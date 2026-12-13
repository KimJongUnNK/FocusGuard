//! Seitensperre über die Hosts-Datei. Wirkt systemweit in allen Browsern, braucht Admin-Rechte.
//! Der Block steht zwischen zwei Markern und wird beim Entsperren byte-genau wieder entfernt.

use std::path::{Path, PathBuf};

use crate::config::expand_all;

pub const BEGIN: &str = "# >>> FOCUSGUARD BEGIN (nicht manuell aendern) >>>";
pub const END: &str = "# <<< FOCUSGUARD END <<<";
/// Kennzeichen an jeder von uns geschriebenen Zeile
pub const TAG: &str = "# fg";

#[derive(Debug)]
pub struct BlockerError(pub String);

impl std::fmt::Display for BlockerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for BlockerError {}

pub fn default_hosts_path() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        PathBuf::from(root)
            .join("System32")
            .join("drivers")
            .join("etc")
            .join("hosts")
    } else {
        PathBuf::from("/etc/hosts")
    }
}

const BOM: &[u8] = b"\xEF\xBB\xBF";

pub struct HostsBlocker {
    pub path: PathBuf,
    flush_dns: bool,
    /// Mac: schreiben über den Admin-Helfer (die App selbst darf /etc/hosts nicht ändern)
    via_helper: bool,
}

struct Content {
    text: String,
    latin1: bool,
    bom: bool,
}

impl HostsBlocker {
    /// Echte System-Hosts-Datei (mit DNS-Flush).
    pub fn system() -> Self {
        HostsBlocker {
            path: default_hosts_path(),
            flush_dns: true,
            via_helper: cfg!(target_os = "macos"),
        }
    }

    /// Im Helfer-Prozess (Mac, läuft als root): schreibt die echte Datei selbst.
    pub fn direct_system() -> Self {
        HostsBlocker {
            path: default_hosts_path(),
            flush_dns: true,
            via_helper: false,
        }
    }

    /// Beliebige Datei, ohne DNS-Flush (Tests, Selbsttest).
    pub fn at(path: impl AsRef<Path>) -> Self {
        HostsBlocker {
            path: path.as_ref().to_path_buf(),
            flush_dns: false,
            via_helper: false,
        }
    }

