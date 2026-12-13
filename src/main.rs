//! Focus Guard
//!
//!   FocusGuard.exe              App starten (Windows fragt nach Admin-Rechten)
//!   FocusGuard.exe --cleanup    Notfall: Seiten-Sperre + https-Zertifikat entfernen, Session löschen
//!   FocusGuard.exe --selftest   Modelle, Sperre, Sperrseite, Oberfläche prüfen (schreibt selftest.log)
//!   FocusGuard.exe --install    nur installieren (Programme, Startmenü, Desktop, Apps-Liste), nicht starten
//!   FocusGuard.exe --uninstall  alles wieder entfernen (so ruft es auch Einstellungen → Apps auf); --quiet ohne Fragen
//!   FocusGuard.exe --portable   ohne Installation direkt starten

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::sync::Arc;

use focus_guard::{
    blocker::HostsBlocker, camera, certs::HttpsPage, config::Settings, controller::Controller,
    paths::data_dir, platform, session::FocusSession, stats::Stats, ui::FocusApp,
};

const TITLE: &str = "Focus Guard";

/// Erste Zeile der letzten Panik, für die Absturz-Meldung.
static LAST_PANIC: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Hier merkt sich die App, dass wgpu abgestürzt ist: dann startet sie mit OpenGL.
fn renderer_file() -> std::path::PathBuf {
    data_dir().join("renderer.txt")
}

fn crash_log(info: &std::panic::PanicHookInfo<'_>) {
    let msg = info
        .payload_as_str()
        .unwrap_or("unbekannter Fehler")
        .to_string();
    if msg.contains("wgpu") {
        let _ = std::fs::write(renderer_file(), "glow");
    }
    if let Ok(mut m) = LAST_PANIC.lock() {
        *m = msg.lines().take(4).collect::<Vec<_>>().join("\n");
    }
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
    if ok {
        0
    } else {
        1
    }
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
    if ok {
        0
    } else {
        1
    }
}

/// Die heruntergeladene exe installiert sich selbst und startet dann die installierte Kopie.
/// None: hier weiterlaufen. Some(code): fertig, diese Instanz beenden.
#[cfg(windows)]
fn self_install(args: &[String]) -> Option<i32> {
    use focus_guard::install::{self, Plan};
    if args.iter().any(|a| a == "--portable") {
        return None;
    }
    let me = std::env::current_exe().ok()?;
    let target = install::installed_exe();
    let launch = |exe: &std::path::Path| std::process::Command::new(exe).args(args).spawn().is_ok();
    match install::plan(
        &me,
        &target,
        target.exists(),
        install::installed_version().as_deref(),
        env!("CARGO_PKG_VERSION"),
    ) {
        Plan::RunHere => {
            // Nach Updates Version im Apps-Eintrag auffrischen, fehlende Verknüpfungen wiederherstellen
            let _ = install::ensure_registered(&me);
            None
        }
        Plan::LaunchInstalled => launch(&target).then_some(0),
        Plan::InstallThenLaunch => match install::install_self() {
            Ok(exe) if launch(&exe) => Some(0),
            Ok(_) => None,
            Err(e) => {
                platform::message_box(
                    &format!("Installation fehlgeschlagen: {e:#}\n\nFocus Guard startet jetzt ohne Installation."),
                    true,
                );
                None
            }
        },
    }
}

#[cfg(not(windows))]
fn self_install(_: &[String]) -> Option<i32> {
    None
}

fn cmd_install() -> i32 {
    match focus_guard::install::install_self() {
        Ok(exe) => {
            if let Err(e) = focus_guard::install::set_autostart(Settings::load().autostart) {
                eprintln!("{e:#}");
            }
            println!("Installiert: {}", exe.display());
            0
        }
        Err(e) => {
            eprintln!("Installation fehlgeschlagen: {e:#}");
            1
        }
    }
}

