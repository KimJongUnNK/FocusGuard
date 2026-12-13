//! Uhr unten rechts in der Taskleiste im Fokus ausblenden (Windows), damit man nicht ständig draufschaut.
//!
//! Zwei Wege, weil Windows 10 und 11 die Uhr verschieden zeichnen:
//! * Windows 11 (ab 22H2): die offizielle Einstellung „Uhrzeit und Datum im Infobereich anzeigen“
//!   (HKCU\…\Explorer\Advanced\ShowSystrayDateTimeValueName, 0 = aus). Der Explorer liest sie live.
//! * Windows 10: das Uhr-Fenster der Taskleiste (TrayClockWClass, auf weiteren Bildschirmen ClockButton)
//!   direkt verstecken. Startet der Explorer neu, ist es wieder da: `keep_hidden` versteckt es erneut.
//!
//! Was vorher eingestellt war, steht in `clock.json` im Datenordner. `restore` stellt genau das wieder her,
//! auch nach einem Absturz (beim nächsten Start) und beim Deinstallieren. Ohne die Datei tut `restore` nichts.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Saved {
    /// Registry-Wert vor dem Ausblenden (None = gab es nicht)
    reg: Option<u32>,
    /// Haben wir Uhr-Fenster versteckt (Windows 10)?
    windows: bool,
}

/// Zugriff auf die Taskleiste. Echt nur unter Windows; Tests nehmen eine Attrappe.
trait Taskbar {
    fn reg_get(&self) -> Option<u32>;
    fn reg_set(&self, v: Option<u32>);
    /// Uhr-Fenster verstecken. true, wenn es welche gab.
    fn hide_windows(&self) -> bool;
    fn show_windows(&self);
}

fn state_path() -> PathBuf {
    crate::paths::data_dir().join("clock.json")
}

fn load(p: &Path) -> Option<Saved> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

fn hide_with(tb: &dyn Taskbar, p: &Path) {
    // Schon versteckt (z. B. Fokus läuft nach Neustart weiter): den alten Ursprungswert behalten
    let mut saved = load(p).unwrap_or_else(|| Saved {
        reg: tb.reg_get(),
        windows: false,
    });
    if let Ok(data) = serde_json::to_vec(&saved) {
        // erst merken, dann ändern: so geht der Ursprungswert bei einem Absturz nicht verloren
        let _ = crate::paths::write_atomic(p, &data);
    }
    tb.reg_set(Some(0));
    if tb.hide_windows() && !saved.windows {
        saved.windows = true;
        if let Ok(data) = serde_json::to_vec(&saved) {
            let _ = crate::paths::write_atomic(p, &data);
        }
    }
}

fn restore_with(tb: &dyn Taskbar, p: &Path) {
    let Some(saved) = load(p) else { return };
    tb.reg_set(saved.reg);
    if saved.windows {
        tb.show_windows();
    }
    let _ = std::fs::remove_file(p);
}

fn keep_hidden_with(tb: &dyn Taskbar, p: &Path) {
    if load(p).is_some_and(|s| s.windows) {
        tb.hide_windows();
    }
}

/// Uhr ausblenden (merkt sich, was vorher war).
pub fn hide() {
    if let Some(tb) = real() {
        hide_with(tb.as_ref(), &state_path());
    }
}

/// Uhr wieder so wie vorher. Ohne gemerkten Zustand: nichts.
pub fn restore() {
    if let Some(tb) = real() {
        restore_with(tb.as_ref(), &state_path());
    }
}

/// Im Fokus ab und zu aufrufen: Explorer-Neustart holt die Uhr unter Windows 10 sonst zurück.
pub fn keep_hidden() {
    if let Some(tb) = real() {
        keep_hidden_with(tb.as_ref(), &state_path());
    }
}

/// Gibt es das hier überhaupt? (Menüpunkt nur dann zeigen)
pub fn supported() -> bool {
    cfg!(windows)
}

