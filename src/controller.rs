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

/// Zeitplan-Zustand, den auch die Sperrseite (anderer Thread) liest
#[derive(Default)]
pub struct Sched {
    /// Ein Fokus läuft: der hat Vorrang, keine Freigaben
    pub focus: bool,
    /// Ende des Zeitfensters (Unix-Sekunden), None = gerade kein Zeitplan
    pub until: Option<f64>,
    pub label: String,
    pub list: Vec<String>,
    pub unlocks: crate::schedule::Unlocks,
    pub minutes: u32,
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
    /// Läuft in diesem Fokus die Handy-Erkennung? (Kamera an und beim Start gefunden)
    cam_live: bool,
    /// Lief die Erkennung in diesem Fokus überhaupt mal? (für den Fertig-Text)
    cam_used: bool,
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
    /// Zeitplan (geteilt mit der Sperrseite): Fenster, Liste, Freigaben
    sched: Arc<std::sync::Mutex<Sched>>,
    /// Was der Zeitplan zuletzt in die Hosts-Datei geschrieben hat (None = nichts von ihm)
    sched_applied: Option<Vec<String>>,
    sched_err: bool,
    /// Letzter fehlgeschlagener Zeitplan-Stand und ab wann wieder probiert wird (nicht in jedem Frame:
    /// am Mac startet jeder Versuch einen Prozess)
    sched_retry: Option<(Option<Vec<String>>, Instant)>,
    /// Timer abgelaufen, Freigeben schlug fehl: ab wann wieder probieren (nicht in jedem Frame)
    finish_retry: Option<Instant>,
    /// Wann die Taskleisten-Uhr zuletzt nachversteckt wurde
    clock_check: Instant,
    /// Mega-Fokus: Laptop und Bildschirm wach halten
    pub awake: crate::awake::Awake,
    /// Mega-Fokus frisch gestartet: beim ersten Durchgang alles schließen (nicht nach Neustart der App)
    mega_clean: bool,
    /// Wie oft im Mega-Fokus die Brave-Startseite geöffnet wurde (für Tests)
    pub brave_opened: u32,
    /// Brave ist auf die Startseite beschränkt (oder es wurde versucht)
    browser_locked: bool,
    unlock_tx: Sender<(String, String)>,
    unlock_rx: Receiver<(String, String)>,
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
        let (unlock_tx, unlock_rx) = channel();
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
            cam_live: false,
            cam_used: false,
            violating_since: None,
            https_job: None,
            notices: Vec::new(),
            apps: None,
            app_tx,
            app_rx,
            app_blocked: None,
            finished: None,
            countdown: Arc::new(std::sync::Mutex::new((0.0, None))),
            sched: Arc::new(std::sync::Mutex::new(Sched::default())),
            sched_applied: None,
            sched_err: false,
            sched_retry: None,
            finish_retry: None,
            clock_check: Instant::now(),
            awake: crate::awake::Awake::default(),
            mega_clean: false,
            brave_opened: 0,
            browser_locked: false,
            unlock_tx,
            unlock_rx,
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
                self.cam_live = self.settings.camera_on;
                self.cam_used = self.cam_live;
                self.start_services();
                self.apply_clock();
                self.info(
                    "Fokus läuft weiter",
                    "Die letzte Session war noch nicht vorbei.",
                );
                Recovered::Resumed
            }
            Ok(Recovered::Expired) => {
                crate::clock::restore();
                crate::browser_lock::unlock();
                self.info(
                    "Fokus vorbei",
                    "Die Session ist abgelaufen. Die Seiten sind wieder frei.",
                );
                Recovered::Expired
            }
            Ok(r) => {
                crate::clock::restore(); // Absturz in einem Fokus: Uhr wieder einblenden
                crate::browser_lock::unlock();
                r
            }
        }
    }

    /// Mega-Fokus: Brave nur auf die Startseite (wenn Brave erlaubt und eine Startseite gesetzt ist).
    fn apply_browser_lock(&mut self, mega: bool) {
        let want = mega
            && !self.settings.mega_brave_url.trim().is_empty()
            && self
                .settings
                .mega_list(self.settings.profile)
                .iter()
                .any(|a| a == "brave");
        if want == self.browser_locked {
            return;
        }
        self.browser_locked = want;
        if want {
            let hosts = crate::browser_lock::allowed_hosts(self.settings.mega_brave_url.trim());
            if let Err(e) = crate::browser_lock::lock(&hosts) {
                self.info("Brave nicht beschränkt", e);
            }
        } else {
            crate::browser_lock::unlock();
        }
    }

    /// Uhr unten rechts: im Fokus aus (wenn eingestellt), sonst wie vorher.
    fn apply_clock(&mut self) {
        if self.active() && self.settings.hide_clock {
            crate::clock::hide();
        } else {
            crate::clock::restore();
        }
        self.clock_check = Instant::now();
    }

    /// Uhr im Fokus ausblenden an/aus. Wirkt sofort.
    pub fn set_hide_clock(&mut self, on: bool) {
        self.settings.hide_clock = on;
        self.save_settings();
        self.apply_clock();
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
            self.error(
                "Keine Seiten",
                "Die Liste der gesperrten Seiten ist leer. Trag mindestens eine ein.",
            );
            return false;
        }
        if !self.settings.camera_on {
            // Ohne Kamera: sofort los, nur Seiten- und App-Sperre
            self.begin(minutes.clamp(1, crate::timefmt::MAX_MINUTES), None);
            return self.active();
        }
        let (opener, idx, wake) = (
            self.opener.clone(),
            self.settings.camera_index,
            self.wake.clone(),
        );
        let h = std::thread::spawn(move || {
            let r = probe(&opener, idx);
            wake();
            r
        });
        self.probe = Some((minutes.clamp(1, crate::timefmt::MAX_MINUTES), h));
        true
    }

    /// cam: None = Kamera ausgeschaltet, Some(Err) = Kamera gewollt, aber nicht da.
    fn begin(&mut self, minutes: u32, cam: Option<Result<(), String>>) {
        let cam_err = match &cam {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        };
        let list = self.settings.sites().clone();
        crate::blockpage::set_profile(self.settings.profile);
        if let Err(e) = self.session.start_as(minutes, &list, self.settings.profile) {
            self.error("Seiten nicht gesperrt", e.0);
            return;
        }
        if self.settings.mega {
            self.session.set_mega(true);
            self.mega_clean = true;
        }
        self.settings.last_duration_min = minutes;
        self.save_settings();
        self.cam_live = matches!(cam, Some(Ok(())));
        self.cam_used = self.cam_live;
        self.start_services();
        self.apply_clock();
        if let Some(why) = cam_err {
            // Fokus läuft trotzdem, nur ohne Handy-Erkennung
            self.info(
                "Fokus ohne Kamera",
                format!(
                    "{why} Seiten und Apps sind trotzdem gesperrt, nur die Handy-Erkennung fehlt."
                ),
            );
        }
    }

    /// Kamera (Handy-Erkennung) an/aus. Einschalten wirkt sofort, auch mitten im Fokus.
    /// Ausschalten gilt erst ab dem nächsten Fokus: sonst wäre es ein Schlupfloch.
    pub fn set_camera(&mut self, on: bool) {
        self.settings.camera_on = on;
        self.save_settings();
        if !self.active() {
            return;
        }
        if on && !self.cam_live {
            self.cam_live = true;
            if !self.session.paused() {
                self.start_worker();
            }
        } else if !on && self.cam_live {
            self.info(
                "Kamera bleibt an",
                "Ausgeschaltet ab dem nächsten Fokus. Diesen ziehst du mit Kamera durch.",
            );
        }
    }

    /// Läuft gerade ein Mega-Fokus?
    pub fn mega(&self) -> bool {
        self.active() && self.session.mega()
    }

    /// Mega-Fokus für den nächsten Start an/aus (nicht mitten im Fokus).
    pub fn set_mega(&mut self, on: bool) {
        if self.active() || self.starting() {
            return;
        }
        self.settings.mega = on;
        self.save_settings();
    }

    /// Läuft im aktuellen Fokus die Handy-Erkennung?
    pub fn camera_live(&self) -> bool {
        self.active() && self.cam_live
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
            *c = if self.session.paused() {
                (0.0, Some(rem))
            } else {
                (now() + rem, None)
            };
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
        let mode = if self.session.mega() {
            let watch = if self.settings.mega_brave_url.trim().is_empty() {
                vec![]
            } else {
                vec!["brave".to_string()]
            };
            crate::apps::Mode::AllowOnly {
                allow: self.settings.mega_list(self.settings.profile).clone(),
                clean_start: std::mem::take(&mut self.mega_clean),
                watch,
            }
        } else {
            crate::apps::Mode::Block(self.settings.apps().clone())
        };
        self.apps = Some(crate::apps::AppGuard::start_mode(
            mode,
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
        let sched = self.sched.clone();
        let state = move |host: &str| {
            use crate::blockpage::PageState;
            let Ok(sh) = sched.lock() else {
                return PageState::default();
            };
            if sh.focus {
                let remaining = cd.lock().map(|c| c.1.unwrap_or(c.0 - now())).unwrap_or(0.0);
                return PageState {
                    remaining,
                    ..Default::default()
                };
            }
            let Some(until) = sh.until else {
                return PageState::default();
            };
            let t = now();
            let base = crate::schedule::base_for(host, &sh.list);
            PageState {
                remaining: (until - t).max(0.0),
                unlockable: base.is_some(),
                until: sh.label.clone(),
                unlocked: base.is_some_and(|b| sh.unlocks.until(b, t).is_some()),
                unlock_minutes: sh.minutes,
            }
        };
        let sched = self.sched.clone();
        let (tx, wake) = (self.unlock_tx.clone(), self.wake.clone());
        let unlock = move |host: &str, reason: &str| -> Result<String, String> {
            let reason = crate::schedule::check_reason(reason)?;
            let mut sh = sched
                .lock()
                .map_err(|_| "Focus Guard hakt gerade.".to_string())?;
            if sh.focus || sh.until.is_none() {
                return Err("Während eines Fokus gibt es keine Freigabe.".into());
            }
            let base = crate::schedule::base_for(host, &sh.list)
                .cloned()
                .ok_or("Diese Seite ist gar nicht gesperrt.")?;
            let t = now();
            let mins = sh.minutes;
            if sh.unlocks.until(&base, t).is_some() {
                return Ok(format!("{base} ist schon frei."));
            }
            sh.unlocks.grant(&base, t + f64::from(mins) * 60.0);
            drop(sh);
            let _ = tx.send((base.clone(), reason));
            wake();
            Ok(format!(
                "{base} ist jetzt {mins} Min. frei. Danach braucht es einen neuen Grund."
            ))
        };
        let srv = BlockPageServer::start_gate(
            Arc::new(state),
            Some(Arc::new(unlock)),
            tls,
            self.ports.0,
            self.ports.1,
        );
        if let Some(p) = srv.problems.first().cloned() {
            self.info("Sperrseite eingeschränkt", p);
        }
        self.blockpage = Some(srv);
    }

    fn start_worker(&mut self) {
        if !self.cam_live {
            return;
        }
        self.cam_used = true;
        // alte Meldungen einer früheren Session verwerfen
        while self.rx.try_recv().is_ok() {}
        self.worker = Some(CameraWorker::start(
            &self.settings,
            self.opener.clone(),
            self.tx.clone(),
            self.wake.clone(),
        ));
    }

    // ---------- Takt ----------

    /// In jedem UI-Frame aufrufen. Billig, blockiert nie.
    pub fn poll(&mut self) {
        if self.probe.as_ref().is_some_and(|(_, h)| h.is_finished()) {
            let (m, h) = self.probe.take().unwrap();
            let r = h
                .join()
                .unwrap_or_else(|_| Err("Kamera-Check abgestürzt.".into()));
            self.begin(m, Some(r));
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
            if let Some(started) = app.strip_prefix(crate::apps::STARTED) {
                // Mega-Fokus: Brave ging auf -> Startseite öffnen
                if started == "brave" && self.mega() {
                    let url = self.settings.mega_brave_url.trim().to_string();
                    if !url.is_empty() && !cfg!(test) {
                        std::thread::spawn(move || crate::mega::open_in_brave(&url));
                    }
                    self.brave_opened += 1;
                }
                continue;
            }
            if self.active() {
                self.app_blocked = Some((app, Instant::now()));
            }
        }
        if self.active() && self.session.pause_left().is_some_and(|l| l <= 0.0) {
            self.resume();
            self.info(
                "Pause vorbei",
                format!(
                    "{} Min. sind um, der Timer läuft weiter.",
                    (crate::session::MAX_PAUSE_SECS / 60.0) as u32
                ),
            );
            // kurzer Hinweis im gewählten Ton, einmal
            self.alarm.hint(self.settings.finish_sound, 5.0);
        }
        self.alarm.tick();
        let mega = self.mega();
        self.awake.set(mega); // im Mega-Fokus kein Ruhezustand
        self.apply_browser_lock(mega);
        if self.active()
            && self.settings.hide_clock
            && self.clock_check.elapsed() >= Duration::from_secs(5)
        {
            // Explorer-Neustart bringt die Uhr unter Windows 10 zurück
            crate::clock::keep_hidden();
            self.clock_check = Instant::now();
        }
        if self.active()
            && self.session.expired()
            && self.finish_retry.is_none_or(|t| Instant::now() >= t)
        {
            self.finish("timer", "");
        }
        self.schedule_tick();
    }

    // ---------- Zeitplan ----------

    /// Ist der Zeitplan gerade aktiv (im Fenster, kein Fokus)? Ende als Unix-Sekunden.
    pub fn schedule_until(&self) -> Option<f64> {
        self.sched
            .lock()
            .ok()
            .and_then(|s| if s.focus { None } else { s.until })
    }

    /// Gerade freigegebene Seiten: (Seite, bis wann)
    pub fn unlocked_sites(&self) -> Vec<(String, f64)> {
        let t = now();
        self.sched
            .lock()
            .map(|s| s.unlocks.active(t).map(|(d, u)| (d.clone(), u)).collect())
            .unwrap_or_default()
    }

    /// Zeitplan anwenden: im Fenster (nur Lernen-Profil, kein Fokus) die Lernen-Liste ohne Freigaben sperren.
    fn schedule_tick(&mut self) {
        while let Ok((domain, reason)) = self.unlock_rx.try_recv() {
            self.session.stats.add_unlock(now(), &domain, &reason);
            self.info(
                "Freigegeben",
                format!("{domain}: {} Min. „{reason}“", self.settings.unlock_minutes),
            );
        }
        let t = now();
        let busy = self.active() || self.starting();
        let until = if !busy
            && self.settings.schedule_on
            && self.settings.profile == crate::config::Profile::Lernen
        {
            crate::schedule::window_end(
                t,
                crate::stats::local_offset(),
                self.settings.schedule_from,
                self.settings.schedule_to,
            )
        } else {
            None
        };
        let want = {
            let Ok(mut sh) = self.sched.lock() else {
                return;
            };
            sh.focus = busy;
            sh.until = until;
            sh.label = crate::schedule::hhmm(self.settings.schedule_to);
            sh.list = self.settings.blocklist.clone();
            sh.minutes = self.settings.unlock_minutes;
            sh.unlocks.prune(t);
            until.map(|_| crate::schedule::desired(&sh.list, &sh.unlocks, t))
        };
        if busy {
            self.sched_applied = None; // die Session bestimmt die Hosts-Datei
            return;
        }
        let wait = self
            .sched_retry
            .as_ref()
            .is_some_and(|(w, t)| *w == want && Instant::now() < *t);
        if want != self.sched_applied && !wait {
            let r = match &want {
                Some(list) if !list.is_empty() => self.session.blocker.block(list).map(|_| ()),
                _ if self.sched_applied.is_some() || self.session.blocker.is_blocked() => {
                    self.session.blocker.unblock().map(|_| ())
                }
                _ => Ok(()),
            };
            match r {
                Ok(()) => {
                    self.sched_applied = want.clone();
                    self.sched_err = false;
                    self.sched_retry = None;
                }
                Err(e) if !self.sched_err => {
                    self.sched_err = true;
                    self.sched_retry =
                        Some((want.clone(), Instant::now() + Duration::from_secs(30)));
                    // Mac: der Sperr-Helfer fehlt noch -> einmal einrichten (Passwort-Abfrage von macOS)
                    #[cfg(target_os = "macos")]
                    if self.session.blocker.uses_helper() && !self.session.blocker.can_write() {
                        match crate::macos::setup_helper() {
                            Ok(()) => {
                                self.sched_err = false;
                                self.sched_retry = None; // Helfer da: gleich nochmal versuchen
                                return;
                            }
                            Err(m) => self.error("Zeitplan sperrt nicht", m),
                        }
                        return;
                    }
                    self.error("Zeitplan sperrt nicht", e.0);
                }
                Err(_) => {
                    self.sched_retry =
                        Some((want.clone(), Instant::now() + Duration::from_secs(30)))
                }
            }
        }
        // Sperrseite läuft, solange der Zeitplan sperrt
        if want.is_some() && self.blockpage.is_none() {
            self.start_blockpage();
        } else if want.is_none() && self.blockpage.is_some() {
            self.blockpage = None;
        }
    }

    fn on_cam(&mut self, ev: CamEvent) {
        if !self.active() || self.paused() {
            return;
        }
        match ev {
            CamEvent::ViolationStart => {
                self.violating_since =
                    Some(Instant::now() - Duration::from_secs_f32(self.settings.grace_seconds));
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
        self.settings
            .max_false_alarms
            .saturating_sub(self.session.false_alarms())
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
                // Meist kurz gesperrt (Virenscanner prüft die Hosts-Datei). Nicht in jedem Frame neu probieren,
                // sonst hängt die Oberfläche; Meldung nur beim ersten Mal.
                if self.finish_retry.is_none() {
                    self.error(
                        "Seiten noch gesperrt",
                        format!("{} Focus Guard versucht es alle 10 Sekunden weiter.", e.0),
                    );
                }
                self.finish_retry = Some(Instant::now() + Duration::from_secs(10));
                if !self.session.expired() && !self.session.paused() {
                    self.start_worker(); // Notfall-Abbruch ging schief: Fokus läuft weiter
                }
                false
            }
            Ok(sum) => {
                self.finish_retry = None;
                crate::clock::restore();
                self.blockpage = None;
                self.apps = None;
                self.app_blocked = None;
                let mins = ((sum.end - sum.start - sum.paused) / 60.0).round() as i64;
                if reason == "timer" {
                    let x = match sum.phone_events {
                        0 if !self.cam_used => String::new(),
                        0 => "Kein einziges Mal am Handy. Stark.".to_string(),
                        1 => "1 Mal am Handy erwischt.".to_string(),
                        n => format!("{n} Mal am Handy erwischt."),
                    };
                    let streak = self
                        .session
                        .stats
                        .data
                        .overview(now(), crate::stats::local_offset())
                        .streak;
                    let serie = if streak >= 2 {
                        format!(" {streak} Tage in Folge gelernt!")
                    } else {
                        String::new()
                    };
                    self.finished =
                        Some(("FERTIG!".into(), format!("{mins} Min. {} geschafft. {x}{serie} Seiten und Apps sind wieder frei.", self.settings.profile.name())));
                    self.alarm
                        .play_sound(self.settings.finish_sound, self.settings.finish_secs);
                } else {
                    self.info(
                        "Fokus abgebrochen",
                        format!("Nach {mins} Min. Die Seiten sind wieder frei."),
                    );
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
                    if ok {
                        msg
                    } else {
                        format!("Zertifikat installiert, aber: {msg}")
                    }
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
            if ok {
                Ok(msg)
            } else {
                Err(msg)
            }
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
            Ok(Some(Rgb {
                w: 32,
                h: 24,
                data: vec![30; 32 * 24 * 3],
            }))
        }
    }

    fn ctl(e: &Env, opener: Opener) -> Controller {
        let s = Settings {
            schedule_on: false, // Tests steuern den Zeitplan selbst
            blocklist: vec!["youtube.com".into()],
            https_page: false,
            learned_path: Some(e.dir.path().join("learned.json")),
            ..Settings::default()
        };
        Controller::new(
            s,
            Some(e.dir.path().join("settings.json")),
            e.session(),
            None,
            opener,
            (0, 0),
            Arc::new(|| {}),
        )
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

    fn http(port: u16, req: &str) -> String {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut b = String::new();
        s.read_to_string(&mut b).unwrap();
        b
    }

    #[test]
    fn schedule_blocks_learn_list_and_unlocks_with_reason_for_a_while() {
        let e = Env::new();
        let mut c = ctl(&e, ok_cam());
        c.settings.blocklist = vec!["youtube.com".into(), "instagram.com".into()];
        c.settings.schedule_on = true;
        c.settings.schedule_from = 0; // ganzer Tag: Test hängt nicht von der Uhrzeit ab
        c.settings.schedule_to = 24 * 60;
        let hosts = || std::fs::read_to_string(e.dir.path().join("hosts")).unwrap();
        c.poll();
        assert!(
            hosts().contains("youtube.com") && hosts().contains("instagram.com"),
            "Zeitplan sperrt"
        );
        assert!(c.schedule_until().is_some());
        let port = c.blockpage.as_ref().unwrap().http_port.unwrap();

        // Sperrseite im Zeitplan: mit Grund-Feld
        let page = http(port, "GET / HTTP/1.1\r\nHost: www.youtube.com\r\n\r\n");
        assert!(
            page.contains("fg-form") && page.contains("Gesperrt bis"),
            "{page}"
        );
        // zu kurzer Grund
        let body = r#"{"reason":"will halt"}"#;
        let r = http(port, &format!("POST /__focusguard/unlock HTTP/1.1\r\nHost: www.youtube.com\r\nContent-Length: {}\r\n\r\n{body}", body.len()));
        assert!(r.contains(r#""ok":false"#), "{r}");
        c.poll();
        assert!(hosts().contains("youtube.com"));
        // echter Grund
        let body = r#"{"reason":"Tutorial-Video zur Bilanz für Kapitel 3"}"#;
        let r = http(port, &format!("POST /__focusguard/unlock HTTP/1.1\r\nHost: www.youtube.com\r\nContent-Length: {}\r\n\r\n{body}", body.len()));
        assert!(r.contains(r#""ok":true"#), "{r}");
        c.poll();
        assert!(
            !hosts().contains("youtube.com") && hosts().contains("instagram.com"),
            "nur YouTube frei:\n{}",
            hosts()
        );
        assert_eq!(c.session.stats.data.unlocks.len(), 1);
        assert_eq!(c.session.stats.data.unlocks[0].domain, "youtube.com");
        assert!(http(
            port,
            "GET /__focusguard/status HTTP/1.1\r\nHost: youtube.com\r\n\r\n"
        )
        .contains(r#""unlocked":true"#));
        assert_eq!(c.unlocked_sites().len(), 1);

        // Freigabe abgelaufen: wieder gesperrt
        c.sched
            .lock()
            .unwrap()
            .unlocks
            .grant("youtube.com", now() - 1.0);
        c.poll();
        assert!(hosts().contains("youtube.com"), "nach Ablauf wieder zu");

        // Fokus hat Vorrang: keine Freigabe
        assert!(c.start_session(10));
        wait(&mut c, |c| c.active());
        let port = c.blockpage.as_ref().unwrap().http_port.unwrap();
        let r = http(port, &format!("POST /__focusguard/unlock HTTP/1.1\r\nHost: instagram.com\r\nContent-Length: {}\r\n\r\n{body}", body.len()));
        assert!(r.contains(r#""ok":false"#), "{r}");
        assert!(c.finish("emergency", "Test"));
        c.poll();
        assert!(
            hosts().contains("youtube.com"),
            "nach dem Fokus sperrt wieder der Zeitplan"
        );

        // Schneiden gewählt: Zeitplan ruht
        c.settings.profile = crate::config::Profile::Schneiden;
        c.poll();
        assert!(!hosts().contains("youtube.com"), "{}", hosts());
        assert!(c.schedule_until().is_none() && c.blockpage.is_none());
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
        assert!(
            hosts.contains("netflix.com") && !hosts.contains("youtube.com"),
            "{hosts}"
        );
        assert_eq!(c.session.profile(), Some(crate::config::Profile::Schneiden));
        // App-Neustart mitten im Fokus: Profil kommt aus der Session, auch wenn die Einstellung anders ist
        c.shutdown();
        let mut c2 = ctl(&e, ok_cam());
        assert_eq!(c2.settings.profile, crate::config::Profile::Lernen);
        c2.recover();
        assert_eq!(c2.settings.profile, crate::config::Profile::Schneiden);
        assert!(c2.finish("timer", ""));
        assert_eq!(
            c2.session.stats.data.sessions[0].profile,
            crate::config::Profile::Schneiden
        );
        assert!(c2
            .finished
            .as_ref()
            .unwrap()
            .1
            .contains("Schneiden geschafft"));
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
        assert_eq!(
            Settings::load_from(&e.dir.path().join("settings.json")).last_duration_min,
            25
        );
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
        assert!(c
            .finished
            .as_ref()
            .is_some_and(|(t, m)| t == "FERTIG!" && m.contains("2 Mal am Handy")));
    }

    #[test]
    fn missing_camera_still_starts_focus_without_detection() {
        let e = Env::new();
        let mut c = ctl(&e, Arc::new(|_| Err("Keine Kamera gefunden.".into())));
        assert!(c.start_session(10));
        wait(&mut c, |c| !c.starting());
        assert!(c.active() && c.session.blocker.is_blocked());
        assert!(!c.camera_live() && c.worker.is_none());
        assert!(
            matches!(c.notices.last(), Some(Notice::Info(t, m)) if t == "Fokus ohne Kamera" && m.contains("Keine Kamera gefunden."))
        );
        // Pause/Weiter startet keine Kamera
        assert!(c.pause() && c.resume());
        assert!(c.worker.is_none());
        assert!(c.finish("timer", ""));
        let (_, m) = c.finished.clone().unwrap();
        assert!(!m.contains("Handy"), "{m}");
    }

    #[test]
    fn failed_release_at_timer_end_retries_calmly_instead_of_every_frame() {
        let e = Env::new();
        let mut c = ctl(&e, ok_cam());
        c.set_camera(false);
        assert!(c.start_session(10));
        let hosts = e.dir.path().join("hosts");
        let saved = std::fs::read(&hosts).unwrap();
        // Hosts-Datei kurz nicht lesbar (z. B. vom Virenscanner gesperrt)
        std::fs::remove_file(&hosts).unwrap();
        std::fs::create_dir(&hosts).unwrap();
        e.advance(601.0);
        let t = Instant::now();
        for _ in 0..50 {
            c.poll();
        }
        assert!(
            t.elapsed() < Duration::from_secs(3),
            "poll darf nicht hängen: {:?}",
            t.elapsed()
        );
        assert!(c.active());
        let errs = c
            .notices
            .iter()
            .filter(|n| matches!(n, Notice::Error(t, _) if t == "Seiten noch gesperrt"))
            .count();
        assert_eq!(errs, 1, "Meldung nur einmal");
        // Datei wieder da: nächster Versuch gibt frei
        std::fs::remove_dir(&hosts).unwrap();
        std::fs::write(&hosts, saved).unwrap();
        c.finish_retry = Some(Instant::now());
        c.poll();
        assert!(!c.active() && !c.session.blocker.is_blocked());
        assert!(c.finished.is_some());
    }

    #[test]
    fn mega_focus_is_remembered_survives_restart_and_locks_its_switch() {
        let e = Env::new();
        let mut c = ctl(&e, ok_cam());
        c.set_camera(false);
        c.set_mega(true);
        assert!(c.start_session(10));
        assert!(c.mega());
        c.set_mega(false); // mitten im Fokus: geht nicht
        assert!(c.settings.mega && c.mega());
        // App stürzt ab / Update: neue Instanz macht im Mega-Fokus weiter
        c.shutdown();
        drop(c);
        let mut c2 = ctl(&e, ok_cam());
        assert_eq!(c2.recover(), Recovered::Resumed);
        assert!(c2.mega());
        c2.poll();
        assert!(c2.awake.is_on(), "Mega-Fokus hält wach");
        assert!(c2.finish("emergency", "Notfall"));
        assert!(!c2.mega());
        c2.poll();
        assert!(!c2.awake.is_on());
        // danach normaler Fokus möglich
        c2.set_mega(false);
        assert!(c2.start_session(5) && !c2.mega());
        c2.finish("timer", "");
    }

    #[test]
    fn camera_off_skips_probe_and_can_be_switched_mid_focus() {
        let e = Env::new();
        let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let o2 = opened.clone();
        let opener: Opener = Arc::new(move |_| {
            o2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Box::new(Blank) as Box<dyn FrameSource>)
        });
        let mut c = ctl(&e, opener);
        c.set_camera(false);
        assert!(c.start_session(10));
        assert!(c.active() && !c.starting(), "ohne Kamera sofort aktiv");
        assert!(!c.camera_live() && c.worker.is_none());
        assert_eq!(opened.load(std::sync::atomic::Ordering::SeqCst), 0);
        // Mitten im Fokus einschalten
        c.set_camera(true);
        assert!(c.camera_live() && c.worker.is_some());
        // Ausschalten wirkt erst beim nächsten Fokus (kein Schlupfloch)
        c.set_camera(false);
        assert!(c.camera_live() && c.worker.is_some());
        // gemerkt
        let saved = Settings::load_from(&e.dir.path().join("settings.json"));
        assert!(!saved.camera_on);
        c.finish("timer", "");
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
        c.session.blocker =
            crate::blocker::HostsBlocker::at(e.dir.path().join("gibtsnicht").join("hosts"));
        assert!(!c.start_session(10));
        assert!(
            matches!(c.notices.last(), Some(Notice::Error(t, _)) if t == "Keine Administrator-Rechte")
        );
    }
}
