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
    "focusguard",
    "explorer",
    "system",
    "svchost",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "smss",
    "dwm",
    "taskmgr",
    "conhost",
    "fontdrvhost",
    "sihost",
    "ctfmon",
    "runtimebroker",
    "searchhost",
    "startmenuexperiencehost",
    "shellexperiencehost",
    "textinputhost",
    "securityhealthsystray",
    "msmpeng",
    "audiodg",
    "spoolsv",
    "registry",
    // macOS
    "focus guard",
    "finder",
    "dock",
    "loginwindow",
    "windowserver",
    "systemuiserver",
    "launchd",
    "kernel_task",
    "controlcenter",
    "terminal",
    "activity monitor",
    "systemsettings",
    "system settings",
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
    let s = s
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(s)
        .trim()
        .to_lowercase();
    let s = s
        .strip_suffix(".exe")
        .or_else(|| s.strip_suffix(".app"))
        .unwrap_or(&s)
        .trim()
        .to_string();
    if s.is_empty()
        || s.len() > 64
        || !s
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
    {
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
    list.iter().find(|e| {
        stem == e.as_str()
            || stem
                .strip_prefix(e.as_str())
                .is_some_and(|r| r.starts_with('.'))
    })
}

/// Anzeigename für die Meldung: "whatsapp" -> "WhatsApp", sonst erster Buchstabe groß.
pub fn display_name(entry: &str) -> String {
    match entry {
        "whatsapp" => "WhatsApp".into(),
        "zapfast" => "ZapFast".into(),
        "spotifast" => "SpotiFast".into(),
        _ => {
            let mut c = entry.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
    }
}

/// Zugriff auf laufende Prozesse (austauschbar für Tests).
pub trait Procs: Send + 'static {
    /// (pid, exe-Name)
    fn list(&mut self) -> Vec<(u32, String)>;
    fn kill(&mut self, pid: u32) -> bool;
    /// Nur Apps mit sichtbarem Fenster (Windows) bzw. normale Programme mit Dock-Symbol (Mac).
    /// Hintergrunddienste (WLAN, Bluetooth, Audio, Treiber) tauchen hier nie auf.
    fn apps(&mut self) -> Vec<(u32, String)> {
        Vec::new()
    }
}

/// Mega-Fokus: Programme, die immer laufen dürfen, auch wenn sie nicht in der Liste stehen.
/// Systemeinstellungen bleiben für WLAN und Bluetooth offen. Store-Apps laufen unter Windows alle im
/// ApplicationFrameHost (auch die Einstellungen): der bleibt, bis Teil 2 sie einzeln schließt.
const MEGA_ALWAYS: &[&str] = &[
    "systemsettings",
    "applicationframehost",
    "lockapp",
    "searchapp",
    "logonui",
    "consent",
    "credentialuibroker",
    "focusguard",
    "focus guard",
    "system settings",
    "systemuiserver",
    "notificationcenter",
    "coreautha",
    "securityagent",
    "universalaccessauthwarn",
    "bluetoothuiserver",
    "wifiagent",
];

/// Laufende Programme mit Fenster (Windows: exe-Name, Mac: App-Name). Für die App-Auswahl.
pub fn running_gui() -> Vec<(u32, String)> {
    #[cfg(windows)]
    {
        win_apps::visible()
    }
    #[cfg(target_os = "macos")]
    {
        crate::macos::gui_apps()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Vec::new()
    }
}

/// Darf diese App im Mega-Fokus laufen?
pub fn mega_allowed(process: &str, allow: &[String]) -> bool {
    let stem = process.to_lowercase();
    let stem = stem.strip_suffix(".exe").unwrap_or(&stem).trim();
    PROTECTED.contains(&stem) || MEGA_ALWAYS.contains(&stem) || matches_any(stem, allow)
}

fn matches_any(stem: &str, list: &[String]) -> bool {
    list.iter().any(|e| {
        stem == e.as_str()
            || stem
                .strip_prefix(e.as_str())
                .is_some_and(|r| r.starts_with('.') || r.starts_with(' '))
    })
}

