//! `FocusGuard.exe --selftest`: prüft alles, was ohne echte Kamera prüfbar ist. Schreibt selftest.log.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::blocker::HostsBlocker;
use crate::blockpage::BlockPageServer;
use crate::camera::{FrameSource, Opener};
use crate::config::Settings;
use crate::controller::Controller;
use crate::detector::{Detector, Rgb, Rule};
use crate::session::FocusSession;
use crate::stats::Stats;
use crate::ui::FocusApp;

struct Tmp(std::path::PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!(
            "focusguard-selftest-{tag}-{}-{}",
            std::process::id(),
            crate::session::now() as u64
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn check(c: bool, what: &str) -> Result<(), String> {
    if c {
        Ok(())
    } else {
        Err(what.to_string())
    }
}

fn t_assets() -> Result<String, String> {
    let w = crate::alarm::siren_wav();
    check(w.len() > 40_000, "Alarm-Ton zu kurz")?;
    check(
        crate::timefmt::parse_minutes("1:15") == Some(75),
        "Zeiteingabe 1:15",
    )?;
    check(
        crate::timefmt::parse_minutes("2h") == Some(120),
        "Zeiteingabe 2h",
    )?;
    Ok("Alarm-Ton, Zeiteingabe".into())
}

fn t_models() -> Result<String, String> {
    let t = Instant::now();
    let mut d = Detector::new(Rule::default()).map_err(|e| format!("{e:#}"))?;
    let blank = Rgb {
        w: 640,
        h: 480,
        data: vec![0; 640 * 480 * 3],
    };
    let f = d.process(&blank).map_err(|e| format!("{e:#}"))?;
    check(!f.in_hand, "Leerbild als Handy erkannt")?;
    // zweites Mal (neue Session): darf nicht an der ONNX-Umgebung scheitern
    let mut d2 = Detector::new(Rule::default()).map_err(|e| format!("zweiter Start: {e:#}"))?;
    d2.process(&blank).map_err(|e| format!("{e:#}"))?;
    Ok(format!(
        "Handy- und Hand-Modell laden + Leerbild ({} ms)",
        t.elapsed().as_millis()
    ))
}

fn t_blocker() -> Result<String, String> {
    let tmp = Tmp::new("hosts");
    let p = tmp.0.join("hosts");
    std::fs::write(&p, b"127.0.0.1 localhost\r\n").map_err(|e| e.to_string())?;
    let b = HostsBlocker::at(&p);
    b.block(&["youtube.com"]).map_err(|e| e.0)?;
    check(b.is_blocked(), "nicht gesperrt")?;
    b.unblock().map_err(|e| e.0)?;
    check(
        std::fs::read(&p).unwrap_or_default() == b"127.0.0.1 localhost\r\n",
        "Hosts-Datei nicht byte-genau",
    )?;
    let real = crate::blocker::default_hosts_path();
    Ok(format!(
        "sperren/entsperren byte-genau. Echte Hosts-Datei {} ({})",
        real.display(),
        match (
            HostsBlocker::system().can_write(),
            cfg!(target_os = "macos")
        ) {
            (true, _) => "beschreibbar",
            (false, true) => "Helfer noch nicht eingerichtet: passiert beim ersten Play (Passwort)",
            (false, false) => "NICHT beschreibbar: ohne Admin-Rechte gestartet",
        }
    ))
}

fn t_blockpage() -> Result<String, String> {
    use std::io::{Read, Write};
    let tmp = Tmp::new("certs");
    let store: Arc<dyn crate::certs::CertStore> = Arc::new(NoStore);
    let hp = crate::certs::HttpsPage::new(&tmp.0, store);
    let domains = vec!["youtube.com".to_string(), "instagram.com".to_string()];
    let _ = hp.setup(&domains); // Installation schlägt mit NoStore absichtlich fehl, Dateien sind trotzdem da
    let tls = hp.tls_paths().ok_or("Zertifikat nicht erzeugt")?;
    let srv = BlockPageServer::start(Arc::new(|| 600.0), Some(tls), 0, 0);
    let port = srv
        .http_port
        .ok_or(format!("http-Server: {:?}", srv.problems))?;
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    s.write_all(b"GET / HTTP/1.1\r\nHost: youtube.com\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut body = String::new();
    s.read_to_string(&mut body).map_err(|e| e.to_string())?;
    check(
        body.to_uppercase().contains("NEIN, NOCH NICHT"),
        "Sperrtext fehlt",
    )?;
    drop(srv);
    let ca = std::fs::read(hp.dir.join("ca.cer")).map_err(|e| e.to_string())?;
    let (ok, msg) = hp.verify(&domains, Some(&ca));
    check(ok, &msg)?;
    Ok(format!(
        "Sperrseite http + https, Zertifikat gültig{}",
        real_port_check()?
    ))
}

/// Die echte Sperrseite auf Port 80 (wie im Fokus). Belegt (Focus Guard läuft schon): nur Hinweis.
fn real_port_check() -> Result<String, String> {
    use std::io::{Read, Write};
    let srv = BlockPageServer::start(Arc::new(|| 600.0), None, 80, 0);
    let Some(port) = srv.http_port else {
        return Ok(format!(
            ". Port 80: Hinweis (kein Fehler): {}",
            srv.problems.join("; ")
        ));
    };
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port))
        .map_err(|e| format!("Port 80 belegt, aber keine Antwort: {e}"))?;
    s.write_all(b"GET / HTTP/1.1\r\nHost: youtube.com\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut body = String::new();
    s.read_to_string(&mut body).map_err(|e| e.to_string())?;
    check(
        body.to_uppercase().contains("NEIN, NOCH NICHT"),
        "Port 80: Sperrtext fehlt",
    )?;
    Ok(". Port 80 antwortet".into())
}

struct NoStore;
impl crate::certs::CertStore for NoStore {
    fn install(&self, _: &std::path::Path) -> Result<(), String> {
        Err("Selbsttest installiert nichts".into())
    }
    fn remove(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn contains(&self, _: &str) -> bool {
        false
    }
}

struct Blank;
impl FrameSource for Blank {
    fn read(&mut self) -> Result<Option<Rgb>, String> {
        std::thread::sleep(Duration::from_millis(30));
        Ok(Some(Rgb {
            w: 64,
            h: 48,
            data: vec![20; 64 * 48 * 3],
        }))
    }
}

fn frames(ctx: &eframe::egui::Context, app: &mut FocusApp, n: usize) -> Result<(), String> {
    for _ in 0..n {
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                Default::default(),
                eframe::egui::vec2(560.0, 680.0),
            )),
            ..Default::default()
        };
        catch_unwind(AssertUnwindSafe(|| {
            app.tick(ctx);
            let mut out = ctx.run_ui(input, |ui| app.draw(ui));
            out.textures_delta.clear(); // ohne Grafikkarte: Texturen bewusst verwerfen
        }))
        .map_err(|_| "Oberfläche abgestürzt".to_string())?;
    }
    Ok(())
}

