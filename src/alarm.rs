//! Alarm-Ton: 1-s-Sirene (880/660 Hz) im Speicher, in Dauerschleife über Windows PlaySound.
//! Fertig-Töne: sechs zur Auswahl, alle hier erzeugt (keine Sound-Dateien in der exe), plus ein eigener Ton
//! aus einer Datei (MP3, M4A, WAV, AIFF, FLAC, OGG), der beim Auswählen in WAV umgewandelt wird.

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use std::sync::{Mutex, OnceLock};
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
    /// Eigene Datei (umgewandelt in `eigener-ton.wav` im Datenordner)
    Eigen,
    Aus,
}

impl Sound {
    pub const ALL: [Sound; 8] = [
        Sound::Pling,
        Sound::Glocke,
        Sound::Gong,
        Sound::Marimba,
        Sound::Fanfare,
        Sound::Wecker,
        Sound::Eigen,
        Sound::Aus,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Sound::Pling => "Pling",
            Sound::Glocke => "Glocke",
            Sound::Gong => "Gong",
            Sound::Marimba => "Marimba",
            Sound::Fanfare => "Fanfare",
            Sound::Wecker => "Wecker",
            Sound::Eigen => "Eigener Ton",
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
            Sound::Eigen => CUSTOM_FILE,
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
            Sound::Eigen => return custom_wav(),
            Sound::Aus => return None,
        };
        Some(CACHE[i].get_or_init(f).as_slice())
    }
}

// ---------- Eigener Ton ----------

const CUSTOM_FILE: &str = "eigener-ton.wav";
/// Längster eigener Ton (wird danach abgeschnitten und ausgeblendet)
pub const CUSTOM_MAX_SECS: u32 = 120;

/// Geladener eigener Ton. Bleibt bis Programmende im Speicher (Windows spielt direkt daraus); wird er ersetzt,
/// bleibt der alte liegen, das sind höchstens ein paar MB pro Wechsel.
static CUSTOM: Mutex<Option<&'static [u8]>> = Mutex::new(None);

fn custom_path() -> std::path::PathBuf {
    crate::paths::data_dir().join(CUSTOM_FILE)
}

fn custom_wav() -> Option<&'static [u8]> {
    let mut g = CUSTOM.lock().unwrap_or_else(|p| p.into_inner());
    if g.is_none() {
        let data = std::fs::read(custom_path())
            .ok()
            .filter(|d| d.len() > 44 && &d[0..4] == b"RIFF")?;
        *g = Some(Box::leak(data.into_boxed_slice()));
    }
    *g
}

/// Gibt es einen eigenen Ton?
pub fn has_custom() -> bool {
    custom_wav().is_some()
}

/// Längste Quelldatei, aus der man einen Ausschnitt wählen kann (länger: nur der Anfang)
pub const SOURCE_MAX_SECS: u32 = 10 * 60;
/// Wählbare Längen für den Ausschnitt
pub const CLIP_LENGTHS: [u32; 6] = [5, 10, 20, 30, 60, 120];

/// Gekürzter Ausschnitt eines eigenen Tons wird gewählt: die Datei (mono, Original-Abtastrate) im Speicher.
pub struct ClipSource {
    pub rate: u32,
    pub mono: Vec<i16>,
}

impl ClipSource {
    /// Datei einlesen (MP3, M4A/AAC, WAV, FLAC, OGG), auf Mono gemischt, höchstens 10 Minuten.
    pub fn load(src: &std::path::Path) -> Result<ClipSource, String> {
        let (rate, ch, pcm) = decode_pcm(src, SOURCE_MAX_SECS)?;
        let mono = if ch == 1 {
            pcm
        } else {
            pcm.chunks(ch)
                .map(|f| ((f[0] as i32 + f[1] as i32) / 2) as i16)
                .collect()
        };
        Ok(ClipSource { rate, mono })
    }

    pub fn secs(&self) -> f32 {
        self.mono.len() as f32 / self.rate as f32
    }