    fn read(&self) -> Result<Content, BlockerError> {
        let raw = match std::fs::read(&self.path) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(BlockerError(format!("Hosts-Datei nicht lesbar: {e}"))),
        };
        let bom = raw.starts_with(BOM);
        let body = if bom { &raw[3..] } else { &raw[..] };
        Ok(match std::str::from_utf8(body) {
            Ok(s) => Content {
                text: s.to_string(),
                latin1: false,
                bom,
            },
            // Kein UTF-8: als Latin-1 lesen und genauso zurückschreiben (verlustfrei)
            Err(_) => Content {
                text: body.iter().map(|&b| b as char).collect(),
                latin1: true,
                bom,
            },
        })
    }

    fn write(&self, text: &str, latin1: bool, bom: bool) -> Result<(), BlockerError> {
        let mut data = Vec::with_capacity(text.len() + 3);
        if bom {
            data.extend_from_slice(BOM);
        }
        if latin1 {
            data.extend(
                text.chars()
                    .map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }),
            );
        } else {
            data.extend_from_slice(text.as_bytes());
        }
        // Windows: Virenscanner oder DNS-Dienst halten die Datei manchmal kurz offen. Ein paar Mal probieren.
        let mut r = std::fs::write(&self.path, &data);
        for _ in 0..4 {
            match &r {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                    r = std::fs::write(&self.path, &data);
                }
                _ => break,
            }
        }
        r.map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                BlockerError("Keine Schreibrechte auf die Hosts-Datei. Focus Guard muss als Administrator laufen.".into())
            } else {
                BlockerError(format!("Hosts-Datei nicht beschreibbar: {e}"))
            }
        })
    }

    fn strip_block(lines: &[&str]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut inside = false;
        for line in lines {
            let s = line.trim();
            if !inside {
                if s == BEGIN {
                    inside = true;
                } else {
                    out.push(line.to_string());
                }
                continue;
            }
            if s == END {
                inside = false;
            } else if s.ends_with(TAG) || s.is_empty() {
                continue; // unsere Zeilen
            } else {
                // Block ohne END-Marker (kaputt): fremde Zeile behalten, Block beenden
                inside = false;
                out.push(line.to_string());
            }
        }
        while out.last().is_some_and(|l| l.trim().is_empty()) {
            out.pop();
        }
        out
    }

    fn split_lines(text: &str) -> Vec<&str> {
        text.lines().collect() // entfernt \n und \r\n
    }

    pub fn is_blocked(&self) -> bool {
        self.read()
            .map(|c| c.text.lines().any(|l| l.trim() == BEGIN))
            .unwrap_or(false)
    }

    /// Mac: schreibt über den Admin-Helfer (nur die echte System-Hosts-Datei)?
    pub fn uses_helper(&self) -> bool {
        self.via_helper
    }

    /// Prüft Schreibrechte, ohne etwas zu ändern (öffnet die Datei zum Anhängen).
    pub fn can_write(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.via_helper {
            return crate::macos::helper_ready();
        }
        if self.path.exists() {
            std::fs::OpenOptions::new()
                .append(true)
                .open(&self.path)
                .is_ok()
        } else {
            self.path.parent().is_some_and(|p| {
                let probe = p.join(".fg-write-probe");
                let ok = std::fs::write(&probe, b"").is_ok();
                let _ = std::fs::remove_file(&probe);
                ok
            })
        }
    }

    pub fn block<S: AsRef<str>>(&self, domains: &[S]) -> Result<Vec<String>, BlockerError> {
        let hosts = expand_all(domains);
        if hosts.is_empty() {
            return Err(BlockerError(
                "Die Liste der gesperrten Seiten ist leer.".into(),
            ));
        }
        #[cfg(target_os = "macos")]
        if self.via_helper {
            let mut args = vec!["--hosts-block".to_string()];
            args.extend(domains.iter().map(|d| d.as_ref().to_string()));
            crate::macos::run_helper(&args).map_err(BlockerError)?;
            return Ok(hosts);
        }
        let c = self.read()?;
        let nl = if c.text.contains("\r\n") {
            "\r\n"
        } else if c.text.contains('\n') {
            "\n"
        } else if cfg!(windows) {
            "\r\n"
        } else {
            "\n"
        };
        let mut lines = Self::strip_block(&Self::split_lines(&c.text));
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(BEGIN.into());
        for h in &hosts {
            // Loopback statt 0.0.0.0: so erreicht der Browser unsere lokale Sperrseite.
            // Läuft sie nicht, ist die Verbindung trotzdem abgelehnt = gesperrt.
            lines.push(format!("127.0.0.1 {h} {TAG}"));
            lines.push(format!("::1 {h} {TAG}"));
        }
        lines.push(END.into());
        self.write(&(lines.join(nl) + nl), c.latin1, c.bom)?;
        self.flush();
        Ok(hosts)
    }

    /// Entfernt den Block. -> true, wenn einer da war.
    pub fn unblock(&self) -> Result<bool, BlockerError> {
        if !self.path.exists() {
            return Ok(false);
        }
        let c = self.read()?;
        if !c.text.contains(BEGIN) {
            return Ok(false);
        }
        #[cfg(target_os = "macos")]
        if self.via_helper {
            crate::macos::run_helper(&["--hosts-unblock".to_string()]).map_err(BlockerError)?;
            return Ok(true);
        }
        let nl = if c.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let lines = Self::strip_block(&Self::split_lines(&c.text));
        let text = if lines.is_empty() {
            String::new()
        } else {
            lines.join(nl) + nl
        };
        self.write(&text, c.latin1, c.bom)?;
        self.flush();
        Ok(true)
    }

    /// DNS-Cache leeren, im Hintergrund: `ipconfig /flushdns` braucht teils über eine Sekunde, und das hier
    /// läuft im Oberflächen-Thread (sonst steht der Timer kurz).
    fn flush(&self) {
        if self.flush_dns {
            std::thread::spawn(crate::platform::flush_dns);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIG: &str = "# Copyright (c) Microsoft\r\n127.0.0.1 localhost\r\n::1 localhost\r\n";

    use crate::testutil::TempDir;

    fn make(text: &str) -> (TempDir, HostsBlocker) {
        let d = TempDir::new();
        let p = d.path().join("hosts");
        std::fs::write(&p, text.as_bytes()).unwrap();
        let b = HostsBlocker::at(&p);
        (d, b)
    }

    #[test]
    fn block_unblock_roundtrip_is_byte_identical() {
        let (_d, b) = make(ORIG);
        let hosts = b.block(&["youtube.com", "instagram.com"]).unwrap();
        let txt = String::from_utf8(std::fs::read(&b.path).unwrap()).unwrap();
        assert!(txt.contains(BEGIN) && txt.contains(END));
        assert!(
            txt.contains("127.0.0.1 www.youtube.com # fg")
                && txt.contains("::1 instagram.com # fg")
        );
        assert!(txt.starts_with(ORIG.trim_end()));
        assert!(!txt.replace("\r\n", "").contains('\n'), "CRLF bleibt");
        assert!(b.is_blocked() && hosts.contains(&"youtube.com".to_string()));
        assert!(b.unblock().unwrap());
        assert_eq!(std::fs::read(&b.path).unwrap(), ORIG.as_bytes());
        assert!(!b.is_blocked());
        assert!(!b.unblock().unwrap());
    }

    #[test]
    fn block_twice_does_not_duplicate() {
        let (_d, b) = make(ORIG);
        b.block(&["youtube.com"]).unwrap();
        b.block(&["youtube.com"]).unwrap();
        let txt = std::fs::read_to_string(&b.path).unwrap();
        assert_eq!(txt.matches(BEGIN).count(), 1);
        b.unblock().unwrap();
        assert_eq!(std::fs::read(&b.path).unwrap(), ORIG.as_bytes());
    }

    #[test]
    fn broken_block_without_end_keeps_foreign_lines() {
        let broken =
            format!("{ORIG}{BEGIN}\r\n127.0.0.1 youtube.com # fg\r\n127.0.0.1 wichtig.local\r\n");
        let (_d, b) = make(&broken);
        b.unblock().unwrap();
        let out = std::fs::read_to_string(&b.path).unwrap();
        assert!(
            out.contains("wichtig.local") && !out.contains("youtube.com") && !out.contains(BEGIN)
        );
    }

    #[test]
    fn unix_line_endings_empty_file_bom_and_latin1() {
        let (_d, b) = make("");
        b.block(&["x.com"]).unwrap();
        assert!(b.is_blocked());
        b.unblock().unwrap();
        assert_eq!(std::fs::read(&b.path).unwrap(), b"");

        let (_d2, b2) = make("127.0.0.1 localhost\n");
        b2.block(&["x.com"]).unwrap();
        assert!(!std::fs::read_to_string(&b2.path).unwrap().contains('\r'));

        let (_d3, b3) = make("");
        std::fs::write(&b3.path, b"\xEF\xBB\xBF127.0.0.1 localhost\r\n").unwrap();
        b3.block(&["x.com"]).unwrap();
        b3.unblock().unwrap();
        assert_eq!(
            std::fs::read(&b3.path).unwrap(),
            b"\xEF\xBB\xBF127.0.0.1 localhost\r\n"
        );

        let latin = b"# Kommentar mit \xE4\r\n127.0.0.1 localhost\r\n".to_vec();
        std::fs::write(&b3.path, &latin).unwrap();
        b3.block(&["x.com"]).unwrap();
        b3.unblock().unwrap();
        assert_eq!(std::fs::read(&b3.path).unwrap(), latin);
    }

    #[test]
    fn empty_list_is_an_error() {
        let (_d, b) = make(ORIG);
        assert!(b.block::<&str>(&[]).is_err());
        assert!(b.can_write());
    }
}
