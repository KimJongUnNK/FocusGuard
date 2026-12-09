//! Controller: verbindet Session, Sperrseite, Kamera und Alarm. Kennt keine Oberfläche:
//! die UI ruft `poll()` in jedem Frame und liest Zustand + Meldungen ab.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::alarm::Alarm;
use crate::blockpage::BlockPageServer;
use crate::camera::{probe, CamEvent, CameraWorker, Opener, Wake};
use crate::certs::HttpsPage;
use crate::config::Settings;
use crate::session::{now, FocusSession, Recovered};

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// kurze Info (verschwindet von selbst)
    Info(String, String),
    /// Fehler mit Ursache + nächstem Schritt
    Error(String, String),
}

pub struct Controller {
    pub settings: Settings,
    settings_path: Option<PathBuf>,
    pub session: FocusSession,
    https: Option<Arc<HttpsPage>>,
    ports: (u16, u16),
    blockpage: Option<BlockPageServer>,
    pub alarm: Alarm,
    opener: Opener,
    worker: Option<CameraWorker>,
    tx: Sender<CamEvent>,
    rx: Receiver<CamEvent>,
    wake: Wake,
    probe: Option<(u32, JoinHandle<Result<(), String>>)>,
    violating_since: Option<Instant>,
    https_job: Option<JoinHandle<Result<String, String>>>,
    pub notices: Vec<Notice>,
    apps: Option<crate::apps::AppGuard>,
    app_tx: Sender<String>,
    app_rx: Receiver<String>,
    /// Zuletzt beendete App und wann (für die "Ätsch"-Meldung)
    pub app_blocked: Option<(String, Instant)>,
    /// Fokus vorbei: (Titel, Text) für das Fertig-Fenster
    pub finished: Option<(String, String)>,
    /// Restzeit für die Sperrseite: (Ende in Wanduhr-Zeit, eingefrorene Restzeit während der Pause)
    countdown: Arc<std::sync::Mutex<(f64, Option<f64>)>>,
}

impl Controller {
    pub fn new(
        settings: Settings,
        settings_path: Option<PathBuf>,
        session: FocusSession,
        https: Option<HttpsPage>,
        opener: Opener,
        ports: (u16, u16),
        wake: Wake,
    ) -> Self {
        let (tx, rx) = channel();
        let (app_tx, app_rx) = channel();
        Controller {
            settings,
            settings_path,
            session,
            https: https.map(Arc::new),
            ports,
            blockpage: None,
            alarm: Alarm::default(),
            opener,
            worker: None,
            tx,
            rx,
            wake,
            probe: None,
            violating_since: None,
            https_job: None,
            notices: Vec::new(),
            apps: None,
            app_tx,
            app_rx,
            app_blocked: None,
            finished: None,
            countdown: Arc::new(std::sync::Mutex::new((0.0, None))),
        }
    }

    fn info(&mut self, t: &str, m: impl Into<String>) {
        self.notices.push(Notice::Info(t.into(), m.into()));
    }
    fn error(&mut self, t: &str, m: impl Into<String>) {
        self.notices.push(Notice::Error(t.into(), m.into()));
    }

    pub fn save_settings(&mut self) {
        self.settings.sanitize();
        let r = match &self.settings_path {
            Some(p) => self.settings.save_to(p),
            None => self.settings.save(),
        };
        if let Err(e) = r {
            self.error("Einstellungen nicht gespeichert", format!("{e}"));
        }
    }

    // ---------- Start / Recover ----------

    pub fn recover(&mut self) -> Recovered {
        match self.session.recover() {
            Err(e) => {
                self.error("Alte Session nicht aufgeräumt", e.0);
                Recovered::None
            }
            Ok(Recovered::Resumed) => {
                // Fokus-Art der laufenden Session übernehmen (Apps, Texte, Sperrseite)
                if let Some(p) = self.session.profile() {
                    self.settings.profile = p;
                }
                crate::blockpage::set_profile(self.settings.profile);
                self.start_services();
                self.info("Fokus läuft weiter", "Die letzte Session war noch nicht vorbei.");
                Recovered::Resumed
            }
            Ok(Recovered::Expired) => {
                self.info("Fokus vorbei", "Die Session ist abgelaufen. Die Seiten sind wieder frei.");
                Recovered::Expired
            }
            Ok(r) => r,
        }
    }

