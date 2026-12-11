//! Alarm-Ton: 1-s-Sirene (880/660 Hz) im Speicher, in Dauerschleife über Windows PlaySound.
//! Fertig-Töne: sechs zur Auswahl, alle hier erzeugt (keine Sound-Dateien in der exe).

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Welcher Ton kommt, wenn der Fokus fertig ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Sound {
    #[default]
    Pling,
    Glocke,
    Gong,
    Marimba,
    Fanfare,
    Wecker,
    Aus,
}

impl Sound {
    pub const ALL: [Sound; 7] = [Sound::Pling, Sound::Glocke, Sound::Gong, Sound::Marimba, Sound::Fanfare, Sound::Wecker, Sound::Aus];
    pub fn name(self) -> &'static str {
        match self {
            Sound::Pling => "Pling",
            Sound::Glocke => "Glocke",
            Sound::Gong => "Gong",
            Sound::Marimba => "Marimba",
            Sound::Fanfare => "Fanfare",
            Sound::Wecker => "Wecker",
            Sound::Aus => "Aus",
        }
    }
    #[cfg_attr(windows, allow(dead_code))] // Windows spielt aus dem Speicher
    fn file(self) -> &'static str {
        match self {
            Sound::Pling => "chime.wav",
            Sound::Glocke => "chime-glocke.wav",
            Sound::Gong => "chime-gong.wav",
            Sound::Marimba => "chime-marimba.wav",
            Sound::Fanfare => "chime-fanfare.wav",
            Sound::Wecker => "chime-wecker.wav",
            Sound::Aus => "",
        }
    }
    /// WAV-Daten. Bei Wiederholung kommt nach jedem Durchgang eine kurze Stille (steckt im Ton selbst).
    pub fn wav(self) -> Option<&'static [u8]> {
        static CACHE: [OnceLock<Vec<u8>>; 6] = [const { OnceLock::new() }; 6];
        let (i, f): (usize, fn() -> Vec<u8>) = match self {
            Sound::Pling => return Some(chime_wav()),
            Sound::Glocke => (0, glocke),
            Sound::Gong => (1, gong),
            Sound::Marimba => (2, marimba),
            Sound::Fanfare => (3, fanfare),
            Sound::Wecker => (4, wecker),
            Sound::Aus => return None,
        };
        Some(CACHE[i].get_or_init(f).as_slice())
    }
}

/// Wie lange der Fertig-Ton läuft. 0 = einmal, `UNTIL_CLICK` = bis das Fertig-Fenster geschlossen wird.
pub const UNTIL_CLICK: u32 = u32::MAX;
pub const DURATIONS: [(u32, &str); 6] = [(0, "Einmal"), (5, "5 s"), (10, "10 s"), (30, "30 s"), (60, "1 Min."), (UNTIL_CLICK, "Bis ich klicke")];

const RATE: u32 = 22050;

/// Tonspur aus Einzeltönen: (Start in s, Frequenz, Lautstärke, Abklingrate, Obertöne [(Faktor, Anteil, extra Abklingen)]).
type Partials<'a> = &'a [(f64, f64, f64)];
fn render(total: f64, notes: &[(f64, f64, f64, f64, Partials)]) -> Vec<u8> {
    let n = (RATE as f64 * total) as usize;
    let mut buf = vec![0f64; n];
    for &(start, f, vol, decay, partials) in notes {
        let s0 = (start * RATE as f64) as usize;
        for (k, v) in buf.iter_mut().enumerate().skip(s0) {
            let t = (k - s0) as f64 / RATE as f64;
            let attack = (t * 400.0).min(1.0); // kein Knacken am Anfang
            let mut x = 0.0;
            for &(mul, amp, extra) in partials {
                x += amp * (-(decay + extra) * t).exp() * (2.0 * PI * f * mul * t).sin();
            }
            *v += vol * attack * x;
        }
    }
    // Ende sanft ausblenden, auf 0,8 der Vollaussteuerung normieren
    let peak = buf.iter().fold(0f64, |m, v| m.max(v.abs())).max(1e-9);
    let fade = (RATE as usize / 20).min(n);
    let mut pcm = Vec::with_capacity(n * 2);
    for (k, v) in buf.iter().enumerate() {
        let tail = if k + fade > n { (n - k) as f64 / fade as f64 } else { 1.0 };
        let y = (v / peak * 0.8 * tail).clamp(-1.0, 1.0);
        pcm.extend_from_slice(&((y * 32767.0) as i16).to_le_bytes());
    }
    wav(RATE, &pcm)
}

/// Kirchenglocken-artig: unharmonische Teiltöne, langes Ausklingen.
fn glocke() -> Vec<u8> {
    const P: Partials = &[(0.5, 0.35, 0.0), (1.0, 1.0, 0.0), (1.19, 0.4, 0.6), (1.5, 0.35, 1.0), (2.0, 0.3, 1.5), (2.74, 0.2, 2.5), (4.07, 0.1, 4.0)];
    render(2.6, &[(0.0, 659.3, 1.0, 1.6, P)])
}

/// Tiefer Gong mit leichter Schwebung.
fn gong() -> Vec<u8> {
    const P: Partials = &[(1.0, 1.0, 0.0), (1.006, 0.6, 0.0), (1.48, 0.45, 0.4), (2.09, 0.3, 0.8), (2.95, 0.15, 1.6), (4.2, 0.08, 2.5)];
    render(3.2, &[(0.0, 130.8, 1.0, 1.0, P)])
}

