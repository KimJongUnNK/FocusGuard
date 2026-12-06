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

/// Liest die Release-Antwort von GitHub. Getrennt für Tests.
pub fn parse_release(json: &str) -> Result<Release> {
    let v: serde_json::Value = serde_json::from_str(json)?;
    let version = v["tag_name"].as_str().context("kein tag_name")?.trim_start_matches(['v', 'V']).to_string();
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str() == Some(ASSET)))
        .context("Release ohne FocusGuard.exe")?;
    Ok(Release {
        version,
        url: asset["browser_download_url"].as_str().context("kein Download-Link")?.to_string(),
        size: asset["size"].as_u64().unwrap_or(0),
    })
}

/// Neuere Version auf GitHub? None = aktuell.
pub fn check() -> Result<Option<Release>> {
    let body = agent()
        .get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .set("Accept", "application/vnd.github+json")
        .call()
        .context("GitHub nicht erreichbar")?
        .into_string()?;
    let r = parse_release(&body)?;
    Ok(is_newer(&r.version, env!("CARGO_PKG_VERSION")).then_some(r))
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
    swap_in(&exe, &new, &data, rel.size)?;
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
    std::thread::spawn(move || {
        if let Ok(Some(r)) = check() {
            *state.lock().unwrap_or_else(|p| p.into_inner()) = State::Available(r);
            wake();
        }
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
    fn parses_github_release() {
        let j = r#"{"tag_name":"v2.1.0","assets":[{"name":"other.zip","browser_download_url":"x","size":1},
            {"name":"FocusGuard.exe","browser_download_url":"https://github.com/a/b/releases/download/v2.1.0/FocusGuard.exe","size":85000000}]}"#;
        let r = parse_release(j).unwrap();
        assert_eq!(r.version, "2.1.0");
        assert!(r.url.ends_with("/FocusGuard.exe") && r.size == 85_000_000);
        assert!(parse_release(r#"{"tag_name":"v2","assets":[]}"#).is_err());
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
