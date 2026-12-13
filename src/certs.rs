//! Zertifikat für die Sperrseite bei https-Seiten.
//!
//! Browser zeigen die Sperrseite bei https nur, wenn sie dem Zertifikat vertrauen. Darum:
//!  * Eine eigene Mini-CA mit *Name Constraint*: Sie darf AUSSCHLIESSLICH Zertifikate für die Domains der
//!    Blockliste ausstellen. Für google.com, die Bank oder sonst etwas ist sie wertlos.
//!  * Der CA-Schlüssel existiert nur im Speicher und wird nach dem Ausstellen verworfen.
//!  * Installiert/entfernt wird per Windows-eigenem `certutil` bzw. Mac-eigenem `security`
//!    (Anmelde-Schlüsselbund, macOS fragt dabei nach dem Passwort), nur nach Zustimmung.
//!  * Entfernt wird über den SHA-1-Fingerabdruck der eigenen CA, nie über einen Namen.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose,
    GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, SerialNumber,
};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::paths::write_atomic;

pub const CA_CN: &str = "Focus Guard Sperrseite";
const VALID_DAYS: i64 = 365; // Chrome akzeptiert Server-Zertifikate bis max. 398 Tage
const RENEW_BEFORE_DAYS: f64 = 30.0;
const FILES: [&str; 4] = ["ca.cer", "leaf.pem", "leaf.key", "meta.json"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub domains: Vec<String>,
    pub thumbprint: String,
    pub not_after: f64,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("Zertifikat: {e}")
}

fn serial() -> SerialNumber {
    let mut b = [0u8; 15];
    // Zufall aus einem frischen Schlüssel ableiten: keine extra Abhängigkeit nötig
    let k = KeyPair::generate()
        .map(|k| k.serialize_der())
        .unwrap_or_default();
    let h = Sha1::digest(&k);
    b.copy_from_slice(&h[..15]);
    b[0] &= 0x7f; // positiv
    b[0] |= 0x01;
    SerialNumber::from_slice(&b)
}

pub(crate) struct Built {
    pub meta: Meta,
    #[cfg(test)]
    pub ca: (CertificateParams, KeyPair),
}

/// Erzeugt CA (name-constrained) + Server-Zertifikat. Schreibt ca.cer, leaf.pem, leaf.key, meta.json.
pub(crate) fn build_chain(domains: &[String], out_dir: &Path) -> Result<Built, String> {
    if domains.is_empty() {
        return Err("Keine Domains für das Zertifikat.".into());
    }
    std::fs::create_dir_all(out_dir).map_err(err)?;
    let now = time::OffsetDateTime::now_utc();
    let (start, end) = (
        now - time::Duration::days(1),
        now + time::Duration::days(VALID_DAYS),
    );

    let mut ca_dn = DistinguishedName::new();
    ca_dn.push(DnType::CommonName, CA_CN);

    let ca_key = KeyPair::generate().map_err(err)?;
    let mut ca = CertificateParams::new(Vec::<String>::new()).map_err(err)?;
    ca.distinguished_name = ca_dn;
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    ca.name_constraints = Some(NameConstraints {
        permitted_subtrees: domains
            .iter()
            .map(|d| GeneralSubtree::DnsName(d.clone()))
            .collect(),
        excluded_subtrees: vec![],
    });
    ca.not_before = start;
    ca.not_after = end;
    ca.serial_number = Some(serial());
    let ca_cert = ca.self_signed(&ca_key).map_err(err)?;

    let leaf_key = KeyPair::generate().map_err(err)?;
    let mut sans = Vec::new();
    for d in domains {
        sans.push(d.clone());
        sans.push(format!("*.{d}"));
    }
    let mut leaf = CertificateParams::new(sans).map_err(err)?;
    leaf.distinguished_name
        .push(DnType::CommonName, domains[0].as_str());
    leaf.is_ca = IsCa::ExplicitNoCa;
    leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.use_authority_key_identifier_extension = true;
    leaf.not_before = start;
    leaf.not_after = end;
    leaf.serial_number = Some(serial());
    let issuer = Issuer::from_params(&ca, &ca_key);
    let leaf_cert = leaf.signed_by(&leaf_key, &issuer).map_err(err)?;

    let mut sorted = domains.to_vec();
    sorted.sort();
    let meta = Meta {
        domains: sorted,
        thumbprint: thumbprint(ca_cert.der()),
        not_after: end.unix_timestamp() as f64,
    };
    write_atomic(&out_dir.join("ca.cer"), ca_cert.der()).map_err(err)?;
    // Kette mitschicken (Server-Zertifikat + eigene CA): der Browser muss die CA dann nicht selbst im
    // Schlüsselbund/Speicher suchen, das Vertrauen allein reicht. Mac/Brave scheiterte sonst ("offline").
    let chain = format!("{}{}", leaf_cert.pem(), ca_cert.pem());
    write_atomic(&out_dir.join("leaf.pem"), chain.as_bytes()).map_err(err)?;
    write_atomic(
        &out_dir.join("leaf.key"),
        leaf_key.serialize_pem().as_bytes(),
    )
    .map_err(err)?;
    write_atomic(
        &out_dir.join("meta.json"),
        serde_json::to_string(&meta).unwrap().as_bytes(),
    )
    .map_err(err)?;
    drop(issuer);
    Ok(Built {
        meta,
        #[cfg(test)]
        ca: (ca, ca_key),
    })
}

