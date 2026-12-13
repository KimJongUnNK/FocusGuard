//! Einstellungen und Domain-Handling.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::paths::{data_dir, write_atomic};

pub const DEFAULT_BLOCKLIST: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "instagram.com",
    "tiktok.com",
    "facebook.com",
    "x.com",
    "twitter.com",
    "reddit.com",
    "snapchat.com",
    "twitch.tv",
    "netflix.com",
    "primevideo.com",
    "disneyplus.com",
    "threads.net",
    "pinterest.com",
    "9gag.com",
    "bsky.app",
];

/// 2.15.2: Streaming und restliche Social-Media-Seiten kommen auch in gespeicherte Lernen-Listen.
const LEARN_ADDED_3: &[&str] = &[
    "netflix.com",
    "primevideo.com",
    "disneyplus.com",
    "threads.net",
    "pinterest.com",
    "9gag.com",
    "bsky.app",
];

/// Schneidefokus: nur Ablenkung (Social Media, Streaming). Recherche-Seiten, Cloud, Stock-Footage bleiben offen.
pub const DEFAULT_CUT_BLOCKLIST: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "netflix.com",
    "instagram.com",
    "tiktok.com",
    "facebook.com",
    "x.com",
    "twitter.com",
    "threads.net",
    "reddit.com",
    "snapchat.com",
    "twitch.tv",
    "pinterest.com",
    "primevideo.com",
    "disneyplus.com",
    "9gag.com",
    "linkedin.com",
    "bsky.app",
];

/// Mega-Fokus: erlaubte Apps ab Werk (SpotiFast ist ein Spotify-Client)
/// Mega-Fokus: Startseite in Brave
pub const DEFAULT_MEGA_BRAVE_URL: &str = "https://claude.ai/artifact/DyBRimJKoa8cQKM9EWdK1j";
pub const DEFAULT_MEGA_APPS: &[&str] = &["claude", "spotify", "spotifast", "brave"];
/// Mega-Fokus beim Schneiden: dazu Filmora. "wondershare" deckt auch Filmoras Hilfsprogramme ab
/// (Export, Player, Updater heißen alle "Wondershare …").
pub const DEFAULT_MEGA_CUT_APPS: &[&str] = &[
    "claude",
    "spotify",
    "spotifast",
    "brave",
    "filmora",
    "wondershare",
];

/// Fokus-Art: bestimmt Sperrliste, Apps und Texte ("Weiter lernen!" / "Weiter schneiden!").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    #[default]
    Lernen,
    Schneiden,
}

impl Profile {
    pub const ALL: [Profile; 2] = [Profile::Lernen, Profile::Schneiden];
    pub fn name(self) -> &'static str {
        match self {
            Profile::Lernen => "Lernen",
            Profile::Schneiden => "Schneiden",
        }
    }
    /// "Lernfokus" / "Schneidefokus"
    pub fn focus_name(self) -> &'static str {
        match self {
            Profile::Lernen => "Lernfokus",
            Profile::Schneiden => "Schneidefokus",
        }
    }
    /// "lernen" / "schneiden" für Sätze wie "Du musst noch …"
    pub fn verb(self) -> &'static str {
        match self {
            Profile::Lernen => "lernen",
            Profile::Schneiden => "schneiden",
        }
    }
}

/// Die Hosts-Datei kennt keine Wildcards, darum gängige Subdomains explizit mitsperren.
fn subdomains(domain: &str) -> &'static [&'static str] {
    match domain {
        "youtube.com" => &["www", "m", "music", "studio", "tv", "kids"],
        "instagram.com" => &["www", "i", "help"],
        "tiktok.com" => &["www", "m", "vm", "vt"],
        "facebook.com" => &["www", "m", "web", "mbasic", "l"],
        "reddit.com" => &["www", "old", "new", "np", "i"],
        "x.com" | "twitter.com" => &["www", "mobile"],
        "snapchat.com" => &["www", "web"],
        "twitch.tv" => &["www", "m"],
        "netflix.com" => &["www", "assets"],
        "primevideo.com" => &["www", "app"],
        "disneyplus.com" => &["www", "apps"],
        "pinterest.com" => &["www", "de", "at", "ch"],
        "linkedin.com" => &["www", "de", "at", "ch"],
        _ => &["www", "m"],
    }
}

fn valid_label(l: &str) -> bool {
    let b = l.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
}

