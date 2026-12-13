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

/// Was die Sperrseite für einen Hostnamen zeigt.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageState {
    /// Sekunden bis zum Ende der Sperre (Fokus oder Zeitplan); 0 = gleich frei
    pub remaining: f64,
    /// Zeitplan (nicht Fokus): Freigabe mit Grund möglich
    pub unlockable: bool,
    /// "21:00": Ende des Zeitplans
    pub until: String,
    /// Diese Seite ist gerade freigegeben (Browser hängt nur noch an der alten Adresse)
    pub unlocked: bool,
    /// Minuten einer Freigabe
    pub unlock_minutes: u32,
}

/// Zustand je Hostname
pub type StateFn = Arc<dyn Fn(&str) -> PageState + Send + Sync>;
/// Freigabe: (Hostname, Grund) -> Bestätigung oder Fehlermeldung
pub type UnlockFn = Arc<dyn Fn(&str, &str) -> Result<String, String> + Send + Sync>;

#[derive(Clone)]
struct Gate {
    state: StateFn,
    unlock: Option<UnlockFn>,
}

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
  form{margin:3vh 0 0;display:flex;flex-direction:column;gap:10px;max-width:640px}
  label{font-size:clamp(14px,min(1.5vw,2.4vh),19px);font-weight:700}
  textarea{font:inherit;font-size:16px;color:#EDEBE6;background:#1A1A1A;border:2px solid #3A3A38;border-radius:14px;padding:12px 14px;min-height:72px;resize:vertical}
  textarea:focus{outline:none;border-color:#EDEBE6}
  button{align-self:flex-start;font:inherit;font-weight:800;font-size:16px;color:#0D0D0D;background:#EDEBE6;border:0;border-radius:14px;padding:12px 20px;cursor:pointer}
  #fg-msg{margin:0;font-size:15px;color:#EDEBE6}
  main.sched h1{font-size:clamp(26px,min(7.5vw,9.5vh),120px)}
  main.sched p{margin-top:2.5vh}
</style></head><body><main>
<h1>Nein, noch nicht!<span>{motto}</span></h1>
<p id="fg-note">{note}</p>
{form}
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
        if (j.remaining > 0 && !j.until) note.textContent = "Focus Guard. Noch " + Math.ceil(j.remaining / 60) + " Min.";
        later();
      }, function () { location.reload(); });
  }
  later();
  // Zeitplan: Freigabe mit Grund
  var f = document.getElementById("fg-form");
  if (f) f.addEventListener("submit", function (e) {
    e.preventDefault();
    var msg = document.getElementById("fg-msg"), why = document.getElementById("fg-why").value;
    fetch("/__focusguard/unlock", { method: "POST", cache: "no-store", headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ reason: why }) })
      .then(function (r) { return r.json(); })
      .then(function (j) {
        msg.textContent = j.msg;
        if (j.ok) { f.querySelector("button").disabled = true; setTimeout(probe, 1500); }
      }, function () { msg.textContent = "Focus Guard antwortet nicht."; });
  });
})();
</script>
</body></html>
"#;

/// Fokus-Art für den Text der Sperrseite (0 = Lernen, 1 = Schneiden). Global, weil es nur eine Sperrseite gibt.
static PROFILE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_profile(p: crate::config::Profile) {
    PROFILE.store(
        matches!(p, crate::config::Profile::Schneiden) as u8,
        std::sync::atomic::Ordering::SeqCst,
    );
}

pub fn render_page(remaining_s: f64) -> String {
    let p = if PROFILE.load(std::sync::atomic::Ordering::SeqCst) == 1 {
        crate::config::Profile::Schneiden
    } else {
        crate::config::Profile::Lernen
    };
    render_page_for(remaining_s, p)
}

