//! Fokus-Session mit Timer-Lock. Zustand in session.json: stirbt die App (Task-Manager, Absturz),
//! bleibt die Sperre bestehen und die Session läuft beim nächsten Start weiter.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::blocker::{BlockerError, HostsBlocker};
use crate::paths::{data_dir, write_atomic};
use crate::stats::Stats;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct State {
    pub start: f64,
    pub end: f64,
    pub planned_min: u32,
    pub domains: Vec<String>,
    #[serde(default)]
    pub phone_events: u32,
    #[serde(default)]
    pub false_alarms: u32,
    /// Seit wann pausiert (None = läuft)
    #[serde(default)]
    pub paused_at: Option<f64>,
    /// Bisher pausierte Sekunden (schon in `end` eingerechnet)
    #[serde(default)]
    pub paused_total: f64,
    #[serde(default)]
    pub pauses: u32,
    /// Fokus-Art (alte session.json ohne Feld = Lernen)
    #[serde(default)]
    pub profile: crate::config::Profile,
    /// Mega-Fokus: nur erlaubte Apps, Focus Guard im Vollbild
    #[serde(default)]
    pub mega: bool,
}

/// Längste Pause am Stück. Danach läuft der Timer von selbst weiter.
pub const MAX_PAUSE_SECS: f64 = 15.0 * 60.0;

