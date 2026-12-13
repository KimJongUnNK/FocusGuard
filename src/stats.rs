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
    #[serde(default)]
    pub profile: crate::config::Profile,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UnlockRec {
    pub ts: f64,
    pub domain: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StatsData {
    pub sessions: Vec<SessionRec>,
    pub phone_events: Vec<PhoneRec>,
    pub false_alarms: Vec<FalseAlarmRec>,
    /// Freigaben im Zeitplan: wann, welche Seite, mit welchem Grund
    pub unlocks: Vec<UnlockRec>,
}

pub struct Stats {
    path: PathBuf,
    pub data: StatsData,
}

impl Stats {
    pub fn open(path: Option<PathBuf>) -> Stats {
        let path = path.unwrap_or_else(|| data_dir().join("stats.json"));
        let data = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Stats { path, data }
    }

    fn save(&self) {
        if let Ok(b) = serde_json::to_vec(&self.data) {
            let _ = write_atomic(&self.path, &b); // Statistik darf nie die Sperre stören
        }
    }

    pub fn add_session(
        &mut self,
        start: f64,
        end: f64,
        planned_min: u32,
        ended_by: &str,
        note: &str,
        paused: f64,
    ) {
        let paused = (paused * 10.0).round() / 10.0;
        self.data.sessions.push(SessionRec {
            start,
            end,
            planned_min,
            ended_by: ended_by.into(),
            note: note.into(),
            paused,
            profile: Default::default(),
        });
        self.save();
    }

    pub fn add_phone_event(&mut self, ts: f64, dur: f64) {
        self.data.phone_events.push(PhoneRec {
            ts,
            dur: (dur * 10.0).round() / 10.0,
        });
        self.save();
    }

    pub fn add_unlock(&mut self, ts: f64, domain: &str, reason: &str) {
        self.data.unlocks.push(UnlockRec {
            ts,
            domain: domain.into(),
            reason: reason.into(),
        });
        let n = self.data.unlocks.len();
        if n > 500 {
            self.data.unlocks.drain(..n - 500);
        }
        self.save();
    }

    pub fn add_false_alarm(&mut self, ts: f64) {
        self.data.false_alarms.push(FalseAlarmRec { ts });
        self.save();
    }
}

// ---------- Auswertung für die Statistik-Ansicht ----------

const DAY: f64 = 86_400.0;
const WEEKDAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
/// Ab so vielen Fokus-Minuten zählt ein Tag für die Serie.
pub const STREAK_MIN: f64 = 5.0;

#[derive(Debug, Clone, PartialEq)]
pub struct DayBar {
    pub label: &'static str,
    pub minutes: f64,
    pub today: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Overview {
    /// Die letzten 7 Tage, heute zuletzt
    pub days: Vec<DayBar>,
    pub week_min: f64,
    pub prev_week_min: f64,
    pub sessions_week: usize,
    pub done_week: usize,
    pub emergencies_week: usize,
    pub phone_week: usize,
    pub false_week: usize,
    pub paused_min_week: f64,
    /// Freigaben mit Grund (Zeitplan) in den letzten 7 Tagen
    pub unlocks_week: usize,
    /// davon Schneidefokus (Rest: Lernen)
    pub cut_min_week: f64,
    /// Tage in Folge mit Fokus (heute zählt, sobald gelernt; sonst ab gestern)
    pub streak: u32,
    pub total_min: f64,
    pub total_sessions: usize,
    pub best_min: f64,
}

/// Lokale Zeitzone in Sekunden östlich von UTC (Windows). Fällt auf UTC zurück.
pub fn local_offset() -> i64 {
    // macOS/Linux: direkt über localtime_r. Die time-Bibliothek verweigert die Ortszeit dort in Programmen
    // mit mehreren Threads (und lieferte dann UTC, also eine Stunde daneben).
    #[cfg(unix)]
    unsafe {
        let t: libc::time_t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if !libc::localtime_r(&t, &mut tm).is_null() {
            return tm.tm_gmtoff as i64;
        }
    }
    time::UtcOffset::current_local_offset()
        .map(|o| i64::from(o.whole_seconds()))
        .unwrap_or(0)
}

impl SessionRec {
    /// Reine Fokuszeit in Minuten (ohne Pausen).
    pub fn focus_min(&self) -> f64 {
        ((self.end - self.start - self.paused) / 60.0).max(0.0)
    }
}

impl StatsData {
    pub fn overview(&self, now: f64, offset: i64) -> Overview {
        let day = |ts: f64| ((ts + offset as f64) / DAY).floor() as i64;
        let today = day(now);
        let in_week = |ts: f64| (0..7).contains(&(today - day(ts)));
        let in_prev = |ts: f64| (7..14).contains(&(today - day(ts)));
        let mut per_day: std::collections::HashMap<i64, f64> = std::collections::HashMap::new();
        let mut o = Overview::default();
        for s in &self.sessions {
            let m = s.focus_min();
            *per_day.entry(day(s.start)).or_default() += m;
            o.total_min += m;
            o.total_sessions += 1;
            o.best_min = o.best_min.max(m);
            if in_week(s.start) {
                o.week_min += m;
                o.sessions_week += 1;
                o.paused_min_week += s.paused / 60.0;
                if s.profile == crate::config::Profile::Schneiden {
                    o.cut_min_week += m;
                }
                if s.ended_by == "timer" {
                    o.done_week += 1;
                } else {
                    o.emergencies_week += 1;
                }
            } else if in_prev(s.start) {
                o.prev_week_min += m;
            }
        }
        o.phone_week = self.phone_events.iter().filter(|p| in_week(p.ts)).count();
        o.false_week = self.false_alarms.iter().filter(|f| in_week(f.ts)).count();
        o.unlocks_week = self.unlocks.iter().filter(|u| in_week(u.ts)).count();
        o.days = (0..7)
            .rev()
            .map(|back| {
                let d = today - back;
                DayBar {
                    label: WEEKDAYS[(d + 3).rem_euclid(7) as usize], // 1.1.1970 war ein Donnerstag
                    minutes: per_day.get(&d).copied().unwrap_or(0.0),
                    today: back == 0,
                }
            })
            .collect();
        let learned = |d: i64| per_day.get(&d).is_some_and(|m| *m >= STREAK_MIN);
        let mut d = if learned(today) { today } else { today - 1 };
        while learned(d) {
            o.streak += 1;
            d -= 1;
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn rec(start: f64, min: f64, paused_min: f64, by: &str) -> SessionRec {
        SessionRec {
            start,
            end: start + (min + paused_min) * 60.0,
            planned_min: min as u32,
            ended_by: by.into(),
            note: String::new(),
            paused: paused_min * 60.0,
            profile: Default::default(),
        }
    }

    #[test]
    fn overview_counts_week_streak_and_days() {
        // "jetzt" = Montag, 7.12.2026, 15:00 in UTC+1
        let off = 3600;
        let now = 1_796_598_000.0 + 15.0 * 3600.0; // lokale Mitternacht + 15 h
        let d = |back: f64, h: f64| now - back * DAY - 15.0 * 3600.0 + h * 3600.0;
        let data = StatsData {
            sessions: vec![
                rec(d(0.0, 9.0), 50.0, 10.0, "timer"),     // heute
                rec(d(1.0, 23.5), 30.0, 0.0, "emergency"), // gestern spät (lokal)
                rec(d(2.0, 10.0), 3.0, 0.0, "timer"),      // vorgestern, zu kurz für die Serie
                rec(d(3.0, 10.0), 45.0, 0.0, "timer"),
                rec(d(9.0, 10.0), 120.0, 0.0, "timer"), // Vorwoche
            ],
            phone_events: vec![
                PhoneRec {
                    ts: d(0.0, 9.5),
                    dur: 4.0,
                },
                PhoneRec {
                    ts: d(9.0, 11.0),
                    dur: 2.0,
                },
            ],
            false_alarms: vec![FalseAlarmRec { ts: d(1.0, 23.6) }],
            unlocks: vec![UnlockRec {
                ts: d(0.0, 10.0),
                domain: "youtube.com".into(),
                reason: "Tutorial".into(),
            }],
        };
        let o = data.overview(now, off);
        assert_eq!(o.days.len(), 7);
        assert_eq!(o.days[6].label, "Mo");
        assert!(o.days[6].today && !o.days[5].today);
        assert_eq!(o.days[6].minutes, 50.0, "Pause zählt nicht als Fokus");
        assert_eq!(o.days[5].minutes, 30.0);
        assert_eq!(o.week_min, 50.0 + 30.0 + 3.0 + 45.0);
        assert_eq!(o.prev_week_min, 120.0);
        assert_eq!(
            (o.sessions_week, o.done_week, o.emergencies_week),
            (4, 3, 1)
        );
        assert_eq!((o.phone_week, o.false_week, o.unlocks_week), (1, 1, 1));
        assert_eq!(o.paused_min_week, 10.0);
        assert_eq!(o.streak, 2, "heute + gestern; vorgestern nur 3 Min.");
        assert_eq!(o.best_min, 120.0);
        assert_eq!(o.total_sessions, 5);
        // Heute noch nichts gelernt: Serie zählt ab gestern weiter
        let o2 = data.overview(now + DAY, off);
        assert_eq!(o2.streak, 2, "Mo + So, Sa war zu kurz");
        assert_eq!(o2.days[6].minutes, 0.0);
    }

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
