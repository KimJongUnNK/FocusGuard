//! Alles, was nur unter Windows anders ist. Auf anderen Systemen harmlose Platzhalter.

use std::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Befehl ohne aufblitzendes Konsolenfenster.
pub fn quiet(cmd: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// DNS-Cache leeren, damit die Sperre sofort wirkt.
pub fn flush_dns() {
    if cfg!(windows) {
        let _ = quiet("ipconfig").arg("/flushdns").output();
    }
    #[cfg(target_os = "macos")]
    crate::macos::flush_dns();
}

/// Meldung, die man auch ohne Konsole sieht.
pub fn message_box(text: &str, error: bool) {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND};
        let icon = if error { MB_ICONERROR } else { MB_ICONINFORMATION };
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("Focus Guard"), MB_OK | icon | MB_SETFOREGROUND);
    }
    #[cfg(target_os = "macos")]
    crate::macos::message_box(text, error);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = error;
        eprintln!("{text}");
    }
}

/// Ja/Nein-Frage. Ohne Windows: immer Nein.
pub fn ask(text: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_SETFOREGROUND, MB_YESNO};
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("Focus Guard"), MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND) == IDYES
    }
    #[cfg(target_os = "macos")]
    {
        crate::macos::ask(text)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        eprintln!("{text} (nein)");
        false
    }
}

/// Anzahl der Bildschirme (für die rote Warnung auf jedem).
pub fn monitor_count() -> usize {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
        GetSystemMetrics(SM_CMONITORS).max(1) as usize
    }
    #[cfg(not(windows))]
    1
}

/// Läuft Focus Guard schon? Dann dessen Fenster nach vorn holen.
pub fn focus_existing_window(title: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE};
        if let Ok(h) = FindWindowW(None, &HSTRING::from(title)) {
            if !h.is_invalid() {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
                return true;
            }
        }
        false
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        false
    }
}
