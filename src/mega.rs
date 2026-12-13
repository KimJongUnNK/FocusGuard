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

/// Gruppen, die sich einen Knopf teilen: (Knopf, Einträge in Start-Reihenfolge).
const GROUPS: &[(&str, &[&str])] = &[
    ("Spotify", &["spotifast", "spotify"]),
    ("Filmora", &["filmora", "wondershare"]),
];

/// Knöpfe aus der Erlaubt-Liste. Spotify/SpotiFast und Filmora/Wondershare teilen sich je einen Knopf.
pub fn launchers(allow: &[String]) -> Vec<Launcher> {
    let mut out: Vec<Launcher> = Vec::new();
    for id in allow {
        if let Some((label, order)) = GROUPS.iter().find(|(_, ids)| ids.contains(&id.as_str())) {
            if let Some(l) = out.iter_mut().find(|l| l.label == *label) {
                l.ids.push(id.clone());
                l.ids
                    .sort_by_key(|x| order.iter().position(|o| *o == x.as_str()));
            } else {
                out.push(Launcher {
                    label: label.to_string(),
                    ids: vec![id.clone()],
                });
            }
            continue;
        }
        let label = if id == "claude" {
            "Claude".to_string()
        } else {
            crate::apps::display_name(id)
        };
        out.push(Launcher {
            label,
            ids: vec![id.clone()],
        });
    }
    out
}

/// Mac-Programmnamen für `open -a` (der erste vorhandene wird genommen).
pub fn mac_app_names(id: &str) -> Vec<String> {
    match id {
        "claude" => vec!["Claude".into()],
        "brave" => vec!["Brave Browser".into()],
        "spotify" => vec!["Spotify".into()],
        "spotifast" => vec!["SpotiFast".into()],
        "filmora" | "wondershare" => vec![
            "Wondershare Filmora Mac".into(),
            "Wondershare Filmora".into(),
            "Filmora".into(),
        ],
        _ => vec![crate::apps::display_name(id)],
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
        let m = std::fs::read(paths_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        *g = Some(m);
    }
    g
}

/// Laufendes Programm gesehen: Pfad merken, damit der Start-Knopf es später findet.
pub fn remember(exe_path: &str) {
    let Some(stem) = crate::apps::normalize_app(exe_path) else {
        return;
    };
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
    seen()
        .as_ref()?
        .get(id)
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

/// Übliche Installationsorte unter Windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn known_paths(id: &str) -> Vec<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut v = Vec::new();
    let (local, roaming, pf) = (env("LOCALAPPDATA"), env("APPDATA"), env("ProgramFiles"));
    match id {
        "brave" => {
            for base in [&local, &pf].into_iter().flatten() {
                v.push(
                    base.join("BraveSoftware")
                        .join("Brave-Browser")
                        .join("Application")
                        .join("brave.exe"),
                );
            }
        }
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
                v.push(
                    base.join("Programs")
                        .join("SpotiFast")
                        .join("SpotiFast.exe"),
                );
            }
        }
        "filmora" | "wondershare" => {
            // Filmora liegt in einem Versionsordner: …\Wondershare\Wondershare Filmora\<Version>\…exe
            for base in [&local, &pf].into_iter().flatten() {
                v.extend(find_filmora(
                    &base.join("Wondershare").join("Wondershare Filmora"),
                ));
            }
        }
        _ => {}
    }
    v
}

/// Haupt-exe von Filmora in einem Ordner und seinen Versions-Unterordnern (neueste zuerst).
/// Hilfsprogramme (Deinstaller, Updater, Absturzmelder) zählen nicht.
pub fn find_filmora(dir: &std::path::Path) -> Vec<PathBuf> {
    let is_main = |p: &std::path::Path| {
        let n = p
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        n.ends_with(".exe")
            && n.contains("filmora")
            && ![
                "unins", "update", "crash", "helper", "report", "setup", "install",
            ]
            .iter()
            .any(|x| n.contains(x))
    };
    let mut dirs = vec![dir.to_path_buf()];
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut subs: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        subs.sort();
        subs.reverse(); // höchste Versionsnummer zuerst
        dirs.extend(subs);
    }
    let mut out = Vec::new();
    for d in dirs {
        if let Ok(rd) = std::fs::read_dir(&d) {
            let mut exes: Vec<PathBuf> = rd
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| is_main(p))
                .collect();
            exes.sort();
            out.extend(exes);
        }
    }
    out
}

