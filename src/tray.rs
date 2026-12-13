//! Symbol im Infobereich der Taskleiste (unten rechts) mit Rechtsklick-Menü.
//! Direkt über die Windows-API, ohne Zusatz-Bibliothek. Auf anderen Systemen gibt es kein Tray.
//!
//! Die Oberfläche legt mit `set` fest, was im Menü steht. Klicks landen als `Event` in einer
//! Warteschlange, die die Oberfläche in jedem Frame mit `poll` abholt.

use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// grau, nicht klickbar (Status oben)
    Header(String),
    /// (Befehl, Text, klickbar)
    Action(u32, String, bool),
    Sep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Linksklick aufs Symbol
    Show,
    /// Menüpunkt gewählt
    Cmd(u32),
    /// Mac: App wurde nach vorne geholt (Klick aufs Dock-Symbol, nochmal geöffnet, Cmd+Tab)
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Activated,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Shared {
    items: Vec<Item>,
    tip: String,
    events: Vec<Event>,
    wake: Option<Wake>,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut g = SHARED.lock().unwrap_or_else(|p| p.into_inner());
    f(g.get_or_insert_with(Shared::default))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn push(ev: Event) {
    let wake = with(|s| {
        s.events.push(ev);
        s.wake.clone()
    });
    if let Some(w) = wake {
        w();
    }
}

pub struct Tray {
    #[cfg(windows)]
    hwnd: windows::Win32::Foundation::HWND,
    #[cfg(target_os = "macos")]
    mac: mac::MacTray,
}

impl Tray {
    /// None, wenn es kein Tray gibt (nicht Windows, oder Explorer verweigert das Symbol).
    pub fn new(wake: Wake) -> Option<Tray> {
        with(|s| s.wake = Some(wake));
        #[cfg(windows)]
        {
            win::create().map(|hwnd| Tray { hwnd })
        }
        #[cfg(target_os = "macos")]
        {
            mac::MacTray::new().map(|mac| Tray { mac })
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        None
    }

    /// Menü und Tooltip setzen. Billig, wenn sich nichts geändert hat.
    pub fn set(&self, tip: &str, items: Vec<Item>) {
        #[cfg(target_os = "macos")]
        self.mac.set(tip, &items);
        let changed_tip = with(|s| {
            s.items = items;
            let changed = s.tip != tip;
            if changed {
                s.tip = tip.to_string();
            }
            changed
        });
        #[cfg(windows)]
        if changed_tip {
            win::update_tip(self.hwnd, tip);
        }
        #[cfg(not(windows))]
        let _ = changed_tip;
    }

    /// Kurze Windows-Benachrichtigung am Symbol (z. B. "läuft im Hintergrund weiter").
    pub fn notify(&self, title: &str, text: &str) {
        #[cfg(windows)]
        win::notify(self.hwnd, title, text);
        #[cfg(target_os = "macos")]
        mac::notify(title, text);
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = (title, text);
    }

    pub fn poll(&self) -> Vec<Event> {
        with(|s| std::mem::take(&mut s.events))
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        #[cfg(windows)]
        win::destroy(self.hwnd);
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD,
        NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, KillTimer, LoadIconW,
        LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
        SetForegroundWindow, SetTimer, TrackPopupMenu, TranslateMessage, HICON, IDI_APPLICATION,
        IMAGE_ICON, LR_DEFAULTCOLOR, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON,
        SM_CYSMICON, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
        WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER,
        WNDCLASSW, WS_OVERLAPPED,
    };

    const CALLBACK: u32 = WM_APP + 1;
    const ID: u32 = 1;
    /// Timer für "Symbol nochmal anlegen", solange die Taskleiste es nicht annimmt (z. B. Autostart vor dem Explorer)
    const RETRY: usize = 1;

    /// Ist das Symbol gerade in der Taskleiste?
    static ADDED: AtomicBool = AtomicBool::new(false);
    /// Einmal geladenes Icon. Früher bei jedem Tooltip-Update neu geladen und nie freigegeben: im Fokus jede
    /// Sekunde ein Windows-Objekt mehr, nach ~2,5 h war das Limit (10.000) voll. Dann fehlte das Tray-Symbol,
    /// Menüs blieben weiß und die Oberfläche fror ein.
    static ICON: AtomicIsize = AtomicIsize::new(0);

    fn taskbar_created() -> u32 {
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }
    }

    fn icon() -> HICON {
        let cached = ICON.load(Ordering::Relaxed);
        if cached != 0 {
            return HICON(cached as *mut _);
        }
        let h = load_icon();
        if !h.is_invalid() {
            // Bei einem Wettlauf gewinnt das erste; ein zweites wäre nur ein einmaliges Objekt, kein Leck pro Sekunde
            let _ = ICON.compare_exchange(0, h.0 as isize, Ordering::Relaxed, Ordering::Relaxed);
        }
        HICON(ICON.load(Ordering::Relaxed) as *mut _)
    }

    fn load_icon() -> HICON {
        unsafe {
            let inst = GetModuleHandleW(None).ok();
            let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
            // Icon 1 = App-Icon aus der exe (build.rs / winresource). PCWSTR(1) ist MAKEINTRESOURCE(1), kein Zeiger.
            #[allow(clippy::manual_dangling_ptr)]
            if let Some(i) = inst {
                if let Ok(h) = LoadImageW(
                    Some(i.into()),
                    PCWSTR(1 as *const u16),
                    IMAGE_ICON,
                    cx,
                    cy,
                    LR_DEFAULTCOLOR,
                ) {
                    return HICON(h.0);
                }
            }
            LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
        }
    }

    pub(super) fn data(hwnd: HWND, tip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CALLBACK,
            hIcon: icon(),
            ..Default::default()
        };
        for (d, c) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
            *d = c;
        }
        nid
    }

    /// Symbol anlegen. Klappt das nicht (Taskleiste noch nicht da), alle 2 s nochmal.
    fn add(hwnd: HWND) -> bool {
        let tip = with(|s| {
            if s.tip.is_empty() {
                "Focus Guard".to_string()
            } else {
                s.tip.clone()
            }
        });
        unsafe {
            let nid = data(hwnd, &tip);
            // Falls noch ein altes Symbol mit derselben ID hängt: erst weg, dann neu
            let mut ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            if !ok {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            }
            ADDED.store(ok, Ordering::SeqCst);
            if ok {
                let _ = KillTimer(Some(hwnd), RETRY);
            } else {
                SetTimer(Some(hwnd), RETRY, 2000, None);
            }
            ok
        }
    }

    #[cfg(test)]
    pub fn added() -> bool {
        ADDED.load(Ordering::SeqCst)
    }

    /// Eigener Thread mit eigener Nachrichtenschleife für das Symbol. Das Rechtsklick-Menü ist modal:
    /// im Oberflächen-Thread hätte es die App angehalten, solange es offen ist (Timer stand still).
    static THREAD: std::sync::Mutex<Option<std::thread::JoinHandle<()>>> =
        std::sync::Mutex::new(None);
    const QUIT: u32 = WM_APP + 2;

    pub fn create() -> Option<HWND> {
        let (tx, rx) = std::sync::mpsc::channel::<Option<isize>>();
        let h = std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || unsafe {
                let Some(hwnd) = create_window() else {
                    let _ = tx.send(None);
                    return;
                };
                let _ = tx.send(Some(hwnd.0 as isize));
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .ok()?;
        let hwnd = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .ok()
            .flatten()?;
        *THREAD.lock().unwrap_or_else(|p| p.into_inner()) = Some(h);
        Some(HWND(hwnd as *mut _))
    }

    fn create_window() -> Option<HWND> {
        unsafe {
            let inst = GetModuleHandleW(None).ok()?;
            let class = w!("FocusGuardTray");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: inst.into(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            // Unsichtbares normales Fenster (kein Nur-Nachrichten-Fenster): bekommt "TaskbarCreated",
            // wenn der Explorer neu startet, und kann das Symbol dann wieder anlegen.
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("Focus Guard Tray"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(inst.into()),
                None,
            )
            .ok()?;
            let _ = taskbar_created();
            let _ = add(hwnd);
            Some(hwnd)
        }
    }

    pub fn update_tip(hwnd: HWND, tip: &str) {
        if !ADDED.load(Ordering::SeqCst) {
            return; // der Timer legt es mit dem aktuellen Tooltip an
        }
        unsafe {
            if !Shell_NotifyIconW(NIM_MODIFY, &data(hwnd, tip)).as_bool() {
                // Symbol ist weg (Explorer abgestürzt, ohne dass "TaskbarCreated" kam): neu anlegen
                let _ = add(hwnd);
            }
        }
    }

    pub fn notify(hwnd: HWND, title: &str, text: &str) {
        if !ADDED.load(Ordering::SeqCst) {
            return;
        }
        let tip = with(|s| s.tip.clone());
        let mut nid = data(hwnd, &tip);
        nid.uFlags |= NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;
        for (d, c) in nid
            .szInfoTitle
            .iter_mut()
            .zip(title.encode_utf16().take(63))
        {
            *d = c;
        }
        for (d, c) in nid.szInfo.iter_mut().zip(text.encode_utf16().take(255)) {
            *d = c;
        }
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    /// Symbol entfernen und den Tray-Thread beenden (Fenster gehört ihm, also dort zerstören).
    pub fn destroy(hwnd: HWND) {
        unsafe {
            let _ = PostMessageW(Some(hwnd), QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(h) = THREAD.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while !h.is_finished() && std::time::Instant::now() < end {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }

    fn remove(hwnd: HWND) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: ID,
                ..Default::default()
            };
            let _ = KillTimer(Some(hwnd), RETRY);
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            ADDED.store(false, Ordering::SeqCst);
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(0);
        }
    }

    fn menu(hwnd: HWND) {
        let items = with(|s| s.items.clone());
        unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            // "&" markiert in Windows-Menüs ein Tastenkürzel: als "&&" anzeigen
            let esc = |t: &str| HSTRING::from(t.replace('&', "&&").as_str());
            for it in &items {
                let _ = match it {
                    Item::Header(t) => AppendMenuW(m, MF_STRING | MF_GRAYED, 0, &esc(t)),
                    Item::Action(id, t, en) => {
                        let flags = if *en {
                            MF_STRING
                        } else {
                            MF_STRING | MF_GRAYED
                        };
                        AppendMenuW(m, flags, *id as usize, &esc(t))
                    }
                    Item::Sep => AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()),
                };
            }
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            // Ohne Vordergrund schließt das Menü nicht beim Klick daneben (bekanntes Windows-Verhalten)
            let _ = SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenu(
                m,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_NONOTIFY,
                pt.x,
                pt.y,
                None,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(m);
            if cmd.0 > 0 {
                push(Event::Cmd(cmd.0 as u32));
            }
        }
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == CALLBACK {
            match lp.0 as u32 {
                WM_LBUTTONUP => push(Event::Show),
                WM_RBUTTONUP | WM_CONTEXTMENU => menu(hwnd),
                _ => {}
            }
            return LRESULT(0);
        }
        if msg == taskbar_created() {
            ADDED.store(false, Ordering::SeqCst);
            let _ = add(hwnd); // Explorer neu gestartet: Symbol wieder anlegen
            return LRESULT(0);
        }
        if msg == QUIT {
            remove(hwnd);
            return LRESULT(0);
        }
        if msg == WM_TIMER && wp.0 == RETRY {
            let _ = add(hwnd);
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }
}

/// Mac: Symbol oben rechts in der Menüleiste (tray-icon/muda). Ein Klick öffnet das Menü (Mac-üblich),
/// neben dem Symbol steht im Fokus die Restzeit.
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::cell::RefCell;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    pub struct MacTray {
        icon: TrayIcon,
        shown: RefCell<(String, Vec<Item>)>,
        // Beobachter "App aktiviert" (muss leben, solange das Symbol lebt)
        _activated: objc2::rc::Retained<
            objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>,
        >,
    }

    /// Versteckt gestartet (Anmeldung) und dann im Dock angeklickt oder nochmal geöffnet: macOS holt nur die
    /// laufende App nach vorne. Das als Event melden, damit das Fenster aufgeht.
    fn observe_activation(
    ) -> objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>
    {
        use objc2_app_kit::NSApplicationDidBecomeActiveNotification;
        use objc2_foundation::{NSNotification, NSNotificationCenter, NSOperationQueue};
        let block =
            block2::RcBlock::new(|_n: std::ptr::NonNull<NSNotification>| push(Event::Activated));
        unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidBecomeActiveNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            )
        }
    }

    /// Schwarz-transparentes Vorlagen-Symbol (Ring + Play-Dreieck); macOS färbt es passend zur Menüleiste.
    fn template_icon() -> Option<Icon> {
        const N: u32 = 44;
        let mut rgba = vec![0u8; (N * N * 4) as usize];
        let c = N as f32 / 2.0;
        for y in 0..N {
            for x in 0..N {
                let (fx, fy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
                let d = (fx * fx + fy * fy).sqrt();
                let ring = (d - 17.0).abs() < 3.5;
                // Dreieck mit Spitze nach rechts
                let tri = fx > -6.0 && fx < 9.0 && fy.abs() < (9.0 - fx) * 0.6;
                if ring || tri {
                    let i = ((y * N + x) * 4) as usize;
                    rgba[i + 3] = 255;
                }
            }
        }
        Icon::from_rgba(rgba, N, N).ok()
    }

    pub fn notify(title: &str, text: &str) {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            esc(text),
            esc(title)
        );
        let _ = std::process::Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(script)
            .spawn();
    }

    impl MacTray {
        pub fn new() -> Option<MacTray> {
            MenuEvent::set_event_handler(Some(|e: MenuEvent| {
                if let Ok(id) = e.id.0.parse::<u32>() {
                    push(Event::Cmd(id));
                }
            }));
            let icon = TrayIconBuilder::new()
                .with_icon(template_icon()?)
                .with_icon_as_template(true)
                .with_menu_on_left_click(true)
                .with_tooltip("Focus Guard")
                .build()
                .ok()?;
            Some(MacTray {
                icon,
                shown: RefCell::new((String::new(), Vec::new())),
                _activated: observe_activation(),
            })
        }

        /// Menü nur neu bauen, wenn sich etwas geändert hat (sonst flackert ein offenes Menü).
        pub fn set(&self, tip: &str, items: &[Item]) {
            let mut shown = self.shown.borrow_mut();
            if shown.1 != items {
                let menu = Menu::new();
                for it in items {
                    let _ = match it {
                        Item::Header(t) => {
                            menu.append(&MenuItem::with_id("0", t.replace('&', "&&"), false, None))
                        }
                        Item::Action(id, t, en) => menu.append(&MenuItem::with_id(
                            id.to_string(),
                            t.replace('&', "&&"),
                            *en,
                            None,
                        )),
                        Item::Sep => menu.append(&PredefinedMenuItem::separator()),
                    };
                }
                self.icon.set_menu(Some(Box::new(menu)));
                shown.1 = items.to_vec();
            }
            if shown.0 != tip {
                let _ = self.icon.set_tooltip(Some(tip));
                // Restzeit direkt neben dem Symbol: "Fokus läuft · noch 23:12" -> "23:12"
                // Kein Fokus: leerer Titel. `None` würde die alte Zeit stehen lassen (tray-icon setzt dann gar nichts).
                let title = tip
                    .rsplit_once("noch ")
                    .map(|(_, t)| t.to_string())
                    .unwrap_or_default();
                self.icon.set_title(Some(title));
                shown.0 = tip.to_string();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_queue_and_wake() {
        // Ohne echtes Symbol (Mac erlaubt es nur im Haupt-Thread, Tests laufen in anderen):
        // nur die Warteschlange, die beide Systeme teilen.
        let woke = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let w2 = woke.clone();
        with(|s| {
            s.wake = Some(Arc::new(move || {
                w2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }))
        });
        push(Event::Cmd(7));
        push(Event::Show);
        assert_eq!(woke.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(
            with(|s| std::mem::take(&mut s.events)),
            vec![Event::Cmd(7), Event::Show]
        );
    }

    /// Regression: jedes Tooltip-Update hat ein Icon geladen und nie freigegeben (nach Stunden: kein
    /// Tray-Symbol, weiße Menüs, eingefrorene Oberfläche). Windows-Objekte dürfen nicht mitwachsen.
    #[cfg(windows)]
    #[test]
    fn tooltip_updates_do_not_leak_windows_objects() {
        use windows::Win32::System::Threading::{
            GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS,
        };
        let count = || unsafe {
            GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS)
                + GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS)
        };
        let hwnd = win::create().expect("Tray-Fenster");
        let _ = win::added();
        for i in 0..20 {
            win::update_tip(hwnd, &format!("warm {i}"));
        }
        let before = count();
        for i in 0..2000 {
            let tip = format!("Focus Guard · noch {}:{:02}", i / 60, i % 60);
            win::update_tip(hwnd, &tip);
            let _ = win::data(hwnd, &tip); // so baut jedes Update seine Daten, auch ohne Taskleiste
        }
        let after = count();
        win::destroy(hwnd);
        assert!(
            after <= before + 5,
            "Windows-Objekte gewachsen: {before} -> {after}"
        );
    }
}
