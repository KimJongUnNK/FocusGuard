//! Statistik: Sessions, Handy-Erwischungen, Fehlalarme. Lokal in stats.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::paths::{data_dir, write_atomic};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionRec {
    pub start: f64,
    pub end: f64,
    pub planned_min: u32,
    pub ended_by: String,
    #[serde(default)]
    pub note: String,
    /// Pausen in Sekunden (Fokuszeit = end - start - paused)
    #[serde(default)]
    pub paused: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PhoneRec {
    pub ts: f64,
    pub dur: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FalseAlarmRec {
    pub ts: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StatsData {
    pub sessions: Vec<SessionRec>,
    pub phone_events: Vec<PhoneRec>,
    pub false_alarms: Vec<FalseAlarmRec>,
}

pub struct Stats {
    path: PathBuf,
    pub data: StatsData,
}

impl Stats {
    pub fn open(path: Option<PathBuf>) -> Stats {
        let path = path.unwrap_or_else(|| data_dir().join("stats.json"));
        let data = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Stats { path, data }
    }

    fn save(&self) {
        if let Ok(b) = serde_json::to_vec(&self.data) {
            let _ = write_atomic(&self.path, &b); // Statistik darf nie die Sperre stören
        }
    }

    pub fn add_session(&mut self, start: f64, end: f64, planned_min: u32, ended_by: &str, note: &str, paused: f64) {
        let paused = (paused * 10.0).round() / 10.0;
        self.data.sessions.push(SessionRec { start, end, planned_min, ended_by: ended_by.into(), note: note.into(), paused });
        self.save();
    }

    pub fn add_phone_event(&mut self, ts: f64, dur: f64) {
        self.data.phone_events.push(PhoneRec { ts, dur: (dur * 10.0).round() / 10.0 });
        self.save();
    }

    pub fn add_false_alarm(&mut self, ts: f64) {
        self.data.false_alarms.push(FalseAlarmRec { ts });
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn persists_and_survives_garbage() {
        let d = TempDir::new();
        let p = d.path().join("stats.json");
        let mut s = Stats::open(Some(p.clone()));
        s.add_session(1.0, 61.0, 1, "timer", "", 0.0);
        s.add_phone_event(30.0, 6.54);
        s.add_false_alarm(40.0);
        let s2 = Stats::open(Some(p.clone()));
        assert_eq!(s2.data, s.data);
        assert_eq!(s2.data.phone_events[0].dur, 6.5);
        std::fs::write(&p, b"{kaputt").unwrap();
        assert!(Stats::open(Some(p)).data.sessions.is_empty());
    }
}