/// Drei Holzschläge aufwärts (C5 E5 G5) und das hohe C.
fn marimba() -> Vec<u8> {
    const P: Partials = &[(1.0, 1.0, 0.0), (4.0, 0.25, 18.0), (10.0, 0.06, 40.0)];
    render(1.8, &[(0.0, 523.3, 1.0, 6.0, P), (0.16, 659.3, 1.0, 6.0, P), (0.32, 784.0, 1.0, 6.0, P), (0.52, 1046.5, 1.1, 4.0, P)])
}

/// Kurzer Bläser-Tusch: G4 C5 E5 und lang G5.
fn fanfare() -> Vec<u8> {
    // obertonreich wie Blech; langsames Abklingen = gehaltener Ton
    const P: Partials = &[(1.0, 1.0, 0.0), (2.0, 0.55, 0.3), (3.0, 0.35, 0.6), (4.0, 0.2, 1.0), (5.0, 0.12, 1.5)];
    render(
        2.0,
        &[(0.0, 392.0, 0.8, 7.0, P), (0.14, 523.3, 0.8, 7.0, P), (0.28, 659.3, 0.8, 7.0, P), (0.46, 784.0, 1.0, 1.6, P), (0.46, 523.3, 0.5, 1.6, P)],
    )
}

/// Digitaler Wecker: viermal piep, dann kurze Pause.
fn wecker() -> Vec<u8> {
    let n = (RATE as f64 * 1.3) as usize;
    let mut pcm = Vec::with_capacity(n * 2);
    for k in 0..n {
        let t = k as f64 / RATE as f64;
        let slot = t / 0.15;
        let on = slot < 4.0 && slot.fract() < 0.55;
        let local = slot.fract() * 0.15;
        let env = if on { (local * 300.0).min(1.0).min((0.0825 - local) * 300.0).max(0.0) } else { 0.0 };
        // Rechteck-artig (Grundton + ungerade Obertöne), klingt nach Wecker
        let x = (2.0 * PI * 2000.0 * t).sin() + 0.3 * (2.0 * PI * 6000.0 * t).sin();
        let y = 0.55 * env * x;
        pcm.extend_from_slice(&((y.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    wav(RATE, &pcm)
}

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
    /// Fertig-Ton in Schleife bis hierhin (None = kein laufender Fertig-Ton mit Ende)
    chime_until: Option<Instant>,
    /// Fertig-Ton läuft in Schleife (bis Ende oder Klick)
    pub chiming: bool,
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
        self.play_sound(Sound::Pling, 0);
    }

    /// Fertig-Ton: `secs` = 0 einmal, sonst so lange wiederholen (`UNTIL_CLICK`: bis `stop`).
    pub fn play_sound(&mut self, sound: Sound, secs: u32) {
        self.stop();
        let Some(data) = sound.wav() else { return };
        let looped = secs > 0;
        if looped {
            self.playing = true; // damit stop() die Schleife beendet
            self.chiming = true;
            self.chime_until = (secs != UNTIL_CLICK).then(|| Instant::now() + Duration::from_secs(u64::from(secs)));
        }
        #[cfg(windows)]
        unsafe {
            use windows::core::PCWSTR;
            use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY, SND_NODEFAULT};
            let mut flags = SND_MEMORY | SND_ASYNC | SND_NODEFAULT;
            if looped {
                flags |= SND_LOOP;
            }
            let _ = PlaySoundW(PCWSTR(data.as_ptr() as *const u16), None, flags);
        }
        #[cfg(target_os = "macos")]
        self.mac.play(sound.file(), data, looped);
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = (data, sound.file());
    }

    /// Regelmäßig aufrufen: beendet einen Fertig-Ton, dessen Zeit um ist.
    pub fn tick(&mut self) {
        if self.chime_until.is_some_and(|t| Instant::now() >= t) {
            self.stop();
        }
    }

    pub fn stop(&mut self) {
        self.chime_until = None;
        self.chiming = false;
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
    use super::*;

    #[test]
    fn every_finish_sound_is_a_valid_audible_wav() {
        for s in Sound::ALL {
            let Some(w) = s.wav() else {
                assert_eq!(s, Sound::Aus);
                continue;
            };
            assert_eq!(&w[0..4], b"RIFF", "{s:?}");
            assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44, "{s:?}");
            let secs = (w.len() - 44) as f64 / 2.0 / RATE as f64;
            assert!((0.5..=3.5).contains(&secs), "{s:?}: {secs} s");
            let max = w[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap();
            assert!(max > 9000 && max < 32767, "{s:?}: {max}");
            // endet leise (kein Knacken beim Wiederholen)
            let last = i16::from_le_bytes([w[w.len() - 2], w[w.len() - 1]]).unsigned_abs();
            assert!(last < 1500, "{s:?}: {last}");
        }
    }

    #[test]
    fn looping_chime_stops_after_its_time_or_on_stop() {
        let mut a = Alarm::default();
        a.play_sound(Sound::Glocke, 0);
        assert!(!a.chiming, "einmal = keine Schleife");
        a.play_sound(Sound::Glocke, 1);
        assert!(a.chiming && a.playing);
        a.tick();
        assert!(a.chiming, "Zeit noch nicht um");
        std::thread::sleep(Duration::from_millis(1100));
        a.tick();
        assert!(!a.chiming && !a.playing);
        a.play_sound(Sound::Gong, UNTIL_CLICK);
        std::thread::sleep(Duration::from_millis(50));
        a.tick();
        assert!(a.chiming, "bis zum Klick");
        a.stop();
        assert!(!a.chiming);
        a.play_sound(Sound::Aus, 30);
        assert!(!a.chiming, "Aus spielt nichts");
    }

    #[test]
    fn wav_header_is_valid() {
        let w = siren_wav();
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
