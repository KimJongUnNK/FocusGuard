//! Alarm-Ton: 1-s-Sirene (880/660 Hz) im Speicher, in Dauerschleife über Windows PlaySound.

use std::sync::OnceLock;

/// Fertig-Ton: zwei weiche, aufsteigende Töne (C6, G6), ~0,7 s, leiser als der Alarm.
pub fn chime_wav() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        let rate = 22050u32;
        let n = rate as usize * 7 / 10;
        let mut pcm = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f64 / rate as f64;
            let (f, t0) = if t < 0.25 { (1046.5, 0.0) } else { (1568.0, 0.25) };
            let local = t - t0;
            let env = (local * 200.0).min(1.0) * (-local * 6.0).exp();
            let v = 0.30 * env * (2.0 * std::f64::consts::PI * f * t).sin();
            pcm.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes());
        }
        wav(rate, &pcm)
    })
}

/// Komplette WAV-Datei (PCM 16 bit mono, 22050 Hz).
pub fn siren_wav() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        let rate = 22050u32;
        let mut pcm = Vec::with_capacity(rate as usize * 2);
        for i in 0..rate {
            let f = if (i / (rate / 4)).is_multiple_of(2) { 880.0 } else { 660.0 };
            // weiches Ein-/Ausblenden pro Viertelsekunde: kein Knacken an den Übergängen
            let pos = (i % (rate / 4)) as f64 / (rate / 4) as f64;
            let env = (pos * 40.0).min(1.0).min((1.0 - pos) * 40.0);
            let v = 0.55 * env * (2.0 * std::f64::consts::PI * f * i as f64 / rate as f64).sin();
            pcm.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes());
        }
        wav(rate, &pcm)
    })
}

fn wav(rate: u32, pcm: &[u8]) -> Vec<u8> {
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(pcm);
    w
}

#[derive(Default)]
pub struct Alarm {
    pub playing: bool,
    #[cfg(target_os = "macos")]
    mac: mac::Player,
}

/// Mac: `afplay` spielt die WAV-Datei (folgt der Systemlautstärke, stumm = still). Für die Dauerschleife
/// startet ein Thread afplay immer wieder, bis `stop`.
#[cfg(target_os = "macos")]
mod mac {
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub struct Player {
        run: Arc<AtomicBool>,
        child: Arc<Mutex<Option<Child>>>,
    }

    fn file(name: &str, data: &[u8]) -> Option<std::path::PathBuf> {
        let p = crate::paths::data_dir().join(name);
        if std::fs::metadata(&p).map(|m| m.len() as usize).ok() != Some(data.len()) {
            std::fs::write(&p, data).ok()?;
        }
        Some(p)
    }

    impl Player {
        pub fn play(&mut self, name: &str, data: &'static [u8], looped: bool) {
            self.stop();
            // Tests (und der Build-Rechner ohne Lautsprecher) spielen nichts ab
            if cfg!(test) {
                return;
            }
            let Some(path) = file(name, data) else { return };
            let run = Arc::new(AtomicBool::new(true));
            self.run = run.clone();
            let child = self.child.clone();
            std::thread::spawn(move || {
                while run.load(Ordering::SeqCst) {
                    // eigene Ausgaben nicht erben: afplay soll nie Fenster/Pipes des Aufrufers offen halten
                    let Ok(c) = Command::new("/usr/bin/afplay")
                        .arg(&path)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                    else {
                        return;
                    };
                    if let Ok(mut g) = child.lock() {
                        *g = Some(c);
                    }
                    // warten, bis der Ton durch ist (oder stop() ihn beendet)
                    loop {
                        let done = child
                            .lock()
                            .map(|mut g| g.as_mut().is_none_or(|c| c.try_wait().map(|s| s.is_some()).unwrap_or(true)))
                            .unwrap_or(true);
                        if done {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    if !looped {
                        break;
                    }
                }
            });
        }

        pub fn stop(&mut self) {
            self.run.store(false, Ordering::SeqCst);
            if let Ok(mut g) = self.child.lock() {
                if let Some(mut c) = g.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
        }
    }
}

impl Alarm {
    pub fn start(&mut self) {
        if self.playing {
            return;
        }
        self.playing = true;
        #[cfg(windows)]
        unsafe {
            use windows::core::PCWSTR;
            use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY, SND_NODEFAULT};
            // SND_MEMORY: Zeiger auf die WAV-Daten statt Dateiname. Die Daten leben bis Programmende (static).
            let _ = PlaySoundW(PCWSTR(siren_wav().as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_LOOP | SND_NODEFAULT);
        }
        #[cfg(target_os = "macos")]
        self.mac.play("siren.wav", siren_wav(), true);
    }

    /// Einmaliger Fertig-Ton (nicht in Schleife). Folgt der Windows-Lautstärke, stumm = still.
    pub fn chime(&mut self) {
        self.stop();
        #[cfg(windows)]
        unsafe {
            use windows::core::PCWSTR;
            use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
            let _ = PlaySoundW(PCWSTR(chime_wav().as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
        }
        #[cfg(target_os = "macos")]
        self.mac.play("chime.wav", chime_wav(), false);
    }

    pub fn stop(&mut self) {
        if !self.playing {
            return;
        }
        self.playing = false;
        #[cfg(windows)]
        unsafe {
            use windows::core::PCWSTR;
            use windows::Win32::Media::Audio::{PlaySoundW, SND_PURGE};
            let _ = PlaySoundW(PCWSTR::null(), None, SND_PURGE);
        }
        #[cfg(target_os = "macos")]
        self.mac.stop();
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wav_header_is_valid() {
        let w = super::siren_wav();
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44);
        assert_eq!(w.len(), 44 + 22050 * 2);
        // nicht stumm, nicht übersteuert
        let max = w[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap();
        assert!(max > 15000 && max < 32767, "{max}");
    }
}