    pub fn active(&self) -> bool {
        self.session.active()
    }

    pub fn starting(&self) -> bool {
        self.probe.is_some()
    }

    /// Startet den Fokus. Der Kamera-Check läuft im Hintergrund, `poll()` macht danach weiter.
    pub fn start_session(&mut self, minutes: u32) -> bool {
        if self.active() || self.starting() {
            return false;
        }
        // Mac: beim ersten Mal den Admin-Helfer einrichten (macOS fragt nach dem Passwort)
        #[cfg(target_os = "macos")]
        if self.session.blocker.uses_helper() && !self.session.blocker.can_write() {
            if let Err(e) = crate::macos::setup_helper() {
                self.error("Seiten-Sperre nicht eingerichtet", e);
                return false;
            }
        }
        if !self.session.blocker.can_write() {
            self.error(
                "Keine Administrator-Rechte",
                if cfg!(target_os = "macos") {
                    "Focus Guard darf die Seiten noch nicht sperren. Nochmal Play drücken und das Mac-Passwort eingeben."
                } else {
                    "Ohne Admin-Rechte kann Focus Guard die Seiten nicht sperren. Schließ die App und starte sie neu: \
                     Rechtsklick > Als Administrator ausführen."
                },
            );
            return false;
        }
        if self.settings.sites().is_empty() {
            self.error("Keine Seiten", "Die Liste der gesperrten Seiten ist leer. Trag mindestens eine ein.");
            return false;
        }
        let (opener, idx, wake) = (self.opener.clone(), self.settings.camera_index, self.wake.clone());
        let h = std::thread::spawn(move || {
            let r = probe(&opener, idx);
            wake();
            r
        });
        self.probe = Some((minutes.clamp(1, 480), h));
        true
    }

    fn begin(&mut self, minutes: u32, cam: Result<(), String>) {
        if let Err(why) = cam {
            self.error("Kamera nicht verfügbar", why);
            return;
        }
        let list = self.settings.sites().clone();
        crate::blockpage::set_profile(self.settings.profile);
        if let Err(e) = self.session.start_as(minutes, &list, self.settings.profile) {
            self.error("Seiten nicht gesperrt", e.0);
            return;
        }
        self.settings.last_duration_min = minutes;
        self.save_settings();
        self.start_services();
    }

    fn start_services(&mut self) {
        self.start_blockpage();
        if !self.session.paused() {
            self.start_worker();
        }
        self.start_app_guard();
    }

    /// Sperrseite auf den aktuellen Stand (läuft / pausiert) bringen.
    fn sync_countdown(&self) {
        // Ende in Wanduhr-Zeit umrechnen (die Session kann eine eigene Uhr haben)
        let rem = self.session.remaining();
        if let Ok(mut c) = self.countdown.lock() {
            *c = if self.session.paused() { (0.0, Some(rem)) } else { (now() + rem, None) };
        }
    }

    // ---------- Pause ----------

    pub fn paused(&self) -> bool {
        self.session.paused()
    }

    /// Pause (Klo, Essen holen): Timer steht, Kamera aus. Seiten und Apps bleiben gesperrt.
    pub fn pause(&mut self) -> bool {
        if !self.active() || !self.session.pause() {
            return false;
        }
        if let Some(mut w) = self.worker.take() {
            w.stop(Duration::from_secs(3));
        }
        while self.rx.try_recv().is_ok() {}
        self.end_violation();
        self.sync_countdown();
        true
    }

    pub fn resume(&mut self) -> bool {
        if !self.session.resume() {
            return false;
        }
        self.sync_countdown();
        self.start_worker();
        true
    }

    fn start_app_guard(&mut self) {
        self.apps = None;
        while self.app_rx.try_recv().is_ok() {}
        self.apps = Some(crate::apps::AppGuard::start(
            self.settings.apps().clone(),
            crate::apps::SystemProcs,
            Duration::from_millis(800),
            self.app_tx.clone(),
            self.wake.clone(),
        ));
    }