/// "https://www.YouTube.com/watch?v=1" -> "youtube.com". Ungültig -> None.
pub fn normalize_domain(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_lowercase();
    if s.is_empty() || s.starts_with('#') {
        return None;
    }
    if let Some(i) = s.find("://") {
        s = s[i + 3..].to_string();
    }
    if let Some(i) = s.find(['/', '?', '#']) {
        s.truncate(i);
    }
    if let Some(i) = s.rfind('@') {
        s = s[i + 1..].to_string();
    }
    if let Some(i) = s.find(':') {
        s.truncate(i);
    }
    let mut s = s.trim().trim_matches('.').to_string();
    if let Some(rest) = s.strip_prefix("www.") {
        s = rest.to_string();
    }
    let labels: Vec<&str> = s.split('.').collect();
    if labels.len() < 2 || !labels.iter().all(|l| valid_label(l)) {
        return None;
    }
    Some(s)
}

pub fn normalize_blocklist<S: AsRef<str>>(items: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in items {
        if let Some(d) = normalize_domain(raw.as_ref()) {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

pub fn expand_domain(domain: &str) -> Vec<String> {
    let mut out = vec![domain.to_string()];
    for s in subdomains(domain) {
        let h = format!("{s}.{domain}");
        if !out.contains(&h) {
            out.push(h);
        }
    }
    out
}

pub fn expand_all<S: AsRef<str>>(domains: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in domains {
        for h in expand_domain(d.as_ref()) {
            if !out.contains(&h) {
                out.push(h);
            }
        }
    }
    out
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

/// Aktueller Stand der Erkennungs-Abstimmung (siehe `Settings::tuning`).
pub const TUNING: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Lernfokus: gesperrte Seiten
    pub blocklist: Vec<String>,
    /// Lernfokus: Apps, die im Fokus sofort beendet werden (Prozessname ohne .exe)
    pub app_blocklist: Vec<String>,
    /// Gewählte Fokus-Art
    pub profile: Profile,
    /// Schneidefokus: gesperrte Seiten
    pub cut_blocklist: Vec<String>,
    /// Schneidefokus: gesperrte Apps
    pub cut_app_blocklist: Vec<String>,
    pub camera_index: u32,
    /// Handy-Erkennung per Kamera. Aus = Fokus nur mit Seiten- und App-Sperre.
    pub camera_on: bool,
    pub last_duration_min: u32,
    /// Mindest-Konfidenz für "Handy" (0..1)
    pub phone_score: f32,
    /// Ab dieser Konfidenz zählt das Handy auch ohne erkannte Hand daneben
    pub phone_score_alone: f32,
    /// true = nur Handy in/an der Hand zählt
    pub require_hand: bool,
    /// So lange muss das Handy in der Hand sein, bevor Alarm kommt
    pub grace_seconds: f32,
    /// So lange muss es weg sein, bevor der Alarm endet
    pub clear_seconds: f32,
    /// Analysen pro Sekunde
    pub fps: f32,
    pub https_page: bool,
    pub https_prompted: bool,
    pub alarm_sound: bool,
    pub overlay: bool,
    pub max_false_alarms: u32,
    pub snooze_seconds: u32,
    /// Zeitplan: täglich in diesem Fenster die Seiten der gewählten Liste sperren, auch ohne Fokus
    pub schedule_on: bool,
    /// Beginn/Ende in Minuten nach Mitternacht (Ortszeit), z. B. 540 = 9:00, 1260 = 21:00
    pub schedule_from: u32,
    pub schedule_to: u32,
    /// So lange gilt eine Freigabe mit Grund
    pub unlock_minutes: u32,
    /// Mit dem Computer starten (still im Tray/in der Menüleiste)
    pub autostart: bool,
    /// Im Fokus die Uhr unten rechts in der Taskleiste ausblenden (Windows)
    pub hide_clock: bool,
    /// Mega-Fokus beim nächsten Start (nur erlaubte Apps, Vollbild)
    pub mega: bool,
    /// Mega-Fokus beim Lernen: diese Apps dürfen laufen (Focus Guard und Systemeinstellungen immer)
    pub mega_apps: Vec<String>,
    /// Mega-Fokus beim Schneiden: dazu das Schnittprogramm
    pub mega_cut_apps: Vec<String>,
    /// Mega-Fokus: diese Seite öffnet sich, sobald Brave aufgeht (leer = nichts)
    pub mega_brave_url: String,
    /// Fertig-Ton
    pub finish_sound: crate::alarm::Sound,
    /// Name der Datei, aus der der eigene Fertig-Ton stammt (nur zur Anzeige)
    #[serde(default)]
    pub finish_custom_name: String,
    /// Gewählter Ausschnitt des eigenen Tons (Start, Länge in Millisekunden; 0 = noch keiner)
    #[serde(default)]
    pub finish_custom_start_ms: u32,
    #[serde(default)]
    pub finish_custom_len_ms: u32,
    /// So lange läuft der Fertig-Ton: 0 = einmal, Sekunden, `alarm::UNTIL_CLICK` = bis zum Klick
    pub finish_secs: u32,
    /// Stand der Erkennungs-Abstimmung dieser Datei. Ältere Dateien bekommen beim Laden
    /// die neuen Werte, sofern sie noch die alten Standardwerte hatten.
    #[serde(default)]
    pub tuning: u32,
    /// Nur Tests: wo gelernte Fehlalarme liegen (sonst Datenordner)
    #[serde(skip)]
    pub learned_path: Option<std::path::PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            blocklist: DEFAULT_BLOCKLIST.iter().map(|s| s.to_string()).collect(),
            app_blocklist: crate::apps::DEFAULT_APPS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            profile: Profile::Lernen,
            cut_blocklist: DEFAULT_CUT_BLOCKLIST
                .iter()
                .map(|s| s.to_string())
                .collect(),
            cut_app_blocklist: crate::apps::DEFAULT_APPS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            camera_index: 0,
            camera_on: true,
            last_duration_min: 45,
            phone_score: 0.40,
            phone_score_alone: 0.50,
            require_hand: true,
            grace_seconds: 4.0,
            clear_seconds: 1.5,
            fps: 4.0,
            https_page: false,
            https_prompted: false,
            alarm_sound: true,
            overlay: true,
            max_false_alarms: 3,
            snooze_seconds: 60,
            schedule_on: true,
            schedule_from: 9 * 60,
            schedule_to: 21 * 60,
            unlock_minutes: 20,
            autostart: true,
            hide_clock: true,
            mega: false,
            mega_apps: DEFAULT_MEGA_APPS.iter().map(|s| s.to_string()).collect(),
            mega_cut_apps: DEFAULT_MEGA_CUT_APPS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            mega_brave_url: DEFAULT_MEGA_BRAVE_URL.to_string(),
            finish_sound: crate::alarm::Sound::Pling,
            finish_custom_name: String::new(),
            finish_custom_start_ms: 0,
            finish_custom_len_ms: 0,
            finish_secs: 0,
            tuning: TUNING,
            learned_path: None,
        }
    }
}

impl Settings {
    pub fn load_from(path: &Path) -> Settings {
        let mut s: Settings = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        s.sanitize();
        s
    }

    pub fn load() -> Settings {
        Self::load_from(&settings_path())
    }

    /// Gesperrte Seiten der gewählten Fokus-Art.
    /// Erlaubte Apps im Mega-Fokus dieser Fokus-Art.
    pub fn mega_list(&self, p: Profile) -> &Vec<String> {
        match p {
            Profile::Lernen => &self.mega_apps,
            Profile::Schneiden => &self.mega_cut_apps,
        }
    }

    pub fn sites(&self) -> &Vec<String> {
        match self.profile {
            Profile::Lernen => &self.blocklist,
            Profile::Schneiden => &self.cut_blocklist,
        }
    }
    pub fn sites_mut(&mut self) -> &mut Vec<String> {
        match self.profile {
            Profile::Lernen => &mut self.blocklist,
            Profile::Schneiden => &mut self.cut_blocklist,
        }
    }
    /// Gesperrte Apps der gewählten Fokus-Art.
    pub fn apps(&self) -> &Vec<String> {
        match self.profile {
            Profile::Lernen => &self.app_blocklist,
            Profile::Schneiden => &self.cut_app_blocklist,
        }
    }
    pub fn apps_mut(&mut self) -> &mut Vec<String> {
        match self.profile {
            Profile::Lernen => &mut self.app_blocklist,
            Profile::Schneiden => &mut self.cut_app_blocklist,
        }
    }
    /// Alle Seiten beider Fokus-Arten (fürs https-Zertifikat: einmal einrichten, für beide gültig).
    pub fn all_sites(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .blocklist
            .iter()
            .chain(self.cut_blocklist.iter())
            .cloned()
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// Unsinnige Werte aus einer handbearbeiteten settings.json abfangen.
    pub fn sanitize(&mut self) {
        let d = Settings::default();
        self.blocklist = normalize_blocklist(&self.blocklist);
        self.app_blocklist = crate::apps::normalize_apps(&self.app_blocklist);
        if self.blocklist.is_empty() {
            self.blocklist = d.blocklist.clone();
        }
        self.cut_blocklist = normalize_blocklist(&self.cut_blocklist);
        self.cut_app_blocklist = crate::apps::normalize_apps(&self.cut_app_blocklist);
        self.mega_apps = crate::apps::normalize_apps(&self.mega_apps);
        self.mega_cut_apps = crate::apps::normalize_apps(&self.mega_cut_apps);
        if self.cut_blocklist.is_empty() {
            self.cut_blocklist = d.cut_blocklist.clone();
        }
        self.last_duration_min = self.last_duration_min.clamp(1, crate::timefmt::MAX_MINUTES);
        if self.tuning < 3 {
            for d in LEARN_ADDED_3 {
                if !self.blocklist.iter().any(|b| b == d) {
                    self.blocklist.push(d.to_string());
                }
            }
        }
        if self.tuning < 2 {
            // 2.14.2: Brave im Mega-Fokus erlaubt (gesperrt bleiben die Seiten der Fokus-Art)
            for l in [&mut self.mega_apps, &mut self.mega_cut_apps] {
                if !l.iter().any(|a| a == "brave") {
                    l.push("brave".into());
                }
            }
        }
        if !(self.mega_brave_url.is_empty()
            || self.mega_brave_url.starts_with("https://")
            || self.mega_brave_url.starts_with("http://"))
        {
            self.mega_brave_url = d.mega_brave_url.clone(); // nur echte Web-Adressen an Brave geben
        }
        if self.tuning < 1 {
            // 2.11: Flasche/Hand lösten zu oft aus. Nur alte Standardwerte anheben, eigene bleiben.
            if self.phone_score == 0.35 {
                self.phone_score = d.phone_score;
            }
            if self.grace_seconds == 2.0 {
                self.grace_seconds = d.grace_seconds;
            }
        }
        self.tuning = TUNING;
        if !(0.05..=0.99).contains(&self.phone_score) {
            self.phone_score = d.phone_score;
        }
        if !(0.05..=1.0).contains(&self.phone_score_alone) {
            self.phone_score_alone = d.phone_score_alone;
        }
        if !(0.0..=30.0).contains(&self.grace_seconds) {
            self.grace_seconds = d.grace_seconds;
        }
        if !(0.0..=30.0).contains(&self.clear_seconds) {
            self.clear_seconds = d.clear_seconds;
        }
        if !(0.5..=15.0).contains(&self.fps) {
            self.fps = d.fps;
        }
        self.snooze_seconds = self.snooze_seconds.clamp(10, 600);
        self.schedule_from = self.schedule_from.min(24 * 60);
        self.schedule_to = self.schedule_to.min(24 * 60);
        self.unlock_minutes = self.unlock_minutes.clamp(1, 120);
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let data = serde_json::to_vec_pretty(self).expect("Settings serialisierbar");
        write_atomic(path, &data)
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&settings_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_have_own_lists_and_old_settings_stay_learn() {
        // alte settings.json ohne Profil-Felder: alles bleibt Lernen, Schneiden bekommt die Vorgabe
        let old: Settings = serde_json::from_str(
            r#"{"blocklist": ["example.com"], "app_blocklist": ["whatsapp"]}"#,
        )
        .unwrap();
        let mut s = old.clone();
        s.sanitize();
        assert_eq!(s.profile, Profile::Lernen);
        assert_eq!(s.sites()[0], "example.com", "eigene Einträge bleiben vorne");
        assert!(
            s.sites().contains(&"netflix.com".to_string()),
            "Streaming kommt dazu (2.15.2)"
        );
        assert!(s.cut_blocklist.contains(&"netflix.com".to_string()));
        s.profile = Profile::Schneiden;
        assert!(
            s.sites().contains(&"youtube.com".to_string())
                && !s.sites().contains(&"example.com".to_string())
        );
        s.sites_mut().push("vimeo.com".into());
        assert!(
            s.cut_blocklist.contains(&"vimeo.com".to_string())
                && !s.blocklist.contains(&"vimeo.com".to_string())
        );
        let all = s.all_sites();
        assert!(
            all.contains(&"example.com".to_string()) && all.contains(&"netflix.com".to_string())
        );
        assert_eq!(
            all.iter().filter(|d| *d == "youtube.com").count(),
            1,
            "keine Doppelten"
        );
        // Profil wird gespeichert und wieder gelesen
        let j = serde_json::to_string(&s).unwrap();
        assert!(j.contains(r#""profile":"schneiden""#), "{j}");
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(back.profile, Profile::Schneiden);
    }

    #[test]
    fn normalizes_urls_to_domains() {
        let cases = [
            ("https://www.YouTube.com/watch?v=1", Some("youtube.com")),
            ("instagram.com", Some("instagram.com")),
            ("  http://m.tiktok.com:443/@x  ", Some("m.tiktok.com")),
            ("user@reddit.com", Some("reddit.com")),
            ("reddit.com.", Some("reddit.com")),
            ("localhost", None),
            ("", None),
            ("# kommentar", None),
            ("bad_domain.com", None),
            ("-x.com", None),
            ("http://", None),
        ];
        for (raw, exp) in cases {
            assert_eq!(normalize_domain(raw).as_deref(), exp, "{raw}");
        }
    }

    #[test]
    fn expands_subdomains_without_duplicates() {
        assert_eq!(
            expand_domain("example.org"),
            ["example.org", "www.example.org", "m.example.org"]
        );
        assert_eq!(
            normalize_blocklist(&["YouTube.com", "https://youtube.com/x", "bad"]),
            ["youtube.com"]
        );
        let all = expand_all(&["youtube.com", "youtube.com"]);
        assert_eq!(all.len(), 7);
    }

    #[test]
    fn old_files_get_new_detection_defaults_but_keep_own_values() {
        let dir = std::env::temp_dir().join(format!("fg-tune-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("s.json");
        // Datei von 2.10: alte Standardwerte, kein "tuning"
        std::fs::write(&p, br#"{"phone_score": 0.35, "grace_seconds": 2.0}"#).unwrap();
        let l = Settings::load_from(&p);
        assert_eq!(
            (l.phone_score, l.grace_seconds, l.tuning),
            (0.40, 4.0, TUNING)
        );
        assert!(l.camera_on, "Kamera bleibt standardmäßig an");
        // selbst eingestellte Werte bleiben
        std::fs::write(&p, br#"{"phone_score": 0.6, "grace_seconds": 1.0}"#).unwrap();
        let l = Settings::load_from(&p);
        assert_eq!((l.phone_score, l.grace_seconds), (0.6, 1.0));
        // Brave kommt in beide Mega-Listen, auch in gespeicherte von 2.14
        assert!(
            l.mega_apps.contains(&"brave".to_string())
                && l.mega_cut_apps.contains(&"brave".to_string())
        );
        std::fs::write(
            &p,
            br#"{"tuning": 1, "mega_apps": ["claude"], "mega_cut_apps": ["claude", "filmora"]}"#,
        )
        .unwrap();
        let m = Settings::load_from(&p);
        assert_eq!(m.mega_apps, ["claude", "brave"]);
        assert_eq!(m.mega_cut_apps, ["claude", "filmora", "brave"]);
        // Netflix & Co. kommen in die Lernen-Liste (2.15.2)
        std::fs::write(&p, br#"{"tuning": 2, "blocklist": ["youtube.com"]}"#).unwrap();
        let n = Settings::load_from(&p);
        assert!(
            n.blocklist.contains(&"netflix.com".to_string())
                && n.blocklist.contains(&"youtube.com".to_string())
        );
        assert!(n.cut_blocklist.contains(&"netflix.com".to_string()));
        // nach dem Speichern wird nichts mehr umgestellt
        let mut l = Settings::load_from(&p);
        l.grace_seconds = 2.0;
        l.save_to(&p).unwrap();
        assert_eq!(Settings::load_from(&p).grace_seconds, 2.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_roundtrip_and_sanitize() {
        let dir = std::env::temp_dir().join(format!("fg-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.json");
        let s = Settings {
            last_duration_min: 52,
            blocklist: vec!["https://www.example.com/a".into()],
            ..Default::default()
        };
        s.save_to(&p).unwrap();
        let l = Settings::load_from(&p);
        assert_eq!(l.last_duration_min, 52);
        assert_eq!(l.blocklist, ["example.com"]);
        std::fs::write(
            &p,
            br#"{"last_duration_min": 9999, "fps": -1, "blocklist": ["kaputt"], "neu": 1}"#,
        )
        .unwrap();
        let l = Settings::load_from(&p);
        assert_eq!(l.last_duration_min, 1440);
        assert_eq!(l.fps, Settings::default().fps);
        assert_eq!(l.blocklist, Settings::default().blocklist);
        std::fs::write(&p, b"kein json").unwrap();
        assert_eq!(Settings::load_from(&p), Settings::default());
    }
}
