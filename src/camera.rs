//! Kamera-Thread: Bilder holen, Handy-in-Hand erkennen, Verstöße melden.
//!
//! Die Bildquelle ist austauschbar (`Opener`): unter Windows Media Foundation, in Tests ein Fake.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::config::Settings;
use crate::detector::{decide, Detector, Rgb, Rule};
use crate::learn::{signature, Memory, Signature};
use crate::tracker::{Event, Tracker};

pub trait FrameSource: Send {
    /// Nächstes Bild. Ok(None) = gerade keins (später nochmal versuchen).
    fn read(&mut self) -> Result<Option<Rgb>, String>;
}

pub type Opener = Arc<dyn Fn(u32) -> Result<Box<dyn FrameSource>, String> + Send + Sync>;
pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, PartialEq)]
pub enum CamEvent {
    /// Handy seit `grace_seconds` in der Hand
    ViolationStart,
    /// Handy weg, Dauer in Sekunden
    ViolationEnd(f64),
    /// Kamera/Modell-Problem im Klartext
    Problem(String),
    /// Kamera wieder da
    Recovered,
}

/// Kurzer Check vor dem Start: geht die Kamera auf und liefert sie ein Bild?
pub fn probe(opener: &Opener, index: u32) -> Result<(), String> {
    let mut src = opener(index)?;
    for _ in 0..30 {
        // manche Kameras brauchen ein paar Bilder zum Warmlaufen
        match src.read() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e),
        }
    }
    Err(NO_PICTURE.into())
}

const NO_PICTURE: &str = "Die Kamera liefert kein Bild. Ist sie abgedeckt oder in einer anderen App offen \
     (Teams, Zoom, Browser)? Sonst in Windows prüfen: Einstellungen > Datenschutz & Sicherheit > Kamera > \
     'Desktop-Apps den Zugriff auf die Kamera erlauben'.";

struct Shared {
    stop: AtomicBool,
    /// "Fehlalarm" gedrückt: die letzten Treffer als harmlos merken
    learn: AtomicBool,
    snooze_until: Mutex<Option<Instant>>,
    reset: AtomicBool,
}

pub struct CameraWorker {
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

impl CameraWorker {
    pub fn start(settings: &Settings, opener: Opener, tx: Sender<CamEvent>, wake: Wake) -> Self {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            learn: AtomicBool::new(false),
            snooze_until: Mutex::new(None),
            reset: AtomicBool::new(false),
        });
        let s = settings.clone();
        let sh = shared.clone();
        let handle = std::thread::Builder::new()
            .name("kamera".into())
            .spawn(move || {
                let send = |e: CamEvent| {
                    let _ = tx.send(e);
                    wake();
                };
                run(&s, &opener, &sh, &send);
            })
            .ok();
        CameraWorker { shared, handle }
    }

    /// Fehlalarm: Erkennung pausiert, laufender Kandidat wird verworfen.
    /// Die letzten Treffer als Fehlalarm lernen (z.B. Hand mit Stift auf Papier).
    pub fn learn_false_alarm(&self) {
        self.shared.learn.store(true, Ordering::SeqCst);
    }

    pub fn snooze(&self, seconds: f64) {
        *self.shared.snooze_until.lock().unwrap() =
            Some(Instant::now() + Duration::from_secs_f64(seconds));
        self.shared.reset.store(true, Ordering::SeqCst);
    }

    /// Stoppt den Thread. Wartet höchstens `wait`, damit die Oberfläche nie hängt.
    pub fn stop(&mut self, wait: Duration) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let end = Instant::now() + wait;
            while !h.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            if h.is_finished() {
                let _ = h.join();
            } // sonst läuft er im Hintergrund zu Ende und meldet sich nicht mehr
        }
    }
}

impl Drop for CameraWorker {
    fn drop(&mut self) {
        self.stop(Duration::from_secs(2));
    }
}

/// Schlafen, das sofort abbricht, wenn die Session endet.
fn nap(sh: &Shared, secs: f64) {
    let end = Instant::now() + Duration::from_secs_f64(secs.max(0.0));
    while !sh.stop.load(Ordering::SeqCst) && Instant::now() < end {
        std::thread::sleep((end - Instant::now()).min(Duration::from_millis(40)));
    }
}