/// Was die App-Sperre tut.
#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    /// Diese Apps beenden
    Block(Vec<String>),
    /// Mega-Fokus: alle sichtbaren Apps beenden, außer `allow`.
    /// `clean_start`: erste Runde schließt auch die erlaubten (frischer Start, nicht nach Neustart der App).
    /// `watch`: erlaubte Apps, deren Start gemeldet wird (als "+name" über denselben Kanal).
    AllowOnly {
        allow: Vec<String>,
        clean_start: bool,
        watch: Vec<String>,
    },
}

/// Meldung "App gestartet" im Kanal der App-Sperre: "+brave". Namen geschlossener Apps beginnen nie mit "+".
pub const STARTED: char = '+';

pub struct AppGuard {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl AppGuard {
    /// Prüft alle `every`, beendet Treffer und meldet den Anzeigenamen über `tx`.
    pub fn start(
        list: Vec<String>,
        procs: impl Procs,
        every: Duration,
        tx: Sender<String>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self::start_mode(Mode::Block(list), procs, every, tx, wake)
    }

    pub fn start_mode(
        mode: Mode,
        mut procs: impl Procs,
        every: Duration,
        tx: Sender<String>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let own = std::process::id();
        let thread = std::thread::spawn(move || {
            let mut first = true;
            let mut running: Vec<String> = Vec::new();
            while !st.load(Ordering::SeqCst) {
                if let Mode::AllowOnly {
                    allow,
                    clean_start,
                    watch,
                } = &mode
                {
                    let mut hit: Option<String> = None;
                    let apps = procs.apps();
                    let none: Vec<String> = Vec::new();
                    // Frischer Start: in der ersten Runde ist nur das System erlaubt
                    let list = if first && *clean_start { &none } else { allow };
                    let mut now_running: Vec<String> = Vec::new();
                    for (pid, name) in apps {
                        if pid == own || pid <= 4 || mega_allowed(&name, list) {
                            if !first || !*clean_start {
                                let stem = name.to_lowercase();
                                if let Some(w) = watch.iter().find(|w| {
                                    matches_any(
                                        stem.strip_suffix(".exe").unwrap_or(&stem),
                                        std::slice::from_ref(*w),
                                    )
                                }) {
                                    if !now_running.contains(w) {
                                        now_running.push(w.clone());
                                    }
                                }
                            }
                            continue;
                        }
                        if procs.kill(pid) && hit.is_none() {
                            hit = normalize_app(&name).map(|n| display_name(&n));
                        }
                    }
                    // Erste Runde schließt beim Start alles auf einmal: dafür kein "Ätsch"
                    if let (Some(h), false) = (hit, first) {
                        let _ = tx.send(h);
                        wake();
                    }
                    // Neu aufgegangene beobachtete Apps melden (nicht die, die schon beim Start liefen)
                    for w in &now_running {
                        if !running.contains(w) && !first {
                            let _ = tx.send(format!("{STARTED}{w}"));
                            wake();
                        }
                    }
                    running = now_running;
                    first = false;
                } else if let Mode::Block(list) = &mode {
                    if list.is_empty() {
                        // nichts zu tun
                    } else {
                        let mut hit: Option<String> = None;
                        // Prozessliste + Fenster-Apps (Mac: dort stehen die App-Namen, wie sie die App-Auswahl anbietet)
                        let mut all = procs.list();
                        for a in procs.apps() {
                            if !all.iter().any(|(p, _)| *p == a.0) {
                                all.push(a);
                            }
                        }
                        for (pid, name) in all {
                            if pid == own || pid <= 4 {
                                continue;
                            }
                            if let Some(e) = matches(&name, list) {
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
                }
                let end = std::time::Instant::now() + every;
                while !st.load(Ordering::SeqCst) && std::time::Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        AppGuard {
            stop,
            thread: Some(thread),
        }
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
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        let mut out = Vec::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return out;
            };
            let mut e = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut e).is_ok() {
                loop {
                    let len = e
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(e.szExeFile.len());
                    out.push((
                        e.th32ProcessID,
                        String::from_utf16_lossy(&e.szExeFile[..len]),
                    ));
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
            let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
                return false;
            };
            let ok = TerminateProcess(h, 1).is_ok();
            let _ = CloseHandle(h);
            ok
        }
    }

    /// Prozesse mit sichtbarem, normalem Fenster (keine Werkzeug-Fenster, keine versteckten Store-Fenster,
    /// nicht Desktop und Taskleiste).
    fn apps(&mut self) -> Vec<(u32, String)> {
        if cfg!(test) {
            return Vec::new(); // Tests beenden nie echte Programme (die CI läuft auf echtem Windows)
        }
        win_apps::visible()
    }
}

#[cfg(windows)]
mod win_apps {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW,
        GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    const SHELL: &[&str] = &[
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
    ];

    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lp.0 as *mut Vec<u32>) };
        unsafe {
            if !IsWindowVisible(h).as_bool() || GetWindowTextLengthW(h) == 0 {
                return BOOL(1);
            }
            if GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
                return BOOL(1);
            }
            // Werkzeug-Fenster, Overlays (Grafiktreiber, Aufnahme-Tools) und Fenster ohne Fokus sind keine "Apps"
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0
                || ex & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)
                    == (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)
            {
                return BOOL(1);
            }
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_err() || r.right - r.left < 80 || r.bottom - r.top < 50 {
                return BOOL(1);
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4)
                .is_ok()
                && cloaked != 0
            {
                return BOOL(1);
            }
            let mut cls = [0u16; 64];
            let n = GetClassNameW(h, &mut cls) as usize;
            if SHELL.contains(&String::from_utf16_lossy(&cls[..n]).as_str()) {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != 0 && !out.contains(&pid) {
                out.push(pid);
            }
        }
        BOOL(1)
    }

