//! Lokale Sperrseite: "NEIN, NOCH NICHT! WEITER LERNEN!".
//!
//! Die Hosts-Datei lenkt gesperrte Domains auf 127.0.0.1 / ::1. Hier lauscht dieser Server auf Port 80 (http)
//! und 443 (https, nur mit eingerichtetem Zertifikat). Läuft er nicht oder ist ein Port belegt,
//! bleibt die Seite trotzdem gesperrt (Verbindung abgelehnt).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub type Remaining = Arc<dyn Fn() -> f64 + Send + Sync>;

const PAGE: &str = r#"<!doctype html>
<html lang="de"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="robots" content="noindex">
<title>Nein, noch nicht!</title>
<style>
  html,body{margin:0;height:100%;background:#0D0D0D;color:#EDEBE6;
    font-family:"Helvetica Neue","Segoe UI",Arial,sans-serif;}
  main{min-height:100%;box-sizing:border-box;padding:6vmin 7vw;display:flex;flex-direction:column;justify-content:center}
  h1{margin:0;font-weight:900;font-size:clamp(28px,min(11vw,15.5vh),190px);line-height:1.04;letter-spacing:-.02em;text-transform:uppercase}
  h1 span{display:block;color:#FF2D3A}
  p{margin:4vh 0 0;font-size:clamp(14px,min(1.6vw,2.6vh),22px);color:#9A9892;font-weight:600}
</style></head><body><main>
<h1>Nein, noch nicht!<span>{motto}</span></h1>
<p id="fg-note">{note}</p>
</main>
<script>
// Ohne Neuladen aktuell bleiben: Restzeit nachführen und, sobald der Fokus vorbei ist,
// von selbst die echte Seite laden (erst wenn sie wirklich erreichbar ist, nicht vorher).
(function () {
  var note = document.getElementById("fg-note");
  function later() { setTimeout(tick, 2000); }
  function probe() {
    fetch(location.origin + "/favicon.ico?fg=" + Date.now(), { mode: "no-cors", cache: "no-store" })
      .then(function () { location.reload(); }, later);
  }
  function tick() {
    fetch("/__focusguard/status?t=" + Date.now(), { cache: "no-store" })
      .then(function (r) { return r.json(); }, function () { return null; })
      .then(function (j) {
        if (j === null) { probe(); return; }
        if (j.remaining > 0) note.textContent = "Focus Guard. Noch " + Math.ceil(j.remaining / 60) + " Min.";
        later();
      }, function () { location.reload(); });
  }
  later();
})();
</script>
</body></html>
"#;

/// Fokus-Art für den Text der Sperrseite (0 = Lernen, 1 = Schneiden). Global, weil es nur eine Sperrseite gibt.
static PROFILE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_profile(p: crate::config::Profile) {
    PROFILE.store(matches!(p, crate::config::Profile::Schneiden) as u8, std::sync::atomic::Ordering::SeqCst);
}

pub fn render_page(remaining_s: f64) -> String {
    let p = if PROFILE.load(std::sync::atomic::Ordering::SeqCst) == 1 {
        crate::config::Profile::Schneiden
    } else {
        crate::config::Profile::Lernen
    };
    render_page_for(remaining_s, p)
}

pub fn render_page_for(remaining_s: f64, profile: crate::config::Profile) -> String {
    let note = if remaining_s > 0.0 {
        let mins = (remaining_s / 60.0).ceil() as u64;
        format!("Focus Guard. Noch {mins} Min.")
    } else {
        "Focus Guard.".to_string()
    };
    let motto = format!("Weiter {}!", profile.verb());
    PAGE.replace("{note}", &note).replace("{motto}", &motto)
}

/// Pfad, unter dem die Sperrseite die Restzeit abfragt.
pub const STATUS_PATH: &str = "/__focusguard/status";

fn response(remaining: f64, head_only: bool, status: bool) -> Vec<u8> {
    let (body, ctype) = if status {
        (format!("{{\"remaining\":{}}}", remaining.max(0.0).round() as u64), "application/json")
    } else {
        (render_page(remaining), "text/html; charset=utf-8")
    };
    let mut r = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store, max-age=0\r\nConnection: close\r\nServer: FocusGuard\r\n\r\n",
        body.len()
    )
    .into_bytes();
    if !head_only {
        r.extend_from_slice(body.as_bytes());
    }
    r
}

/// Liest die Anfrage bis zum Ende der Kopfzeilen (max. 16 KB) und antwortet immer mit der Sperrseite.
fn serve<S: Read + Write>(s: &mut S, remaining: f64) {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    while buf.len() < 16 * 1024 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    // Anfragezeile: "GET /pfad?query HTTP/1.1"
    let path = buf.split(|&b| b == b' ').nth(1).unwrap_or(b"/");
    let path = path.split(|&b| b == b'?').next().unwrap_or(b"/");
    let status = path == STATUS_PATH.as_bytes();
    let _ = s.write_all(&response(remaining, buf.starts_with(b"HEAD "), status));
    let _ = s.flush();
}

fn handle(stream: TcpStream, tls: Option<Arc<rustls::ServerConfig>>, remaining: f64) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_nonblocking(false);
    match tls {
        None => {
            let mut s = stream;
            serve(&mut s, remaining);
        }
        Some(cfg) => {
            // Handshake schlägt fehl, wenn der Browser dem Zertifikat nicht traut: dann einfach schließen
            let Ok(conn) = rustls::ServerConnection::new(cfg) else { return };
            let mut s = rustls::StreamOwned::new(conn, stream);
            serve(&mut s, remaining);
            s.conn.send_close_notify();
            let _ = s.flush();
        }
    }
}