    pub fn set_app_blocklist(&mut self, list: Vec<String>) {
        *self.settings.apps_mut() = crate::apps::normalize_apps(&list);
        self.save_settings();
    }

    /// Sperrseite hochfahren. Fehler hier schwächen die Sperre nicht (Verbindung bleibt dann abgelehnt).
    fn start_blockpage(&mut self) {
        self.blockpage = None;
        let mut tls = None;
        if let (Some(h), true) = (&self.https, self.settings.https_page) {
            let h = h.clone();
            match h.ensure_current(&self.settings.all_sites()) {
                Ok(()) => tls = h.tls_paths(),
                Err(e) => self.info("Sperrseite nur für http", e),
            }
        }
        self.sync_countdown();
        let cd = self.countdown.clone();
        let remaining = move || match cd.lock() {
            Ok(c) => c.1.unwrap_or(c.0 - now()),
            Err(_) => 0.0,
        };
        let srv = BlockPageServer::start(Arc::new(remaining), tls, self.ports.0, self.ports.1);
        if let Some(p) = srv.problems.first().cloned() {
            self.info("Sperrseite eingeschränkt", p);
        }
        self.blockpage = Some(srv);
    }

    fn start_worker(&mut self) {
        // alte Meldungen einer früheren Session verwerfen
        while self.rx.try_recv().is_ok() {}
        self.worker = Some(CameraWorker::start(&self.settings, self.opener.clone(), self.tx.clone(), self.wake.clone()));
    }

    // ---------- Takt ----------

    /// In jedem UI-Frame aufrufen. Billig, blockiert nie.
    pub fn poll(&mut self) {
        if self.probe.as_ref().is_some_and(|(_, h)| h.is_finished()) {
            let (m, h) = self.probe.take().unwrap();
            let r = h.join().unwrap_or_else(|_| Err("Kamera-Check abgestürzt.".into()));
            self.begin(m, r);
        }
        if self.https_job.as_ref().is_some_and(|h| h.is_finished()) {
            match self.https_job.take().unwrap().join() {
                Ok(Ok(msg)) => {
                    self.info("https-Sperrseite", msg);
                    // Läuft ein Fokus, die Sperrseite gleich mit dem neuen Zertifikat neu starten
                    if self.active() && self.settings.https_page {
                        self.start_blockpage();
                    }
                }
                Ok(Err(e)) => self.error("https-Sperrseite", e),
                Err(_) => self.error("https-Sperrseite", "Einrichtung abgestürzt."),
            }
        }
        while let Ok(ev) = self.rx.try_recv() {
            self.on_cam(ev);
        }
        while let Ok(app) = self.app_rx.try_recv() {
            if self.active() {
                self.app_blocked = Some((app, Instant::now()));
            }
        }
        if self.active() && self.session.pause_left().is_some_and(|l| l <= 0.0) {
            self.resume();
            self.info("Pause vorbei", format!("{} Min. sind um, der Timer läuft weiter.", (crate::session::MAX_PAUSE_SECS / 60.0) as u32));
            if self.settings.alarm_sound {
                self.alarm.chime();
            }
        }
        if self.active() && self.session.expired() {
            self.finish("timer", "");
        }
    }

    fn on_cam(&mut self, ev: CamEvent) {
        if !self.active() || self.paused() {
            return;
        }
        match ev {
            CamEvent::ViolationStart => {
                self.violating_since = Some(Instant::now() - Duration::from_secs_f32(self.settings.grace_seconds));
                self.session.note_phone_event();
                if self.settings.alarm_sound {
                    self.alarm.start();
                }
            }
            CamEvent::ViolationEnd(d) => {
                self.end_violation();
                if d > 0.0 {
                    self.session.stats.add_phone_event(now(), d);
                }
            }
            CamEvent::Problem(m) => self.error("Kamera-Problem", m),
            CamEvent::Recovered => self.info("Kamera wieder da", "Die Erkennung läuft wieder."),
        }
    }

    fn end_violation(&mut self) {
        self.violating_since = None;
        self.alarm.stop();
    }