// Tests fassen die echte Taskleiste nie an (die CI läuft auf echtem Windows)
#[cfg(all(windows, not(test)))]
fn real() -> Option<Box<dyn Taskbar>> {
    Some(Box::new(win::Real))
}
#[cfg(not(all(windows, not(test))))]
fn real() -> Option<Box<dyn Taskbar>> {
    None
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
mod win {
    use super::Taskbar;
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD,
        RRF_RT_REG_DWORD,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, IsWindowVisible, SendMessageTimeoutW, ShowWindow, HWND_BROADCAST,
        SMTO_ABORTIFHUNG, SW_HIDE, SW_SHOW, WM_SETTINGCHANGE,
    };

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    const VALUE: &str = "ShowSystrayDateTimeValueName";

    pub struct Real;

    /// Alle Uhr-Fenster: Haupt-Taskleiste und Taskleisten auf weiteren Bildschirmen.
    fn clocks() -> Vec<HWND> {
        let mut out = Vec::new();
        unsafe {
            if let Ok(tray) = FindWindowExW(None, None, w!("Shell_TrayWnd"), PCWSTR::null()) {
                if let Ok(notify) =
                    FindWindowExW(Some(tray), None, w!("TrayNotifyWnd"), PCWSTR::null())
                {
                    if let Ok(c) =
                        FindWindowExW(Some(notify), None, w!("TrayClockWClass"), PCWSTR::null())
                    {
                        out.push(c);
                    }
                }
            }
            let mut prev: Option<HWND> = None;
            while let Ok(sec) =
                FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), PCWSTR::null())
            {
                if let Ok(c) = FindWindowExW(Some(sec), None, w!("ClockButton"), PCWSTR::null()) {
                    out.push(c);
                }
                prev = Some(sec);
            }
        }
        out
    }

    /// Explorer Bescheid geben, dass sich Taskleisten-Einstellungen geändert haben. Im Hintergrund:
    /// ein hängendes Fenster irgendeiner App darf die Oberfläche nicht aufhalten.
    fn announce() {
        std::thread::spawn(|| unsafe {
            let what = HSTRING::from("TraySettings");
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(what.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                2000,
                None,
            );
        });
    }

    impl Taskbar for Real {
        fn reg_get(&self) -> Option<u32> {
            let mut v = 0u32;
            let mut len = 4u32;
            unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(KEY),
                    &HSTRING::from(VALUE),
                    RRF_RT_REG_DWORD,
                    None,
                    Some(&mut v as *mut u32 as *mut _),
                    Some(&mut len),
                )
                .ok()
                .ok()?;
            }
            Some(v)
        }

        fn reg_set(&self, v: Option<u32>) {
            unsafe {
                let _ = match v {
                    Some(v) => RegSetKeyValueW(
                        HKEY_CURRENT_USER,
                        &HSTRING::from(KEY),
                        &HSTRING::from(VALUE),
                        REG_DWORD.0,
                        Some(&v as *const u32 as *const _),
                        4,
                    ),
                    None => RegDeleteKeyValueW(
                        HKEY_CURRENT_USER,
                        &HSTRING::from(KEY),
                        &HSTRING::from(VALUE),
                    ),
                };
            }
            announce();
        }

        fn hide_windows(&self) -> bool {
            let cs = clocks();
            for c in &cs {
                unsafe {
                    if IsWindowVisible(*c).as_bool() {
                        let _ = ShowWindow(*c, SW_HIDE);
                    }
                }
            }
            !cs.is_empty()
        }

        fn show_windows(&self) {
            for c in clocks() {
                unsafe {
                    let _ = ShowWindow(c, SW_SHOW);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        reg: RefCell<Option<u32>>,
        has_windows: bool,
        windows_hidden: RefCell<bool>,
        hides: RefCell<u32>,
    }
    impl Taskbar for Fake {
        fn reg_get(&self) -> Option<u32> {
            *self.reg.borrow()
        }
        fn reg_set(&self, v: Option<u32>) {
            *self.reg.borrow_mut() = v;
        }
        fn hide_windows(&self) -> bool {
            *self.hides.borrow_mut() += 1;
            if self.has_windows {
                *self.windows_hidden.borrow_mut() = true;
            }
            self.has_windows
        }
        fn show_windows(&self) {
            *self.windows_hidden.borrow_mut() = false;
        }
    }

    fn tmp() -> (crate::testutil::TempDir, PathBuf) {
        let d = crate::testutil::TempDir::new();
        let p = d.path().join("clock.json");
        (d, p)
    }

    #[test]
    fn windows11_setting_is_restored_exactly() {
        let (_d, p) = tmp();
        // Wert gab es nicht: danach wieder weg
        let tb = Fake::default();
        hide_with(&tb, &p);
        assert_eq!(tb.reg_get(), Some(0));
        restore_with(&tb, &p);
        assert_eq!(tb.reg_get(), None);
        assert!(!p.exists());
        // Wert war 1: danach wieder 1
        let tb = Fake {
            reg: RefCell::new(Some(1)),
            ..Default::default()
        };
        hide_with(&tb, &p);
        restore_with(&tb, &p);
        assert_eq!(tb.reg_get(), Some(1));
    }

    #[test]
    fn hiding_twice_keeps_the_original_value() {
        // z. B. Fokus läuft nach einem Absturz weiter und blendet nochmal aus
        let (_d, p) = tmp();
        let tb = Fake {
            reg: RefCell::new(Some(1)),
            ..Default::default()
        };
        hide_with(&tb, &p);
        hide_with(&tb, &p);
        restore_with(&tb, &p);
        assert_eq!(tb.reg_get(), Some(1));
    }

    #[test]
    fn windows10_clock_window_comes_back_and_is_rehidden() {
        let (_d, p) = tmp();
        let tb = Fake {
            has_windows: true,
            ..Default::default()
        };
        hide_with(&tb, &p);
        assert!(*tb.windows_hidden.borrow());
        // Explorer neu gestartet: Uhr wieder sichtbar
        *tb.windows_hidden.borrow_mut() = false;
        keep_hidden_with(&tb, &p);
        assert!(*tb.windows_hidden.borrow());
        restore_with(&tb, &p);
        assert!(!*tb.windows_hidden.borrow());
        // ohne gemerkten Zustand: nichts anfassen
        let before = *tb.hides.borrow();
        keep_hidden_with(&tb, &p);
        restore_with(&tb, &p);
        assert_eq!(*tb.hides.borrow(), before);
    }

    #[test]
    fn restore_without_state_changes_nothing() {
        let (_d, p) = tmp();
        let tb = Fake {
            reg: RefCell::new(Some(0)),
            ..Default::default()
        }; // vom Nutzer selbst ausgeblendet
        restore_with(&tb, &p);
        assert_eq!(tb.reg_get(), Some(0));
    }
}
