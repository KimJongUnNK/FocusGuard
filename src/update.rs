//! Selbst-Update über GitHub-Releases: prüfen, neue exe laden, austauschen, neu starten.
//!
//! Windows erlaubt, eine laufende exe umzubenennen (nicht zu löschen). Darum:
//! neue Datei laden -> laufende exe in `FocusGuard.old.exe` umbenennen -> neue an ihren Platz.
//! Die alte Datei räumt der nächste Start weg.

use anyhow::{bail, Context, Result};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const REPO: &str = "KimJongUnNK/FocusGuard";
const ASSET: &str = "FocusGuard.exe";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    CheckFailed(String),
    Available(Release),
    /// Fortschritt 0..1
    Downloading(f32),
    /// Neue exe liegt an ihrem Platz, Neustart steht an
    Ready(PathBuf),
    Failed(String),
}

pub type Shared = Arc<Mutex<State>>;

/// "v2.10.1" -> (2, 10, 1). Fehlende Teile = 0.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let mut it = s.split(['.', '-', '+']).map(|p| p.parse::<u64>());
    let a = it.next()?.ok()?;
    let b = it.next().and_then(|r| r.ok()).unwrap_or(0);
    let c = it.next().and_then(|r| r.ok()).unwrap_or(0);
    Some((a, b, c))
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    match (parse_version(remote), parse_version(local)) {
        (Some(r), Some(l)) => r > l,
        _ => false,
    }
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .user_agent(concat!("FocusGuard/", env!("CARGO_PKG_VERSION")))
        .build()
}

/// Aus der Weiterleitung von github.com/…/releases/latest die Version holen.
/// "https://github.com/o/r/releases/tag/v2.3.0" -> Release v2.3.0 mit festem Download-Link.
pub fn release_from_location(location: &str) -> Result<Release> {
    let (_, tag) = location.trim_end_matches('/').split_once("/releases/tag/").context("GitHub hat kein Release genannt")?;
    if tag.is_empty() || tag.contains('/') {
        bail!("GitHub hat kein Release genannt");
    }
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if !version.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        bail!("Versionsnummer unlesbar: {tag}");
    }
    Ok(Release { url: format!("https://github.com/{REPO}/releases/download/{tag}/{ASSET}"), version, size: 0 })
}

/// Neuere Version auf GitHub? None = aktuell.
/// Über die normale Release-Seite statt der API: die API sperrt nach 60 Anfragen pro Stunde und Netz.
pub fn check() -> Result<Option<Release>> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(20))
        .redirects(0)
        .user_agent(concat!("FocusGuard/", env!("CARGO_PKG_VERSION")))
        .build();
    let url = format!("https://github.com/{REPO}/releases/latest");
    let resp = match agent.head(&url).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) if (300..400).contains(&code) => r,
        Err(e) => return Err(anyhow::anyhow!("GitHub nicht erreichbar: {e}")),
    };
    let loc = resp.header("Location").context("GitHub hat nicht weitergeleitet")?.to_string();
    let r = release_from_location(&loc)?;
    Ok(is_newer(&r.version, &current_version()).then_some(r))
}

/// Laufende Version. Entwickler-Build: mit FOCUSGUARD_FAKE_VERSION überschreibbar (Update testen).
pub fn current_version() -> String {
    if cfg!(debug_assertions) {
        if let Ok(v) = std::env::var("FOCUSGUARD_FAKE_VERSION") {
            return v;
        }
    }
    env!("CARGO_PKG_VERSION").to_string()
}

fn old_path(exe: &Path) -> PathBuf {
    exe.with_file_name("FocusGuard.old.exe")
}

/// Rest eines früheren Updates entfernen (beim Start).
pub fn cleanup_old() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_path(&exe));
        let _ = std::fs::remove_file(exe.with_file_name("FocusGuard.new.exe"));
    }
}

/// Neue exe neben die laufende laden und austauschen. Gibt den Pfad der (neuen) exe zurück.
pub fn install(rel: &Release, progress: &dyn Fn(f32)) -> Result<PathBuf> {
    let exe = std::env::current_exe().context("Pfad der exe unbekannt")?;
    let new = exe.with_file_name("FocusGuard.new.exe");
    let resp = agent().get(&rel.url).call().context("Download fehlgeschlagen")?;
    let total = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok()).unwrap_or(rel.size);
    let mut reader = resp.into_reader();
    let mut data = Vec::with_capacity(total as usize);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf).context("Download abgebrochen")?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if total > 0 {
            progress((data.len() as f64 / total as f64).min(1.0) as f32);
        }
    }
    swap_in(&exe, &new, &data, total)?;
    Ok(exe)
}