    /// Sekunden seit das Handy in der Hand ist (None = alles gut).
    pub fn violation_secs(&self) -> Option<u64> {
        self.violating_since.map(|t| t.elapsed().as_secs())
    }

    /// Rote Warnung zeigen?
    pub fn overlay_visible(&self) -> bool {
        self.settings.overlay && self.violating_since.is_some()
    }

    pub fn snoozes_left(&self) -> u32 {
        self.settings.max_false_alarms.saturating_sub(self.session.false_alarms())
    }

    /// Fehlalarm-Pause: Alarm aus, Erkennung pausiert. Begrenzt pro Session.
    pub fn false_alarm(&mut self) -> bool {
        if !self.active() || self.snoozes_left() == 0 {
            return false;
        }
        self.session.note_false_alarm();
        self.session.stats.add_false_alarm(now());
        self.end_violation();
        if let Some(w) = &self.worker {
            w.learn_false_alarm();
            w.snooze(self.settings.snooze_seconds as f64);
        }
        true
    }

    // ---------- Ende ----------

    /// reason: "timer" | "emergency"
    pub fn finish(&mut self, reason: &str, note: &str) -> bool {
        if !self.active() {
            return false;
        }
        if let Some(mut w) = self.worker.take() {
            w.stop(Duration::from_secs(3));
        }
        while let Ok(ev) = self.rx.try_recv() {
            self.on_cam(ev); // Ende eines laufenden Verstoßes noch mitzählen
        }
        self.end_violation();
        match self.session.finish(reason, note, None) {
            Err(e) => {
                self.error(
                    "Seiten bleiben gesperrt",
                    format!("{} Starte Focus Guard als Administrator neu, dann werden sie freigegeben.", e.0),
                );
                self.start_worker();
                false
            }
            Ok(sum) => {
                self.blockpage = None;
                self.apps = None;
                self.app_blocked = None;
                let mins = ((sum.end - sum.start - sum.paused) / 60.0).round() as i64;
                if reason == "timer" {
                    let x = match sum.phone_events {
                        0 => "Kein einziges Mal am Handy. Stark.".to_string(),
                        1 => "1 Mal am Handy erwischt.".to_string(),
                        n => format!("{n} Mal am Handy erwischt."),
                    };
                    let streak = self.session.stats.data.overview(now(), crate::stats::local_offset()).streak;
                    let serie = if streak >= 2 { format!(" {streak} Tage in Folge gelernt!") } else { String::new() };
                    self.finished =
                        Some(("FERTIG!".into(), format!("{mins} Min. {} geschafft. {x}{serie} Seiten und Apps sind wieder frei.", self.settings.profile.name())));
                    if self.settings.alarm_sound {
                        self.alarm.chime();
                    }
                } else {
                    self.info("Fokus abgebrochen", format!("Nach {mins} Min. Die Seiten sind wieder frei."));
                }
                true
            }
        }
    }

    // ---------- https-Sperrseite ----------

    pub fn https_busy(&self) -> bool {
        self.https_job.is_some()
    }

    /// Zertifikat einrichten (an) oder entfernen (aus). Läuft im Hintergrund.
    pub fn set_https(&mut self, on: bool) {
        let Some(h) = self.https.clone() else { return };
        if self.https_job.is_some() {
            return;
        }
        self.settings.https_page = on;
        self.settings.https_prompted = true;
        self.save_settings();
        let domains = self.settings.all_sites();
        let wake = self.wake.clone();
        self.https_job = Some(std::thread::spawn(move || {
            let r = if on {
                h.setup(&domains).map(|_| {
                    let (ok, msg) = h.verify(&domains, None);
                    if ok { msg } else { format!("Zertifikat installiert, aber: {msg}") }
                })
            } else {
                h.teardown().map(|_| "Zertifikat entfernt. Gesperrte https-Seiten zeigen jetzt eine Browser-Fehlerseite.".into())
            };
            wake();
            r
        }));
    }