pub fn thumbprint(der: &[u8]) -> String {
    Sha1::digest(der)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}

// ---------- Windows-Zertifikatsspeicher ----------

pub trait CertStore: Send + Sync {
    fn install(&self, ca_cer: &Path) -> Result<(), String>;
    fn remove(&self, thumbprint: &str) -> Result<(), String>;
    fn contains(&self, thumbprint: &str) -> bool;
}

/// Echter Speicher: LocalMachine\Root über certutil (braucht Admin, hat die App).
pub struct WindowsStore;

fn certutil(args: &[&str]) -> Result<(bool, String), String> {
    if !cfg!(windows) {
        return Err("Zertifikat-Installation gibt es nur unter Windows.".into());
    }
    let out = crate::platform::quiet("certutil")
        .args(args)
        .output()
        .map_err(|e| format!("certutil nicht ausführbar: {e}"))?;
    // certutil schreibt in der OEM-Codepage: verlustfrei genug für Fehlermeldungen
    let mut text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        text = String::from_utf8_lossy(&out.stderr).trim().to_string();
    }
    let tail: String = text
        .chars()
        .rev()
        .take(400)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Ok((out.status.success(), tail))
}

impl CertStore for WindowsStore {
    fn install(&self, ca_cer: &Path) -> Result<(), String> {
        let p = ca_cer.to_string_lossy();
        match certutil(&["-addstore", "-f", "Root", &p])? {
            (true, _) => Ok(()),
            (false, t) => Err(format!(
                "Zertifikat konnte nicht installiert werden (Administrator-Rechte?):\n{t}"
            )),
        }
    }
    fn remove(&self, thumbprint: &str) -> Result<(), String> {
        let (ok, t) = certutil(&["-delstore", "Root", thumbprint])?;
        // sprachunabhängig: nur ein Fehler, wenn es danach noch da ist
        if !ok && self.contains(thumbprint) {
            return Err(format!("Zertifikat konnte nicht entfernt werden:\n{t}"));
        }
        Ok(())
    }
    fn contains(&self, thumbprint: &str) -> bool {
        matches!(certutil(&["-store", "Root", thumbprint]), Ok((true, _)))
    }
}

// ---------- Mac-Schlüsselbund ----------

