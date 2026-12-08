//! App-Sperre: während des Fokus werden Apps wie WhatsApp oder ZapFast sofort beendet.
//!
//! Abgleich über den Prozessnamen: Eintrag "whatsapp" trifft `WhatsApp.exe` und `WhatsApp.Root.exe`,
//! aber nicht `WhatsAppHelperXyz.exe`. Systemprozesse und Focus Guard selbst sind tabu.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

pub const DEFAULT_APPS: &[&str] = &["whatsapp", "zapfast"];

/// Darf nie beendet werden, egal was in der Liste steht.
const PROTECTED: &[&str] = &[
    "focusguard", "explorer", "system", "svchost", "csrss", "wininit", "winlogon", "services", "lsass", "smss", "dwm",
    "taskmgr", "conhost", "fontdrvhost", "sihost", "ctfmon", "runtimebroker", "searchhost", "startmenuexperiencehost",
    "shellexperiencehost", "textinputhost", "securityhealthsystray", "msmpeng", "audiodg", "spoolsv", "registry",
    // macOS
    "focus guard", "finder", "dock", "loginwindow", "windowserver", "systemuiserver", "launchd", "kernel_task",
    "controlcenter", "terminal", "activity monitor", "systemsettings", "system settings",
];

/// "C:\\...\\WhatsApp.exe" / "WhatsApp.exe" / "/Applications/WhatsApp.app" / " WhatsApp " -> "whatsapp".
/// None bei Unsinn oder geschützten Namen.
pub fn normalize_app(raw: &str) -> Option<String> {
    let s = raw.trim().trim_matches('"');
    // "/Applications/X.app/" (Finder-Pfad mit Schrägstrich am Ende); sonst Schrägstrich am Ende = kein Name
    let s = match s.trim_end_matches('/') {
        t if t.to_lowercase().ends_with(".app") => t,
        _ => s,
    };
    let s = s.rsplit(['\\', '/']).next().unwrap_or(s).trim().to_lowercase();
    let s = s.strip_suffix(".exe").or_else(|| s.strip_suffix(".app")).unwrap_or(&s).trim().to_string();
    if s.is_empty() || s.len() > 64 || !s.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ')) {
        return None;
    }
    if PROTECTED.contains(&s.as_str()) {
        return None;
    }
    Some(s)
}

