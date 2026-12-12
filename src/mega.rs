//! Mega-Fokus: Focus Guard wird zum eigenen kleinen System. Nur erlaubte Apps laufen (Claude, Spotify/SpotiFast,
//! Focus Guard, Systemeinstellungen für WLAN und Bluetooth), alles andere schließt die App-Sperre.
//! Hier: die Start-Knöpfe für die erlaubten Apps und die Abkürzungen zu WLAN und Bluetooth.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// Ein Start-Knopf: Anzeigename und die Einträge der Erlaubt-Liste, die er startet (der erste, der klappt).
#[derive(Debug, Clone, PartialEq)]
pub struct Launcher {
    pub label: String,
    pub ids: Vec<String>,
}

/// Knöpfe aus der Erlaubt-Liste. Spotify und SpotiFast teilen sich einen Knopf (SpotiFast zuerst).
pub fn launchers(allow: &[String]) -> Vec<Launcher> {
    let mut out: Vec<Launcher> = Vec::new();
    for id in allow {
        let music = id == "spotify" || id == "spotifast";
        if music {
            if let Some(l) = out.iter_mut().find(|l| l.label == "Spotify") {
                if id == "spotifast" {
                    l.ids.insert(0, id.clone());
                } else {
                    l.ids.push(id.clone());
                }
                continue;
            }
        }
        let label = match id.as_str() {
            "claude" => "Claude".to_string(),
            "spotify" | "spotifast" => "Spotify".to_string(),
            _ => crate::apps::display_name(id),
        };
        out.push(Launcher { label, ids: vec![id.clone()] });
    }
    out
}

/// Mac-Programmname für `open -a`.
pub fn mac_app_name(id: &str) -> String {
    match id {
        "claude" => "Claude".into(),
        "spotify" => "Spotify".into(),
        "spotifast" => "SpotiFast".into(),
        _ => crate::apps::display_name(id),
    }
}

// ---------- Wo liegen die Programme (Windows) ----------

static SEEN: Mutex<Option<BTreeMap<String, String>>> = Mutex::new(None);

fn paths_file() -> PathBuf {
    crate::paths::data_dir().join("app_paths.json")
}

fn seen() -> std::sync::MutexGuard<'static, Option<BTreeMap<String, String>>> {
    let mut g = SEEN.lock().unwrap_or_else(|p| p.into_inner());
    if g.is_none() {
        let m = std::fs::read(paths_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        *g = Some(m);
    }
    g
}

/// Laufendes Programm gesehen: Pfad merken, damit der Start-Knopf es später findet.
pub fn remember(exe_path: &str) {
    let Some(stem) = crate::apps::normalize_app(exe_path) else { return };
    let mut g = seen();
    let m = g.get_or_insert_with(BTreeMap::new);
    if m.get(&stem).map(String::as_str) != Some(exe_path) {
        m.insert(stem, exe_path.to_string());
        if let Ok(data) = serde_json::to_vec_pretty(&*m) {
            let _ = crate::paths::write_atomic(&paths_file(), &data);
        }
    }
}

#[cfg_attr(target_os = "macos", allow(dead_code))] // Mac startet per Name (open -a)
fn remembered(id: &str) -> Option<PathBuf> {
    seen().as_ref()?.get(id).map(PathBuf::from).filter(|p| p.exists())
}

/// Übliche Installationsorte unter Windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn known_paths(id: &str) -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut v = Vec::new();
    let (local, roaming, pf) = (env("LOCALAPPDATA"), env("APPDATA"), env("ProgramFiles"));
    match id {
        "claude" => {
            if let Some(l) = &local {
                v.push(l.join("AnthropicClaude").join("claude.exe"));
                v.push(l.join("Programs").join("Claude").join("Claude.exe"));
            }
        }
        "spotify" => {
            if let Some(r) = &roaming {
                v.push(r.join("Spotify").join("Spotify.exe"));
            }
        }
        "spotifast" => {
            for base in [&local, &roaming, &pf].into_iter().flatten() {
                v.push(base.join("SpotiFast").join("SpotiFast.exe"));
                v.push(base.join("Programs").join("SpotiFast").join("SpotiFast.exe"));
            }
        }
        _ => {}
    }
    v
}

/// Startet die App (der erste Eintrag, der sich starten lässt).
pub fn launch(l: &Launcher) -> Result<(), String> {
    for id in &l.ids {
        if launch_one(id) {
            return Ok(());
        }
    }
    Err(format!("{} nicht gefunden. Einmal normal öffnen, dann merkt sich Focus Guard, wo es liegt.", l.label))
}

#[cfg(windows)]
fn launch_one(id: &str) -> bool {
    let exe = remembered(id).or_else(|| known_paths(id).into_iter().find(|p| p.exists()));
    if let Some(p) = exe {
        return std::process::Command::new(p).spawn().is_ok();
    }
    // App-Link (spotify:, claude:) oder Name aus "App Paths"
    let target = match id {
        "spotify" => "spotify:".to_string(),
        "claude" => "claude:".to_string(),
        _ => return false,
    };
    shell_open(&target)
}

#[cfg(target_os = "macos")]
fn launch_one(id: &str) -> bool {
    std::process::Command::new("/usr/bin/open")
        .args(["-a", &mac_app_name(id)])
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn launch_one(id: &str) -> bool {
    let _ = remembered(id);
    false
}

/// Link/Datei mit dem zuständigen Programm öffnen (Windows: ShellExecute).
#[cfg(windows)]
fn shell_open(target: &str) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let r = unsafe { ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
    r.0 as isize > 32
}

/// WLAN- bzw. Bluetooth-Einstellungen öffnen (die bleiben im Mega-Fokus erlaubt).
pub fn open_network(bluetooth: bool) {
    #[cfg(windows)]
    {
        let _ = shell_open(if bluetooth { "ms-settings:bluetooth" } else { "ms-settings:network-wifi" });
    }
    #[cfg(target_os = "macos")]
    {
        let pane = if bluetooth { "com.apple.BluetoothSettings" } else { "com.apple.wifi-settings-extension" };
        let _ = std::process::Command::new("/usr/bin/open").arg(format!("x-apple.systempreferences:{pane}")).spawn();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = bluetooth;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotify_and_spotifast_share_one_button_spotifast_first() {
        let l = launchers(&["claude".into(), "spotify".into(), "spotifast".into(), "notion".into()]);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0], Launcher { label: "Claude".into(), ids: vec!["claude".into()] });
        assert_eq!(l[1], Launcher { label: "Spotify".into(), ids: vec!["spotifast".into(), "spotify".into()] });
        assert_eq!(l[2].label, "Notion");
        assert_eq!(mac_app_name("spotifast"), "SpotiFast");
    }
}
