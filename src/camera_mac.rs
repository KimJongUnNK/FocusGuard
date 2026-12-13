//! Mac-Kamera über AVFoundation. Die Kamera liefert BGRA-Bilder an einen Delegate auf einer eigenen
//! Dispatch-Queue; der merkt sich nur das jeweils neueste Bild. `read()` holt es ab.
//!
//! Beim ersten Zugriff fragt macOS, ob Focus Guard die Kamera benutzen darf (Text aus Info.plist,
//! NSCameraUsageDescription). Abgelehnt: Systemeinstellungen > Datenschutz & Sicherheit > Kamera.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput,
    AVCaptureOutput, AVCaptureSession, AVCaptureSessionPreset640x480, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaTypeVideo,
};
use objc2_core_media::CMSampleBuffer;
use objc2_core_video::{
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA, CVPixelBufferGetBaseAddress,
    CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString};

use super::{FrameSource, Opener, Rgb};

type Latest = Arc<Mutex<Option<Rgb>>>;

define_class!(
    // Empfängt die Kamerabilder (auf der Kamera-Queue, nicht dem Hauptthread)
    #[unsafe(super(NSObject))]
    #[name = "FocusGuardFrameSink"]
    #[ivars = Latest]
    struct FrameSink;

    unsafe impl NSObjectProtocol for FrameSink {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for FrameSink {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn did_output(
            &self,
            _output: &AVCaptureOutput,
            buffer: &CMSampleBuffer,
            _connection: &AVCaptureConnection,
        ) {
            if let Some(rgb) = unsafe { to_rgb(buffer) } {
                if let Ok(mut l) = self.ivars().lock() {
                    *l = Some(rgb);
                }
            }
        }
    }
);

impl FrameSink {
    fn new(latest: Latest) -> Retained<Self> {
        let this = Self::alloc().set_ivars(latest);
        unsafe { msg_send![super(this), init] }
    }
}

/// BGRA-Pixelpuffer -> RGB (zeilenweise, Zeilenabstand beachten).
unsafe fn to_rgb(buffer: &CMSampleBuffer) -> Option<Rgb> {
    let pb = unsafe { buffer.image_buffer() }?;
    unsafe {
        if CVPixelBufferLockBaseAddress(&pb, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return None;
        }
    }
    let (w, h, stride) = (
        CVPixelBufferGetWidth(&pb),
        CVPixelBufferGetHeight(&pb),
        CVPixelBufferGetBytesPerRow(&pb),
    );
    let base = CVPixelBufferGetBaseAddress(&pb) as *const u8;
    let out = if base.is_null() || w == 0 || h == 0 || stride < w * 4 {
        None
    } else {
        let mut data = vec![0u8; w * h * 3];
        for y in 0..h {
            let row = unsafe { std::slice::from_raw_parts(base.add(y * stride), w * 4) };
            let o = &mut data[y * w * 3..(y + 1) * w * 3];
            for x in 0..w {
                o[x * 3] = row[x * 4 + 2];
                o[x * 3 + 1] = row[x * 4 + 1];
                o[x * 3 + 2] = row[x * 4];
            }
        }
        Some(Rgb { w, h, data })
    };
    unsafe {
        CVPixelBufferUnlockBaseAddress(&pb, CVPixelBufferLockFlags::ReadOnly);
    }
    out
}

pub struct MacCamera {
    session: Retained<AVCaptureSession>,
    // hält Delegate und Ausgabe am Leben, solange die Session läuft
    _sink: Retained<FrameSink>,
    _output: Retained<AVCaptureVideoDataOutput>,
    latest: Latest,
}

// Die AVFoundation-Objekte sind thread-sicher; die Session wird nur von diesem Objekt bedient.
unsafe impl Send for MacCamera {}

impl FrameSource for MacCamera {
    fn read(&mut self) -> Result<Option<Rgb>, String> {
        Ok(self
            .latest
            .lock()
            .map_err(|_| "Kamera: Sperre kaputt".to_string())?
            .take())
    }
}

impl Drop for MacCamera {
    fn drop(&mut self) {
        unsafe { self.session.stopRunning() };
    }
}

const DENIED: &str = "macOS erlaubt Focus Guard die Kamera nicht. Systemeinstellungen > Datenschutz & Sicherheit > Kamera > \
                      Focus Guard einschalten, dann Focus Guard neu starten.";

/// Kamera-Erlaubnis holen. Fragt beim ersten Mal (Systemdialog) und wartet bis zu 60 s auf die Antwort.
fn ensure_access(media: &objc2_av_foundation::AVMediaType) -> Result<(), String> {
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) } {
        AVAuthorizationStatus::Authorized => Ok(()),
        AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted => Err(DENIED.into()),
        _ => {
            let answer: Arc<Mutex<Option<bool>>> = Arc::new(Mutex::new(None));
            let a2 = answer.clone();
            let block = RcBlock::new(move |granted: Bool| {
                if let Ok(mut a) = a2.lock() {
                    *a = Some(granted.as_bool());
                }
            });
            unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &block) };
            let end = Instant::now() + Duration::from_secs(60);
            while Instant::now() < end {
                if let Some(ok) = *answer.lock().map_err(|_| "Kamera: Sperre kaputt")? {
                    return if ok { Ok(()) } else { Err(DENIED.into()) };
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err("Keine Antwort auf die Kamera-Frage von macOS. Nochmal Play drücken.".into())
        }
    }
}