pub fn normalize_apps<S: AsRef<str>>(items: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in items {
        if let Some(a) = normalize_app(i.as_ref()) {
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

/// Prozessname (z.B. "WhatsApp.Root.exe") gegen die Liste. Gibt den passenden Eintrag zurück.
pub fn matches<'a>(process: &str, list: &'a [String]) -> Option<&'a String> {
    let stem = process.to_lowercase();
    let stem = stem.strip_suffix(".exe").unwrap_or(&stem);
    if PROTECTED.contains(&stem) {
        return None;
    }
    list.iter().find(|e| stem == e.as_str() || stem.strip_prefix(e.as_str()).is_some_and(|r| r.starts_with('.')))
}

/// Anzeigename für die Meldung: "whatsapp" -> "WhatsApp", sonst erster Buchstabe groß.
pub fn display_name(entry: &str) -> String {
    match entry {
        "whatsapp" => "WhatsApp".into(),
        "zapfast" => "ZapFast".into(),
        _ => {
            let mut c = entry.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

/// Zugriff auf laufende Prozesse (austauschbar für Tests).
pub trait Procs: Send + 'static {
    /// (pid, exe-Name)
    fn list(&mut self) -> Vec<(u32, String)>;
    fn kill(&mut self, pid: u32) -> bool;
}

pub struct AppGuard {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl AppGuard {
    /// Prüft alle `every`, beendet Treffer und meldet den Anzeigenamen über `tx`.
    pub fn start(list: Vec<String>, mut procs: impl Procs, every: Duration, tx: Sender<String>, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let own = std::process::id();
        let thread = std::thread::spawn(move || {
            while !st.load(Ordering::SeqCst) {
                if !list.is_empty() {
                    let mut hit: Option<String> = None;
                    for (pid, name) in procs.list() {
                        if pid == own || pid <= 4 {
                            continue;
                        }
                        if let Some(e) = matches(&name, &list) {
                            if procs.kill(pid) && hit.is_none() {
                                hit = Some(display_name(e));
                            }
                        }
                    }
                    if let Some(h) = hit {
                        let _ = tx.send(h);
                        wake();
                    }
                }
                let end = std::time::Instant::now() + every;
                while !st.load(Ordering::SeqCst) && std::time::Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        AppGuard { stop, thread: Some(thread) }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for AppGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Echte Prozesse unter Windows; anderswo leer.
pub struct SystemProcs;

#[cfg(windows)]
impl Procs for SystemProcs {
    fn list(&mut self) -> Vec<(u32, String)> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
        };
        let mut out = Vec::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut e).is_ok() {
                loop {
                    let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                    out.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..len])));
                    if Process32NextW(snap, &mut e).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        out
    }

    fn kill(&mut self, pid: u32) -> bool {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) else { return false };
            let ok = TerminateProcess(h, 1).is_ok();
            let _ = CloseHandle(h);
            ok
        }
    }
}

/// Mac: `ps` lesen, mit SIGKILL beenden.
#[cfg(target_os = "macos")]
impl Procs for SystemProcs {
    fn list(&mut self) -> Vec<(u32, String)> {
        crate::macos::processes()
    }
    fn kill(&mut self, pid: u32) -> bool {
        crate::macos::kill(pid)
    }
}

/// Linux (Entwicklung): /proc lesen, mit kill beenden.
#[cfg(not(any(windows, target_os = "macos")))]
impl Procs for SystemProcs {
    fn list(&mut self) -> Vec<(u32, String)> {
        let Ok(rd) = std::fs::read_dir("/proc") else { return Vec::new() };
        rd.filter_map(|e| {
            let e = e.ok()?;
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let name = std::fs::read_to_string(e.path().join("comm")).ok()?;
            Some((pid, name.trim().to_string()))
        })
        .collect()
    }
    fn kill(&mut self, pid: u32) -> bool {
        std::process::Command::new("kill").arg("-9").arg(pid.to_string()).status().is_ok_and(|s| s.success())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn names_are_normalized_and_system_is_protected() {
        assert_eq!(normalize_app(r#""C:\Program Files\WhatsApp\WhatsApp.exe""#).as_deref(), Some("whatsapp"));
        assert_eq!(normalize_app(" ZapFast.EXE ").as_deref(), Some("zapfast"));
        assert_eq!(normalize_app("explorer.exe"), None);
        assert_eq!(normalize_app("/Applications/WhatsApp.app/").as_deref(), Some("whatsapp"));
        assert_eq!(normalize_app("Finder"), None);
        assert_eq!(normalize_app("FocusGuard"), None);
        assert_eq!(normalize_app("rm -rf /"), None);
        assert_eq!(normalize_apps(&["WhatsApp", "whatsapp.exe", "", "Discord"]), ["whatsapp", "discord"]);
    }

    #[test]
    fn matching_is_exact_or_dotted() {
        let l = vec!["whatsapp".to_string(), "zapfast".to_string()];
        assert!(matches("WhatsApp.exe", &l).is_some());
        assert!(matches("WhatsApp.Root.exe", &l).is_some());
        assert!(matches("zapfast.exe", &l).is_some());
        assert!(matches("WhatsAppHelper.exe", &l).is_none());
        assert!(matches("chrome.exe", &l).is_none());
        assert!(matches("explorer.exe", &["explorer".to_string()]).is_none());
        assert_eq!(display_name("whatsapp"), "WhatsApp");
        assert_eq!(display_name("discord"), "Discord");
    }

    struct Fake(Arc<Mutex<Vec<(u32, String)>>>);
    impl Procs for Fake {
        fn list(&mut self) -> Vec<(u32, String)> {
            self.0.lock().unwrap().clone()
        }
        fn kill(&mut self, pid: u32) -> bool {
            let mut v = self.0.lock().unwrap();
            let n = v.len();
            v.retain(|p| p.0 != pid);
            v.len() < n
        }
    }

    #[test]
    fn guard_kills_blocked_apps_and_reports_once_per_round() {
        let procs = Arc::new(Mutex::new(vec![
            (100, "WhatsApp.Root.exe".to_string()),
            (101, "WhatsApp.exe".to_string()),
            (200, "chrome.exe".to_string()),
            (300, "explorer.exe".to_string()),
        ]));
        let (tx, rx) = std::sync::mpsc::channel();
        let mut g = AppGuard::start(vec!["whatsapp".into(), "explorer".into()], Fake(procs.clone()), Duration::from_millis(20), tx, Arc::new(|| {}));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "WhatsApp");
        // App wird neu gestartet: wieder beendet
        procs.lock().unwrap().push((102, "zapfast.exe".into()));
        procs.lock().unwrap().push((103, "WhatsApp.exe".into()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "WhatsApp");
        g.stop();
        let left: Vec<String> = procs.lock().unwrap().iter().map(|p| p.1.clone()).collect();
        assert_eq!(left, ["chrome.exe", "explorer.exe", "zapfast.exe"]);
        assert!(rx.try_recv().is_err());
    }
}
