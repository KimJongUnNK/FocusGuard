//! Mega-Fokus: Brave öffnet nur noch die Startseite (claude.ai), jede andere Seite ist gesperrt.
//! Die Hosts-Datei kann nur einzelne Seiten sperren, nicht "alles außer". Dafür gibt es die offiziellen
//! Browser-Richtlinien (Brave = Chromium): URLBlocklist ["*"] + URLAllowlist [erlaubte Seiten].
//! Windows: HKLM\SOFTWARE\Policies\BraveSoftware\Brave, Brave liest Änderungen ohne Neustart (brave://policy).
//!
//! Was Focus Guard angelegt hat, steht in `browser_lock.json`; nur das wird wieder entfernt (nach dem Fokus,
//! nach einem Absturz beim nächsten Start, beim Deinstallieren). Gibt es schon fremde Listen (Firmen-PC),
//! bleibt alles, wie es ist.

use std::path::{Path, PathBuf};

/// Seiten, die eine claude.ai-Seite zum Laden braucht (Anmeldung, Artifact-Inhalt, Cloudflare-Prüfung).
const CLAUDE_HOSTS: &[&str] = &[
    "claude.ai",
    "anthropic.com",
    "claudeusercontent.com",
    "challenges.cloudflare.com",
];

/// Erlaubte Seiten für eine Startseite: ihre Domain, bei claude.ai dazu, was claude.ai braucht.
pub fn allowed_hosts(url: &str) -> Vec<String> {
    let host = url
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(url)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let mut out = Vec::new();
    if !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        out.push(host.clone());
    }
    if host == "claude.ai" || host.ends_with(".claude.ai") {
        for h in CLAUDE_HOSTS {
            if !out.iter().any(|o| o == h) {
                out.push(h.to_string());
            }
        }
    }
    out
}

trait Policy {
    /// Gibt es diese Liste schon?
    fn exists(&self, list: &str) -> bool;
    fn write(&self, list: &str, entries: &[String]) -> bool;
    fn remove(&self, list: &str);
}

const BLOCK: &str = "URLBlocklist";
const ALLOW: &str = "URLAllowlist";

fn state_path() -> PathBuf {
    crate::paths::data_dir().join("browser_lock.json")
}

fn lock_with(p: &dyn Policy, state: &Path, hosts: &[String]) -> Result<(), String> {
    if hosts.is_empty() {
        return Err("Keine gültige Startseite.".into());
    }
    if !state.exists() {
        if p.exists(BLOCK) || p.exists(ALLOW) {
            return Err("Brave hat schon eigene Seiten-Regeln (z. B. von einer Firma). Die bleiben unangetastet.".into());
        }
        // erst merken, dann ändern: nach einem Absturz wird sicher aufgeräumt
        crate::paths::write_atomic(state, b"{\"created\":true}").map_err(|e| e.to_string())?;
    }
    let ok = p.write(ALLOW, hosts) && p.write(BLOCK, &["*".to_string()]);
    if ok {
        Ok(())
    } else {
        unlock_with(p, state);
        Err("Brave-Regeln ließen sich nicht schreiben (Admin-Rechte?).".into())
    }
}

fn unlock_with(p: &dyn Policy, state: &Path) {
    if !state.exists() {
        return; // nichts von uns
    }
    p.remove(BLOCK);
    p.remove(ALLOW);
    let _ = std::fs::remove_file(state);
}

/// Brave auf diese Seiten beschränken. Ok(false): gibt es hier nicht (Mac, Linux).
pub fn lock(hosts: &[String]) -> Result<bool, String> {
    match real() {
        Some(p) => lock_with(p.as_ref(), &state_path(), hosts).map(|_| true),
        None => Ok(false),
    }
}

/// Wieder alle Seiten (außer der normalen Sperrliste). Ohne gemerkten Zustand: nichts.
pub fn unlock() {
    if let Some(p) = real() {
        unlock_with(p.as_ref(), &state_path());
    }
}

/// Gibt es die Brave-Sperre auf diesem System?
pub fn supported() -> bool {
    cfg!(windows)
}