fn run(s: &Settings, opener: &Opener, sh: &Shared, send: &dyn Fn(CamEvent)) {
    let rule = Rule {
        phone_score: s.phone_score,
        phone_score_alone: s.phone_score_alone,
        require_hand: s.require_hand,
        ..Rule::default()
    };
    let mut det = match Detector::new(rule) {
        Ok(d) => d,
        Err(e) => {
            send(CamEvent::Problem(format!(
                "Erkennungsmodell konnte nicht geladen werden: {e:#}"
            )));
            return;
        }
    };
    let t0 = Instant::now();
    let clock = || t0.elapsed().as_secs_f64();
    let mut tracker = Tracker::new(s.grace_seconds as f64, s.clear_seconds as f64);
    let interval = 1.0 / s.fps.clamp(1.0, 15.0) as f64;
    let mut cam: Option<Box<dyn FrameSource>> = None;
    let mut trouble = false;
    let mut empty = 0u32;
    let mut detect_err = 0u32;
    let mut memory = s
        .learned_path
        .clone()
        .map(Memory::load_from)
        .unwrap_or_else(Memory::load);
    // Merkmale der letzten positiven Bilder (für "Fehlalarm" lernen)
    let mut recent: std::collections::VecDeque<Vec<Signature>> = std::collections::VecDeque::new();

    while !sh.stop.load(Ordering::SeqCst) {
        let start = clock();
        let Some(src) = cam.as_mut() else {
            match opener(s.camera_index) {
                Ok(c) => {
                    cam = Some(c);
                    empty = 0;
                    if trouble {
                        trouble = false;
                        send(CamEvent::Recovered);
                    }
                }
                Err(e) => {
                    if !trouble {
                        trouble = true;
                        send(CamEvent::Problem(format!(
                            "{e} Neuer Versuch alle 3 Sekunden."
                        )));
                    }
                    nap(sh, 3.0);
                }
            }
            continue;
        };
        let frame = match src.read() {
            Ok(Some(f)) => {
                empty = 0;
                f
            }
            Ok(None) => {
                empty += 1;
                if empty > 50 {
                    cam = None; // ~5 s nichts: Kamera neu öffnen
                    if !trouble {
                        trouble = true;
                        send(CamEvent::Problem(
                            "Kamerabild ist weg. Neuer Versuch alle 3 Sekunden.".into(),
                        ));
                    }
                } else {
                    nap(sh, 0.1);
                }
                continue;
            }
            Err(e) => {
                cam = None;
                if !trouble {
                    trouble = true;
                    send(CamEvent::Problem(format!(
                        "{e} Neuer Versuch alle 3 Sekunden."
                    )));
                }
                nap(sh, 3.0);
                continue;
            }
        };
        let positive = match det.process(&frame) {
            Ok(f) => {
                detect_err = 0;
                let rule = det.rule;
                let sure: Vec<_> = f
                    .phones
                    .iter()
                    .filter(|p| p.score >= rule.phone_score)
                    .map(|p| (*p, signature(&frame, p)))
                    .collect();
                if f.in_hand {
                    recent.push_back(sure.iter().map(|(_, s)| s.clone()).collect());
                    if recent.len() > 6 {
                        recent.pop_front();
                    }
                }
                if memory.items.is_empty() || !f.in_hand {
                    f.in_hand
                } else {
                    // gelernte Fehlalarme herausnehmen, Rest neu bewerten
                    let kept: Vec<_> = f
                        .phones
                        .iter()
                        .copied()
                        .filter(|p| !sure.iter().any(|(d, s)| d == p && memory.known(s)))
                        .collect();
                    decide(&kept, &f.palms, &rule)
                }
            }
            Err(e) => {
                detect_err += 1;
                if detect_err == 5 {
                    send(CamEvent::Problem(format!("Bilderkennung hakt: {e:#}")));
                }
                false
            }
        };
        let now = clock();
        if sh.reset.swap(false, Ordering::SeqCst) {
            tracker.reset();
        }
        if sh.learn.swap(false, Ordering::SeqCst) {
            let sigs: Vec<Signature> = recent.drain(..).flatten().collect();
            if !sigs.is_empty() {
                let _ = memory.add(sigs);
            }
        }
        let snoozed = sh
            .snooze_until
            .lock()
            .unwrap()
            .is_some_and(|t| Instant::now() < t);
        if !snoozed {
            match tracker.update(positive, now) {
                Some(Event::Start) => send(CamEvent::ViolationStart),
                Some(Event::End(d)) => send(CamEvent::ViolationEnd(d)),
                None => {}
            }
        }
        nap(sh, interval - (clock() - start));
    }
    if let Some(Event::End(d)) = tracker.flush() {
        send(CamEvent::ViolationEnd(d));
    }
}