pub fn load_tls(cert_pem: &PathBuf, key_pem: &PathBuf) -> Result<Arc<rustls::ServerConfig>, String> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert_pem)
        .map_err(|e| format!("Zertifikat nicht lesbar: {e}"))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("Zertifikat kaputt: {e}"))?;
    let key = PrivateKeyDer::from_pem_file(key_pem).map_err(|e| format!("Schlüssel nicht lesbar: {e}"))?;
    let provider = crypto();
    let cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| format!("Zertifikat unbrauchbar: {e}"))?;
    Ok(Arc::new(cfg))
}

/// ring ohne aws-lc: baut sauber für Windows. Post-Quantum ist für eine Seite auf 127.0.0.1 egal.
#[allow(deprecated)]
pub(crate) fn crypto() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub struct BlockPageServer {
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
    pub http_port: Option<u16>,
    pub https_port: Option<u16>,
    pub problems: Vec<String>,
}

impl BlockPageServer {
    /// Startet sofort. Ports 0 = beliebig (Tests). tls = (leaf.pem, leaf.key).
    pub fn start(remaining: Remaining, tls: Option<(PathBuf, PathBuf)>, http_port: u16, https_port: u16) -> Self {
        let mut me = BlockPageServer {
            stop: Arc::new(AtomicBool::new(false)),
            threads: Vec::new(),
            http_port: None,
            https_port: None,
            problems: Vec::new(),
        };
        let mut plan: Vec<(&str, u16, Option<Arc<rustls::ServerConfig>>)> = vec![("http", http_port, None)];
        if let Some((c, k)) = tls {
            match load_tls(&c, &k) {
                Ok(cfg) => plan.push(("https", https_port, Some(cfg))),
                Err(e) => me.problems.push(format!("https-Sperrseite aus: {e}")),
            }
        }
        for (name, port, cfg) in plan {
            let mut bound: Option<u16> = None;
            let mut denied = false;
            for ip in ["127.0.0.1", "::1"] {
                // IPv6 nutzt denselben Port wie IPv4 (wichtig bei Port 0)
                let p = bound.unwrap_or(port);
                let addr: SocketAddr = format!("{}:{p}", if ip.contains(':') { "[::1]" } else { ip }).parse().unwrap();
                match TcpListener::bind(addr) {
                    Ok(l) => {
                        let actual = l.local_addr().map(|a| a.port()).unwrap_or(p);
                        bound.get_or_insert(actual);
                        me.spawn(l, cfg.clone(), remaining.clone(), false);
                    }
                    Err(e) if ip == "::1" && bound.is_some() && is_no_ipv6(&e) => {} // System ohne IPv6: egal
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && bound.is_none() => denied = true,
                    Err(e) => me.problems.push(format!("{name}://{ip}:{p} nicht belegbar: {e}")),
                }
            }
            // macOS: Ports unter 1024 darf eine normale App nur auf "alle Adressen" öffnen, nicht auf 127.0.0.1.
            // Dann dort lauschen, aber nur Verbindungen vom eigenen Rechner beantworten (local_only).
            if denied && bound.is_none() {
                for any in ["[::]", "0.0.0.0"] {
                    let addr: SocketAddr = format!("{any}:{port}").parse().unwrap();
                    match TcpListener::bind(addr) {
                        Ok(l) => {
                            bound.get_or_insert(port);
                            me.spawn(l, cfg.clone(), remaining.clone(), true);
                        }
                        // [::] nimmt meist schon IPv4 mit an (dual-stack): dann ist 0.0.0.0 belegt, das ist gut
                        Err(e) if bound.is_some() && e.kind() == std::io::ErrorKind::AddrInUse => {}
                        Err(e) if any == "[::]" && is_no_ipv6(&e) => {}
                        Err(e) => me.problems.push(format!("{name}://{any}:{port} nicht belegbar: {e}")),
                    }
                }
                if bound.is_none() {
                    me.problems.push(format!("{name}-Sperrseite: Port {port} nicht erlaubt"));
                }
            }
            match name {
                "http" => me.http_port = bound,
                _ => me.https_port = bound,
            }
        }
        me
    }