/// Mac: Anmelde-Schlüsselbund des Benutzers, Vertrauen nur als Root für SSL. Safari, Chrome, Brave und
/// Edge lesen es dort. `security` zeigt dafür die macOS-Passwortabfrage (einmal pro Zertifikat).
pub struct MacStore;

fn security(args: &[&str]) -> Result<(bool, String), String> {
    let out = std::process::Command::new("/usr/bin/security")
        .args(args)
        .output()
        .map_err(|e| format!("security nicht ausführbar: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !err.is_empty() {
        text = if text.is_empty() {
            err
        } else {
            format!("{text}\n{err}")
        };
    }
    let tail: String = text
        .chars()
        .rev()
        .take(400)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Ok((out.status.success(), tail))
}

/// SHA-1-Fingerabdrücke aus `security find-certificate -Z` ("SHA-1 hash: ABCD...").
pub fn parse_sha1_hashes(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("SHA-1 hash:"))
        .map(|h| h.trim().to_uppercase())
        .collect()
}

impl CertStore for MacStore {
    fn install(&self, ca_cer: &Path) -> Result<(), String> {
        let p = ca_cer.to_string_lossy();
        // -k: ausdrücklich in den Anmelde-Schlüsselbund. Ohne landete nur die Vertrauenseinstellung dort, nicht das
        // Zertifikat: Focus Guard fand es beim nächsten Start nicht und fragte jedes Mal wieder nach dem Passwort.
        let login = std::env::var("HOME")
            .map(|h| format!("{h}/Library/Keychains/login.keychain-db"))
            .unwrap_or_default();
        let mut args = vec!["add-trusted-cert", "-r", "trustRoot", "-p", "ssl"];
        if !login.is_empty() && std::path::Path::new(&login).exists() {
            args.extend(["-k", login.as_str()]);
        }
        args.push(&p);
        match security(&args)? {
            (true, _) => Ok(()),
            (false, t) if t.contains("-128") || t.to_lowercase().contains("cancel") => {
                Err("Abgebrochen. Ohne Passwort zeigt der Browser bei https nur \"offline\". Gesperrt ist es trotzdem.".into())
            }
            (false, t) => Err(format!("Zertifikat konnte nicht in den Schlüsselbund:\n{t}")),
        }
    }
    fn remove(&self, thumbprint: &str) -> Result<(), String> {
        // -t: auch die Vertrauenseinstellung löschen
        let (ok, t) = security(&["delete-certificate", "-Z", thumbprint, "-t"])?;
        if !ok && self.contains(thumbprint) {
            return Err(format!("Zertifikat konnte nicht entfernt werden:\n{t}"));
        }
        Ok(())
    }
    fn contains(&self, thumbprint: &str) -> bool {
        security(&["find-certificate", "-a", "-Z", "-c", CA_CN])
            .map(|(_, t)| {
                parse_sha1_hashes(&t)
                    .iter()
                    .any(|h| h == &thumbprint.to_uppercase())
            })
            .unwrap_or(false)
    }
}

/// Mac: vertraut das System dem Server-Zertifikat für diesen Namen? (Apples eigene Prüfung)
fn mac_trusts(leaf_pem: &Path, host: &str) -> (bool, String) {
    let leaf = leaf_pem.to_string_lossy();
    match security(&["verify-cert", "-c", &leaf, "-p", "ssl", "-s", host, "-L"]) {
        Ok((true, _)) => (true, "Der Mac vertraut dem Zertifikat. Die Sperrseite erscheint auch bei https (Brave/Chrome einmal neu starten).".into()),
        Ok((false, t)) => (false, format!("Der Mac vertraut dem Zertifikat (noch) nicht: {t}")),
        Err(e) => (false, e),
    }
}

/// Verwaltet Zertifikat-Dateien + Installation.
pub struct HttpsPage {
    pub dir: PathBuf,
    store: Arc<dyn CertStore>,
}