/// Sperrseite für einen Zustand (Zeitplan oder Fokus).
pub fn render_state(st: &PageState) -> String {
    if !st.unlockable {
        return render_page(st.remaining);
    }
    let note = if st.unlocked {
        "Freigegeben. Der Browser lädt gleich die echte Seite (kann bis zu einer Minute dauern)."
            .to_string()
    } else {
        format!("Focus Guard. Gesperrt bis {} Uhr.", st.until)
    };
    let form = if st.unlocked {
        String::new()
    } else {
        format!(
            "<form id=\"fg-form\"><label for=\"fg-why\">Brauchst du die Seite wirklich? Schreib warum, dann ist sie {} Min. frei.</label>\
             <textarea id=\"fg-why\" maxlength=\"300\" placeholder=\"z. B. Vorlesungsvideo zu Kapitel 3 nachschauen\"></textarea>\
             <button type=\"submit\">{} Min. freigeben</button><p id=\"fg-msg\" role=\"status\"></p></form>",
            st.unlock_minutes, st.unlock_minutes
        )
    };
    PAGE.replace("<main>", "<main class=\"sched\">")
        .replace("{note}", &note)
        .replace("{motto}", "Weiter lernen!")
        .replace("{form}", &form)
}

pub fn render_page_for(remaining_s: f64, profile: crate::config::Profile) -> String {
    let note = if remaining_s > 0.0 {
        let mins = (remaining_s / 60.0).ceil() as u64;
        format!("Focus Guard. Noch {mins} Min.")
    } else {
        "Focus Guard.".to_string()
    };
    let motto = format!("Weiter {}!", profile.verb());
    PAGE.replace("{note}", &note)
        .replace("{motto}", &motto)
        .replace("{form}", "")
}

/// Pfad, unter dem die Sperrseite die Restzeit abfragt.
pub const STATUS_PATH: &str = "/__focusguard/status";

/// Pfad, über den die Sperrseite eine Freigabe anfragt (POST, JSON {"reason": "..."}).
pub const UNLOCK_PATH: &str = "/__focusguard/unlock";

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn status_json(st: &PageState) -> String {
    format!(
        "{{\"remaining\":{},\"unlocked\":{},\"until\":{}}}",
        st.remaining.max(0.0).round() as u64,
        st.unlocked,
        if st.unlockable {
            json_str(&st.until)
        } else {
            "null".into()
        }
    )
}

fn http(body: &str, ctype: &str, head_only: bool) -> Vec<u8> {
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

/// Ersetzt den Service Worker einer gesperrten Seite und meldet ihn ab.
const KILL_SW: &str = "self.addEventListener('install',()=>self.skipWaiting());\n\
self.addEventListener('activate',e=>e.waitUntil(self.registration.unregister()\n\
.then(()=>self.clients.matchAll({type:'window'})).then(cs=>Promise.all(cs.map(c=>c.navigate(c.url).catch(()=>{}))))));\n";

/// Liest die Anfrage (Kopfzeilen max. 16 KB, Inhalt max. 4 KB) und antwortet: Sperrseite, Status oder Freigabe.
fn serve<S: Read + Write>(s: &mut S, gate: &Gate) {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    while buf.len() < 16 * 1024 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let head_end = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)
        .unwrap_or(buf.len());
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut body = buf[head_end..].to_vec();
    let header = |name: &str| {
        head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    };
    let host = header("host").unwrap_or_default();
    // Anfragezeile: "GET /pfad?query HTTP/1.1"
    let mut first = head.lines().next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("GET").to_string();
    let path = first
        .next()
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string();
    let st = (gate.state)(&host);
    let out = if method == "POST" && path == UNLOCK_PATH {
        let len = header("content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(4096);
        while body.len() < len {
            match s.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => body.extend_from_slice(&chunk[..n]),
            }
        }
        let reason = serde_json::from_slice::<serde_json::Value>(&body[..body.len().min(len)])
            .ok()
            .and_then(|v| v.get("reason").and_then(|r| r.as_str()).map(str::to_string))
            .unwrap_or_default();
        let r = match (&gate.unlock, st.unlockable) {
            (Some(f), true) => f(&host, &reason),
            _ => Err("Während eines Fokus gibt es keine Freigabe.".into()),
        };
        let j = match r {
            Ok(m) => format!("{{\"ok\":true,\"msg\":{}}}", json_str(&m)),
            Err(m) => format!("{{\"ok\":false,\"msg\":{}}}", json_str(&m)),
        };
        http(&j, "application/json", false)
    } else if path == STATUS_PATH {
        http(&status_json(&st), "application/json", method == "HEAD")
    } else if header("service-worker").is_some_and(|v| v.eq_ignore_ascii_case("script")) {
        // Seiten wie YouTube haben einen Service Worker mit Offline-Kopie: der Browser zeigt dann deren
        // "Du bist offline" statt der Sperrseite. Beim Update-Check holt er das Skript von uns: ein Skript,
        // das sich selbst abmeldet und die offenen Tabs neu lädt. Danach kommt die Sperrseite.
        http(
            KILL_SW,
            "application/javascript; charset=utf-8",
            method == "HEAD",
        )
    } else {
        http(
            &render_state(&st),
            "text/html; charset=utf-8",
            method == "HEAD",
        )
    };
    let _ = s.write_all(&out);
    let _ = s.flush();
}

