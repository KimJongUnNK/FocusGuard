//! Focus Guard
//!
//!   FocusGuard.exe              App starten (Windows fragt nach Admin-Rechten)
//!   FocusGuard.exe --cleanup    Notfall: Seiten-Sperre + https-Zertifikat entfernen, Session löschen
//!   FocusGuard.exe --selftest   Modelle, Sperre, Sperrseite, Oberfläche prüfen (schreibt selftest.log)

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::sync::Arc;

use focus_guard::{
    blocker::HostsBlocker, camera, certs::HttpsPage, config::Settings, controller::Controller, paths::data_dir,
    platform, session::FocusSession, stats::Stats, ui::FocusApp,
};

const TITLE: &str = "Focus Guard";

fn crash_log(info: &std::panic::PanicHookInfo<'_>) {
    let path = data_dir().join("crash.log");
    let text = format!(
        "Focus Guard {} ist abgestürzt ({:.0}).\n{info}\n\n{}",
        env!("CARGO_PKG_VERSION"),
        focus_guard::session::now(),
        std::backtrace::Backtrace::force_capture()
    );
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(&path, text);
}

fn cmd_selftest() -> i32 {
    let (ok, report) = focus_guard::selftest::run();
    let log = data_dir().join("selftest.log");
    let _ = std::fs::create_dir_all(data_dir());
    let _ = std::fs::write(&log, &report);
    println!("{report}");
    if ok { 0 } else { 1 }
}

fn cmd_cleanup() -> i32 {
    let mut msgs = Vec::new();
    let mut ok = true;
    match HostsBlocker::system().unblock() {
        Ok(true) => msgs.push("Sperre entfernt. Alle Seiten sind wieder frei.".to_string()),
        Ok(false) => msgs.push("Es war keine Sperre aktiv.".to_string()),
        Err(e) => {
            ok = false;
            msgs.push(format!("Fehler: {}", e.0));
        }
    }
    let _ = std::fs::remove_file(data_dir().join("session.json"));
    let hp = HttpsPage::system();
    if hp.meta().is_some() {
        match hp.teardown() {
            Ok(()) => msgs.push("https-Zertifikat entfernt.".into()),
            Err(e) => {
                ok = false;
                msgs.push(e);
            }
        }
        let mut s = Settings::load();
        s.https_page = false;
        let _ = s.save();
    }
    platform::message_box(&msgs.join("\n"), !ok);
    if ok { 0 } else { 1 }
}

fn icon() -> Option<eframe::egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some(eframe::egui::IconData { rgba: img.into_raw(), width: w, height: h })
}

fn run_app() -> i32 {
    let _ = std::fs::create_dir_all(data_dir());
    // Nur eine Instanz: sonst kämpfen zwei um Hosts-Datei und Kamera
    let lock_file = match std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(data_dir().join("app.lock")) {
        Ok(f) => f,
        Err(e) => {
            platform::message_box(&format!("Datenordner nicht beschreibbar ({}): {e}", data_dir().display()), true);
            return 1;
        }
    };
    let mut lock = fd_lock::RwLock::new(lock_file);
    // Nach einem Update startet die neue exe, während die alte noch schließt: kurz auf die Sperre warten
    if std::env::args().any(|a| a == "--updated") {
        for _ in 0..100 {
            if lock.try_write().is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }
    let _guard = match lock.try_write() {
        Ok(g) => g,
        Err(_) => {
            if !platform::focus_existing_window(TITLE) {
                platform::message_box("Focus Guard läuft bereits.", false);
            }
            return 0;
        }
    };

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([560.0, 680.0])
        .with_min_inner_size([420.0, 560.0])
        .with_app_id("focus-guard");
    if let Some(i) = icon() {
        viewport = viewport.with_icon(Arc::new(i));
    }
    // Erst wgpu (DirectX 12/Vulkan, auch Software-Fallback), sonst OpenGL: Fenster muss auf jedem Rechner aufgehen.
    let started = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut r = Ok(());
    for renderer in [eframe::Renderer::Wgpu, eframe::Renderer::Glow] {
        let options = eframe::NativeOptions { viewport: viewport.clone(), renderer, centered: true, persist_window: false, ..Default::default() };
        let started2 = started.clone();
        r = eframe::run_native(
            TITLE,
            options,
            Box::new(move |cc| {
                started2.store(true, std::sync::atomic::Ordering::SeqCst);
                let ctx = cc.egui_ctx.clone();
                let blocker = HostsBlocker::system();
                let session = FocusSession::new(blocker, Stats::open(None), None, None);
                let ctl = Controller::new(
                    Settings::load(),
                    None,
                    session,
                    Some(HttpsPage::system()),
                    camera::system_opener(),
                    (80, 443),
                    Arc::new(move || ctx.request_repaint()),
                );
                Ok(Box::new(FocusApp::new(cc, ctl, platform::monitor_count())))
            }),
        );
        // Nur neu versuchen, wenn die App gar nicht erst lief (Grafik-Start gescheitert)
        if r.is_ok() || started.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
    }
    if let Err(e) = r {
        platform::message_box(
            &format!(
                "Das Fenster konnte nicht starten: {e}\n\nGrafiktreiber aktuell? Eine laufende Session bleibt gesperrt; \
                 zum Freigeben FocusGuard.exe --cleanup ausführen."
            ),
            true,
        );
        return 1;
    }
    0
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        crash_log(info);
        eprintln!("{info}");
    }));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = if args.iter().any(|a| a == "--selftest") {
        cmd_selftest()
    } else if args.iter().any(|a| a == "--cleanup") {
        cmd_cleanup()
    } else if args.iter().any(|a| a == "--version") {
        println!("Focus Guard {}", env!("CARGO_PKG_VERSION"));
        0
    } else {
        let r = std::panic::catch_unwind(run_app);
        match r {
            Ok(c) => c,
            Err(_) => {
                platform::message_box(
                    &format!(
                        "Focus Guard ist abgestürzt. Details: {}\n\nEine laufende Session bleibt gesperrt und läuft beim \
                         nächsten Start weiter.",
                        data_dir().join("crash.log").display()
                    ),
                    true,
                );
                1
            }
        }
    };
    std::process::exit(code);
}
