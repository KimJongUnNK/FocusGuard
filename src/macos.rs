//! Mac-spezifisch: Seiten-Sperre über einen kleinen Admin-Helfer, Dialoge, DNS.
//!
//! Eine Mac-App läuft nie als Administrator, die Hosts-Datei gehört aber root. Darum richtet Focus Guard
//! einmalig (Passwort-Abfrage von macOS) einen Helfer ein:
//!   * eine Kopie der App-Datei unter /Library/PrivilegedHelperTools, root gehört sie, nur root darf sie ändern
//!   * eine sudoers-Regel, nach der genau diese Datei ohne Passwort als root laufen darf
//!
//! Der Helfer kann nur zwei Dinge: Focus-Guard-Block in /etc/hosts schreiben (`--hosts-block`) oder
//! entfernen (`--hosts-unblock`). Domains prüft er selbst, alles andere in der Hosts-Datei bleibt unberührt.

use std::path::Path;
use std::process::Command;

pub const HELPER: &str = "/Library/PrivilegedHelperTools/de.focusguard.hosts";
pub const SUDOERS: &str = "/etc/sudoers.d/focusguard";
pub const HOSTS: &str = "/etc/hosts";

/// Ist der Helfer eingerichtet und darf ohne Passwort laufen?
pub fn helper_ready() -> bool {
    Path::new(HELPER).exists()
        && Command::new("/usr/bin/sudo")
            .args(["-n", "-l", HELPER])
            .output()
            .is_ok_and(|o| o.status.success())
}

/// Helfer als root ausführen (ohne Passwort, dank sudoers-Regel).
pub fn run_helper(args: &[String]) -> Result<(), String> {
    let out = Command::new("/usr/bin/sudo")
        .arg("-n")
        .arg(HELPER)
        .args(args)
        .output()
        .map_err(|e| format!("Helfer nicht startbar: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            format!("Helfer fehlgeschlagen ({})", out.status)
        } else {
            err
        })
    }
}

/// Text für AppleScript: in "..." einbetten.
fn applescript_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Text für die Shell: in '...' einbetten.
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Shell-Befehl mit Admin-Rechten. macOS zeigt dafür seine eigene Passwort-Abfrage.
fn run_as_admin(script: &str, prompt: &str) -> Result<(), String> {
    let apple = format!(
        "do shell script {} with administrator privileges with prompt {}",
        applescript_str(script),
        applescript_str(prompt)
    );
    let out = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(apple)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    if err.contains("-128") {
        return Err("Abgebrochen. Ohne Passwort kann Focus Guard keine Seiten sperren.".into());
    }
    Err(format!("Einrichtung fehlgeschlagen: {}", err.trim()))
}

fn user_name() -> Result<String, String> {
    let u = std::env::var("USER").unwrap_or_default();
    if !u.is_empty()
        && u.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        Ok(u)
    } else {
        Err("Benutzername unbekannt oder ungewöhnlich, Einrichtung nicht möglich.".into())
    }
}

/// Shell-Skript der Einrichtung (läuft als root). Eigene Funktion, damit der Build es ohne
/// Passwort-Dialog mit sudo testen kann (`--mac-setup-script`).
pub fn setup_script(exe: &str, user: &str) -> String {
    let rule = format!("{user} ALL=(root) NOPASSWD: {HELPER}");
    // mktemp statt fester Datei: keine Angriffsfläche über /tmp. visudo prüft die Regel, bevor sie gilt.
    format!(
        "set -e; mkdir -p /Library/PrivilegedHelperTools; cp {exe} {helper}; chown root:wheel {helper}; chmod 755 {helper}; \
         t=$(mktemp /tmp/focusguard.XXXXXX); printf '%s\\n' {rule} > \"$t\"; chmod 440 \"$t\"; /usr/sbin/visudo -cf \"$t\"; \
         chown root:wheel \"$t\"; mkdir -p /etc/sudoers.d; mv \"$t\" {sudoers}",
        exe = sh_quote(exe),
        helper = sh_quote(HELPER),
        rule = sh_quote(&rule),
        sudoers = sh_quote(SUDOERS),
    )
}

/// Einmalige Einrichtung des Helfers (Passwort-Abfrage).
pub fn setup_helper() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let script = setup_script(&exe.to_string_lossy(), &user_name()?);
    run_as_admin(
        &script,
        "Focus Guard braucht einmalig dein Passwort, damit es Seiten sperren darf.",
    )?;
    if helper_ready() {
        Ok(())
    } else {
        Err("Helfer eingerichtet, aber sudo lässt ihn nicht laufen. Ist /etc/sudoers.d eingebunden?".into())
    }
}