    /// Lautstärke-Verlauf für die Anzeige: `n` Werte 0..1
    pub fn peaks(&self, n: usize) -> Vec<f32> {
        let n = n.max(1);
        let per = (self.mono.len() / n).max(1);
        let raw: Vec<f32> = (0..n)
            .map(|i| {
                let a = (i * per).min(self.mono.len());
                let b = ((i + 1) * per).min(self.mono.len());
                // RMS statt Spitze: zeigt, wo die Musik laut ist (Refrain), nicht nur einzelne Knackser
                let sq: f64 = self.mono[a..b]
                    .iter()
                    .map(|&v| (v as f64) * (v as f64))
                    .sum();
                ((sq / (b - a).max(1) as f64).sqrt() / 32768.0) as f32
            })
            .collect();
        let max = raw.iter().cloned().fold(1e-6f32, f32::max);
        raw.iter().map(|v| v / max).collect()
    }

    /// Vorschlag für den Start: wo die Datei über `len` Sekunden am lautesten ist (meist der Refrain).
    pub fn loudest(&self, len: f32) -> f32 {
        let secs = self.secs();
        if secs <= len {
            return 0.0;
        }
        let n = secs.ceil() as usize; // ein Wert pro Sekunde
        let p = self.peaks(n);
        let w = (len.round() as usize).clamp(1, n);
        let mut best = (0usize, f32::MIN);
        for i in 0..=n.saturating_sub(w) {
            let sum: f32 = p[i..i + w].iter().sum();
            if sum > best.1 {
                best = (i, sum);
            }
        }
        self.clamp(best.0 as f32 * secs / n as f32, len).0
    }

    /// Start und Länge auf die Datei begrenzen.
    pub fn clamp(&self, start: f32, len: f32) -> (f32, f32) {
        let len = len.min(self.secs()).max(0.1);
        (start.clamp(0.0, (self.secs() - len).max(0.0)), len)
    }

    /// Ausschnitt als WAV: Anfang kurz eingeblendet, Ende ausgeblendet (kein Knacken, auch in Schleife).
    pub fn clip_wav(&self, start: f32, len: f32) -> Vec<u8> {
        let (start, len) = self.clamp(start, len);
        let a = (start * self.rate as f32) as usize;
        let b = (a + (len * self.rate as f32) as usize).min(self.mono.len());
        let mut pcm = self.mono[a..b].to_vec();
        let fin = (self.rate as usize / 60).min(pcm.len() / 4); // ~15 ms
        let fout = (self.rate as usize * 3 / 10).min(pcm.len() / 3); // 0,3 s
        for (k, v) in pcm[..fin].iter_mut().enumerate() {
            *v = (*v as f32 * k as f32 / fin.max(1) as f32) as i16;
        }
        let n = pcm.len();
        for (k, v) in pcm[n - fout..].iter_mut().enumerate() {
            *v = (*v as f32 * (1.0 - k as f32 / fout.max(1) as f32)) as i16;
        }
        let bytes: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
        wav_spec(self.rate, 1, &bytes)
    }

    /// Ausschnitt als eigenen Fertig-Ton speichern.
    pub fn save(&self, start: f32, len: f32) -> Result<(), String> {
        let wav_bytes = self.clip_wav(start, len);
        crate::paths::write_atomic(&custom_path(), &wav_bytes)
            .map_err(|e| format!("Nicht gespeichert: {e}"))?;
        *CUSTOM.lock().unwrap_or_else(|p| p.into_inner()) =
            Some(Box::leak(wav_bytes.into_boxed_slice()));
        Ok(())
    }

    /// Ausschnitt zum Anhören in eine Vorschau-Datei schreiben.
    pub fn write_preview(&self, start: f32, len: f32) -> Result<std::path::PathBuf, String> {
        let p = crate::paths::data_dir().join("eigener-ton-vorschau.wav");
        std::fs::write(&p, self.clip_wav(start, len)).map_err(|e| e.to_string())?;
        Ok(p)
    }
}

/// Original-Datei des eigenen Tons im Datenordner aufbewahren (damit der Ausschnitt später änderbar bleibt).
pub fn keep_source(src: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("audio")
        .to_lowercase();
    let dst = crate::paths::data_dir().join(format!("eigener-ton-quelle.{ext}"));
    if let Some(old) = source_path() {
        if old != dst {
            let _ = std::fs::remove_file(old);
        }
    }
    std::fs::copy(src, &dst).map_err(|e| format!("Datei nicht kopiert: {e}"))?;
    Ok(dst)
}