fn handle(stream: TcpStream, tls: Option<Arc<rustls::ServerConfig>>, gate: Gate) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_nonblocking(false);
    match tls {
        None => {
            let mut s = stream;
            serve(&mut s, &gate);
        }
        Some(cfg) => {
            // Handshake schlägt fehl, wenn der Browser dem Zertifikat nicht traut: dann einfach schließen
            let Ok(conn) = rustls::ServerConnection::new(cfg) else {
                return;
            };
            let mut s = rustls::StreamOwned::new(conn, stream);
            serve(&mut s, &gate);
            s.conn.send_close_notify();
            let _ = s.flush();
        }
    }
}

pub fn load_tls(
    cert_pem: &PathBuf,
    key_pem: &PathBuf,
) -> Result<Arc<rustls::ServerConfig>, String> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert_pem)
        .map_err(|e| format!("Zertifikat nicht lesbar: {e}"))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("Zertifikat kaputt: {e}"))?;
    let key = PrivateKeyDer::from_pem_file(key_pem)
        .map_err(|e| format!("Schlüssel nicht lesbar: {e}"))?;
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
    pub fn start(
        remaining: Remaining,
        tls: Option<(PathBuf, PathBuf)>,
        http_port: u16,
        https_port: u16,
    ) -> Self {
        let state: StateFn = Arc::new(move |_| PageState {
            remaining: remaining(),
            ..Default::default()
        });
        Self::start_gate(state, None, tls, http_port, https_port)
    }

    /// Wie `start`, aber mit Zustand je Hostname und optionaler Freigabe (Zeitplan).
    pub fn start_gate(
        state: StateFn,
        unlock: Option<UnlockFn>,
        tls: Option<(PathBuf, PathBuf)>,
        http_port: u16,
        https_port: u16,
    ) -> Self {
        let gate = Gate { state, unlock };
        let mut me = BlockPageServer {
            stop: Arc::new(AtomicBool::new(false)),
            threads: Vec::new(),
            http_port: None,
            https_port: None,
            problems: Vec::new(),
        };
        let mut plan: Vec<(&str, u16, Option<Arc<rustls::ServerConfig>>)> =
            vec![("http", http_port, None)];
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
                let addr: SocketAddr =
                    format!("{}:{p}", if ip.contains(':') { "[::1]" } else { ip })
                        .parse()
                        .unwrap();
                match TcpListener::bind(addr) {
                    Ok(l) => {
                        let actual = l.local_addr().map(|a| a.port()).unwrap_or(p);
                        bound.get_or_insert(actual);
                        me.spawn(l, cfg.clone(), gate.clone(), false);
                    }
                    Err(e) if ip == "::1" && bound.is_some() && is_no_ipv6(&e) => {} // System ohne IPv6: egal
                    Err(e)
                        if e.kind() == std::io::ErrorKind::PermissionDenied && bound.is_none() =>
                    {
                        denied = true
                    }
                    Err(e) => me
                        .problems
                        .push(format!("{name}://{ip}:{p} nicht belegbar: {e}")),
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
                            me.spawn(l, cfg.clone(), gate.clone(), true);
                        }
                        // [::] nimmt meist schon IPv4 mit an (dual-stack): dann ist 0.0.0.0 belegt, das ist gut
                        Err(e) if bound.is_some() && e.kind() == std::io::ErrorKind::AddrInUse => {}
                        Err(e) if any == "[::]" && is_no_ipv6(&e) => {}
                        Err(e) => me
                            .problems
                            .push(format!("{name}://{any}:{port} nicht belegbar: {e}")),
                    }
                }
                if bound.is_none() {
                    me.problems
                        .push(format!("{name}-Sperrseite: Port {port} nicht erlaubt"));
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
    fn spawn(
        &mut self,
        l: TcpListener,
        tls: Option<Arc<rustls::ServerConfig>>,
        gate: Gate,
        local_only: bool,
    ) {
        let stop = self.stop.clone();
        let _ = l.set_nonblocking(true);
        self.threads.push(std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((_, peer)) if local_only && !is_local(&peer) => {} // von außen: sofort schließen
                    Ok((s, _)) => {
                        let (tls, gate) = (tls.clone(), gate.clone());
                        std::thread::spawn(move || handle(s, tls, gate));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(30))
                    }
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
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

fn is_no_ipv6(e: &std::io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(97) | Some(99) | Some(10047) | Some(10049)
    ) || e.kind() == std::io::ErrorKind::AddrNotAvailable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_own_machine_counts_as_local() {
        let ok = |s: &str| is_local(&s.parse::<SocketAddr>().unwrap());
        assert!(ok("127.0.0.1:5000") && ok("[::1]:5000") && ok("[::ffff:127.0.0.1]:5000"));
        assert!(
            !ok("192.168.1.20:5000") && !ok("[::ffff:192.168.1.20]:5000") && !ok("[fe80::1]:5000")
        );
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
        assert!(render_page_for(5.0, crate::config::Profile::Lernen)
            .to_uppercase()
            .contains("WEITER LERNEN"));
        assert!(render_page_for(5.0, crate::config::Profile::Schneiden)
            .to_uppercase()
            .contains("WEITER SCHNEIDEN"));
    }

    #[test]
    fn status_endpoint_reports_remaining_seconds_for_live_page() {
        let mut srv = BlockPageServer::start(Arc::new(|| 754.4), None, 0, 0);
        let port = srv.http_port.unwrap();
        let r = get(
            port,
            &format!("GET {STATUS_PATH}?t=123 HTTP/1.1\r\nHost: youtube.com\r\n\r\n"),
        );
        assert!(
            r.contains("application/json")
                && r.contains("no-store")
                && r.ends_with(r#"{"remaining":754,"unlocked":false,"until":null}"#),
            "{r}"
        );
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
            assert!(
                r.starts_with("HTTP/1.1 200")
                    && r.contains("no-store")
                    && r.contains("Noch 20 Min."),
                "{m}"
            );
        }
        let head = get(port, "HEAD / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(head.contains("Content-Length") && !head.contains("<html"));
        srv.stop();
        assert!(TcpStream::connect_timeout(
            &format!("127.0.0.1:{port}").parse().unwrap(),
            Duration::from_millis(500)
        )
        .is_err());
    }

    #[test]
    fn service_worker_update_gets_self_destructing_script() {
        let mut srv = BlockPageServer::start(Arc::new(|| 1200.0), None, 0, 0);
        let port = srv.http_port.unwrap();
        let r = get(
            port,
            "GET /sw.js HTTP/1.1\r\nHost: www.youtube.com\r\nService-Worker: script\r\n\r\n",
        );
        assert!(
            r.starts_with("HTTP/1.1 200")
                && r.contains("application/javascript")
                && r.contains("no-store"),
            "{r}"
        );
        assert!(r.contains("unregister()") && !r.contains("<html"));
        // normale Anfrage auf dieselbe Datei: Sperrseite wie immer
        let r = get(port, "GET /sw.js HTTP/1.1\r\nHost: www.youtube.com\r\n\r\n");
        assert!(r.contains("<html"));
        srv.stop();
    }

    #[test]
    fn port_in_use_is_reported_not_fatal() {
        let blocker = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = blocker.local_addr().unwrap().port();
        let srv = BlockPageServer::start(Arc::new(|| 1.0), None, port, 0);
        assert!(srv.problems.iter().any(|p| p.contains("nicht belegbar")));
    }
}