impl HttpsPage {
    pub fn new(base_dir: &Path, store: Arc<dyn CertStore>) -> Self {
        HttpsPage {
            dir: base_dir.join("blockpage"),
            store,
        }
    }

    pub fn system() -> Self {
        if cfg!(target_os = "macos") {
            Self::new(&crate::paths::data_dir(), Arc::new(MacStore))
        } else {
            Self::new(&crate::paths::data_dir(), Arc::new(WindowsStore))
        }
    }

    pub fn meta(&self) -> Option<Meta> {
        let s = std::fs::read_to_string(self.dir.join("meta.json")).ok()?;
        serde_json::from_str(&s).ok()
    }

    pub fn tls_paths(&self) -> Option<(PathBuf, PathBuf)> {
        let (pem, key) = (self.dir.join("leaf.pem"), self.dir.join("leaf.key"));
        (pem.exists() && key.exists() && self.meta().is_some()).then_some((pem, key))
    }

    pub fn installed(&self) -> bool {
        self.meta()
            .is_some_and(|m| self.store.contains(&m.thumbprint))
    }

    pub fn is_current(&self, domains: &[String]) -> bool {
        let Some(m) = self.meta() else { return false };
        let mut d = domains.to_vec();
        d.sort();
        m.domains == d && m.not_after - now() > RENEW_BEFORE_DAYS * 86400.0
    }

    /// Neu erzeugen + installieren. Eine ältere eigene CA wird danach entfernt.
    pub fn setup(&self, domains: &[String]) -> Result<(), String> {
        let old = self.meta();
        let new = build_chain(domains, &self.dir)?.meta;
        self.store.install(&self.dir.join("ca.cer"))?;
        if let Some(o) = old {
            if o.thumbprint != new.thumbprint {
                let _ = self.store.remove(&o.thumbprint);
            }
        }
        Ok(())
    }

    pub fn ensure_current(&self, domains: &[String]) -> Result<(), String> {
        if self.is_current(domains) && (self.installed() || self.system_trusts(domains)) {
            return Ok(());
        }
        self.setup(domains)
    }

    /// Mac: vertraut das System dem vorhandenen Zertifikat schon? Dann keine neue Passwort-Abfrage,
    /// auch wenn das CA-Zertifikat selbst nicht im Schlüsselbund auftaucht.
    fn system_trusts(&self, domains: &[String]) -> bool {
        #[cfg(target_os = "macos")]
        if let (Some((pem, _)), Some(d)) = (self.tls_paths(), domains.first()) {
            return mac_trusts(&pem, d).0;
        }
        let _ = domains;
        false
    }

    /// Echter Test: temporärer Server mit unserem Zertifikat, Verbindung über den Windows-Speicher.
    /// `root_der` nur für Tests, statt der System-Zertifikate.
    pub fn verify(&self, domains: &[String], root_der: Option<&[u8]>) -> (bool, String) {
        let Some(tls) = self.tls_paths() else {
            return (false, "Noch kein Zertifikat erzeugt.".into());
        };
        let Some(first) = domains.first() else {
            return (false, "Keine Domains.".into());
        };
        let host = format!("www.{first}");
        let leaf = tls.0.clone();
        let srv = crate::blockpage::BlockPageServer::start(Arc::new(|| 0.0), Some(tls), 0, 0);
        let Some(port) = srv.https_port else {
            return (
                false,
                format!(
                    "Testserver ließ sich nicht starten: {}",
                    srv.problems.join("; ")
                ),
            );
        };
        // Mac: rustls-native-certs sieht frisch vom Benutzer vertraute Zertifikate oft nicht. Darum dort
        // (1) die Sperrseite mit unserer eigenen CA prüfen und (2) das Vertrauen mit Apples eigener Prüfung,
        // derselben, die Safari und Chrome machen.
        let own_ca = if cfg!(target_os = "macos") && root_der.is_none() {
            std::fs::read(self.dir.join("ca.cer")).ok()
        } else {
            None
        };
        let root = root_der.or(own_ca.as_deref());
        match fetch_tls(port, &host, root) {
            // Text unabhängig von Lern-/Schneidefokus
            Ok(body) if body.to_uppercase().contains("NEIN, NOCH NICHT") => {}
            Ok(_) => {
                return (
                    false,
                    "Verbindung klappt, aber die Sperrseite kam nicht an.".into(),
                )
            }
            Err(e) => return (false, e),
        }
        if cfg!(target_os = "macos") && root_der.is_none() {
            return mac_trusts(&leaf, &host);
        }
        (
            true,
            "Windows vertraut dem Zertifikat. Die Sperrseite erscheint auch bei https.".into(),
        )
    }