fn cmd_uninstall(quiet: bool) -> i32 {
    let say = |text: &str, error: bool| {
        if quiet {
            eprintln!("{text}");
        } else {
            platform::message_box(text, error);
        }
    };
    let data = data_dir();
    if focus_guard::install::session_running(&data, focus_guard::session::now()) {
        say(
            "Gerade läuft eine Fokus-Session. Deinstallieren geht erst, wenn sie vorbei ist.",
            true,
        );
        return 1;
    }
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join("app.lock"));
    if let Ok(f) = lock_file {
        let mut lock = fd_lock::RwLock::new(f);
        if lock.try_write().is_err() {
            say("Focus Guard läuft noch. Bitte erst das Fenster schließen, dann nochmal deinstallieren.", true);
            return 1;
        }
    }
    // Sperre, Zertifikat und Verknüpfungen weg; Programmordner verschwindet, sobald dieser Prozess endet
    let _ = HostsBlocker::system().unblock();
    let hp = HttpsPage::system();
    if hp.meta().is_some() {
        let _ = hp.teardown();
    }
    let errors = focus_guard::install::uninstall_files();
    let purge = args_has("--purge") || (!quiet && platform::ask("Focus Guard ist entfernt.\n\nStatistik, Einstellungen und gelernte Fehlalarme auch löschen?"));
    if purge {
        let _ = std::fs::remove_dir_all(&data);
    }
    if !errors.is_empty() {
        say(
            &format!("Nicht alles ließ sich entfernen:\n{}", errors.join("\n")),
            true,
        );
        return 1;
    }
    0
}

/// Mac-Helfer (läuft über sudo als root): nur Focus-Guard-Block in /etc/hosts setzen oder entfernen.
#[cfg(target_os = "macos")]
fn cmd_hosts_helper(args: &[String]) -> i32 {
    if !focus_guard::macos::is_root() {
        eprintln!("Nur als Helfer (root) erlaubt.");
        return 2;
    }
    let blocker = HostsBlocker::direct_system();
    let r = if args.first().map(String::as_str) == Some("--hosts-unblock") {
        blocker.unblock().map(|_| ())
    } else {
        // Domains selbst prüfen: der Helfer vertraut dem Aufrufer nicht
        let list = focus_guard::config::normalize_blocklist(&args[1..]);
        if list.is_empty() {
            eprintln!("Keine gültigen Domains.");
            return 2;
        }
        blocker.block(&list).map(|_| ())
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}", e.0);
            1
        }
    }
}

fn args_has(flag: &str) -> bool {
    std::env::args().any(|a| a == flag)
}