/// Aufbewahrte Original-Datei, falls vorhanden.
pub fn source_path() -> Option<std::path::PathBuf> {
    let dir = crate::paths::data_dir();
    std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.file_stem().is_some_and(|s| s == "eigener-ton-quelle") && p.is_file())
}

/// Datei -> WAV (16 Bit, Original-Abtastrate, 1 oder 2 Kanäle), höchstens `max_secs`, Ende sanft ausgeblendet.
pub fn decode_to_wav(src: &std::path::Path, max_secs: u32) -> Result<Vec<u8>, String> {
    let (rate, channels, mut pcm) = decode_pcm(src, max_secs)?;
    // Ende 0,3 s ausblenden (abgeschnitten oder nicht): kein Knacken beim Wiederholen
    let fade = ((rate as usize) * 3 / 10 * channels).min(pcm.len());
    let start = pcm.len() - fade;
    for (k, v) in pcm[start..].iter_mut().enumerate() {
        let g = 1.0 - (k / channels) as f32 / (fade / channels).max(1) as f32;
        *v = (*v as f32 * g) as i16;
    }
    let bytes: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
    Ok(wav_spec(rate, channels as u16, &bytes))
}

/// Datei -> (Abtastrate, Kanäle 1-2, PCM verschachtelt), höchstens `max_secs`.
fn decode_pcm(src: &std::path::Path, max_secs: u32) -> Result<(u32, usize, Vec<i16>), String> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
    use symphonia::core::errors::Error;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    const UNREADABLE: &str =
        "Diese Datei kann Focus Guard nicht abspielen. Geht: MP3, M4A, WAV, AIFF, FLAC, OGG.";
    let file = std::fs::File::open(src).map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = src.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|_| UNREADABLE.to_string())?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or(UNREADABLE)?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| UNREADABLE.to_string())?;
    let (mut rate, mut channels) = (track.codec_params.sample_rate.unwrap_or(0), 0usize);
    let mut pcm: Vec<i16> = Vec::new();
    let mut limit = usize::MAX;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(_) if !pcm.is_empty() => break, // kaputtes Ende: das Gelesene reicht
            Err(_) => return Err(UNREADABLE.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(Error::DecodeError(_)) => continue, // einzelnes kaputtes Paket überspringen
            Err(_) if !pcm.is_empty() => break,
            Err(_) => return Err(UNREADABLE.into()),
        };
        let spec = *decoded.spec();
        let n_in = spec.channels.count().max(1);
        if channels == 0 {
            rate = spec.rate;
            channels = n_in.min(2);
            limit = (rate as usize) * (max_secs as usize) * channels;
        }
        let mut sb = SampleBuffer::<i16>::new(decoded.capacity() as u64, spec);
        sb.copy_interleaved_ref(decoded);
        for frame in sb.samples().chunks(n_in) {
            pcm.extend_from_slice(&frame[..channels.min(frame.len())]);
            if channels == 2 && frame.len() == 1 {
                pcm.push(frame[0]);
            }
        }
        if pcm.len() >= limit {
            pcm.truncate(limit);
            break;
        }
    }
    if channels == 0 || rate == 0 || pcm.len() < (rate as usize / 10) * channels {
        return Err("Die Datei ist leer oder zu kurz.".into());
    }
    Ok((rate, channels, pcm))
}

/// Wie lange der Fertig-Ton läuft. 0 = einmal, `UNTIL_CLICK` = bis das Fertig-Fenster geschlossen wird.
pub const UNTIL_CLICK: u32 = u32::MAX;
pub const DURATIONS: [(u32, &str); 6] = [
    (0, "Einmal"),
    (5, "5 s"),
    (10, "10 s"),
    (30, "30 s"),
    (60, "1 Min."),
    (UNTIL_CLICK, "Bis ich klicke"),
];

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
        let tail = if k + fade > n {
            (n - k) as f64 / fade as f64
        } else {
            1.0
        };
        let y = (v / peak * 0.8 * tail).clamp(-1.0, 1.0);
        pcm.extend_from_slice(&((y * 32767.0) as i16).to_le_bytes());
    }
    wav(RATE, &pcm)
}