#[allow(deprecated)] // devicesWithMediaType: reicht für "Kamera Nr. X" und läuft auf allen macOS-Versionen
pub fn open(index: u32) -> Result<MacCamera, String> {
    let media = unsafe { AVMediaTypeVideo }.ok_or("AVFoundation: kein Video-Medientyp")?;
    ensure_access(media)?;
    let devices = unsafe { AVCaptureDevice::devicesWithMediaType(media) };
    if devices.count() == 0 {
        return Err("Keine Kamera gefunden. Ist sie angeschlossen? (Ein Mac im zugeklappten Modus hat keine.)".into());
    }
    let device = if (index as usize) < devices.count() {
        devices.objectAtIndex(index as usize)
    } else {
        return Err(format!(
            "Kamera {index} gibt es nicht ({} gefunden). In den Einstellungen eine andere wählen.",
            devices.count()
        ));
    };
    unsafe {
        let session = AVCaptureSession::new();
        if session.canSetSessionPreset(AVCaptureSessionPreset640x480) {
            session.setSessionPreset(AVCaptureSessionPreset640x480);
        }
        let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device).map_err(|e| {
            format!(
                "Kamera lässt sich nicht öffnen (in einer anderen App offen?): {}",
                e.localizedDescription()
            )
        })?;
        if !session.canAddInput(&input) {
            return Err("Kamera lässt sich nicht öffnen (in einer anderen App offen?)".into());
        }
        session.addInput(&input);

        let output = AVCaptureVideoDataOutput::new();
        // BGRA: einfach in RGB umzurechnen, egal was die Kamera intern liefert
        let key: &NSString = std::mem::transmute::<&objc2_core_foundation::CFString, &NSString>(
            kCVPixelBufferPixelFormatTypeKey,
        );
        let fmt = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
        let settings =
            NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[fmt.as_ref() as &AnyObject]);
        output.setVideoSettings(Some(&settings));
        output.setAlwaysDiscardsLateVideoFrames(true);
        let latest: Latest = Arc::new(Mutex::new(None));
        let sink = FrameSink::new(latest.clone());
        let queue = DispatchQueue::new("focusguard.camera", DispatchQueueAttr::SERIAL);
        output.setSampleBufferDelegate_queue(Some(ProtocolObject::from_ref(&*sink)), Some(&queue));
        if !session.canAddOutput(&output) {
            return Err("Kamera liefert kein nutzbares Bildformat.".into());
        }
        session.addOutput(&output);
        session.startRunning();
        Ok(MacCamera {
            session,
            _sink: sink,
            _output: output,
            latest,
        })
    }
}

/// Namen der Kameras ("FaceTime HD-Kamera", "iPhone von …", externe Webcams).
#[allow(deprecated)]
pub fn names() -> Vec<String> {
    let Some(media) = (unsafe { AVMediaTypeVideo }) else {
        return Vec::new();
    };
    let devices = unsafe { AVCaptureDevice::devicesWithMediaType(media) };
    (0..devices.count())
        .map(|i| unsafe { devices.objectAtIndex(i).localizedName() }.to_string())
        .collect()
}

pub fn opener() -> Opener {
    Arc::new(|i| open(i).map(|c| Box::new(c) as Box<dyn FrameSource>))
}
