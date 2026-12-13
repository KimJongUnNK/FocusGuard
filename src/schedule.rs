//! Zeitplan: täglich (Standard 9 bis 21 Uhr) die Seiten der gewählten Liste sperren, auch ohne Fokus.
//! Wer eine Seite wirklich braucht, nennt auf der Sperrseite einen Grund und bekommt genau diese Seite
//! für eine Weile (Standard 20 Min.) frei. Danach ist sie wieder zu, und es braucht einen neuen Grund.
//!
//! Alles hier ist reine Logik ohne System-Zugriff, darum gut testbar. Der Controller wendet sie an.

use std::collections::HashMap;

/// Mindestlänge eines Grundes: ein ehrlicher Satz, kein "asdf".
pub const MIN_REASON_CHARS: usize = 15;
pub const MIN_REASON_WORDS: usize = 3;

/// Liegt `now` (Unix-Sekunden) im täglichen Fenster [from, to) (Minuten nach Mitternacht, Ortszeit)?
/// Ergebnis: Ende des Fensters als Unix-Sekunden. Fenster über Mitternacht (z. B. 22 bis 6 Uhr) gehen auch.
pub fn window_end(now: f64, offset: i64, from: u32, to: u32) -> Option<f64> {
    if from == to {
        return None;
    }
    let local = now + offset as f64;
    let day_start = (local / 86_400.0).floor() * 86_400.0;
    let minute = ((local - day_start) / 60.0).floor() as u32;
    let to_local = |day: f64, m: u32| day + m as f64 * 60.0 - offset as f64;
    if from < to {
        (from..to)
            .contains(&minute)
            .then(|| to_local(day_start, to))
    } else if minute >= from {
        Some(to_local(day_start + 86_400.0, to))
    } else if minute < to {
        Some(to_local(day_start, to))
    } else {
        None
    }
}

/// "09:00"
pub fn hhmm(minutes: u32) -> String {
    format!("{:02}:{:02}", (minutes / 60) % 24, minutes % 60)
}

/// Zu welchem Listeneintrag gehört ein Hostname? "www.youtube.com" -> "youtube.com".
pub fn base_for<'a>(host: &str, list: &'a [String]) -> Option<&'a String> {
    let host = host.trim().trim_end_matches('.').to_lowercase();
    let host = host.split(':').next().unwrap_or(&host).to_string(); // Port weg
    list.iter()
        .filter(|d| host == **d || host.ends_with(&format!(".{d}")))
        .max_by_key(|d| d.len())
}

/// Ist das ein Grund (und kein Tastatur-Mash)?
pub fn check_reason(reason: &str) -> Result<String, String> {
    let r = reason.trim();
    let words = r
        .split_whitespace()
        .filter(|w| w.chars().any(|c| c.is_alphabetic()))
        .count();
    if r.chars().count() < MIN_REASON_CHARS || words < MIN_REASON_WORDS {
        return Err(format!(
            "Schreib einen echten Grund, mindestens {MIN_REASON_WORDS} Wörter."
        ));
    }
    let distinct: std::collections::HashSet<char> = r
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphabetic())
        .collect();
    if distinct.len() < 6 {
        return Err("Das ist kein Grund. Schreib, wofür du die Seite brauchst.".into());
    }
    Ok(r.chars().take(300).collect())
}

/// Freigaben: Listeneintrag -> bis wann (Unix-Sekunden).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unlocks(pub HashMap<String, f64>);

impl Unlocks {
    pub fn grant(&mut self, base: &str, until: f64) {
        self.0.insert(base.to_string(), until);
    }
    /// Abgelaufene entfernen.
    pub fn prune(&mut self, now: f64) {
        self.0.retain(|_, until| *until > now);
    }
    pub fn until(&self, base: &str, now: f64) -> Option<f64> {
        self.0.get(base).copied().filter(|u| *u > now)
    }
    pub fn active<'a>(&'a self, now: f64) -> impl Iterator<Item = (&'a String, f64)> + 'a {
        self.0
            .iter()
            .filter(move |(_, u)| **u > now)
            .map(|(d, u)| (d, *u))
    }
}