fn icon() -> Option<eframe::egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .ok()?
        .into_rgba8();
    let (w, h) = img.dimensions();
    Some(eframe::egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

fn run_app() -> i32 {
    let _ = std::fs::create_dir_all(data_dir());
    // Nur eine Instanz: sonst kämpfen zwei um Hosts-Datei und Kamera
    let lock_file = match std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data_dir().join("app.lock"))
    {
        Ok(f) => f,
        Err(e) => {
            platform::message_box(
                &format!(
                    "Datenordner nicht beschreibbar ({}): {e}",
                    data_dir().display()
                ),
                true,
            );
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
            // Autostart, aber Focus Guard läuft schon: still beenden
            if std::env::args().any(|a| a == "--autostart") {
                return 0;
            }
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
    // Grafik-Ausgabe: wgpu, nach einem wgpu-Absturz OpenGL (glow). Gemerkt in renderer.txt.
    // Windows: OpenGL (glow) als Standard. wgpu zeichnete dort Zusatzfenster (Ätsch, Fertig) weiß und stürzte
    // beim Alarm-Fenster ab; glow ist erprobt und braucht weniger RAM. renderer.txt = "wgpu" erzwingt wgpu
    // (schreibt der Fallback, wenn OpenGL auf einem Rechner nicht startet).
    let saved = std::fs::read_to_string(renderer_file())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let glow = match saved.as_str() {
        "glow" => true,
        "wgpu" => false,
        _ => cfg!(windows),
    };
    let renderer = if glow {
        eframe::Renderer::Glow
    } else {
        eframe::Renderer::Wgpu
    };
    let options = eframe::NativeOptions {
        viewport,
        renderer,
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    let started2 = started.clone();
    let r = eframe::run_native(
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
    if let Err(e) = r {
        // Grafik-Start gescheitert: einmal mit der anderen Ausgabe neu starten (ein zweites Fenstersystem im
        // selben Prozess geht nicht). FG_RENDERER_RETRY verhindert eine Endlosschleife.
        if !started.load(std::sync::atomic::Ordering::SeqCst)
            && std::env::var_os("FG_RENDERER_RETRY").is_none()
        {
            let other = if glow { "wgpu" } else { "glow" };
            let _ = std::fs::write(renderer_file(), other);
            drop(_guard);
            let args: Vec<String> = std::env::args()
                .skip(1)
                .filter(|a| a != "--updated")
                .collect();
            if let Ok(exe) = std::env::current_exe() {
                if std::process::Command::new(exe)
                    .args(&args)
                    .arg("--updated")
                    .env("FG_RENDERER_RETRY", "1")
                    .spawn()
                    .is_ok()
                {
                    return 0;
                }
            }
        }
        let _ = std::fs::remove_file(renderer_file()); // nächster Start probiert wieder beides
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
    #[cfg(target_os = "macos")]
    if matches!(
        args.first().map(String::as_str),
        Some("--hosts-block" | "--hosts-unblock")
    ) {
        std::process::exit(cmd_hosts_helper(&args));
    }
    #[cfg(target_os = "macos")]
    if args.first().map(String::as_str) == Some("--mac-setup-script") {
        match focus_guard::macos::current_setup_script() {
            Ok(s) => println!("{s}"),
            Err(e) => eprintln!("{e}"),
        }
        std::process::exit(0);
    }
    // Windows: die exe fordert keine Admin-Rechte mehr an (Windows fragte sonst bei jedem Klick "Ja?").
    // Ohne Admin-Rechte gestartet: über die installierte Aufgabe mit Rechten starten (ohne Nachfrage),
    // sonst einmal fragen (erster Start, Installation).
    #[cfg(windows)]
    if !platform::is_elevated() && !args.iter().any(|a| a == "--version" || a == "--selftest") {
        let plain = args.iter().all(|a| a == "--autostart");
        if plain && focus_guard::install::launch_via_task() {
            std::process::exit(0);
        }
        if platform::relaunch_elevated(&args) {
            std::process::exit(0);
        }
        platform::message_box("Focus Guard braucht einmal Administrator-Rechte, um Seiten sperren zu können. Bitte nochmal öffnen und \"Ja\" klicken.", true);
        std::process::exit(1);
    }
    let code = if args.iter().any(|a| a == "--selftest") {
        cmd_selftest()
    } else if args.iter().any(|a| a == "--cleanup") {
        cmd_cleanup()
    } else if args.iter().any(|a| a == "--uninstall") {
        cmd_uninstall(args.iter().any(|a| a == "--quiet"))
    } else if args.iter().any(|a| a == "--install") {
        cmd_install()
    } else if args.iter().any(|a| a == "--version") {
        println!("Focus Guard {}", env!("CARGO_PKG_VERSION"));
        0
    } else if let Some(code) = self_install(&args) {
        code
    } else {
        let r = std::panic::catch_unwind(run_app);
        match r {
            Ok(c) => c,
            Err(_) => {
                let reason = LAST_PANIC.lock().map(|m| m.clone()).unwrap_or_default();
                // Fokus läuft? Sofort neu starten (mit OpenGL, falls die Grafik schuld war): Sperre, Kamera und
                // App-Sperre laufen ohne Klick weiter. --updated wartet, bis diese Instanz ihre Sperre freigibt.
                let running =
                    focus_guard::install::session_running(&data_dir(), focus_guard::session::now());
                let restarted = running
                    && std::env::current_exe()
                        .is_ok_and(|exe| focus_guard::update::relaunch(&exe).is_ok());
                if !restarted {
                    platform::message_box(
                        &format!(
                            "Focus Guard ist abgestürzt:\n{reason}\n\nEinfach neu starten, beim nächsten Mal nimmt Focus Guard \
                             wenn nötig eine andere Grafik-Ausgabe. Details: {}",
                            data_dir().join("crash.log").display()
                        ),
                        true,
                    );
                }
                1
            }
        }
    };
    std::process::exit(code);
}
