//! Alarm-Ton: 1-s-Sirene (880/660 Hz) im Speicher, in Dauerschleife über Windows PlaySound.

use std::sync::OnceLock;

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
        w.extend_from_slice(&pcm);
        w
    })
}

#[derive(Default)]
pub struct Alarm {
    pub playing: bool,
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
