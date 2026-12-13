//! Wachhalten im Mega-Fokus: Laptop und Bildschirm gehen nicht in den Ruhezustand (wie "caffeinate").
//! Windows: SetThreadExecutionState (gilt für den Oberflächen-Thread, der die ganze Zeit lebt).
//! Mac: /usr/bin/caffeinate -dims -w <eigene pid>: endet von selbst, wenn Focus Guard beendet wird oder abstürzt.
//! Den Deckel zuklappen schickt den Laptop trotzdem schlafen (das entscheidet das System).

#[derive(Default)]
pub struct Awake {
    on: bool,
    #[cfg(target_os = "macos")]
    child: Option<std::process::Child>,
}

impl Awake {
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// An/aus. Billig, wenn sich nichts ändert.
    pub fn set(&mut self, on: bool) {
        if on == self.on {
            return;
        }
        self.on = on;
        // Tests (und der Build-Rechner) fassen die Energieeinstellungen nie an
        if !cfg!(test) {
            self.apply(on);
        }
    }

    #[cfg_attr(
        not(any(windows, target_os = "macos")),
        allow(unused_variables, clippy::unused_self)
    )]
    fn apply(&mut self, on: bool) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Power::{
                SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
            };
            let flags = if on {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
            } else {
                ES_CONTINUOUS
            };
            SetThreadExecutionState(flags);
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(mut c) = self.child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            if on {
                self.child = std::process::Command::new("/usr/bin/caffeinate")
                    .args(["-dims", "-w", &std::process::id().to_string()])
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .ok();
            }
        }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn toggles() {
        let mut a = super::Awake::default();
        a.set(true);
        assert!(a.is_on());
        a.set(true);
        a.set(false);
        assert!(!a.is_on());
    }
}