    pub fn test_https(&mut self) {
        let Some(h) = self.https.clone() else { return };
        if self.https_job.is_some() {
            return;
        }
        let domains = self.settings.all_sites();
        let wake = self.wake.clone();
        self.https_job = Some(std::thread::spawn(move || {
            let (ok, msg) = h.verify(&domains, None);
            wake();
            if ok { Ok(msg) } else { Err(msg) }
        }));
    }

    /// Liste geändert: Sperre und Zertifikat greifen ab der nächsten Session.
    pub fn set_blocklist(&mut self, list: Vec<String>) {
        *self.settings.sites_mut() = crate::config::normalize_blocklist(&list);
        self.save_settings();
    }

    // ---------- Ende der App ----------

    /// App wird beendet. Eine laufende Session bleibt gesperrt und läuft beim nächsten Start weiter.
    pub fn shutdown(&mut self) {
        if let Some((_, h)) = self.probe.take() {
            let end = Instant::now() + Duration::from_secs(3);
            while !h.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        if let Some(mut w) = self.worker.take() {
            w.stop(Duration::from_secs(3));
        }
        self.blockpage = None;
        self.apps = None;
        self.end_violation();
    }

    #[cfg(test)]
    pub(crate) fn inject(&self, ev: CamEvent) {
        let _ = self.tx.send(ev);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::FrameSource;
    use crate::detector::Rgb;
    use crate::session::tests::Env;

    struct Blank;
    impl FrameSource for Blank {
        fn read(&mut self) -> Result<Option<Rgb>, String> {
            std::thread::sleep(Duration::from_millis(20));
            Ok(Some(Rgb { w: 32, h: 24, data: vec![30; 32 * 24 * 3] }))
        }
    }

    fn ctl(e: &Env, opener: Opener) -> Controller {
        let s = Settings {
            blocklist: vec!["youtube.com".into()],
            https_page: false,
            learned_path: Some(e.dir.path().join("learned.json")),
            ..Settings::default()
        };
        Controller::new(s, Some(e.dir.path().join("settings.json")), e.session(), None, opener, (0, 0), Arc::new(|| {}))
    }

    fn ok_cam() -> Opener {
        Arc::new(|_| Ok(Box::new(Blank) as Box<dyn FrameSource>))
    }

    fn wait(c: &mut Controller, cond: impl Fn(&Controller) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !cond(c) && Instant::now() < end {
            c.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(cond(c), "Bedingung nicht erreicht");
    }

    #[test]
    fn cut_profile_blocks_its_own_list_and_is_remembered() {
        let e = Env::new();
        let mut c = ctl(&e, ok_cam());
        c.settings.profile = crate::config::Profile::Schneiden;
        c.settings.cut_blocklist = vec!["netflix.com".into()];
        assert!(c.start_session(10));
        wait(&mut c, |c| c.active());
        let hosts = std::fs::read_to_string(e.dir.path().join("hosts")).unwrap();
        assert!(hosts.contains("netflix.com") && !hosts.contains("youtube.com"), "{hosts}");
        assert_eq!(c.session.profile(), Some(crate::config::Profile::Schneiden));
        // App-Neustart mitten im Fokus: Profil kommt aus der Session, auch wenn die Einstellung anders ist
        c.shutdown();
        let mut c2 = ctl(&e, ok_cam());
        assert_eq!(c2.settings.profile, crate::config::Profile::Lernen);
        c2.recover();
        assert_eq!(c2.settings.profile, crate::config::Profile::Schneiden);
        assert!(c2.finish("timer", ""));
        assert_eq!(c2.session.stats.data.sessions[0].profile, crate::config::Profile::Schneiden);
        assert!(c2.finished.as_ref().unwrap().1.contains("Schneiden geschafft"));
    }

    #[test]
    fn pause_stops_camera_keeps_block_and_freezes_blockpage() {
        let e = Env::new();
        let mut c = ctl(&e, ok_cam());
        assert!(c.start_session(25));
        wait(&mut c, |c| c.active());
        assert!(c.pause() && c.paused() && c.worker.is_none());
        assert!(c.session.blocker.is_blocked());
        c.inject(CamEvent::ViolationStart);
        c.poll();
        assert!(!c.overlay_visible(), "in der Pause kein Alarm");
        e.advance(600.0);
        c.poll();
        assert!(c.paused());
        let frozen = c.countdown.lock().unwrap().1.unwrap();
        assert!((frozen - 25.0 * 60.0).abs() < 2.0, "{frozen}");
        assert!(c.resume() && !c.paused() && c.worker.is_some());
        assert!(c.countdown.lock().unwrap().1.is_none());
        // überlange Pause: läuft nach 15 Min. von selbst weiter
        assert!(c.pause());
        e.advance(crate::session::MAX_PAUSE_SECS + 1.0);
        c.poll();
        assert!(!c.paused() && c.active() && c.worker.is_some());
        c.finish("emergency", "");
    }

    #[test]
    fn full_session_with_violation_and_false_alarm() {
        let e = Env::new();
        let mut c = ctl(&e, ok_cam());
        assert!(c.start_session(25));
        assert!(!c.start_session(25), "kein Doppelstart");
        wait(&mut c, |c| c.active());
        assert!(c.session.blocker.is_blocked());
        assert_eq!(Settings::load_from(&e.dir.path().join("settings.json")).last_duration_min, 25);
        let port = c.blockpage.as_ref().unwrap().http_port.unwrap();
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        use std::io::{Read, Write};
        s.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
        let mut body = String::new();
        s.read_to_string(&mut body).unwrap();
        assert!(body.contains("Noch 25 Min."), "{body}");

        c.inject(CamEvent::ViolationStart);
        c.poll();
        assert!(c.overlay_visible() && c.alarm.playing && c.violation_secs().unwrap() >= 2);
        assert_eq!(c.snoozes_left(), 3);
        assert!(c.false_alarm());
        assert!(!c.overlay_visible() && !c.alarm.playing && c.snoozes_left() == 2);
        c.inject(CamEvent::ViolationStart);
        c.poll();
        c.inject(CamEvent::ViolationEnd(4.0));
        c.poll();
        assert!(!c.overlay_visible() && !c.alarm.playing);

        e.advance(25.0 * 60.0);
        c.poll();
        assert!(!c.active() && !c.session.blocker.is_blocked());
        assert!(c.blockpage.is_none());
        let st = &c.session.stats.data;
        assert_eq!(st.phone_events.len(), 1);
        assert_eq!(st.false_alarms.len(), 1);
        assert_eq!(st.sessions[0].ended_by, "timer");
        assert!(c.finished.as_ref().is_some_and(|(t, m)| t == "FERTIG!" && m.contains("2 Mal am Handy")));
    }

    #[test]
    fn camera_failure_blocks_nothing() {
        let e = Env::new();
        let mut c = ctl(&e, Arc::new(|_| Err("Keine Kamera gefunden.".into())));
        assert!(c.start_session(10));
        wait(&mut c, |c| !c.starting());
        assert!(!c.active() && !c.session.blocker.is_blocked());
        assert_eq!(c.notices.last(), Some(&Notice::Error("Kamera nicht verfügbar".into(), "Keine Kamera gefunden.".into())));
    }

    #[test]
    fn emergency_exit_and_resume_after_crash() {
        let e = Env::new();
        let mut c = ctl(&e, ok_cam());
        c.start_session(60);
        wait(&mut c, |c| c.active());
        c.shutdown(); // App zu, Session läuft weiter
        drop(c);
        let mut c2 = ctl(&e, ok_cam());
        assert_eq!(c2.recover(), Recovered::Resumed);
        assert!(c2.active() && c2.blockpage.is_some());
        assert!(c2.finish("emergency", "Notfall Familie"));
        assert!(!c2.session.blocker.is_blocked());
        assert_eq!(c2.session.stats.data.sessions[0].note, "Notfall Familie");
        assert!(!c2.false_alarm());
    }

    #[test]
    fn no_admin_rights_is_explained() {
        let e = Env::new();
        let mut c = ctl(&e, ok_cam());
        c.session.blocker = crate::blocker::HostsBlocker::at(e.dir.path().join("gibtsnicht").join("hosts"));
        assert!(!c.start_session(10));
        assert!(matches!(c.notices.last(), Some(Notice::Error(t, _)) if t == "Keine Administrator-Rechte"));
    }
}