/// Windows-Kamera über Media Foundation. Der Source Reader wandelt jedes Kameraformat
/// (YUY2, NV12, MJPEG ...) in RGB32 um.
#[cfg(windows)]
pub mod mf {
    use super::{FrameSource, Opener, Rgb};
    use std::sync::Arc;
    use windows::core::Interface;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

    pub fn opener() -> Opener {
        Arc::new(|i| open(i).map(|c| Box::new(c) as Box<dyn FrameSource>))
    }

    /// Namen aller Kameras, in der Reihenfolge der Indizes.
    pub fn names() -> Vec<String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
                return Vec::new();
            }
            let mut attrs: Option<IMFAttributes> = None;
            if MFCreateAttributes(&mut attrs, 1).is_err() {
                return Vec::new();
            }
            let Some(attrs) = attrs else {
                return Vec::new();
            };
            if attrs
                .SetGUID(
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                )
                .is_err()
            {
                return Vec::new();
            }
            let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;
            if MFEnumDeviceSources(&attrs, &mut list, &mut count).is_err() || list.is_null() {
                return Vec::new();
            }
            let mut out = Vec::new();
            for i in 0..count as usize {
                let name = (*list.add(i)).take().and_then(|a| {
                    let mut p = windows::core::PWSTR::null();
                    let mut len = 0u32;
                    a.GetAllocatedString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut p, &mut len)
                        .ok()?;
                    let s = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as _));
                    s
                });
                out.push(name.unwrap_or_else(|| format!("Kamera {}", i + 1)));
            }
            CoTaskMemFree(Some(list as _));
            out
        }
    }

    pub struct MfCamera {
        reader: IMFSourceReader,
        source: IMFMediaSource,
        w: usize,
        h: usize,
        stride: isize,
    }
    // COM-Objekte im MTA: dürfen den Thread wechseln
    unsafe impl Send for MfCamera {}

    fn hr_text(e: &windows::core::Error) -> String {
        match e.code().0 as u32 {
            0x8007_0005 => "Windows verweigert den Kamerazugriff. Einstellungen > Datenschutz & Sicherheit > Kamera > \
                 'Desktop-Apps den Zugriff auf die Kamera erlauben' einschalten."
                .into(),
            0xC00D_3704 | 0x8007_00AA => "Die Kamera ist in einer anderen App offen (Teams, Zoom, Browser?).".into(),
            _ => format!("Kamerafehler: {e}"),
        }
    }

    pub fn open(index: u32) -> Result<MfCamera, String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| hr_text(&e))?;
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 1).map_err(|e| hr_text(&e))?;
            let attrs = attrs.ok_or("Kamera: keine Attribute")?;
            attrs
                .SetGUID(
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                )
                .map_err(|e| hr_text(&e))?;
            let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;
            MFEnumDeviceSources(&attrs, &mut list, &mut count).map_err(|e| hr_text(&e))?;
            let devices: Vec<Option<IMFActivate>> = if list.is_null() {
                vec![]
            } else {
                (0..count as usize).map(|i| (*list.add(i)).take()).collect()
            };
            if !list.is_null() {
                CoTaskMemFree(Some(list as _));
            }
            if devices.is_empty() {
                return Err(
                    "Keine Kamera gefunden. Ist sie angeschlossen und in Windows aktiviert?".into(),
                );
            }
            let Some(Some(act)) = devices.get(index as usize).cloned() else {
                return Err(format!(
                    "Kamera {index} gibt es nicht ({count} gefunden). In den Einstellungen eine andere wählen."
                ));
            };
            drop(devices);
            let source: IMFMediaSource = act.ActivateObject().map_err(|e| hr_text(&e))?;
            let mut last = String::new();
            // erst einfache Umwandlung, dann die erweiterte: eine davon kann jede Kamera
            for key in [
                MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
                MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
            ] {
                match reader_for(&source, key) {
                    Ok(cam) => return Ok(cam),
                    Err(e) => last = e,
                }
            }
            let _ = source.Shutdown();
            Err(last)
        }
    }

    unsafe fn reader_for(
        source: &IMFMediaSource,
        key: windows::core::GUID,
    ) -> Result<MfCamera, String> {
        unsafe {
            let mut ra: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut ra, 1).map_err(|e| hr_text(&e))?;
            let ra = ra.ok_or("Kamera: keine Attribute")?;
            ra.SetUINT32(&key, 1).map_err(|e| hr_text(&e))?;
            let reader =
                MFCreateSourceReaderFromMediaSource(source, &ra).map_err(|e| hr_text(&e))?;
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let mt = MFCreateMediaType().map_err(|e| hr_text(&e))?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| hr_text(&e))?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(|e| hr_text(&e))?;
            reader
                .SetCurrentMediaType(stream, None, &mt)
                .map_err(|e| format!("Kameraformat nicht nutzbar: {e}"))?;
            let cur = reader
                .GetCurrentMediaType(stream)
                .map_err(|e| hr_text(&e))?;
            let size = cur.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|e| hr_text(&e))?;
            let (w, h) = ((size >> 32) as usize, (size & 0xffff_ffff) as usize);
            if w == 0 || h == 0 {
                return Err("Kamera meldet keine Bildgröße.".into());
            }
            // RGB ohne Angabe ist in Media Foundation von unten nach oben gespeichert
            let stride = match cur.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                Ok(v) => v as i32 as isize,
                Err(_) => -((w * 4) as isize),
            };
            Ok(MfCamera {
                reader,
                source: source.clone(),
                w,
                h,
                stride,
            })
        }
    }

    impl FrameSource for MfCamera {
        fn read(&mut self) -> Result<Option<Rgb>, String> {
            unsafe {
                let mut flags = 0u32;
                let mut sample: Option<IMFSample> = None;
                self.reader
                    .ReadSample(
                        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                        0,
                        None,
                        Some(&mut flags),
                        None,
                        Some(&mut sample),
                    )
                    .map_err(|e| hr_text(&e))?;
                if flags
                    & (MF_SOURCE_READERF_ERROR.0 as u32 | MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)
                    != 0
                {
                    return Err("Kamerabild ist weg.".into());
                }
                let Some(sample) = sample else {
                    return Ok(None);
                };
                let buf = sample
                    .ConvertToContiguousBuffer()
                    .map_err(|e| hr_text(&e))?;
                let (w, h) = (self.w, self.h);
                let mut out = vec![0u8; w * h * 3];
                if let Ok(b2) = buf.cast::<IMF2DBuffer>() {
                    let mut p: *mut u8 = std::ptr::null_mut();
                    let mut pitch = 0i32;
                    b2.Lock2D(&mut p, &mut pitch).map_err(|e| hr_text(&e))?;
                    copy_bgra(p, pitch as isize, w, h, &mut out);
                    let _ = b2.Unlock2D();
                } else {
                    let mut p: *mut u8 = std::ptr::null_mut();
                    let mut len = 0u32;
                    buf.Lock(&mut p, None, Some(&mut len))
                        .map_err(|e| hr_text(&e))?;
                    if (len as usize) < w * h * 4 {
                        let _ = buf.Unlock();
                        return Ok(None);
                    }
                    let first = if self.stride < 0 {
                        p.add((h - 1) * w * 4)
                    } else {
                        p
                    };
                    copy_bgra(first, self.stride, w, h, &mut out);
                    let _ = buf.Unlock();
                }
                Ok(Some(Rgb { w, h, data: out }))
            }
        }
    }

    /// BGRA-Zeilen (beliebiger Abstand, auch negativ) nach RGB.
    unsafe fn copy_bgra(first: *const u8, pitch: isize, w: usize, h: usize, out: &mut [u8]) {
        for y in 0..h {
            let row =
                unsafe { std::slice::from_raw_parts(first.offset(y as isize * pitch), w * 4) };
            let o = &mut out[y * w * 3..(y + 1) * w * 3];
            for x in 0..w {
                o[x * 3] = row[x * 4 + 2];
                o[x * 3 + 1] = row[x * 4 + 1];
                o[x * 3 + 2] = row[x * 4];
            }
        }
    }

    impl Drop for MfCamera {
        fn drop(&mut self) {
            unsafe {
                let _ = self.source.Shutdown();
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[path = "camera_mac.rs"]
pub mod avf;

/// Namen der angeschlossenen Kameras (Index = Position). Leer, wenn keine oder unbekannt.
pub fn camera_names() -> Vec<String> {
    #[cfg(debug_assertions)]
    if std::env::var_os("FOCUSGUARD_FAKE_CAMERA").is_some() {
        return vec![
            "Testbild (Entwickler)".into(),
            "Zweite Testkamera mit sehr langem Namen".into(),
        ];
    }
    #[cfg(windows)]
    {
        mf::names()
    }
    #[cfg(target_os = "macos")]
    {
        avf::names()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Vec::new()
    }
}

/// Bildquelle für das aktuelle System.
pub fn system_opener() -> Opener {
    // Nur Entwickler-Build: Foto statt Kamera (FOCUSGUARD_FAKE_CAMERA=bild.jpg)
    #[cfg(debug_assertions)]
    if let Ok(p) = std::env::var("FOCUSGUARD_FAKE_CAMERA") {
        struct Still(Rgb);
        impl FrameSource for Still {
            fn read(&mut self) -> Result<Option<Rgb>, String> {
                std::thread::sleep(Duration::from_millis(30));
                Ok(Some(self.0.clone()))
            }
        }
        return Arc::new(move |_| {
            let img = std::fs::read(&p).map_err(|e| e.to_string())?;
            let rgb = crate::detector::load_rgb(&img).map_err(|e| e.to_string())?;
            Ok(Box::new(Still(rgb)) as Box<dyn FrameSource>)
        });
    }
    #[cfg(windows)]
    {
        mf::opener()
    }
    #[cfg(target_os = "macos")]
    {
        avf::opener()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Arc::new(|_| Err("Kamera gibt es nur unter Windows und macOS.".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Liefert Bilder aus einer Liste (true = Foto mit Handy in der Hand).
    struct Fake {
        frames: Arc<Mutex<std::collections::VecDeque<Option<bool>>>>,
        phone: Rgb,
        empty: Rgb,
    }
    impl FrameSource for Fake {
        fn read(&mut self) -> Result<Option<Rgb>, String> {
            match self.frames.lock().unwrap().pop_front() {
                Some(Some(true)) => Ok(Some(self.phone.clone())),
                Some(Some(false)) | None => Ok(Some(self.empty.clone())),
                Some(None) => Err("Kamera weg".into()),
            }
        }
    }

    fn photo() -> Option<Rgb> {
        let p = std::env::var("FG_PHOTO").ok()?;
        crate::detector::load_rgb(&std::fs::read(p).ok()?).ok()
    }

    #[test]
    fn probe_reports_open_errors() {
        let bad: Opener = Arc::new(|_| Err("Keine Kamera gefunden.".to_string()));
        assert_eq!(probe(&bad, 0).unwrap_err(), "Keine Kamera gefunden.");
    }

    #[test]
    fn worker_reports_camera_loss_and_recovery_and_stops_fast() {
        let opens = Arc::new(Mutex::new(0));
        let o2 = opens.clone();
        let opener: Opener = Arc::new(move |_| {
            let mut n = o2.lock().unwrap();
            *n += 1;
            if *n == 1 {
                return Err("Kamera 0 gibt es nicht.".into());
            }
            let frames = Arc::new(Mutex::new(std::collections::VecDeque::from(vec![
                Some(
                    false
                );
                3
            ])));
            Ok(Box::new(Fake {
                frames,
                phone: Rgb {
                    w: 8,
                    h: 8,
                    data: vec![0; 192],
                },
                empty: Rgb {
                    w: 8,
                    h: 8,
                    data: vec![0; 192],
                },
            }) as Box<dyn FrameSource>)
        });
        let (tx, rx) = mpsc::channel();
        let s = Settings {
            fps: 15.0,
            ..Settings::default()
        };
        let mut w = CameraWorker::start(&s, opener, tx, Arc::new(|| {}));
        let first = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(
            matches!(first, CamEvent::Problem(ref m) if m.contains("gibt es nicht")),
            "{first:?}"
        );
        let second = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(second, CamEvent::Recovered);
        // Vertrag: stop blockiert nie länger als die Wartezeit (eine laufende Erkennung kann auf einem
        // langsamen Build-Rechner selbst Sekunden dauern; danach endet der Thread im Hintergrund).
        let t = Instant::now();
        w.stop(Duration::from_secs(3));
        assert!(
            t.elapsed() < Duration::from_millis(3500),
            "stop darf nicht länger als die Wartezeit blockieren"
        );
    }

    #[test]
    fn worker_alarms_on_real_phone_photo() {
        // Läuft nur mit lokalem Testfoto (FG_PHOTO=Foto mit Handy in der Hand), Fotos sind nicht im Repo.
        let Some(phone) = photo() else { return };
        let empty = Rgb {
            w: phone.w,
            h: phone.h,
            data: vec![40; phone.data.len()],
        };
        let mut seq = vec![Some(true); 40];
        seq.extend(vec![Some(false); 40]);
        let frames = Arc::new(Mutex::new(std::collections::VecDeque::from(seq)));
        let (p, e) = (phone.clone(), empty.clone());
        let opener: Opener = Arc::new(move |_| {
            Ok(Box::new(Fake {
                frames: frames.clone(),
                phone: p.clone(),
                empty: e.clone(),
            }) as Box<dyn FrameSource>)
        });
        let (tx, rx) = mpsc::channel();
        let s = Settings {
            fps: 10.0,
            grace_seconds: 1.0,
            clear_seconds: 1.0,
            ..Settings::default()
        };
        let mut w = CameraWorker::start(&s, opener, tx, Arc::new(|| {}));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(60)).unwrap(),
            CamEvent::ViolationStart
        );
        match rx.recv_timeout(Duration::from_secs(60)).unwrap() {
            CamEvent::ViolationEnd(d) => assert!(d >= 1.0, "{d}"),
            other => panic!("{other:?}"),
        }
        w.stop(Duration::from_secs(3));
    }

    #[test]
    fn false_alarm_is_learned_and_stays_quiet() {
        // Läuft nur mit lokalem Testfoto (FG_PHOTO). Das Foto zählt erst als Handy, nach "Fehlalarm" nicht mehr.
        let Some(phone) = photo() else { return };
        let dir = crate::testutil::TempDir::new();
        let learned = dir.path().join("learned.json");
        let frames = Arc::new(Mutex::new(std::collections::VecDeque::from(vec![
            Some(true);
            400
        ])));
        let (p, e) = (phone.clone(), phone.clone());
        let f2 = frames.clone();
        let opener: Opener = Arc::new(move |_| {
            Ok(Box::new(Fake {
                frames: f2.clone(),
                phone: p.clone(),
                empty: e.clone(),
            }) as Box<dyn FrameSource>)
        });
        let (tx, rx) = mpsc::channel();
        let s = Settings {
            fps: 10.0,
            grace_seconds: 1.0,
            clear_seconds: 1.0,
            learned_path: Some(learned.clone()),
            ..Settings::default()
        };
        let mut w = CameraWorker::start(&s, opener.clone(), tx, Arc::new(|| {}));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(60)).unwrap(),
            CamEvent::ViolationStart
        );
        w.learn_false_alarm();
        w.snooze(0.5);
        // gleiche Szene geht weiter: kein neuer Alarm
        assert!(
            rx.recv_timeout(Duration::from_secs(8)).is_err(),
            "gelernter Fehlalarm darf nicht wieder alarmieren"
        );
        w.stop(Duration::from_secs(3));
        assert!(learned.exists());
        // auch nach Neustart (neuer Worker liest learned.json)
        let (tx2, rx2) = mpsc::channel();
        let mut w2 = CameraWorker::start(&s, opener, tx2, Arc::new(|| {}));
        assert!(rx2.recv_timeout(Duration::from_secs(8)).is_err());
        w2.stop(Duration::from_secs(3));
    }
}