    /// `local_only`: Lauscht auf allen Adressen, beantwortet aber nur Verbindungen vom eigenen Rechner.
    fn spawn(&mut self, l: TcpListener, tls: Option<Arc<rustls::ServerConfig>>, remaining: Remaining, local_only: bool) {
        let stop = self.stop.clone();
        let _ = l.set_nonblocking(true);
        self.threads.push(std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((_, peer)) if local_only && !is_local(&peer) => {} // von außen: sofort schließen
                    Ok((s, _)) => {
                        let tls = tls.clone();
                        let rem = remaining();
                        std::thread::spawn(move || handle(s, tls, rem));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(30)),
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        }));
    }

    pub fn running(&self) -> bool {
        !self.threads.is_empty()
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for BlockPageServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Verbindung vom eigenen Rechner? (auch IPv4 über einen IPv6-Socket: ::ffff:127.0.0.1)
fn is_local(peer: &SocketAddr) -> bool {
    match peer.ip() {
        std::net::IpAddr::V4(v4) => v4.is_loopback(),
        std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()),
    }
}

fn is_no_ipv6(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(97) | Some(99) | Some(10047) | Some(10049))
        || e.kind() == std::io::ErrorKind::AddrNotAvailable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_own_machine_counts_as_local() {
        let ok = |s: &str| is_local(&s.parse::<SocketAddr>().unwrap());
        assert!(ok("127.0.0.1:5000") && ok("[::1]:5000") && ok("[::ffff:127.0.0.1]:5000"));
        assert!(!ok("192.168.1.20:5000") && !ok("[::ffff:192.168.1.20]:5000") && !ok("[fe80::1]:5000"));
    }

    fn get(port: u16, req: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn page_text_and_remaining() {
        assert!(render_page(600.0).contains("Noch 10 Min."));
        assert!(render_page(61.0).contains("Noch 2 Min."));
        assert!(render_page(0.0).contains("Focus Guard.</p>"));
        assert!(render_page_for(5.0, crate::config::Profile::Lernen).to_uppercase().contains("WEITER LERNEN"));
        assert!(render_page_for(5.0, crate::config::Profile::Schneiden).to_uppercase().contains("WEITER SCHNEIDEN"));
    }

    #[test]
    fn status_endpoint_reports_remaining_seconds_for_live_page() {
        let mut srv = BlockPageServer::start(Arc::new(|| 754.4), None, 0, 0);
        let port = srv.http_port.unwrap();
        let r = get(port, &format!("GET {STATUS_PATH}?t=123 HTTP/1.1\r\nHost: youtube.com\r\n\r\n"));
        assert!(r.contains("application/json") && r.contains("no-store") && r.ends_with("{\"remaining\":754}"), "{r}");
        let page = get(port, "GET / HTTP/1.1\r\nHost: youtube.com\r\n\r\n");
        assert!(page.contains(STATUS_PATH) && page.contains("location.reload()"));
        srv.stop();
    }

    #[test]
    fn serves_page_for_every_method_and_never_caches() {
        let mut srv = BlockPageServer::start(Arc::new(|| 1200.0), None, 0, 0);
        let port = srv.http_port.unwrap();
        for m in ["GET /watch?v=1", "POST /", "DELETE /x"] {
            let r = get(port, &format!("{m} HTTP/1.1\r\nHost: youtube.com\r\n\r\n"));
            assert!(r.starts_with("HTTP/1.1 200") && r.contains("no-store") && r.contains("Noch 20 Min."), "{m}");
        }
        let head = get(port, "HEAD / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(head.contains("Content-Length") && !head.contains("<html"));
        srv.stop();
        assert!(TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse().unwrap(), Duration::from_millis(500)).is_err());
    }

    #[test]
    fn port_in_use_is_reported_not_fatal() {
        let blocker = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = blocker.local_addr().unwrap().port();
        let srv = BlockPageServer::start(Arc::new(|| 1.0), None, port, 0);
        assert!(srv.problems.iter().any(|p| p.contains("nicht belegbar")));
    }
}
