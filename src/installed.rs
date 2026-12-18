//! Installierte und laufende Programme finden, damit man Apps zum Sperren (bzw. für den Mega-Fokus) anhaken
//! kann, statt Namen aus dem Task-Manager abzutippen.
//!
//! Windows: Startmenü-Verknüpfungen (Ziel-exe gibt den Namen, nach dem gesperrt wird) + laufende Fenster-Apps.
//! Mac: /Applications, /System/Applications, ~/Applications + laufende Apps. Gesperrt wird dort nach dem
//! App-Namen (so heißt das Programm auch in der Prozessliste der App-Sperre).

/// Gefundenes Programm: Anzeigename und Eintrag für die Liste (normalisiert wie `apps::normalize_app`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub label: String,
    pub id: String,
}

/// Was sicher kein Programm zum Sperren ist (Deinstaller, Hilfe, Updater, Installer).
fn is_noise(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        // Hilfsverknüpfungen, Systemwerkzeuge, Dokumentation: keine Apps zum Sperren
        "autostart",
        "tools",
        "verifier",
        "recovery",
        "control panel",
        "systemsteuerung",
        "senden",
        "send to",
        "handbuch",
        "manual",
        "license",
        "lizenz",
        "release notes",
        "website",
        "support",
        "debug",
        "diagnose",
        "unins",
        "uninstall",
        "deinstall",
        "update",
        "updater",
        "setup",
        "install",
        "readme",
        "help",
        "hilfe",
        "crash",
        "report",
        "documentation",
    ]
    .iter()
    .any(|x| n.contains(x))
}

/// Zusammenführen: pro Eintrag einmal, alphabetisch nach Anzeigename. Geschützte Systemprogramme fliegen raus.
pub fn merge(items: impl IntoIterator<Item = (String, String)>) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for (label, raw) in items {
        // nur den Dateinamen prüfen, nicht den Ordner ("…\\Support\\App.exe" ist trotzdem eine App)
        let stem = raw.rsplit(['\\', '/']).next().unwrap_or(&raw);
        if is_noise(&label) || is_noise(stem) {
            continue;
        }
        let Some(id) = crate::apps::normalize_app(&raw) else {
            continue;
        };
        if out.iter().any(|f| f.id == id) {
            continue;
        }
        let label = label.trim().to_string();
        out.push(Found {
            label: if label.is_empty() {
                crate::apps::display_name(&id)
            } else {
                label
            },
            id,
        });
    }
    out.sort_by_key(|f| f.label.to_lowercase());
    out
}

/// Suchen (kann ein, zwei Sekunden dauern: im Hintergrund aufrufen).
pub fn scan() -> Vec<Found> {
    let mut items: Vec<(String, String)> = Vec::new();
    // laufende Programme zuerst: die will man meist sperren (WhatsApp, Discord ...)
    for (_, name) in crate::apps::running_gui() {
        let stem = name
            .strip_suffix(".exe")
            .or_else(|| name.strip_suffix(".EXE"))
            .unwrap_or(&name)
            .to_string();
        items.push((crate::apps::display_name(&stem.to_lowercase()), name));
    }
    #[cfg(windows)]
    items.extend(win::start_menu());
    #[cfg(target_os = "macos")]
    items.extend(mac_apps());
    merge(items)
}

#[cfg(target_os = "macos")]
fn mac_apps() -> Vec<(String, String)> {
    let mut dirs = vec![
        std::path::PathBuf::from("/Applications"),
        "/Applications/Utilities".into(),
        "/System/Applications".into(),
    ];
    if let Some(h) = std::env::var_os("HOME") {
        dirs.push(std::path::PathBuf::from(h).join("Applications"));
    }
    let mut out = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if let Some(stem) = n.strip_suffix(".app") {
                out.push((stem.to_string(), stem.to_string()));
            }
        }
    }
    out
}

#[cfg(windows)]
mod win {
    use std::path::{Path, PathBuf};
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    /// Ziel einer .lnk-Verknüpfung (exe), sonst None.
    fn target(lnk: &Path) -> Option<PathBuf> {
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let file: IPersistFile = link.cast().ok()?;
            file.Load(&HSTRING::from(lnk.as_os_str()), STGM_READ).ok()?;
            let mut buf = [0u16; 1024];
            link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let p = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                .then_some(p)
        }
    }

    fn walk(dir: &Path, depth: u32, out: &mut Vec<(String, String)>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 3 {
                    walk(&p, depth + 1, out);
                }
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                if let Some(t) = target(&p) {
                    let label = p
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    // Squirrel-Apps (Discord, Teams alt …): Verknüpfung startet Update.exe, das Programm heißt wie die Verknüpfung
                    // Windows-eigene Werkzeuge (System32, SDK-Kits) sind keine Apps zum Sperren
                    let lower = t.to_string_lossy().to_lowercase();
                    let windir = std::env::var("WINDIR")
                        .unwrap_or_else(|_| r"C:\Windows".into())
                        .to_lowercase();
                    if lower.starts_with(&windir)
                        || lower.contains(r"\windows kits\")
                        || lower.contains(r"\microsoft sdks\")
                    {
                        continue;
                    }
                    let squirrel = t
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case("update.exe"));
                    let raw = if squirrel {
                        label.clone()
                    } else {
                        t.to_string_lossy().to_string()
                    };
                    out.push((label, raw));
                }
            }
        }
    }

    pub fn start_menu() -> Vec<(String, String)> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let mut out = Vec::new();
        let rel = Path::new("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs");
        for base in ["ProgramData", "APPDATA"] {
            if let Some(b) = std::env::var_os(base) {
                walk(&PathBuf::from(b).join(&rel), 0, &mut out);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_dedups_and_drops_noise_and_system() {
        let f = merge(vec![
            (
                "WhatsApp".to_string(),
                r"C:\Users\x\AppData\Local\WhatsApp\WhatsApp.exe".to_string(),
            ),
            ("WhatsApp".to_string(), "WhatsApp.exe".to_string()),
            (
                "Discord".to_string(),
                r"C:\Users\x\AppData\Local\Discord\Update.exe".to_string(),
            ), // Updater, kein Programm
            ("Discord".to_string(), "Discord".to_string()), // so liefert der Startmenü-Scan Squirrel-Apps
            (
                "Uninstall Spotify".to_string(),
                r"C:\x\unins000.exe".to_string(),
            ),
            ("Explorer".to_string(), "explorer.exe".to_string()), // geschützt
            (
                "Brave".to_string(),
                r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe".to_string(),
            ),
            ("Spotify".to_string(), "Spotify".to_string()),
        ]);
        let more = merge(vec![
            (
                "Administrative Tools".to_string(),
                "control.exe".to_string(),
            ),
            (
                "Application Verifier (X64)".to_string(),
                "appverif.exe".to_string(),
            ),
            ("App Recovery".to_string(), "recovery.exe".to_string()),
            (
                "Ableton USB Audio Control Panel Autostart".to_string(),
                "ctrlpanel.exe".to_string(),
            ),
            ("An OneNote senden".to_string(), "onenotem.exe".to_string()),
            (
                "Obsidian".to_string(),
                r"C:\Users\x\AppData\Local\Programs\Support Tools\Obsidian.exe".to_string(),
            ),
        ]);
        assert_eq!(
            more.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
            ["obsidian"],
            "Ordnername zählt nicht, Hilfsverknüpfungen schon"
        );
        let ids: Vec<&str> = f.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["brave", "discord", "spotify", "whatsapp"]);
        assert_eq!(f[0].label, "Brave");
    }
}