    pub fn teardown(&self) -> Result<(), String> {
        if let Some(m) = self.meta() {
            self.store.remove(&m.thumbprint)?;
        }
        for f in FILES {
            let _ = std::fs::remove_file(self.dir.join(f));
        }
        Ok(())
    }
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub(crate) fn fetch_tls(port: u16, host: &str, root_der: Option<&[u8]>) -> Result<String, String> {
    use rustls::pki_types::{CertificateDer, ServerName};
    use std::io::{Read, Write};

    let mut roots = rustls::RootCertStore::empty();
    match root_der {
        Some(d) => roots
            .add(CertificateDer::from(d.to_vec()))
            .map_err(|e| format!("Test-CA: {e}"))?,
        None => {
            for c in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(c);
            }
        }
    }
    let provider = crate::blockpage::crypto();
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_string()).map_err(|e| e.to_string())?;
    let conn = rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| e.to_string())?;
    let sock = std::net::TcpStream::connect(("127.0.0.1", port))
        .map_err(|e| format!("Test fehlgeschlagen: {e}"))?;
    sock.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut s = rustls::StreamOwned::new(conn, sock);
    let map = |e: std::io::Error| {
        let m = e.to_string();
        if m.contains("certificate") || m.contains("Certificate") {
            format!(
                "{} vertraut dem Zertifikat nicht ({m}).",
                if cfg!(target_os = "macos") {
                    "Der Mac"
                } else {
                    "Windows"
                }
            )
        } else {
            format!("Test fehlgeschlagen: {m}")
        }
    };
    s.write_all(format!("GET / HTTP/1.0\r\nHost: {host}\r\n\r\n").as_bytes())
        .map_err(map)?;
    let mut out = Vec::new();
    match s.read_to_end(&mut out) {
        Ok(_) => {}
        // manche Server schließen ohne close_notify: was da ist, zählt
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof && !out.is_empty() => {}
        Err(e) => return Err(map(e)),
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::collections::HashSet;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeStore(Mutex<HashSet<String>>);
    impl CertStore for FakeStore {
        fn install(&self, ca: &Path) -> Result<(), String> {
            let der = std::fs::read(ca).map_err(|e| e.to_string())?;
            self.0.lock().unwrap().insert(thumbprint(&der));
            Ok(())
        }
        fn remove(&self, t: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(t);
            Ok(())
        }
        fn contains(&self, t: &str) -> bool {
            self.0.lock().unwrap().contains(t)
        }
    }

    fn doms() -> Vec<String> {
        vec!["youtube.com".into(), "instagram.com".into()]
    }

    #[test]
    fn setup_verify_renew_teardown() {
        let tmp = TempDir::new();
        let store = Arc::new(FakeStore::default());
        let hp = HttpsPage::new(tmp.path(), store.clone());
        assert!(!hp.is_current(&doms()) && !hp.installed());
        hp.ensure_current(&doms()).unwrap();
        let m1 = hp.meta().unwrap();
        assert!(hp.installed() && hp.is_current(&doms()));
        assert_eq!(m1.thumbprint.len(), 40);

        let ca = std::fs::read(hp.dir.join("ca.cer")).unwrap();
        let (ok, msg) = hp.verify(&doms(), Some(&ca));
        assert!(ok, "{msg}");
        // fremde CA => Browser vertraut nicht
        let other = TempDir::new();
        let b = build_chain(&doms(), other.path()).unwrap();
        let other_ca = std::fs::read(other.path().join("ca.cer")).unwrap();
        let (ok, msg) = hp.verify(&doms(), Some(&other_ca));
        assert!(!ok && msg.contains("vertraut"), "{msg}");
        drop(b);

        // gleiche Liste: nichts passiert; neue Liste: neue CA, alte raus
        hp.ensure_current(&doms()).unwrap();
        assert_eq!(hp.meta().unwrap().thumbprint, m1.thumbprint);
        let mut d2 = doms();
        d2.push("tiktok.com".into());
        hp.ensure_current(&d2).unwrap();
        let m2 = hp.meta().unwrap();
        assert_ne!(m2.thumbprint, m1.thumbprint);
        assert!(!store.contains(&m1.thumbprint) && store.contains(&m2.thumbprint));

        hp.teardown().unwrap();
        assert!(
            store.0.lock().unwrap().is_empty() && hp.meta().is_none() && hp.tls_paths().is_none()
        );
    }

    #[test]
    fn name_constraint_blocks_foreign_domains() {
        // Selbst mit gestohlenem CA-Schlüssel: ein google.com-Zertifikat wird von TLS-Clients abgelehnt.
        let tmp = TempDir::new();
        let built = build_chain(&doms(), tmp.path()).unwrap();
        let (ca_params, ca_key) = built.ca;
        let issuer = Issuer::from_params(&ca_params, &ca_key);
        let evil_key = KeyPair::generate().unwrap();
        let mut evil = CertificateParams::new(vec!["google.com".to_string()]).unwrap();
        evil.use_authority_key_identifier_extension = true;
        let cert = evil.signed_by(&evil_key, &issuer).unwrap();
        let evil_dir = TempDir::new();
        std::fs::write(evil_dir.path().join("leaf.pem"), cert.pem()).unwrap();
        std::fs::write(evil_dir.path().join("leaf.key"), evil_key.serialize_pem()).unwrap();
        let srv = crate::blockpage::BlockPageServer::start(
            Arc::new(|| 0.0),
            Some((
                evil_dir.path().join("leaf.pem"),
                evil_dir.path().join("leaf.key"),
            )),
            0,
            0,
        );
        let ca = std::fs::read(tmp.path().join("ca.cer")).unwrap();
        let r = fetch_tls(srv.https_port.unwrap(), "google.com", Some(&ca));
        assert!(r.is_err(), "google.com darf nicht vertraut werden");
        // Gegenprobe: dieselbe CA, erlaubte Domain => klappt
        let ok_srv = crate::blockpage::BlockPageServer::start(
            Arc::new(|| 0.0),
            Some((tmp.path().join("leaf.pem"), tmp.path().join("leaf.key"))),
            0,
            0,
        );
        let body = fetch_tls(ok_srv.https_port.unwrap(), "m.instagram.com", Some(&ca)).unwrap();
        assert!(body.contains("200 OK"));
    }

    #[test]
    fn mac_keychain_hashes_are_read() {
        let out = "SHA-256 hash: 00\nSHA-1 hash: ab12CD\nkeychain: \"/x\"\n  SHA-1 hash: FFEE\n";
        assert_eq!(
            parse_sha1_hashes(out),
            vec!["AB12CD".to_string(), "FFEE".to_string()]
        );
    }

    #[test]
    fn no_domains_no_cert() {
        let tmp = TempDir::new();
        assert!(build_chain(&[], tmp.path()).is_err());
        let hp = HttpsPage::new(tmp.path(), Arc::new(FakeStore::default()));
        assert!(!hp.verify(&doms(), None).0);
    }
}