/// Startet die App (der erste Eintrag, der sich starten lässt).
pub fn launch(l: &Launcher) -> Result<(), String> {
    for id in &l.ids {
        if launch_one(id) {
            return Ok(());
        }
    }
    Err(format!(
        "{} nicht gefunden. Einmal normal öffnen, dann merkt sich Focus Guard, wo es liegt.",
        l.label
    ))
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
    mac_app_names(id).iter().any(|n| {
        std::process::Command::new("/usr/bin/open")
            .args(["-a", n])
            .status()
            .is_ok_and(|s| s.success())
    })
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
    let r = unsafe {
        ShellExecuteW(
            None,
            &HSTRING::from("open"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    r.0 as isize > 32
}

/// Seite in Brave öffnen (neuer Tab, wenn Brave schon läuft).
pub fn open_in_brave(url: &str) {
    let web = url.starts_with("https://") || url.starts_with("http://");
    #[cfg(windows)]
    if web {
        let exe =
            remembered("brave").or_else(|| known_paths("brave").into_iter().find(|p| p.exists()));
        let ok = exe.is_some_and(|p| std::process::Command::new(p).arg(url).spawn().is_ok());
        if !ok {
            let _ = shell_open(url);
        }
    }
    #[cfg(target_os = "macos")]
    if web {
        let _ = std::process::Command::new("/usr/bin/open")
            .args(["-a", "Brave Browser", url])
            .status();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = web;
}

/// WLAN- bzw. Bluetooth-Einstellungen öffnen (die bleiben im Mega-Fokus erlaubt).
pub fn open_network(bluetooth: bool) {
    #[cfg(windows)]
    {
        let _ = shell_open(if bluetooth {
            "ms-settings:bluetooth"
        } else {
            "ms-settings:network-wifi"
        });
    }
    #[cfg(target_os = "macos")]
    {
        let pane = if bluetooth {
            "com.apple.BluetoothSettings"
        } else {
            "com.apple.wifi-settings-extension"
        };
        let _ = std::process::Command::new("/usr/bin/open")
            .arg(format!("x-apple.systempreferences:{pane}"))
            .spawn();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = bluetooth;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_apps_share_one_button() {
        let l = launchers(&[
            "claude".into(),
            "spotify".into(),
            "spotifast".into(),
            "wondershare".into(),
            "filmora".into(),
            "notion".into(),
        ]);
        assert_eq!(l.len(), 4);
        assert_eq!(
            l[0],
            Launcher {
                label: "Claude".into(),
                ids: vec!["claude".into()]
            }
        );
        assert_eq!(
            l[1],
            Launcher {
                label: "Spotify".into(),
                ids: vec!["spotifast".into(), "spotify".into()]
            }
        );
        assert_eq!(
            l[2],
            Launcher {
                label: "Filmora".into(),
                ids: vec!["filmora".into(), "wondershare".into()]
            }
        );
        assert_eq!(l[3].label, "Notion");
        assert_eq!(mac_app_names("spotifast"), ["SpotiFast"]);
    }

    #[test]
    fn finds_filmora_in_newest_version_folder_and_skips_helpers() {
        let d = crate::testutil::TempDir::new();
        let root = d.path().join("Wondershare Filmora");
        for (ver, files) in [
            ("13.0.1", vec!["Wondershare Filmora.exe"]),
            (
                "14.2.0",
                vec![
                    "Wondershare Filmora.exe",
                    "unins000.exe",
                    "FilmoraCrashReport.exe",
                    "WSHelper.exe",
                ],
            ),
        ] {
            std::fs::create_dir_all(root.join(ver)).unwrap();
            for f in files {
                std::fs::write(root.join(ver).join(f), b"").unwrap();
            }
        }
        let found = find_filmora(&root);
        assert_eq!(
            found.first(),
            Some(&root.join("14.2.0").join("Wondershare Filmora.exe"))
        );
        assert!(found
            .iter()
            .all(|p| !p.to_string_lossy().contains("Crash")
                && !p.to_string_lossy().contains("unins")));
    }
}