/// Kirchenglocken-artig: unharmonische Teiltöne, langes Ausklingen.
fn glocke() -> Vec<u8> {
    const P: Partials = &[
        (0.5, 0.35, 0.0),
        (1.0, 1.0, 0.0),
        (1.19, 0.4, 0.6),
        (1.5, 0.35, 1.0),
        (2.0, 0.3, 1.5),
        (2.74, 0.2, 2.5),
        (4.07, 0.1, 4.0),
    ];
    render(2.6, &[(0.0, 659.3, 1.0, 1.6, P)])
}

/// Tiefer Gong mit leichter Schwebung.
fn gong() -> Vec<u8> {
    const P: Partials = &[
        (1.0, 1.0, 0.0),
        (1.006, 0.6, 0.0),
        (1.48, 0.45, 0.4),
        (2.09, 0.3, 0.8),
        (2.95, 0.15, 1.6),
        (4.2, 0.08, 2.5),
    ];
    render(3.2, &[(0.0, 130.8, 1.0, 1.0, P)])
}

/// Drei Holzschläge aufwärts (C5 E5 G5) und das hohe C.
fn marimba() -> Vec<u8> {
    const P: Partials = &[(1.0, 1.0, 0.0), (4.0, 0.25, 18.0), (10.0, 0.06, 40.0)];
    render(
        1.8,
        &[
            (0.0, 523.3, 1.0, 6.0, P),
            (0.16, 659.3, 1.0, 6.0, P),
            (0.32, 784.0, 1.0, 6.0, P),
            (0.52, 1046.5, 1.1, 4.0, P),
        ],
    )
}

/// Kurzer Bläser-Tusch: G4 C5 E5 und lang G5.
fn fanfare() -> Vec<u8> {
    // obertonreich wie Blech; langsames Abklingen = gehaltener Ton
    const P: Partials = &[
        (1.0, 1.0, 0.0),
        (2.0, 0.55, 0.3),
        (3.0, 0.35, 0.6),
        (4.0, 0.2, 1.0),
        (5.0, 0.12, 1.5),
    ];
    render(
        2.0,
        &[
            (0.0, 392.0, 0.8, 7.0, P),
            (0.14, 523.3, 0.8, 7.0, P),
            (0.28, 659.3, 0.8, 7.0, P),
            (0.46, 784.0, 1.0, 1.6, P),
            (0.46, 523.3, 0.5, 1.6, P),
        ],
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
        let env = if on {
            (local * 300.0)
                .min(1.0)
                .min((0.0825 - local) * 300.0)
                .max(0.0)
        } else {
            0.0
        };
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
            let (f, t0) = if t < 0.25 {
                (1046.5, 0.0)
            } else {
                (1568.0, 0.25)
            };
            let local = t - t0;
            let env = (local * 200.0).min(1.0) * (-local * 6.0).exp();
            let v = 0.30 * env * (2.0 * std::f64::consts::PI * f * t).sin();
            pcm.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes());
        }
        wav(rate, &pcm)
    })
}

/// Spieldauer einer WAV-Datei mit 44-Byte-Kopf (wie `wav_spec` sie schreibt).
fn wav_secs(w: &[u8]) -> f32 {
    if w.len() <= 44 {
        return 0.0;
    }
    let byte_rate = u32::from_le_bytes([w[28], w[29], w[30], w[31]]);
    if byte_rate == 0 {
        return 0.0;
    }
    (w.len() - 44) as f32 / byte_rate as f32
}

/// Komplette WAV-Datei (PCM 16 bit mono, 22050 Hz).
pub fn siren_wav() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        let rate = 22050u32;
        let mut pcm = Vec::with_capacity(rate as usize * 2);
        for i in 0..rate {
            let f = if (i / (rate / 4)).is_multiple_of(2) {
                880.0
            } else {
                660.0
            };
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
    wav_spec(rate, 1, pcm)
}