/// Für den Build-Test: Einrichtungs-Skript für den aktuellen Benutzer.
pub fn current_setup_script() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(setup_script(&exe.to_string_lossy(), &user_name()?))
}

/// Helfer wieder entfernen (Deinstallieren). Hebt vorher eine Sperre auf.
pub fn remove_helper() -> Result<(), String> {
    if helper_ready() {
        let _ = run_helper(&["--hosts-unblock".into()]);
    }
    if !Path::new(HELPER).exists() && !Path::new(SUDOERS).exists() {
        return Ok(());
    }
    let script = format!("rm -f {} {}", sh_quote(SUDOERS), sh_quote(HELPER));
    run_as_admin(
        &script,
        "Focus Guard entfernen: Passwort für das Löschen des Helfers.",
    )
}

/// Läuft dieser Prozess als root? (nur dann darf der Helfer-Modus etwas tun)
pub fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

pub fn flush_dns() {
    let _ = Command::new("/usr/bin/dscacheutil")
        .arg("-flushcache")
        .output();
    let _ = Command::new("/usr/bin/killall")
        .args(["-HUP", "mDNSResponder"])
        .output();
}

/// Meldung mit OK-Knopf.
pub fn message_box(text: &str, error: bool) {
    let icon = if error { "stop" } else { "note" };
    let script = format!(
        "display dialog {} with title \"Focus Guard\" buttons {{\"OK\"}} default button \"OK\" with icon {icon}",
        applescript_str(text)
    );
    let _ = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output();
}

/// Ja/Nein-Frage.
pub fn ask(text: &str) -> bool {
    let script = format!(
        "button returned of (display dialog {} with title \"Focus Guard\" buttons {{\"Nein\", \"Ja\"}} default button \"Ja\")",
        applescript_str(text)
    );
    Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "Ja")
}

/// Laufende Prozesse (pid, Name). `ps -c` liefert nur den Programmnamen, z.B. "WhatsApp".
pub fn processes() -> Vec<(u32, String)> {
    let Ok(out) = Command::new("/bin/ps")
        .args(["-axco", "pid=,comm="])
        .output()
    else {
        return Vec::new();
    };
    parse_ps(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_ps(text: &str) -> Vec<(u32, String)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim_start();
            let (pid, name) = l.split_once(char::is_whitespace)?;
            Some((pid.parse().ok()?, name.trim().to_string()))
        })
        .filter(|(_, n)| !n.is_empty())
        .collect()
}

/// Normale Programme mit Dock-Symbol (pid, Name). Hintergrunddienste und Menüleisten-Helfer fehlen hier.
pub fn gui_apps() -> Vec<(u32, String)> {
    use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};
    let ws = NSWorkspace::sharedWorkspace();
    let apps = ws.runningApplications();
    let mut out = Vec::new();
    for app in apps.iter() {
        if app.activationPolicy() != NSApplicationActivationPolicy::Regular {
            continue;
        }
        let pid = app.processIdentifier();
        if pid <= 0 {
            continue;
        }
        let name = app
            .localizedName()
            .map(|n| n.to_string())
            .unwrap_or_default();
        if !name.is_empty() {
            out.push((pid as u32, name));
        }
    }
    out
}

pub fn kill(pid: u32) -> bool {
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_is_safe() {
        assert_eq!(applescript_str(r#"a "b" \c"#), r#""a \"b\" \\c""#);
        assert_eq!(sh_quote("it's"), r#"'it'\''s'"#);
    }

    #[test]
    fn setup_script_quotes_paths_and_checks_rule() {
        let s = setup_script(
            "/Applications/Focus Guard.app/Contents/MacOS/FocusGuard",
            "emil",
        );
        assert!(s.contains("cp '/Applications/Focus Guard.app/Contents/MacOS/FocusGuard' "));
        assert!(s.contains(
            "'emil ALL=(root) NOPASSWD: /Library/PrivilegedHelperTools/de.focusguard.hosts'"
        ));
        assert!(s.contains("visudo -cf"));
    }

    #[test]
    fn ps_output_is_parsed() {
        let p = parse_ps("  1 launchd\n 523 WhatsApp\n 600 Google Chrome Helper\n\n x bad\n");
        assert_eq!(
            p,
            vec![
                (1, "launchd".into()),
                (523, "WhatsApp".into()),
                (600, "Google Chrome Helper".into())
            ]
        );
    }
}