fn t_ui() -> Result<String, String> {
    let tmp = Tmp::new("ui");
    std::fs::write(tmp.0.join("hosts"), b"127.0.0.1 localhost\r\n").map_err(|e| e.to_string())?;
    let blocker = HostsBlocker::at(tmp.0.join("hosts"));
    let stats = Stats::open(Some(tmp.0.join("stats.json")));
    let session = FocusSession::new(blocker, stats, Some(tmp.0.join("session.json")), None);
    let settings = Settings {
        https_prompted: true,
        schedule_on: false,
        ..Settings::default()
    };
    let opener: Opener = Arc::new(|_| Ok(Box::new(Blank) as Box<dyn FrameSource>));
    let ctl = Controller::new(
        settings,
        Some(tmp.0.join("settings.json")),
        session,
        None,
        opener,
        (0, 0),
        Arc::new(|| {}),
    );
    let ctx = eframe::egui::Context::default();
    let mut app = FocusApp::create(&ctx, ctl, 1);
    frames(&ctx, &mut app, 3)?;
    app.set_duration(25);
    app.step(true);
    check(app.minutes() == 30, "Dauer-Knöpfe wirken nicht")?;
    app.open_sites();
    frames(&ctx, &mut app, 2)?;
    app.close_dialogs();
    app.start();
    let end = Instant::now() + Duration::from_secs(60);
    while !app.controller().active() && Instant::now() < end {
        frames(&ctx, &mut app, 1)?;
        std::thread::sleep(Duration::from_millis(20));
    }
    check(app.controller().active(), "Fokus startet nicht")?;
    app.open_emergency();
    frames(&ctx, &mut app, 3)?;
    app.close_dialogs();
    check(
        app.controller().finish("emergency", "Selbsttest"),
        "Fokus endet nicht",
    )?;
    frames(&ctx, &mut app, 2)?;
    check(
        !app.controller().session.blocker.is_blocked(),
        "Sperre bleibt nach Ende",
    )?;
    app.controller().shutdown();
    Ok("Fenster baut auf, Dauer einstellbar, Fokus startet und endet".into())
}

fn t_camera() -> Result<String, String> {
    // Nur Info: im CI gibt es keine Kamera. Mac: nicht öffnen, sonst fragt macOS nach der Erlaubnis.
    let names = crate::camera::camera_names();
    if cfg!(target_os = "macos") {
        return Ok(if names.is_empty() {
            "Hinweis (kein Fehler): keine Kamera gefunden".into()
        } else {
            format!("Kameras: {}", names.join(", "))
        });
    }
    match crate::camera::probe(&crate::camera::system_opener(), 0) {
        Ok(()) => Ok("Kamera 0 liefert Bilder".into()),
        Err(e) => Ok(format!("Hinweis (kein Fehler): {e}")),
    }
}

/// Führt alle Prüfungen aus. Gibt (alles ok, Bericht) zurück.
type Step = (&'static str, fn() -> Result<String, String>);

pub fn run() -> (bool, String) {
    let mut ok = true;
    let mut lines = vec![format!(
        "Focus Guard {} Selbsttest",
        env!("CARGO_PKG_VERSION")
    )];
    let steps: [Step; 6] = [
        ("assets", t_assets),
        ("models", t_models),
        ("blocker", t_blocker),
        ("blockpage", t_blockpage),
        ("ui", t_ui),
        ("camera", t_camera),
    ];
    for (name, f) in steps {
        let r = catch_unwind(f).unwrap_or_else(|p| {
            Err(p
                .downcast_ref::<String>()
                .cloned()
                .or(p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or("Absturz".into()))
        });
        match r {
            Ok(m) => lines.push(format!("OK     {name}: {m}")),
            Err(e) => {
                ok = false;
                lines.push(format!("FEHLER {name}: {e}"));
            }
        }
    }
    lines.push(if ok {
        "ALLES OK".into()
    } else {
        "SELBSTTEST FEHLGESCHLAGEN".into()
    });
    (ok, lines.join("\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn selftest_passes() {
        let (ok, report) = super::run();
        println!("{report}");
        assert!(ok, "{report}");
    }
}