/// WAV-Datei (PCM 16 Bit) mit beliebiger Abtastrate und Kanalzahl.
fn wav_spec(rate: u32, channels: u16, pcm: &[u8]) -> Vec<u8> {
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&channels.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2 * u32::from(channels)).to_le_bytes()); // Bytes pro Sekunde
    w.extend_from_slice(&(2 * channels).to_le_bytes()); // Bytes pro Abtastzeitpunkt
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
            let Some(path) = file(name, data) else { return };
            self.play_path(path, looped);
        }

        pub fn play_path(&mut self, path: std::path::PathBuf, looped: bool) {
            self.stop();
            // Tests (und der Build-Rechner ohne Lautsprecher) spielen nichts ab
            if cfg!(test) {
                return;
            }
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
                            .map(|mut g| {
                                g.as_mut().is_none_or(|c| {
                                    c.try_wait().map(|s| s.is_some()).unwrap_or(true)
                                })
                            })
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
        if self.playing && !self.chiming {
            return;
        }
        // Ein Fertig-/Hinweiston läuft noch: der Alarm hat Vorrang
        self.stop();
        self.playing = true;
        #[cfg(windows)]
        unsafe {
            use windows::core::PCWSTR;
            use windows::Win32::Media::Audio::{
                PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY, SND_NODEFAULT,
            };
            // SND_MEMORY: Zeiger auf die WAV-Daten statt Dateiname. Die Daten leben bis Programmende (static).
            let _ = PlaySoundW(
                PCWSTR(siren_wav().as_ptr() as *const u16),
                None,
                SND_MEMORY | SND_ASYNC | SND_LOOP | SND_NODEFAULT,
            );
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
        // Eigener Ton gewählt, Datei aber weg: lieber Pling als Stille
        let sound = if sound == Sound::Eigen && sound.wav().is_none() {
            Sound::Pling
        } else {
            sound
        };
        let Some(data) = sound.wav() else { return };
        let looped = secs > 0;
        // Auch einmal abgespielt muss stop() ihn beenden können (eigener Ton bis 2 Min.)
        self.playing = true;
        self.chiming = true;
        self.chime_until = if looped {
            (secs != UNTIL_CLICK).then(|| Instant::now() + Duration::from_secs(u64::from(secs)))
        } else {
            Some(Instant::now() + Duration::from_secs_f32(wav_secs(data) + 0.3))
        };
        #[cfg(windows)]
        unsafe {
            use windows::core::PCWSTR;
            use windows::Win32::Media::Audio::{
                PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY, SND_NODEFAULT,
            };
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

    /// WAV-Datei einmal abspielen (Vorschau beim Wählen des Ausschnitts).
    /// `secs`: Länge der Datei. Danach gilt sie als fertig (`playing` wird false, der Knopf zeigt wieder "Anhören").
    pub fn play_file(&mut self, path: &std::path::Path, secs: f32) {
        self.stop();
        self.playing = true; // damit stop() sie beendet
        self.chiming = true;
        self.chime_until = Some(Instant::now() + Duration::from_secs_f32(secs.max(0.0) + 0.3));
        #[cfg(windows)]
        unsafe {
            use windows::core::HSTRING;
            use windows::Win32::Media::Audio::{
                PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT,
            };
            let _ = PlaySoundW(
                &HSTRING::from(path.as_os_str()),
                None,
                SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
            );
        }
        #[cfg(target_os = "macos")]
        self.mac.play_path(path.to_path_buf(), false);
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = path;
    }

    /// Regelmäßig aufrufen: beendet einen Fertig-Ton, dessen Zeit um ist.
    /// Kurzer Hinweis im gewählten Ton (z.B. Pause vorbei): höchstens `max_secs` lang.
    pub fn hint(&mut self, sound: Sound, max_secs: f32) {
        self.play_sound(sound, 0);
        let cap = Instant::now() + Duration::from_secs_f32(max_secs);
        if let Some(t) = self.chime_until.as_mut() {
            *t = (*t).min(cap);
        }
    }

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
    #[test]
    fn einmal_gespielter_ton_ist_stoppbar_und_alarm_hat_vorrang() {
        let mut a = Alarm::default();
        a.play_sound(Sound::Pling, 0);
        assert!(
            a.playing && a.chiming,
            "auch \"Einmal\" muss stop() erreichen"
        );
        a.stop();
        assert!(!a.playing && !a.chiming);
        // Hinweis läuft, dann Handy: Alarm übernimmt
        a.hint(Sound::Gong, 5.0);
        a.start();
        assert!(a.playing && !a.chiming);
        // Ein-Mal-Ton endet von selbst (tick nach Ablauf)
        let mut b = Alarm::default();
        b.play_sound(Sound::Pling, 0);
        b.chime_until = Some(Instant::now());
        b.tick();
        assert!(!b.playing);
        let w = chime_wav();
        assert!((wav_secs(w) - 0.7).abs() < 0.01);
        assert_eq!(wav_secs(b"zu kurz"), 0.0);
    }

    use super::*;

    #[test]
    fn every_finish_sound_is_a_valid_audible_wav() {
        for s in Sound::ALL {
            if s == Sound::Eigen {
                continue; // hängt von der gewählten Datei ab, eigener Test unten
            }
            let Some(w) = s.wav() else {
                assert_eq!(s, Sound::Aus);
                continue;
            };
            assert_eq!(&w[0..4], b"RIFF", "{s:?}");
            assert_eq!(
                u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize,
                w.len() - 44,
                "{s:?}"
            );
            let secs = (w.len() - 44) as f64 / 2.0 / RATE as f64;
            assert!((0.5..=3.5).contains(&secs), "{s:?}: {secs} s");
            let max = w[44..]
                .chunks(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
                .max()
                .unwrap();
            assert!(max > 9000 && max < 32767, "{s:?}: {max}");
            // endet leise (kein Knacken beim Wiederholen)
            let last = i16::from_le_bytes([w[w.len() - 2], w[w.len() - 1]]).unsigned_abs();
            assert!(last < 1500, "{s:?}: {last}");
        }
    }

    /// Stereo-WAV, 44,1 kHz, `secs` lang (440 Hz links, 660 Hz rechts)
    fn stereo_wav(secs: f32) -> Vec<u8> {
        let rate = 44100u32;
        let n = (rate as f32 * secs) as usize;
        let mut pcm = Vec::with_capacity(n * 4);
        for i in 0..n {
            let t = i as f32 / rate as f32;
            for f in [440.0f32, 660.0] {
                pcm.extend_from_slice(
                    &((0.5 * (2.0 * std::f32::consts::PI * f * t).sin() * 32767.0) as i16)
                        .to_le_bytes(),
                );
            }
        }
        wav_spec(rate, 2, &pcm)
    }

    fn header(w: &[u8]) -> (u16, u32, u32, u16, usize) {
        let u16_at = |o: usize| u16::from_le_bytes([w[o], w[o + 1]]);
        let u32_at = |o: usize| u32::from_le_bytes(w[o..o + 4].try_into().unwrap());
        (
            u16_at(22),
            u32_at(24),
            u32_at(28),
            u16_at(32),
            u32_at(40) as usize,
        )
    }

    #[test]
    fn own_file_is_converted_trimmed_and_faded() {
        let d = crate::testutil::TempDir::new();
        let src = d.path().join("ton.wav");
        std::fs::write(&src, stereo_wav(3.0)).unwrap();
        let w = decode_to_wav(&src, 30).unwrap();
        let (ch, rate, byte_rate, block, data) = header(&w);
        assert_eq!((ch, rate, byte_rate, block), (2, 44100, 44100 * 4, 4));
        assert_eq!(data, 44100 * 3 * 4, "ganze 3 s");
        assert_eq!(data, w.len() - 44);
        // zu lang: auf max_secs gekürzt, Ende ausgeblendet
        std::fs::write(&src, stereo_wav(4.0)).unwrap();
        let w = decode_to_wav(&src, 2).unwrap();
        assert_eq!(header(&w).4, 44100 * 2 * 4);
        let last = i16::from_le_bytes([w[w.len() - 2], w[w.len() - 1]]).unsigned_abs();
        assert!(last < 200, "Ende leise: {last}");
        // Kaputtes / keine Audiodatei
        std::fs::write(&src, b"kein ton").unwrap();
        assert!(decode_to_wav(&src, 30).is_err());
        assert!(decode_to_wav(&d.path().join("fehlt.mp3"), 30).is_err());
        // zu kurz
        std::fs::write(&src, stereo_wav(0.02)).unwrap();
        assert!(decode_to_wav(&src, 30).is_err());
    }

    /// AIFF (Mac-Format): Big-Endian, Abtastrate als 80-Bit-Gleitkommazahl
    fn aiff(rate: u32, secs: f32) -> Vec<u8> {
        let n = (rate as f32 * secs) as u32;
        let mut ssnd = vec![0u8; 8]; // offset + blockSize
        for i in 0..n {
            let v = (0.5
                * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin()
                * 32767.0) as i16;
            ssnd.extend_from_slice(&v.to_be_bytes());
        }
        // 80-Bit extended: Exponent + Mantisse (ganzzahlige Rate)
        let e = 31 - rate.leading_zeros();
        let mut ext = [0u8; 10];
        ext[0..2].copy_from_slice(&((16383 + e) as u16).to_be_bytes());
        ext[2..10].copy_from_slice(&((rate as u64) << (63 - e)).to_be_bytes());
        let mut comm = Vec::new();
        comm.extend_from_slice(&1u16.to_be_bytes()); // Kanäle
        comm.extend_from_slice(&n.to_be_bytes());
        comm.extend_from_slice(&16u16.to_be_bytes());
        comm.extend_from_slice(&ext);
        let mut body = b"AIFF".to_vec();
        for (id, data) in [(b"COMM", comm), (b"SSND", ssnd)] {
            body.extend_from_slice(id);
            body.extend_from_slice(&(data.len() as u32).to_be_bytes());
            body.extend_from_slice(&data);
        }
        let mut f = b"FORM".to_vec();
        f.extend_from_slice(&(body.len() as u32).to_be_bytes());
        f.extend_from_slice(&body);
        f
    }

    #[test]
    fn aiff_from_mac_is_read() {
        let d = crate::testutil::TempDir::new();
        let src = d.path().join("ton.aiff");
        std::fs::write(&src, aiff(44100, 2.0)).unwrap();
        let c = ClipSource::load(&src).unwrap();
        assert_eq!(c.rate, 44100);
        assert!((c.secs() - 2.0).abs() < 0.01, "{}", c.secs());
        assert!(c.mono.iter().map(|v| v.unsigned_abs()).max().unwrap() > 15000);
    }

    #[test]
    fn clip_is_cut_where_chosen_and_faded() {
        let d = crate::testutil::TempDir::new();
        let src = d.path().join("lied.wav");
        std::fs::write(&src, stereo_wav(12.0)).unwrap();
        let c = ClipSource::load(&src).unwrap();
        assert_eq!(c.rate, 44100);
        assert!((c.secs() - 12.0).abs() < 0.01);
        let p = c.peaks(200);
        assert_eq!(p.len(), 200);
        assert!(p.iter().all(|v| (0.0..=1.0).contains(v)) && p.iter().any(|v| *v > 0.99));
        // Ausschnitt 3 s ab 4 s: mono, 3 s lang, Anfang und Ende leise
        let w = c.clip_wav(4.0, 3.0);
        let (ch, rate, _, _, data) = header(&w);
        assert_eq!((ch, rate), (1, 44100));
        assert_eq!(data, 44100 * 3 * 2);
        let first = i16::from_le_bytes([w[44], w[45]]).unsigned_abs();
        let last = i16::from_le_bytes([w[w.len() - 2], w[w.len() - 1]]).unsigned_abs();
        assert!(first < 100 && last < 200, "{first} {last}");
        // über das Ende hinaus: wird zurückgeschoben, Länge bleibt
        assert_eq!(c.clamp(11.0, 5.0), (7.0, 5.0));
        // länger als die Datei: ganze Datei
        assert_eq!(c.clamp(3.0, 30.0), (0.0, 12.0));
    }

    #[test]
    fn looping_chime_stops_after_its_time_or_on_stop() {
        let mut a = Alarm::default();
        a.play_sound(Sound::Glocke, 0);
        assert!(a.chiming && a.playing, "einmal: läuft, stop() beendet ihn");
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
        assert_eq!(
            u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize,
            w.len() - 8
        );
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(
            u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize,
            w.len() - 44
        );
        assert_eq!(w.len(), 44 + 22050 * 2);
        // nicht stumm, nicht übersteuert
        let max = w[44..]
            .chunks(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
            .max()
            .unwrap();
        assert!(max > 15000 && max < 32767, "{max}");
    }
}