/// Prüft die Datei und tauscht sie gegen `exe`. Bei jedem Fehler bleibt die alte exe nutzbar.
pub fn swap_in(exe: &Path, new: &Path, data: &[u8], expected: u64) -> Result<()> {
    if expected > 0 && data.len() as u64 != expected {
        bail!("Download unvollständig ({} von {} Bytes)", data.len(), expected);
    }
    if data.len() < 1024 * 1024 || !data.starts_with(b"MZ") {
        bail!("Download ist keine gültige exe");
    }
    std::fs::write(new, data).with_context(|| format!("{} nicht schreibbar", new.display()))?;
    let old = old_path(exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).context("laufende exe nicht umbenennbar")?;
    if let Err(e) = std::fs::rename(new, exe) {
        let _ = std::fs::rename(&old, exe); // zurück
        let _ = std::fs::remove_file(new);
        bail!("neue exe nicht einsetzbar: {e}");
    }
    Ok(())
}

/// Im Hintergrund prüfen; Ergebnis landet in `state`.
pub fn check_in_background(state: Shared, wake: Arc<dyn Fn() + Send + Sync>) {
    *state.lock().unwrap_or_else(|p| p.into_inner()) = State::Checking;
    std::thread::spawn(move || {
        let s = match check() {
            Ok(Some(r)) => State::Available(r),
            Ok(None) => State::UpToDate,
            Err(e) => State::CheckFailed(format!("{e:#}")),
        };
        *state.lock().unwrap_or_else(|p| p.into_inner()) = s;
        wake();
    });
}

/// Im Hintergrund laden und austauschen.
pub fn install_in_background(rel: Release, state: Shared, wake: Arc<dyn Fn() + Send + Sync>) {
    std::thread::spawn(move || {
        let set = |s: State| *state.lock().unwrap_or_else(|p| p.into_inner()) = s;
        set(State::Downloading(0.0));
        let w2 = wake.clone();
        let st2 = state.clone();
        let r = install(&rel, &move |p| {
            *st2.lock().unwrap_or_else(|p| p.into_inner()) = State::Downloading(p);
            w2();
        });
        set(match r {
            Ok(p) => State::Ready(p),
            Err(e) => State::Failed(format!("{e:#}")),
        });
        wake();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("v2.1.0", "2.0.0"));
        assert!(is_newer("2.10.0", "2.9.9"));
        assert!(is_newer("3", "2.9"));
        assert!(!is_newer("v2.0.0", "2.0.0"));
        assert!(!is_newer("1.9.9", "2.0.0"));
        assert!(!is_newer("kaputt", "2.0.0"));
    }

    #[test]
    fn reads_version_from_release_redirect() {
        let r = release_from_location("https://github.com/KimJongUnNK/FocusGuard/releases/tag/v2.4.0").unwrap();
        assert_eq!(r.version, "2.4.0");
        assert_eq!(r.url, format!("https://github.com/{REPO}/releases/download/v2.4.0/FocusGuard.exe"));
        assert!(release_from_location("https://github.com/KimJongUnNK/FocusGuard/releases").is_err());
        assert!(release_from_location("https://github.com/login").is_err());
        assert!(release_from_location("https://github.com/x/y/releases/tag/kaputt").is_err());
    }

    #[test]
    fn swap_replaces_exe_and_keeps_old_on_bad_download() {
        let dir = std::env::temp_dir().join(format!("fg-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("FocusGuard.exe");
        let new = dir.join("FocusGuard.new.exe");
        std::fs::write(&exe, b"MZ-alt").unwrap();
        // kaputter Download: nichts ändert sich
        assert!(swap_in(&exe, &new, b"<html>", 0).is_err());
        let mut good = b"MZ".to_vec();
        good.resize(2 * 1024 * 1024, 7);
        assert!(swap_in(&exe, &new, &good, good.len() as u64 + 1).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ-alt");
        // gültig: ausgetauscht, alte Version liegt als .old.exe daneben
        swap_in(&exe, &new, &good, good.len() as u64).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), good);
        assert_eq!(std::fs::read(dir.join("FocusGuard.old.exe")).unwrap(), b"MZ-alt");
        assert!(!new.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