/// Was gerade in der Hosts-Datei stehen soll: die Liste ohne freigegebene Einträge.
pub fn desired(list: &[String], unlocks: &Unlocks, now: f64) -> Vec<String> {
    list.iter()
        .filter(|d| unlocks.until(d, now).is_none())
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-07 (Mo) 00:00 Ortszeit in UTC+1
    const MIDNIGHT: f64 = 1_796_598_000.0;
    const OFF: i64 = 3600;

    #[test]
    fn window_9_to_21_in_local_time() {
        let at = |h: f64| MIDNIGHT + h * 3600.0;
        assert_eq!(window_end(at(8.99), OFF, 540, 1260), None);
        assert_eq!(window_end(at(9.0), OFF, 540, 1260), Some(at(21.0)));
        assert_eq!(window_end(at(20.99), OFF, 540, 1260), Some(at(21.0)));
        assert_eq!(window_end(at(21.0), OFF, 540, 1260), None);
        // gleiche UTC-Zeit, andere Zeitzone (UTC): 9:30 Ortszeit hier = 8:30 dort
        assert_eq!(window_end(at(9.5), 0, 540, 1260), None);
        // über Mitternacht: 22 bis 6 Uhr
        assert_eq!(window_end(at(23.0), OFF, 1320, 360), Some(at(30.0)));
        assert_eq!(window_end(at(2.0), OFF, 1320, 360), Some(at(6.0)));
        assert_eq!(window_end(at(12.0), OFF, 1320, 360), None);
        assert_eq!(window_end(at(12.0), OFF, 600, 600), None, "leeres Fenster");
        assert_eq!(hhmm(1260), "21:00");
        assert_eq!(hhmm(545), "09:05");
    }

    #[test]
    fn hosts_map_to_list_entries() {
        let list = vec![
            "youtube.com".to_string(),
            "youtu.be".to_string(),
            "music.youtube.com".to_string(),
        ];
        assert_eq!(
            base_for("www.youtube.com", &list).map(String::as_str),
            Some("youtube.com")
        );
        assert_eq!(
            base_for("YouTube.com:443", &list).map(String::as_str),
            Some("youtube.com")
        );
        assert_eq!(
            base_for("music.youtube.com", &list).map(String::as_str),
            Some("music.youtube.com"),
            "längster Treffer"
        );
        assert_eq!(base_for("notyoutube.com", &list), None);
        assert_eq!(base_for("example.org", &list), None);
    }

    #[test]
    fn reasons_must_be_real() {
        assert!(check_reason("asdf").is_err());
        assert!(check_reason("aaaa aaaa aaaa aaaa").is_err());
        assert!(check_reason("ich will halt").is_err(), "zu kurz");
        assert!(check_reason("Tutorial für die Schnitt-Abgabe in Premiere").is_ok());
        assert_eq!(
            check_reason("  Vorlesung auf YouTube nachschauen  ").unwrap(),
            "Vorlesung auf YouTube nachschauen"
        );
    }

    #[test]
    fn unlock_removes_one_site_for_a_while() {
        let list = vec!["youtube.com".to_string(), "instagram.com".to_string()];
        let mut u = Unlocks::default();
        assert_eq!(desired(&list, &u, 100.0), list);
        u.grant("youtube.com", 100.0 + 20.0 * 60.0);
        assert_eq!(desired(&list, &u, 200.0), vec!["instagram.com".to_string()]);
        assert_eq!(u.until("youtube.com", 200.0), Some(1300.0));
        // nach 20 Min. wieder gesperrt
        assert_eq!(desired(&list, &u, 1300.0), list);
        u.prune(1300.0);
        assert!(u.0.is_empty());
    }
}