    fn exe_name(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let r = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(h);
            r.ok()?;
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            crate::mega::remember(&full); // Start-Knöpfe im Mega-Fokus finden die App später
            full.rsplit('\\').next().map(str::to_string)
        }
    }

    pub fn visible() -> Vec<(u32, String)> {
        let mut pids: Vec<u32> = Vec::new();
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(&mut pids as *mut Vec<u32> as isize));
        }
        pids.into_iter()
            .filter_map(|p| exe_name(p).map(|n| (p, n)))
            .collect()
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
    fn apps(&mut self) -> Vec<(u32, String)> {
        // Tests beenden nie echte Programme
        if cfg!(test) {
            return Vec::new();
        }
        crate::macos::gui_apps()
    }
}

/// Linux (Entwicklung): /proc lesen, mit kill beenden.
#[cfg(not(any(windows, target_os = "macos")))]
impl Procs for SystemProcs {
    fn list(&mut self) -> Vec<(u32, String)> {
        let Ok(rd) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        rd.filter_map(|e| {
            let e = e.ok()?;
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let name = std::fs::read_to_string(e.path().join("comm")).ok()?;
            Some((pid, name.trim().to_string()))
        })
        .collect()
    }
    fn kill(&mut self, pid: u32) -> bool {
        std::process::Command::new("kill")
            .arg("-9")
            .arg(pid.to_string())
            .status()
            .is_ok_and(|s| s.success())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn names_are_normalized_and_system_is_protected() {
        assert_eq!(
            normalize_app(r#""C:\Program Files\WhatsApp\WhatsApp.exe""#).as_deref(),
            Some("whatsapp")
        );
        assert_eq!(normalize_app(" ZapFast.EXE ").as_deref(), Some("zapfast"));
        assert_eq!(normalize_app("explorer.exe"), None);
        assert_eq!(
            normalize_app("/Applications/WhatsApp.app/").as_deref(),
            Some("whatsapp")
        );
        assert_eq!(normalize_app("Finder"), None);
        assert_eq!(normalize_app("FocusGuard"), None);
        assert_eq!(normalize_app("rm -rf /"), None);
        assert_eq!(
            normalize_apps(&["WhatsApp", "whatsapp.exe", "", "Discord"]),
            ["whatsapp", "discord"]
        );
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
        fn apps(&mut self) -> Vec<(u32, String)> {
            self.0.lock().unwrap().clone()
        }
    }

    #[test]
    fn mega_closes_everything_but_allowed_and_system_apps() {
        let procs = Arc::new(Mutex::new(vec![
            (100, "chrome.exe".to_string()),
            (101, "Claude.exe".to_string()),
            (102, "Spotify.exe".to_string()),
            (103, "explorer.exe".to_string()),
            (104, "SystemSettings.exe".to_string()),
            (105, "Discord".to_string()),
            (106, "Google Chrome Helper".to_string()),
        ]));
        let (tx, rx) = std::sync::mpsc::channel();
        let allow = vec!["claude".to_string(), "spotify".to_string()];
        let mode = Mode::AllowOnly {
            allow,
            clean_start: false,
            watch: vec![],
        };
        let mut g = AppGuard::start_mode(
            mode,
            Fake(procs.clone()),
            Duration::from_millis(20),
            tx,
            Arc::new(|| {}),
        );
        std::thread::sleep(Duration::from_millis(200));
        // Start: alles auf einmal zu, ohne "Ätsch"
        assert!(rx.try_recv().is_err());
        let left: Vec<String> = procs.lock().unwrap().iter().map(|p| p.1.clone()).collect();
        assert_eq!(
            left,
            [
                "Claude.exe",
                "Spotify.exe",
                "explorer.exe",
                "SystemSettings.exe"
            ]
        );
        // später geöffnet: zu, mit Meldung
        procs.lock().unwrap().push((107, "WhatsApp.exe".into()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "WhatsApp");
        g.stop();
    }

    #[test]
    fn mega_clean_start_closes_even_allowed_apps_then_reports_brave_opening() {
        let procs = Arc::new(Mutex::new(vec![
            (100, "Claude.exe".to_string()),
            (101, "brave.exe".to_string()),
            (102, "SystemSettings.exe".to_string()),
            (103, "chrome.exe".to_string()),
        ]));
        let (tx, rx) = std::sync::mpsc::channel();
        let allow = vec!["claude".to_string(), "brave".to_string()];
        let mode = Mode::AllowOnly {
            allow,
            clean_start: true,
            watch: vec!["brave".into()],
        };
        let mut g = AppGuard::start_mode(
            mode,
            Fake(procs.clone()),
            Duration::from_millis(20),
            tx,
            Arc::new(|| {}),
        );
        std::thread::sleep(Duration::from_millis(200));
        let left: Vec<String> = procs.lock().unwrap().iter().map(|p| p.1.clone()).collect();
        assert_eq!(
            left,
            ["SystemSettings.exe"],
            "frischer Start: alles zu außer System"
        );
        assert!(
            rx.try_recv().is_err(),
            "kein Ätsch, keine Start-Meldung beim Aufräumen"
        );
        // Claude öffnen: bleibt, keine Meldung. Brave öffnen: bleibt, Meldung "+brave" (einmal)
        procs.lock().unwrap().push((104, "Claude.exe".into()));
        procs.lock().unwrap().push((105, "brave.exe".into()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "+brave");
        std::thread::sleep(Duration::from_millis(150));
        assert!(rx.try_recv().is_err(), "nur einmal pro Öffnen");
        assert_eq!(procs.lock().unwrap().len(), 3);
        g.stop();
    }

    #[test]
    fn mega_allow_matching() {
        let a = vec!["claude".to_string(), "spotify".to_string()];
        assert!(
            mega_allowed("Claude.exe", &a)
                && mega_allowed("Spotify", &a)
                && mega_allowed("Claude Helper", &a)
        );
        assert!(
            mega_allowed("Finder", &a)
                && mega_allowed("System Settings", &a)
                && mega_allowed("FocusGuard.exe", &a)
        );
        assert!(
            !mega_allowed("chrome.exe", &a)
                && !mega_allowed("ClaudeFake", &a)
                && !mega_allowed("Safari", &a)
        );
        let cut: Vec<String> = crate::config::DEFAULT_MEGA_CUT_APPS
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(
            mega_allowed("Wondershare Filmora.exe", &cut)
                && mega_allowed("Filmora.exe", &cut)
                && mega_allowed("Wondershare NativePush.exe", &cut)
        );
        assert!(
            mega_allowed("spotifast.exe", &cut) && !mega_allowed("Wondershare Filmora.exe", &a)
        );
        assert!(mega_allowed("brave.exe", &cut) && mega_allowed("Brave Browser", &cut));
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
        let mut g = AppGuard::start(
            vec!["whatsapp".into(), "explorer".into()],
            Fake(procs.clone()),
            Duration::from_millis(20),
            tx,
            Arc::new(|| {}),
        );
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