impl State {
    /// Ende inkl. laufender Pause (die zählt höchstens MAX_PAUSE_SECS).
    pub fn effective_end(&self, now: f64) -> f64 {
        self.end
            + self
                .paused_at
                .map(|p| (now - p).clamp(0.0, MAX_PAUSE_SECS))
                .unwrap_or(0.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub start: f64,
    pub end: f64,
    pub planned_min: u32,
    pub phone_events: u32,
    pub ended_by: String,
    /// davon pausiert (Sekunden)
    pub paused: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovered {
    None,
    Resumed,
    Expired,
}

pub type Clock = Box<dyn Fn() -> f64 + Send>;

pub fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub struct FocusSession {
    pub blocker: HostsBlocker,
    pub stats: Stats,
    path: PathBuf,
    clock: Clock,
    pub state: Option<State>,
}

impl FocusSession {
    pub fn new(
        blocker: HostsBlocker,
        stats: Stats,
        path: Option<PathBuf>,
        clock: Option<Clock>,
    ) -> Self {
        FocusSession {
            blocker,
            stats,
            path: path.unwrap_or_else(|| data_dir().join("session.json")),
            clock: clock.unwrap_or_else(|| Box::new(now)),
            state: None,
        }
    }

    pub fn now(&self) -> f64 {
        (self.clock)()
    }

    pub fn active(&self) -> bool {
        self.state.is_some()
    }

    fn persist(&self) {
        if let Some(s) = &self.state {
            if let Ok(b) = serde_json::to_vec(s) {
                let _ = write_atomic(&self.path, &b);
            }
        }
    }

    pub fn remaining(&self) -> f64 {
        let now = self.now();
        self.state
            .as_ref()
            .map(|s| (s.effective_end(now) - now).max(0.0))
            .unwrap_or(0.0)
    }

    pub fn total(&self) -> f64 {
        self.state
            .as_ref()
            .map(|s| f64::from(s.planned_min) * 60.0)
            .unwrap_or(0.0)
    }

    pub fn expired(&self) -> bool {
        let now = self.now();
        self.state
            .as_ref()
            .is_some_and(|s| now >= s.effective_end(now))
    }

    /// Fokus-Art der laufenden Session.
    pub fn profile(&self) -> Option<crate::config::Profile> {
        self.state.as_ref().map(|s| s.profile)
    }

    /// Läuft ein Mega-Fokus?
    pub fn mega(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.mega)
    }

    /// Laufenden Fokus als Mega-Fokus markieren (übersteht Absturz und Update).
    pub fn set_mega(&mut self, on: bool) {
        if let Some(s) = self.state.as_mut() {
            s.mega = on;
        }
        self.persist();
    }

    pub fn paused(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.paused_at.is_some())
    }

    /// Restliche Pausenzeit in Sekunden (None = keine Pause).
    pub fn pause_left(&self) -> Option<f64> {
        let now = self.now();
        let p = self.state.as_ref()?.paused_at?;
        Some((MAX_PAUSE_SECS - (now - p)).max(0.0))
    }

    /// Timer anhalten (Klo, Essen holen). Seiten und Apps bleiben gesperrt.
    pub fn pause(&mut self) -> bool {
        let now = self.now();
        match &mut self.state {
            Some(s) if s.paused_at.is_none() => {
                s.paused_at = Some(now);
                s.pauses += 1;
            }
            _ => return false,
        }
        self.persist();
        true
    }

    /// Weiter. Die Pause (höchstens MAX_PAUSE_SECS) hängt sich hinten an.
    pub fn resume(&mut self) -> bool {
        let now = self.now();
        match &mut self.state {
            Some(s) if s.paused_at.is_some() => {
                let d = (now - s.paused_at.take().unwrap_or(now)).clamp(0.0, MAX_PAUSE_SECS);
                s.end += d;
                s.paused_total += d;
            }
            _ => return false,
        }
        self.persist();
        true
    }

    /// Erst sperren. Klappt das nicht (keine Admin-Rechte), startet nichts.
    pub fn start(&mut self, minutes: u32, domains: &[String]) -> Result<(), BlockerError> {
        self.start_as(minutes, domains, crate::config::Profile::Lernen)
    }

    /// Fokus einer bestimmten Art starten (Lernen / Schneiden).
    pub fn start_as(
        &mut self,
        minutes: u32,
        domains: &[String],
        profile: crate::config::Profile,
    ) -> Result<(), BlockerError> {
        if self.active() {
            return Err(BlockerError("Es läuft bereits eine Session.".into()));
        }
        let minutes = minutes.max(1);
        self.blocker.block(domains)?;
        let now = self.now();
        self.state = Some(State {
            start: now,
            end: now + f64::from(minutes) * 60.0,
            planned_min: minutes,
            domains: domains.to_vec(),
            phone_events: 0,
            false_alarms: 0,
            paused_at: None,
            paused_total: 0.0,
            pauses: 0,
            profile,
            mega: false,
        });
        self.persist();
        Ok(())
    }

    /// Beim App-Start aufrufen.
    pub fn recover(&mut self) -> Result<Recovered, BlockerError> {
        let state: Option<State> = std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let Some(state) = state else {
            // Kein gültiger Zustand: ein Block in der Hosts-Datei ist dann verwaist
            if self.blocker.is_blocked() {
                self.blocker.unblock()?;
            }
            let _ = std::fs::remove_file(&self.path);
            return Ok(Recovered::None);
        };
        let end = state.effective_end(self.now());
        self.state = Some(state);
        if self.now() >= end {
            self.finish("timer", "", Some(end))?;
            return Ok(Recovered::Expired);
        }
        if !self.blocker.is_blocked() {
            let domains = self
                .state
                .as_ref()
                .map(|s| s.domains.clone())
                .unwrap_or_default();
            self.blocker.block(&domains)?;
        }
        Ok(Recovered::Resumed)
    }

    pub fn note_phone_event(&mut self) {
        if let Some(s) = &mut self.state {
            s.phone_events += 1;
        }
        self.persist();
    }

    pub fn note_false_alarm(&mut self) -> u32 {
        let n = match &mut self.state {
            Some(s) => {
                s.false_alarms += 1;
                s.false_alarms
            }
            None => return 0,
        };
        self.persist();
        n
    }

    pub fn false_alarms(&self) -> u32 {
        self.state.as_ref().map(|s| s.false_alarms).unwrap_or(0)
    }

    /// reason: "timer" | "emergency". Erst entsperren; schlägt das fehl, bleibt die Session bestehen.
    pub fn finish(
        &mut self,
        reason: &str,
        note: &str,
        at: Option<f64>,
    ) -> Result<Summary, BlockerError> {
        let Some(st) = self.state.clone() else {
            return Err(BlockerError("Keine aktive Session.".into()));
        };
        self.blocker.unblock()?;
        let t = at.unwrap_or_else(|| self.now());
        let eff_end = st.effective_end(t);
        let end = if reason == "timer" { t.min(eff_end) } else { t };
        let paused = st.paused_total
            + st.paused_at
                .map(|p| (end - p).clamp(0.0, MAX_PAUSE_SECS))
                .unwrap_or(0.0);
        self.stats
            .add_session(st.start, end, st.planned_min, reason, note, paused);
        if let Some(r) = self.stats.data.sessions.last_mut() {
            r.profile = st.profile;
        }
        self.state = None;
        let _ = std::fs::remove_file(&self.path);
        Ok(Summary {
            start: st.start,
            end,
            planned_min: st.planned_min,
            phone_events: st.phone_events,
            ended_by: reason.into(),
            paused,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::sync::{Arc, Mutex};

    pub struct Env {
        pub dir: TempDir,
        pub t: Arc<Mutex<f64>>,
    }

    impl Default for Env {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Env {
        pub fn new() -> Self {
            let dir = TempDir::new();
            std::fs::write(dir.path().join("hosts"), b"127.0.0.1 localhost\r\n").unwrap();
            Env {
                dir,
                t: Arc::new(Mutex::new(2_000_000.0)),
            }
        }
        pub fn session(&self) -> FocusSession {
            let t = self.t.clone();
            FocusSession::new(
                HostsBlocker::at(self.dir.path().join("hosts")),
                Stats::open(Some(self.dir.path().join("stats.json"))),
                Some(self.dir.path().join("session.json")),
                Some(Box::new(move || *t.lock().unwrap())),
            )
        }
        pub fn advance(&self, s: f64) {
            *self.t.lock().unwrap() += s;
        }
        pub fn hosts(&self) -> Vec<u8> {
            std::fs::read(self.dir.path().join("hosts")).unwrap()
        }
    }

    fn doms() -> Vec<String> {
        vec!["youtube.com".into()]
    }

    #[test]
    fn start_finish_by_timer() {
        let e = Env::new();
        let mut s = e.session();
        s.start(10, &doms()).unwrap();
        assert!(s.active() && s.blocker.is_blocked() && s.start(5, &doms()).is_err());
        assert_eq!(s.total(), 600.0);
        e.advance(601.0);
        assert!(s.expired());
        let sum = s.finish("timer", "", None).unwrap();
        assert_eq!(sum.end - sum.start, 600.0);
        assert!(!s.active() && !s.blocker.is_blocked());
        assert_eq!(e.hosts(), b"127.0.0.1 localhost\r\n");
        assert_eq!(s.stats.data.sessions[0].ended_by, "timer");
    }

    #[test]
    fn pause_freezes_timer_and_counts_at_most_max() {
        let e = Env::new();
        let mut s = e.session();
        s.start(10, &doms()).unwrap();
        e.advance(120.0);
        assert!(s.pause() && !s.pause() && s.paused());
        e.advance(300.0);
        assert_eq!(s.remaining(), 480.0, "Timer steht in der Pause");
        assert_eq!(s.pause_left(), Some(MAX_PAUSE_SECS - 300.0));
        assert!(s.blocker.is_blocked(), "Sperre bleibt in der Pause");
        assert!(s.resume() && !s.resume() && !s.paused());
        e.advance(60.0);
        assert_eq!(s.remaining(), 420.0);
        // Absturz während einer zweiten, überlangen Pause: höchstens MAX_PAUSE_SECS zählen
        s.pause();
        e.advance(MAX_PAUSE_SECS + 60.0);
        let mut s2 = e.session();
        assert_eq!(s2.recover().unwrap(), Recovered::Resumed);
        assert!(s2.paused());
        assert_eq!(
            s2.remaining(),
            360.0,
            "Pause zählt nur bis zum Maximum, danach läuft die Zeit"
        );
        assert_eq!(s2.pause_left(), Some(0.0));
        let sum = s2.finish("emergency", "", None).unwrap();
        assert_eq!(sum.paused, 300.0 + MAX_PAUSE_SECS);
        assert_eq!(s2.stats.data.sessions[0].paused, 300.0 + MAX_PAUSE_SECS);
        assert_eq!(s2.state.as_ref().map(|s| s.pauses), None);
    }

    #[test]
    fn crash_and_resume_then_expire() {
        let e = Env::new();
        {
            let mut s = e.session();
            s.start(30, &doms()).unwrap();
            s.note_phone_event();
        } // "Absturz": kein finish
        let mut s2 = e.session();
        e.advance(60.0);
        assert_eq!(s2.recover().unwrap(), Recovered::Resumed);
        assert_eq!(s2.state.as_ref().unwrap().phone_events, 1);
        // Hosts-Datei von Hand geleert -> Recover sperrt wieder
        std::fs::write(e.dir.path().join("hosts"), b"").unwrap();
        let mut s3 = e.session();
        assert_eq!(s3.recover().unwrap(), Recovered::Resumed);
        assert!(s3.blocker.is_blocked());
        e.advance(3600.0);
        let mut s4 = e.session();
        assert_eq!(s4.recover().unwrap(), Recovered::Expired);
        assert!(!s4.blocker.is_blocked() && !s4.active());
        assert_eq!(s4.stats.data.sessions.len(), 1);
    }

    #[test]
    fn orphaned_block_is_removed() {
        let e = Env::new();
        let s = e.session();
        s.blocker.block(&doms()).unwrap();
        let mut s2 = e.session();
        assert_eq!(s2.recover().unwrap(), Recovered::None);
        assert!(!s2.blocker.is_blocked());
    }

    #[test]
    fn emergency_and_counters() {
        let e = Env::new();
        let mut s = e.session();
        s.start(60, &doms()).unwrap();
        assert_eq!(s.note_false_alarm(), 1);
        assert_eq!(s.false_alarms(), 1);
        e.advance(120.0);
        let sum = s.finish("emergency", "Anruf", None).unwrap();
        assert_eq!(sum.end - sum.start, 120.0);
        assert_eq!(s.stats.data.sessions[0].note, "Anruf");
        assert!(s.finish("timer", "", None).is_err());
    }
}