// Tests fassen die echte Registry nie an (die CI läuft auf echtem Windows)
#[cfg(all(windows, not(test)))]
fn real() -> Option<Box<dyn Policy>> {
    Some(Box::new(win::Reg))
}
#[cfg(not(all(windows, not(test))))]
fn real() -> Option<Box<dyn Policy>> {
    None
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
mod win {
    use super::Policy;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegSetValueExW, HKEY,
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    const BASE: &str = r"SOFTWARE\Policies\BraveSoftware\Brave";

    pub struct Reg;

    fn path(list: &str) -> HSTRING {
        HSTRING::from(format!(r"{BASE}\{list}"))
    }

    impl Policy for Reg {
        fn exists(&self, list: &str) -> bool {
            let mut k = HKEY::default();
            unsafe {
                let ok =
                    RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path(list), None, KEY_READ, &mut k).is_ok();
                if ok {
                    let _ = RegCloseKey(k);
                }
                ok
            }
        }

        fn write(&self, list: &str, entries: &[String]) -> bool {
            unsafe {
                // frisch anlegen: alte Einträge weg
                let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &path(list));
                let mut k = HKEY::default();
                if RegCreateKeyExW(
                    HKEY_LOCAL_MACHINE,
                    &path(list),
                    None,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_WRITE,
                    None,
                    &mut k,
                    None,
                )
                .is_err()
                {
                    return false;
                }
                let mut ok = true;
                for (i, e) in entries.iter().enumerate() {
                    let w: Vec<u16> = e.encode_utf16().chain(std::iter::once(0)).collect();
                    let bytes = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
                    ok &= RegSetValueExW(
                        k,
                        &HSTRING::from((i + 1).to_string()),
                        None,
                        REG_SZ,
                        Some(bytes),
                    )
                    .is_ok();
                }
                let _ = RegCloseKey(k);
                ok
            }
        }

        fn remove(&self, list: &str) {
            unsafe {
                let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &path(list));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake(RefCell<BTreeMap<String, Vec<String>>>);
    impl Policy for Fake {
        fn exists(&self, list: &str) -> bool {
            self.0.borrow().contains_key(list)
        }
        fn write(&self, list: &str, entries: &[String]) -> bool {
            self.0.borrow_mut().insert(list.into(), entries.to_vec());
            true
        }
        fn remove(&self, list: &str) {
            self.0.borrow_mut().remove(list);
        }
    }

    #[test]
    fn claude_artifact_allows_only_what_claude_needs() {
        let h = allowed_hosts("https://claude.ai/artifact/DyBRimJKoa8cQKM9EWdK1j");
        assert_eq!(
            h,
            [
                "claude.ai",
                "anthropic.com",
                "claudeusercontent.com",
                "challenges.cloudflare.com"
            ]
        );
        assert_eq!(allowed_hosts("https://www.notion.so/x?y#z"), ["notion.so"]);
    }

    #[test]
    fn locks_and_unlocks_exactly_what_it_created() {
        let d = crate::testutil::TempDir::new();
        let st = d.path().join("browser_lock.json");
        let p = Fake::default();
        let hosts = allowed_hosts("https://claude.ai/artifact/x");
        lock_with(&p, &st, &hosts).unwrap();
        assert_eq!(p.0.borrow()[BLOCK], ["*"]);
        assert_eq!(p.0.borrow()[ALLOW], hosts);
        // nochmal (Fokus läuft nach Neustart weiter): geht
        lock_with(&p, &st, &hosts).unwrap();
        unlock_with(&p, &st);
        assert!(p.0.borrow().is_empty() && !st.exists());
        // ohne eigenen Zustand nichts anfassen
        p.write(BLOCK, &["youtube.com".into()]);
        unlock_with(&p, &st);
        assert!(p.exists(BLOCK));
    }

    #[test]
    fn foreign_policy_is_left_alone() {
        let d = crate::testutil::TempDir::new();
        let st = d.path().join("browser_lock.json");
        let p = Fake::default();
        p.write(BLOCK, &["firma.example".into()]);
        assert!(lock_with(&p, &st, &allowed_hosts("https://claude.ai/")).is_err());
        assert_eq!(p.0.borrow()[BLOCK], ["firma.example"]);
        assert!(!st.exists());
    }
}
