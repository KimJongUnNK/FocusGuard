//! Hauptfenster: ein runder Play-Knopf. Darunter die Dauer. Sonst nichts.

pub mod dialogs;
pub mod draw;
pub mod theme;
pub mod widgets;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Rect, RichText, Sense, Stroke, Ui,
};

use crate::controller::{Controller, Notice};
use crate::timefmt::*;
use dialogs::{Emergency, HttpsState, Outcome, Sites, SitesAction};
use theme::*;

enum Dialog {
    Message {
        title: String,
        text: String,
        error: bool,
    },
    HttpsConsent {
        then_start: Option<u32>,
    },
    Sites(Sites),
    Emergency(Emergency),
    Stats(Box<crate::stats::Overview>),
    Camera {
        names: Vec<String>,
        sel: u32,
        on: bool,
    },
    Sound {
        sound: crate::alarm::Sound,
        secs: u32,
        clip: Option<dialogs::ClipEditor>,
    },
    MegaConfirm(u32),
    MegaApps(dialogs::MegaApps),
}

struct Toast {
    title: String,
    text: String,
    since: Instant,
}

pub struct FocusApp {
    ctl: Controller,
    minutes: u32,
    time_text: String,
    time_editing: bool,
    dialogs: VecDeque<Dialog>,
    toasts: VecDeque<Toast>,
    monitors: usize,
    scroll_acc: f32,
    swallow_keys: bool,
    was_violating: bool,
    https_supported: bool,
    update: crate::update::Shared,
    finished_shown: bool,
    /// Mega-Fokus-Ansicht (Vollbild) aktiv; wann zuletzt geprüft, ob jemand sie weggeklickt hat
    mega_shown: bool,
    mega_check: Instant,
    /// Programmstart (Mac: Aktivierung beim Start nicht als "Fenster zeigen" werten)
    launched: Instant,
    update_manual: bool,
    /// Update installiert: Schließen ist erlaubt, auch mitten im Fokus (die neue Version macht weiter)
    updating: bool,
    /// Symbol unten rechts in der Taskleiste (nur Windows)
    tray: Option<crate::tray::Tray>,
    /// Fenster ist ins Tray versteckt
    hidden: bool,
    /// "Beenden" im Tray gewählt
    quitting: bool,
    tray_hint_shown: bool,
    /// Kameranamen (für den Chip oben links), beim Start und beim Öffnen der Auswahl gelesen
    camera_names: Vec<String>,
    /// Mit dem Computer gestartet: Fenster gleich ins Tray (nur wenn es ein Tray gibt)
    start_hidden: bool,
}

// Befehle im Tray-Menü
const T_SHOW: u32 = 1;
const T_START: u32 = 2;
const T_PAUSE: u32 = 3;
const T_STATS: u32 = 4;
const T_SITES: u32 = 5;
const T_UPDATE: u32 = 6;
const T_QUIT: u32 = 7;
const T_PROFILE: u32 = 9;
const T_AUTOSTART: u32 = 10;
const T_CAMERA: u32 = 11;
const T_CLOCK: u32 = 12;
const T_SOUND: u32 = 13;
#[cfg(target_os = "macos")]
const T_UNINSTALL: u32 = 8;

impl FocusApp {
    pub fn new(cc: &eframe::CreationContext<'_>, ctl: Controller, monitors: usize) -> Self {
        let mut app = Self::create(&cc.egui_ctx, ctl, monitors);
        app.camera_names = crate::camera::camera_names();
        app.start_hidden = std::env::args().any(|a| a == "--autostart");
        // Mac: Anmelde-Eintrag auf den neuesten Stand (öffnet im Hintergrund, ohne Fenster-Fokus)
        #[cfg(target_os = "macos")]
        if app.ctl.settings.autostart {
            std::thread::spawn(|| {
                let _ = crate::install::set_autostart(true);
            });
        }
        // Autostart beim Anmelden einrichten bzw. entfernen (im Hintergrund, schtasks braucht etwas)
        let on = app.ctl.settings.autostart;
        std::thread::spawn(move || {
            let _ = crate::install::set_autostart(on);
        });
        let c = cc.egui_ctx.clone();
        app.tray = crate::tray::Tray::new(Arc::new(move || c.request_repaint()));
        // Nur in der echten App: nach Updates schauen (Selbsttest und Tests bleiben offline)
        crate::update::cleanup_old();
        let ctx = cc.egui_ctx.clone();
        crate::update::check_in_background(
            app.update.clone(),
            Arc::new(move || ctx.request_repaint()),
        );
        app
    }

    /// Ohne eframe (Selbsttest, Tests): nur ein egui-Kontext.
    pub fn create(ctx: &egui::Context, mut ctl: Controller, monitors: usize) -> Self {
        theme::install(ctx);
        ctl.recover();
        let minutes = ctl
            .settings
            .last_duration_min
            .clamp(MIN_MINUTES, MAX_MINUTES);
        FocusApp {
            ctl,
            minutes,
            time_text: fmt_minutes(minutes),
            time_editing: false,
            dialogs: VecDeque::new(),
            toasts: VecDeque::new(),
            monitors: monitors.max(1),
            scroll_acc: 0.0,
            swallow_keys: false,
            was_violating: false,
            https_supported: cfg!(any(windows, target_os = "macos")),
            update: Arc::new(std::sync::Mutex::new(crate::update::State::Idle)),
            finished_shown: false,
            mega_shown: false,
            mega_check: Instant::now(),
            launched: Instant::now(),
            update_manual: false,
            updating: false,
            tray: None,
            hidden: false,
            quitting: false,
            tray_hint_shown: false,
            camera_names: Vec::new(),
            start_hidden: false,
        }
    }

    fn set_minutes(&mut self, m: u32) {
        self.minutes = m.clamp(MIN_MINUTES, MAX_MINUTES);
        if !self.time_editing {
            self.time_text = fmt_minutes(self.minutes);
        }
    }

    fn play(&mut self) {
        // Fertig-Meldung offen: Enter/Leertaste schließt sie, startet aber keinen neuen Fokus
        if self.ctl.active()
            || self.ctl.starting()
            || !self.dialogs.is_empty()
            || self.ctl.finished.is_some()
        {
            return;
        }
        // Beim ersten Start einmal die https-Sperrseite anbieten
        if self.https_supported
            && !self.ctl.settings.https_page
            && !self.ctl.settings.https_prompted
        {
            self.dialogs.push_back(Dialog::HttpsConsent {
                then_start: Some(self.minutes),
            });
            return;
        }
        if self.ctl.settings.mega {
            self.dialogs.push_back(Dialog::MegaConfirm(self.minutes));
            return;
        }
        self.ctl.start_session(self.minutes);
    }

    fn https_state(&self) -> HttpsState {
        if !self.https_supported {
            HttpsState::Unsupported
        } else if self.ctl.https_busy() {
            HttpsState::Busy
        } else if self.ctl.settings.https_page {
            HttpsState::On
        } else {
            HttpsState::Off
        }
    }

    // ---------- Play-Knopf ----------

    fn play_button(&mut self, ui: &mut Ui, area: Rect) {
        let side = (area.width().min(area.height()) - 40.0).max(120.0);
        let c = area.center();
        let circle = Rect::from_center_size(c, vec2(side, side));
        let id = Id::unique("play");
        let resp = ui.interact(circle, id, Sense::click());
        let ctx = ui.ctx().clone();
        let inside = |p: Option<egui::Pos2>| p.is_some_and(|p| p.distance(c) <= side / 2.0);
        let hover_pos = ctx.pointer_hover_pos();
        let active = self.ctl.active();
        let busy = self.ctl.starting();
        let idle = !active && !busy;
        let hovering = idle && inside(hover_pos) && self.dialogs.is_empty();
        let hover_t = ctx.animate_bool_with_time(id.with("h"), hovering, 0.15);
        let press_t = ctx.animate_bool_with_time(
            id.with("p"),
            hovering && resp.is_pointer_button_down_on(),
            0.09,
        );
        let alert_t =
            ctx.animate_bool_with_time(id.with("a"), self.ctl.violation_secs().is_some(), 0.22);
        let fade_t = ctx.animate_bool_with_time(id.with("f"), active, 0.25);
        let thick = (side * 0.07).max(14.0);
        let p = ui.painter();

        if idle && hovering {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let paused = active && self.ctl.paused();
        if resp.clicked() && inside(resp.interact_pointer_pos()) && self.dialogs.is_empty() {
            if idle {
                self.play();
            } else if paused {
                self.ctl.resume();
            }
        }
        if paused && inside(hover_pos) && self.dialogs.is_empty() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if idle && hovering {
            // Mausrad: eine Raste = 5 min. Touchpad: alle 40 Punkte ein Schritt.
            let steps: Vec<(egui::MouseWheelUnit, f32)> = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::MouseWheel { unit, delta, .. } => Some((*unit, delta.y)),
                        _ => None,
                    })
                    .collect()
            });
            for (unit, dy) in steps {
                self.scroll_acc += match unit {
                    egui::MouseWheelUnit::Point => dy / 40.0,
                    _ => dy,
                };
            }
            while self.scroll_acc.abs() >= 1.0 {
                let up = self.scroll_acc > 0.0;
                self.set_minutes(step_minutes(self.minutes, up));
                self.scroll_acc -= self.scroll_acc.signum();
            }
        }

        if active {
            let pause_t = ctx.animate_bool_with_time(id.with("pz"), paused, 0.2);
            let col = mix(mix(INK, RED, alert_t), MUTE, pause_t);
            let ring_r = side / 2.0 - thick / 2.0;
            draw::ring(p, c, ring_r, thick, INK.gamma_multiply(0.18 * fade_t));
            let total = self.ctl.session.total().max(1.0);
            let rem = self.ctl.session.remaining();
            let shown = rem as f32 / total as f32 * fade_t + (1.0 - fade_t); // beim Start weich vom Vollkreis
            draw::arc(p, c, ring_r, 0.0, shown, thick, col);
            p.text(
                c,
                Align2::CENTER_CENTER,
                fmt_clock(rem),
                black((side * 0.19).max(24.0)),
                col,
            );
            if let Some(left) = self.ctl.session.pause_left() {
                p.text(
                    c - vec2(0.0, side * 0.17),
                    Align2::CENTER_CENTER,
                    "PAUSE",
                    black((side * 0.06).max(14.0)),
                    INK,
                );
                p.text(
                    c + vec2(0.0, side * 0.17),
                    Align2::CENTER_CENTER,
                    format!("Max. noch {} · Klick = weiter", fmt_clock(left)),
                    bold((side * 0.042).max(12.0)),
                    MUTE,
                );
            } else if let Some(s) = self.ctl.violation_secs() {
                p.text(
                    c + vec2(0.0, side * 0.17),
                    Align2::CENTER_CENTER,
                    format!("Handy weg! {}:{:02}", s / 60, s % 60),
                    bold((side * 0.05).max(13.0)),
                    RED,
                );
            } else {
                p.text(
                    c + vec2(0.0, side * 0.17),
                    Align2::CENTER_CENTER,
                    self.ctl.settings.profile.name().to_uppercase(),
                    bold((side * 0.045).max(13.0)),
                    MUTE,
                );
            }
            // flüssig nur, solange etwas animiert (Start, Alarm, Pause); sonst reichen 4 Bilder/s für die Sekunden
            let animating = fade_t < 1.0
                || (alert_t > 0.0 && alert_t < 1.0)
                || (pause_t > 0.0 && pause_t < 1.0);
            ctx.request_repaint_after(Duration::from_millis(if animating { 16 } else { 250 }));
        } else if busy {
            let ring_r = side / 2.0 - thick / 2.0;
            draw::ring(p, c, ring_r, thick, INK.gamma_multiply(0.18));
            let t = ui.input(|i| i.time) as f32;
            draw::arc(p, c, ring_r, (t * 1.1).fract(), 0.28, thick, INK);
            p.text(
                c,
                Align2::CENTER_CENTER,
                "Kamera-Check …",
                bold((side * 0.065).max(14.0)),
                MUTE,
            );
            ctx.request_repaint();
        } else {
            let scale = 1.0 - 0.035 * press_t;
            let s = side * scale;
            let grow = side * 0.014 * hover_t;
            let ring_r = s / 2.0 - thick / 2.0 + grow;
            let white = mix(INK, WHITE, hover_t);
            p.circle_filled(c, ring_r, PAPER); // innen schwarz
            draw::ring(p, c, ring_r, thick, white); // dicker weißer Ring
            draw::play_triangle(p, c, s, white);
            p.text(
                c + vec2(0.0, s * 0.26),
                Align2::CENTER_CENTER,
                fmt_minutes(self.minutes),
                bold((s * 0.07).max(14.0)),
                white,
            );
            // Zeitplan aktiv: oben im Ring, bis wann; darunter, was gerade mit Grund frei ist
            if self.ctl.schedule_until().is_some() {
                let mut t = format!(
                    "Zeitplan bis {}",
                    crate::schedule::hhmm(self.ctl.settings.schedule_to)
                );
                if let Some((d, until)) = self.ctl.unlocked_sites().first() {
                    t = format!(
                        "{d} frei · noch {}",
                        fmt_clock(until - crate::session::now())
                    );
                }
                p.text(
                    c - vec2(0.0, s * 0.27),
                    Align2::CENTER_CENTER,
                    t,
                    bold((s * 0.042).max(12.0)),
                    MUTE,
                );
            }
        }
    }

    // ---------- Dauer ----------

    fn duration_bar(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        ui.allocate_ui_with_layout(
            vec2(w, 56.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let field_w = 170.0;
                let total = 46.0 * 2.0 + field_w + 18.0 * 2.0;
                ui.add_space(((w - total) / 2.0).max(0.0));
                ui.spacing_mut().item_spacing.x = 18.0;
                if widgets::step_button(ui, "−", self.minutes > MIN_MINUTES)
                    .on_hover_text("Kürzer (5 min)")
                    .clicked()
                {
                    self.set_minutes(step_minutes(self.minutes, false));
                }
                let id = Id::unique("time");
                let editing = ui.memory(|m| m.has_focus(id));
                let te = egui::TextEdit::singleline(&mut self.time_text)
                    .id(id)
                    .font(black(24.0))
                    .align(Align2::CENTER_CENTER)
                    .desired_width(field_w)
                    .char_limit(12)
                    .frame(egui::Frame::NONE)
                    .background_color(if editing { FIELD } else { Color32::TRANSPARENT })
                    .margin(egui::Margin::symmetric(10, 6));
                let r = ui.add(te).on_hover_text(
                    "Anklicken und eigene Zeit tippen: 50, 1:15, 2h, 1h30. Enter übernimmt.",
                );
                // eigener weicher Rahmen um das Feld
                let hover =
                    ui.ctx()
                        .animate_bool_with_time(id.with("h"), r.hovered() || editing, 0.12);
                let border = if editing {
                    INK
                } else {
                    mix(Color32::TRANSPARENT, LINE, hover)
                };
                ui.painter().rect_stroke(
                    r.rect.expand(2.0),
                    CornerRadius::same(20),
                    Stroke::new(2.0, border),
                    egui::StrokeKind::Inside,
                );
                if r.gained_focus() {
                    self.time_editing = true;
                    // alles markieren, damit man direkt tippen kann
                    if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                        let all = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(self.time_text.chars().count()),
                        );
                        st.cursor.set_char_range(Some(all));
                        st.store(ui.ctx(), id);
                    }
                }
                if r.lost_focus() {
                    self.time_editing = false;
                    self.swallow_keys = true; // dieses Enter startet nicht den Fokus
                    let esc = ui.input(|i| i.key_pressed(Key::Escape));
                    if !esc {
                        if let Some(m) = parse_minutes(&self.time_text) {
                            self.minutes = m;
                        }
                    }
                    self.time_text = fmt_minutes(self.minutes);
                }
                if editing {
                    let valid = parse_minutes(&self.time_text).is_some()
                        || self.time_text.trim().is_empty();
                    if !valid {
                        ui.painter().rect_stroke(
                            r.rect.expand(2.0),
                            CornerRadius::same(20),
                            Stroke::new(2.0, RED),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                if widgets::step_button(ui, "+", self.minutes < MAX_MINUTES)
                    .on_hover_text("Länger (5 min)")
                    .clicked()
                {
                    self.set_minutes(step_minutes(self.minutes, true));
                }
            },
        );
        ui.add_space(6.0);
        let chips_w: f32 = PRESETS
            .iter()
            .map(|m| {
                ui.painter()
                    .layout_no_wrap(fmt_chip(*m), bold(14.0), INK)
                    .size()
                    .x
                    + 28.0
            })
            .sum::<f32>()
            + 8.0 * (PRESETS.len() as f32 - 1.0);
        ui.horizontal(|ui| {
            ui.add_space(((w - chips_w) / 2.0).max(0.0));
            ui.spacing_mut().item_spacing.x = 8.0;
            for m in PRESETS {
                if widgets::chip(ui, &fmt_chip(m), m == self.minutes)
                    .on_hover_text(format!("{} wählen", fmt_minutes(m)))
                    .clicked()
                {
                    self.set_minutes(m);
                }
            }
        });
    }

    // ---------- Meldungen ----------

    fn take_notices(&mut self) {
        for n in std::mem::take(&mut self.ctl.notices) {
            match n {
                Notice::Info(title, text) => {
                    self.toasts.push_back(Toast {
                        title,
                        text,
                        since: Instant::now(),
                    });
                    while self.toasts.len() > 3 {
                        self.toasts.pop_front();
                    }
                }
                Notice::Error(title, text) => {
                    // gleiche Meldung nicht stapeln
                    let dup = self
                        .dialogs
                        .iter()
                        .any(|d| matches!(d, Dialog::Message { title: t, .. } if *t == title));
                    if !dup {
                        self.dialogs.push_back(Dialog::Message {
                            title,
                            text,
                            error: true,
                        });
                    }
                }
            }
        }
    }

    fn toasts_ui(&mut self, ctx: &egui::Context) {
        self.toasts
            .retain(|t| t.since.elapsed() < Duration::from_secs(6));
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(Id::unique("toasts"))
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -16.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                for t in &self.toasts {
                    let age = t.since.elapsed().as_secs_f32();
                    let a = (age / 0.2).min(1.0).min((6.0 - age) / 0.4).clamp(0.0, 1.0);
                    egui::Frame::new()
                        .fill(INK.gamma_multiply(a))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(egui::Margin::symmetric(16, 10))
                        .show(ui, |ui| {
                            ui.set_max_width(420.0);
                            ui.label(
                                RichText::new(&t.title)
                                    .font(bold(14.0))
                                    .color(PAPER.gamma_multiply(a)),
                            );
                            ui.label(
                                RichText::new(&t.text)
                                    .font(regular(13.0))
                                    .color(PAPER.gamma_multiply(a)),
                            );
                        });
                    ui.add_space(6.0);
                }
            });
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.pop_front() else {
            return;
        };
        let https = self.https_state();
        let mut keep = true;
        let modal = egui::Modal::new(Id::unique("dialog"))
            .frame(dialogs::modal_frame())
            .backdrop_color(Color32::from_black_alpha(170));
        // Esc / Klick daneben = Abbrechen. Vorher abfragen: ein Textfeld würde Esc sonst schlucken.
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        let max_h = (ctx.content_rect().height() - 96.0).max(200.0);
        let resp = modal.show(ctx, |ui| {
            // Feste Scrollleiste: nimmt Platz ein statt über Knöpfen zu liegen.
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            egui::ScrollArea::vertical()
                .id_salt("dialog-scroll")
                .max_height(max_h)
                .min_scrolled_height(max_h)
                .auto_shrink([true, true])
                .show(ui, |ui| match &mut d {
            Dialog::Message { title, text, error } => {
                if dialogs::message(ui, title, text, *error) {
                    keep = false;
                }
            }
            Dialog::HttpsConsent { then_start } => {
                if let Some(yes) = dialogs::ask(ui, "Sperrseite für https einrichten", dialogs::HTTPS_CONSENT, "Einrichten", "Später") {
                    keep = false;
                    if yes {
                        self.ctl.set_https(true);
                    } else {
                        self.ctl.settings.https_prompted = true;
                        self.ctl.save_settings();
                    }
                    if let Some(m) = *then_start {
                        self.ctl.start_session(m);
                    }
                }
            }
            Dialog::MegaApps(m) => {
                if let Some(save) = dialogs::mega_apps(ui, m) {
                    if save && !m.readonly && !self.ctl.active() {
                        let list = crate::apps::normalize_apps(&m.picker.selected);
                        match m.profile {
                            crate::config::Profile::Lernen => self.ctl.settings.mega_apps = list,
                            crate::config::Profile::Schneiden => self.ctl.settings.mega_cut_apps = list,
                        }
                        self.ctl.save_settings();
                    }
                    keep = false;
                }
            }
            Dialog::MegaConfirm(m) => {
                let names: Vec<String> = crate::mega::launchers(self.ctl.settings.mega_list(self.ctl.settings.profile)).into_iter().map(|l| l.label).collect();
                let text = format!(
                    "Nur noch {} und Focus Guard laufen. Alle anderen Programme werden jetzt geschlossen, \
                     ungespeicherte Arbeit geht verloren: vorher speichern!\n\n\
                     Raus kommst du erst, wenn der Timer ({}) fertig ist, oder über den Notausstieg. WLAN und Bluetooth gehen weiter.",
                    names.join(", "),
                    fmt_minutes(*m)
                );
                if let Some(yes) = dialogs::ask(ui, "Mega-Fokus starten?", &text, "Los", "Abbrechen") {
                    keep = false;
                    if yes {
                        self.ctl.start_session(*m);
                    }
                }
            }
            Dialog::Sites(s) => {
                // nur lesen im Fokus und, beim Lernen, solange der Zeitplan sperrt (sonst wäre Löschen das Schlupfloch)
                let locked = s.sched.as_ref().is_some_and(|x| x.locked);
                s.readonly = self.ctl.active() || locked;
                match s.ui(ui, https) {
                    SitesAction::None => {}
                    SitesAction::Cancel => keep = false,
                    SitesAction::Save(list, apps, sched) => {
                        if let Some((on, from, to)) = sched {
                            self.ctl.settings.schedule_on = on;
                            self.ctl.settings.schedule_from = from;
                            self.ctl.settings.schedule_to = to;
                        }
                        let https_on = self.ctl.settings.https_page && list != *self.ctl.settings.sites();
                        self.ctl.set_app_blocklist(apps);
                        self.ctl.set_blocklist(list);
                        if https_on {
                            self.ctl.set_https(true); // Zertifikat passt zur neuen Liste
                        }
                        keep = false;
                    }
                    SitesAction::HttpsOn(list) => {
                        self.ctl.set_blocklist(list);
                        self.dialogs.push_back(Dialog::HttpsConsent { then_start: None });
                        // Seiten-Dialog bleibt dahinter offen
                    }
                    SitesAction::HttpsOff => self.ctl.set_https(false),
                    SitesAction::HttpsTest => self.ctl.test_https(),
                    SitesAction::Forget => match crate::learn::forget() {
                        Ok(()) => self.ctl.notices.push(Notice::Info("Vergessen".into(), "Gelernte Fehlalarme sind gelöscht.".into())),
                        Err(e) => self.ctl.notices.push(Notice::Error("Nicht gelöscht".into(), e.to_string())),
                    },
                }
            }
            Dialog::Camera { names, sel, on } => {
                if let Some(ok) = dialogs::camera(ui, names, sel, on) {
                    if ok {
                        self.ctl.settings.camera_index = *sel;
                        self.ctl.set_camera(*on);
                        self.camera_names = names.clone();
                    }
                    keep = false;
                }
            }
            Dialog::Sound { sound, secs, clip } => {
                // Ausschnitt des eigenen Tons wählen: eigene Ansicht im selben Fenster
                if let Some(ed) = clip {
                    let playing = self.ctl.alarm.playing && self.ctl.violation_secs().is_none();
                    match dialogs::clip_editor(ui, ed, playing) {
                        dialogs::ClipAction::None => {}
                        // Anhören / Stopp (auch per Leertaste)
                        dialogs::ClipAction::Preview if playing => self.ctl.alarm.stop(),
                        dialogs::ClipAction::Preview => {
                            if let (Some(src), true) = (ed.source(), self.ctl.violation_secs().is_none()) {
                                match src.write_preview(ed.start, ed.len) {
                                    Ok(p) => self.ctl.alarm.play_file(&p, src.clamp(ed.start, ed.len).1),
                                    Err(e) => self.ctl.notices.push(Notice::Error("Vorschau".into(), e)),
                                }
                            }
                        }
                        dialogs::ClipAction::Cancel => {
                            if self.ctl.violation_secs().is_none() {
                                self.ctl.alarm.stop();
                            }
                            *clip = None;
                        }
                        dialogs::ClipAction::Save => {
                            if let Some(src) = ed.source() {
                                match src.save(ed.start, ed.len) {
                                    Ok(()) => {
                                        let st = &mut self.ctl.settings;
                                        st.finish_custom_name = ed.name.clone();
                                        st.finish_custom_start_ms = (ed.start * 1000.0) as u32;
                                        st.finish_custom_len_ms = (ed.len * 1000.0) as u32;
                                        st.finish_sound = crate::alarm::Sound::Eigen; // gleich als Fertig-Ton
                                        self.ctl.save_settings();
                                        *sound = crate::alarm::Sound::Eigen;
                                        // bestätigt = fertig: nichts spielt weiter
                                        if self.ctl.violation_secs().is_none() {
                                            self.ctl.alarm.stop();
                                        }
                                        *clip = None;
                                    }
                                    Err(e) => self.ctl.notices.push(Notice::Error("Ton nicht übernommen".into(), e)),
                                }
                            }
                        }
                    }
                } else {
                let custom_name = self.ctl.settings.finish_custom_name.clone();
                match dialogs::sound(ui, sound, secs, &custom_name) {
                    dialogs::SoundAction::None => {}
                    dialogs::SoundAction::PickFile => {
                        if let Some(path) = pick_audio_file() {
                            match crate::alarm::keep_source(&path) {
                                Ok(kept) => {
                                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                                    *clip = Some(dialogs::ClipEditor::open(kept, name, None, 20.0, ui.ctx()));
                                }
                                Err(e) => self.ctl.notices.push(Notice::Error("Ton nicht übernommen".into(), e)),
                            }
                        }
                    }
                    dialogs::SoundAction::EditClip => {
                        if let Some(p) = crate::alarm::source_path() {
                            let st = &self.ctl.settings;
                            let len = if st.finish_custom_len_ms > 0 { st.finish_custom_len_ms as f32 / 1000.0 } else { 20.0 };
                            let start = (st.finish_custom_len_ms > 0).then(|| st.finish_custom_start_ms as f32 / 1000.0);
                            *clip = Some(dialogs::ClipEditor::open(p, st.finish_custom_name.clone(), start, len, ui.ctx()));
                        }
                    }
                    dialogs::SoundAction::Preview(s) => {
                        // nicht mitten in einen Handy-Alarm reinspielen
                        if self.ctl.violation_secs().is_none() {
                            self.ctl.alarm.play_sound(s, 0);
                        }
                    }
                    dialogs::SoundAction::Close(save) => {
                        if self.ctl.violation_secs().is_none() {
                            self.ctl.alarm.stop();
                        }
                        if save {
                            self.ctl.settings.finish_sound = *sound;
                            self.ctl.settings.finish_secs = *secs;
                            self.ctl.save_settings();
                        }
                        keep = false;
                    }
                }
                }
            }
            Dialog::Stats(o) => {
                if dialogs::stats(ui, o) {
                    keep = false;
                }
            }
            Dialog::Emergency(e) => {
                if !self.ctl.active() {
                    keep = false; // Session lief inzwischen ab
                    return;
                }
                match e.ui(ui) {
                    Outcome::Open => {}
                    Outcome::Cancel => keep = false,
                    Outcome::Done(reason) => {
                        self.ctl.finish("emergency", &reason);
                        keep = false;
                    }
                }
            }
                })
        });
        if keep && (esc || resp.backdrop_response.clicked()) {
            keep = false;
            // Fertig-Ton-Fenster per Esc / Klick daneben zu: Vorschau sofort aus
            if matches!(d, Dialog::Sound { .. }) && self.ctl.violation_secs().is_none() {
                self.ctl.alarm.stop();
            }
            if let Dialog::HttpsConsent { then_start } = d {
                // wie "Später"
                self.ctl.settings.https_prompted = true;
                self.ctl.save_settings();
                if let Some(m) = then_start {
                    self.ctl.start_session(m);
                }
            }
        }
        if keep {
            // Ein neu gestellter Dialog (z.B. https-Frage aus dem Seiten-Dialog) kommt nach vorn
            if matches!(
                self.dialogs.back(),
                Some(Dialog::HttpsConsent { then_start: None })
            ) {
                let consent = self.dialogs.pop_back().unwrap();
                self.dialogs.push_front(d);
                self.dialogs.push_front(consent);
            } else {
                self.dialogs.push_front(d);
            }
        }
    }

    // ---------- Vollbild-Warnung ----------

    fn overlay(&mut self, ctx: &egui::Context) {
        if !self.ctl.overlay_visible() {
            return;
        }
        let secs = self.ctl.violation_secs().unwrap_or(0);
        let left = self.ctl.snoozes_left();
        let snooze = self.ctl.settings.snooze_seconds;
        let mut snoozed = false;
        for i in 0..self.monitors {
            let vb = egui::ViewportBuilder::default()
                .with_title("Focus Guard: Handy weg")
                .with_decorations(false)
                .with_monitor(i)
                .with_window_level(egui::WindowLevel::AlwaysOnTop)
                .with_taskbar(false)
                .with_active(false);
            ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(("alarm", i)), vb, |ui, _| {
                let ctx = ui.ctx().clone();
                egui::CentralPanel::default().frame(egui::Frame::new().fill(RED_FILL).inner_margin(egui::Margin::symmetric(80, 60))).show(ui, |ui| {
                    let h = ui.available_height().max(300.0);
                    ui.add_space(h * 0.22);
                    ui.label(RichText::new("Handy weg.").font(black((h * 0.17).max(64.0))).color(WHITE));
                    ui.label(
                        RichText::new(format!("Du bist im Fokus. Seit {}:{:02} am Handy. Leg es weg, dann geht es weiter.", secs / 60, secs % 60))
                            .font(bold((h * 0.035).max(20.0)))
                            .color(WHITE),
                    );
                    ui.add_space(h * 0.08);
                    if i == 0 {
                        let (text, en) = if left > 0 {
                            (format!("Fehlalarm: merken + {snooze} s Pause ({left} übrig)"), true)
                        } else {
                            ("Keine Fehlalarm-Pausen mehr in dieser Session".to_string(), false)
                        };
                        let b = egui::Button::new(RichText::new(text).font(bold(16.0)).color(WHITE))
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::new(2.0, if en { WHITE } else { Color32::from_rgb(0xFF, 0xB3, 0xB8) }))
                            .corner_radius(CornerRadius::same(R))
                            .min_size(vec2(0.0, 48.0));
                        if ui.add_enabled(en, b).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            snoozed = true;
                        }
                    }
                });
                ctx.request_repaint_after(Duration::from_millis(250));
            });
        }
        if snoozed {
            self.ctl.false_alarm();
        }
    }
}

// Zugriffe für Selbsttest und Tests
impl FocusApp {
    pub fn minutes(&self) -> u32 {
        self.minutes
    }
    pub fn set_duration(&mut self, m: u32) {
        self.set_minutes(m);
    }
    pub fn step(&mut self, up: bool) {
        self.set_minutes(step_minutes(self.minutes, up));
    }
    fn show_window(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Tray-Menü aktuell halten und Klicks ausführen.
    fn tray_ui(&mut self, ctx: &egui::Context) {
        use crate::tray::{Event, Item};
        let Some(tray) = &self.tray else { return };
        let events = tray.poll();
        let ver = crate::update::current_version();
        let rem = fmt_clock(self.ctl.session.remaining());
        let status = if self.ctl.paused() {
            format!("Pause · noch {rem}")
        } else if self.ctl.active() {
            format!("Fokus läuft · noch {rem}")
        } else if self.ctl.starting() {
            "Kamera-Check …".to_string()
        } else if self.ctl.schedule_until().is_some() {
            format!(
                "Zeitplan bis {}",
                crate::schedule::hhmm(self.ctl.settings.schedule_to)
            )
        } else {
            "Bereit".to_string()
        };
        let busy = self.ctl.active() || self.ctl.starting();
        let available = match &*self.update.lock().unwrap_or_else(|p| p.into_inner()) {
            crate::update::State::Available(r) => Some(r.version.clone()),
            _ => None,
        };
        let prof = self.ctl.settings.profile;
        let mut items = vec![
            // Mac: Menü ohne Sekunden-Restzeit, sonst wird es jede Sekunde neu gebaut und ein offenes Menü springt
            // (die Restzeit steht dort direkt neben dem Symbol). Windows baut das Menü erst beim Rechtsklick.
            Item::Header(format!(
                "Focus Guard {ver} · {} · {}",
                prof.name(),
                if cfg!(target_os = "macos") {
                    status.split(" · noch").next().unwrap_or(&status)
                } else {
                    &status
                }
            )),
            Item::Sep,
            Item::Action(T_SHOW, "Fenster öffnen".into(), true),
        ];
        if self.ctl.active() {
            let t = if self.ctl.paused() {
                format!("Weiter {}", prof.verb())
            } else {
                "Pause (Klo, Wasser holen)".to_string()
            };
            items.push(Item::Action(T_PAUSE, t, true));
        } else {
            items.push(Item::Action(
                T_START,
                format!(
                    "{} starten ({})",
                    prof.focus_name(),
                    fmt_minutes(self.minutes)
                ),
                !self.ctl.starting(),
            ));
            let other = match prof {
                crate::config::Profile::Lernen => "Zum Schneidefokus wechseln",
                crate::config::Profile::Schneiden => "Zum Lernfokus wechseln",
            };
            items.push(Item::Action(T_PROFILE, other.into(), !self.ctl.starting()));
        }
        let cam_on = self.ctl.settings.camera_on;
        items.push(if cam_on && self.ctl.camera_live() {
            Item::Action(
                T_CAMERA,
                "✓ Handy-Erkennung (aus erst nach dem Fokus)".into(),
                false,
            )
        } else {
            Item::Action(
                T_CAMERA,
                if cam_on {
                    "✓ Handy-Erkennung (Kamera)".into()
                } else {
                    "Handy-Erkennung (Kamera)".into()
                },
                true,
            )
        });
        if crate::clock::supported() {
            let on = self.ctl.settings.hide_clock;
            items.push(Item::Action(
                T_CLOCK,
                if on {
                    "✓ Uhr im Fokus ausblenden".into()
                } else {
                    "Uhr im Fokus ausblenden".into()
                },
                true,
            ));
        }
        items.push(Item::Action(T_STATS, "Statistik …".into(), true));
        items.push(Item::Action(
            T_SOUND,
            format!("Fertig-Ton: {} …", self.ctl.settings.finish_sound.name()),
            true,
        ));
        items.push(Item::Action(
            T_SITES,
            "Gesperrte Seiten & Apps …".into(),
            true,
        ));
        items.push(Item::Sep);
        items.push(match &available {
            Some(v) => Item::Action(T_UPDATE, format!("Update auf {v} installieren"), true),
            None => Item::Action(T_UPDATE, "Nach Updates suchen".into(), true),
        });
        items.push(Item::Action(
            T_AUTOSTART,
            if self.ctl.settings.autostart {
                "✓ Mit dem Computer starten".into()
            } else {
                "Mit dem Computer starten".into()
            },
            true,
        ));
        items.push(Item::Sep);
        // Mac hat kein "Apps & Features": Deinstallieren direkt hier
        #[cfg(target_os = "macos")]
        items.push(Item::Action(
            T_UNINSTALL,
            "Focus Guard deinstallieren …".into(),
            !busy,
        ));
        items.push(if busy {
            Item::Action(T_QUIT, "Beenden geht erst nach dem Fokus".into(), false)
        } else {
            Item::Action(T_QUIT, "Focus Guard beenden".into(), true)
        });
        tray.set(&format!("Focus Guard · {status}"), items);
        if self.ctl.active() || self.hidden {
            ctx.request_repaint_after(Duration::from_secs(1)); // Tooltip-Restzeit aktuell halten
        }

        let wake = {
            let c = ctx.clone();
            Arc::new(move || c.request_repaint()) as Arc<dyn Fn() + Send + Sync>
        };
        for ev in events {
            match ev {
                Event::Show | Event::Cmd(T_SHOW) => self.show_window(ctx),
                // Mac: versteckt (Anmeldung, Tray) und dann per Dock/Programme-Ordner geöffnet -> Fenster zeigen.
                // Die ersten Sekunden nicht: der Start selbst aktiviert die App auch.
                Event::Activated => {
                    if self.hidden && !self.quitting && self.launched.elapsed() > Duration::from_secs(3) {
                        self.show_window(ctx);
                    }
                }
                Event::Cmd(T_START) => {
                    self.show_window(ctx);
                    self.play();
                }
                Event::Cmd(T_PAUSE) => {
                    if self.ctl.paused() {
                        self.ctl.resume();
                    } else {
                        self.ctl.pause();
                    }
                }
                Event::Cmd(T_AUTOSTART) => {
                    self.ctl.settings.autostart = !self.ctl.settings.autostart;
                    self.ctl.save_settings();
                    let on = self.ctl.settings.autostart;
                    std::thread::spawn(move || {
                        let _ = crate::install::set_autostart(on);
                    });
                }
                Event::Cmd(T_SOUND) => {
                    self.show_window(ctx);
                    if self.dialogs.is_empty() {
                        self.open_sound();
                    }
                }
                Event::Cmd(T_CLOCK) => {
                    let on = !self.ctl.settings.hide_clock;
                    self.ctl.set_hide_clock(on);
                }
                Event::Cmd(T_CAMERA) => {
                    let on = !self.ctl.settings.camera_on;
                    self.ctl.set_camera(on);
                }
                Event::Cmd(T_PROFILE) if !busy => {
                    self.ctl.settings.profile = match self.ctl.settings.profile {
                        crate::config::Profile::Lernen => crate::config::Profile::Schneiden,
                        crate::config::Profile::Schneiden => crate::config::Profile::Lernen,
                    };
                    self.ctl.save_settings();
                }
                Event::Cmd(T_STATS) => {
                    self.show_window(ctx);
                    if self.dialogs.is_empty() {
                        self.open_stats();
                    }
                }
                Event::Cmd(T_SITES) => {
                    self.show_window(ctx);
                    if self.dialogs.is_empty() {
                        self.open_sites();
                    }
                }
                Event::Cmd(T_UPDATE) => {
                    self.show_window(ctx);
                    match &available {
                        Some(_) => {
                            let st = self.update.lock().unwrap_or_else(|p| p.into_inner()).clone();
                            if let crate::update::State::Available(r) = st {
                                crate::update::install_in_background(r, self.update.clone(), wake.clone());
                            }
                        }
                        None => {
                            self.update_manual = true;
                            crate::update::check_in_background(self.update.clone(), wake.clone());
                        }
                    }
                }
                #[cfg(target_os = "macos")]
                Event::Cmd(T_UNINSTALL) if !busy => {
                    if crate::platform::ask("Focus Guard wirklich deinstallieren?\n\nDie Seiten-Sperre und ihr Helfer werden entfernt, die App kommt in den Papierkorb.") {
                        let errors = crate::install::uninstall_files();
                        if !errors.is_empty() {
                            crate::platform::message_box(&format!("Nicht alles ließ sich entfernen:\n{}", errors.join("\n")), true);
                        } else {
                            if crate::platform::ask("Statistik, Einstellungen und gelernte Fehlalarme auch löschen?") {
                                let _ = std::fs::remove_dir_all(crate::paths::data_dir());
                            }
                            if let Some(b) = std::env::current_exe().ok().and_then(|e| crate::update::bundle_of(&e)) {
                                let script = format!(
                                    "tell application \"Finder\" to delete POSIX file \"{}\"",
                                    b.display().to_string().replace('\\', "\\\\").replace('"', "\\\"")
                                );
                                let _ = std::process::Command::new("/usr/bin/osascript").arg("-e").arg(script).output();
                            }
                            self.quitting = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
                Event::Cmd(T_QUIT) if !busy => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }
    }

    pub fn open_sites(&mut self) {
        let st = &self.ctl.settings;
        let learn = st.profile == crate::config::Profile::Lernen;
        // Lernen-Liste ist im laufenden Zeitplan gesperrt (sonst wäre Löschen das Schlupfloch)
        let sched_until = self.ctl.schedule_until();
        let readonly = self.ctl.active() || (learn && sched_until.is_some());
        let mut d = Sites::for_profile(st.profile.name(), st.sites(), st.apps(), readonly);
        if !self.ctl.active() {
            d.msg.clear(); // "Während des Fokus gesperrt" passt nur im Fokus
        }
        if learn {
            d.sched = Some(dialogs::SchedEdit {
                on: st.schedule_on,
                from: crate::schedule::hhmm(st.schedule_from),
                to: crate::schedule::hhmm(st.schedule_to),
                locked: sched_until.is_some(),
                until: crate::schedule::hhmm(st.schedule_to),
            });
        }
        self.dialogs.push_back(Dialog::Sites(d));
    }
    /// Fokus-Art wählen: zwei Chips "Lernen | Schneiden", mittig.
    fn profile_switch(&mut self, ui: &mut Ui) {
        use crate::config::Profile;
        let font = bold(14.0);
        let mut widths: Vec<f32> = Profile::ALL
            .iter()
            .map(|p| {
                ui.painter()
                    .layout_no_wrap(p.name().to_string(), font.clone(), INK)
                    .size()
                    .x
                    + 28.0
            })
            .collect();
        widths.push(
            ui.painter()
                .layout_no_wrap("Mega".to_string(), font.clone(), INK)
                .size()
                .x
                + 28.0,
        );
        let gap = 8.0;
        let total: f32 = widths.iter().sum::<f32>() + gap * (widths.len() - 1) as f32 + 8.0;
        let w = ui.available_width();
        ui.allocate_ui_with_layout(vec2(w, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add_space(((w - total) / 2.0).max(0.0));
            ui.spacing_mut().item_spacing.x = gap;
            for p in Profile::ALL {
                let on = self.ctl.settings.profile == p;
                let tip = match p {
                    Profile::Lernen => "Alles wie bisher: Seiten, Apps, Kamera",
                    Profile::Schneiden => "Nur Ablenkung gesperrt: Netflix, YouTube, Social Media",
                };
                if widgets::chip(ui, p.name(), on).on_hover_text(tip).clicked() && !on && self.dialogs.is_empty() {
                    self.ctl.settings.profile = p;
                    self.ctl.save_settings();
                }
            }
            ui.add_space(8.0);
            let mega = self.ctl.settings.mega;
            let tip = "Mega-Fokus: nur Claude, Brave, Spotify und Focus Guard (beim Schneiden dazu Filmora). Alles andere wird geschlossen, Focus Guard im Vollbild.";
            if widgets::chip(ui, "Mega", mega).on_hover_text(tip).clicked() && self.dialogs.is_empty() {
                self.ctl.set_mega(!mega);
            }
        });
    }

    /// Mega-Fokus: Beschriftungen der Start-Knöpfe (erlaubte Apps, dann WLAN und Bluetooth).
    fn mega_labels(&self) -> (Vec<crate::mega::Launcher>, Vec<String>) {
        let launchers =
            crate::mega::launchers(self.ctl.settings.mega_list(self.ctl.settings.profile));
        let mut labels: Vec<String> = launchers.iter().map(|l| short_label(&l.label)).collect();
        labels.push("WLAN".into());
        labels.push("Bluetooth".into());
        (launchers, labels)
    }

    /// Mega-Fokus: Knöpfe auf Zeilen verteilen, die in `w` passen (viele Apps: mehrere Zeilen statt aus dem Fenster).
    fn mega_rows(ui: &Ui, labels: &[String], w: f32) -> Vec<(Vec<usize>, f32)> {
        let gap = 8.0;
        let mut rows: Vec<(Vec<usize>, f32)> = Vec::new();
        for (i, t) in labels.iter().enumerate() {
            let cw = ui
                .painter()
                .layout_no_wrap(t.clone(), bold(14.0), INK)
                .size()
                .x
                + 28.0;
            match rows.last_mut() {
                Some((r, rw)) if *rw + gap + cw <= w => {
                    r.push(i);
                    *rw += gap + cw;
                }
                _ => rows.push((vec![i], cw)),
            }
        }
        rows
    }

    /// Mega-Fokus: Start-Knöpfe der erlaubten Apps, WLAN und Bluetooth. Die einzigen Wege aus diesem "System".
    fn mega_bar(&mut self, ui: &mut Ui) {
        let (launchers, labels) = self.mega_labels();
        let gap = 8.0;
        let w = ui.available_width();
        let mut clicked: Option<usize> = None;
        for (n, (row, rw)) in Self::mega_rows(ui, &labels, w).into_iter().enumerate() {
            if n > 0 {
                ui.add_space(6.0);
            }
            ui.allocate_ui_with_layout(
                vec2(w, 32.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add_space(((w - rw) / 2.0).max(0.0));
                    ui.spacing_mut().item_spacing.x = gap;
                    for i in row {
                        let r = widgets::chip(ui, &labels[i], false);
                        let r = match launchers.get(i) {
                            Some(l) if l.label != labels[i] => r.on_hover_text(&l.label),
                            _ => r,
                        };
                        if r.clicked() {
                            clicked = Some(i);
                        }
                    }
                },
            );
        }
        match clicked {
            Some(i) if i < launchers.len() => {
                if let Err(e) = crate::mega::launch(&launchers[i]) {
                    self.ctl
                        .notices
                        .push(Notice::Error("Nicht gestartet".into(), e));
                }
            }
            Some(i) => crate::mega::open_network(i > launchers.len()),
            None => {}
        }
    }

    /// Vollbild an/aus passend zum Mega-Fokus; weggeklickt (minimiert) -> wieder her.
    fn mega_window(&mut self, ctx: &egui::Context) {
        let mega = self.ctl.mega();
        if mega && !self.mega_shown {
            self.mega_shown = true;
            self.show_window(ctx);
            // Mac: eigener Vollbild-Bereich wäre ein eigener Schreibtisch, auf dem Claude & Co. fehlen. Daher maximiert.
            if cfg!(target_os = "macos") {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            }
        } else if !mega && self.mega_shown {
            self.mega_shown = false;
            if cfg!(target_os = "macos") {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
        }
        if mega && self.mega_check.elapsed() >= Duration::from_secs(2) {
            self.mega_check = Instant::now();
            let (min, vis) = ctx.input(|i| (i.viewport().minimized, self.hidden));
            if min == Some(true) || vis {
                self.show_window(ctx);
            }
        }
    }

    pub fn open_camera(&mut self) {
        self.camera_names = crate::camera::camera_names();
        let sel = self
            .ctl
            .settings
            .camera_index
            .min(self.camera_names.len().saturating_sub(1) as u32);
        let on = self.ctl.settings.camera_on;
        self.dialogs.push_back(Dialog::Camera {
            names: self.camera_names.clone(),
            sel,
            on,
        });
    }

    /// Chip oben links: welche Kamera aufpasst (oder "aus"). Klick = wählen / an-aus (nicht während des Fokus).
    fn camera_ui(&mut self, ctx: &egui::Context) {
        if self.ctl.active() || self.ctl.starting() {
            return;
        }
        let label = if !self.ctl.settings.camera_on {
            "Kamera: aus".to_string()
        } else if self.camera_names.is_empty() {
            "Kamera: keine gefunden".to_string()
        } else {
            let idx = self.ctl.settings.camera_index as usize;
            let name = self
                .camera_names
                .get(idx)
                .cloned()
                .unwrap_or_else(|| format!("Kamera {}", idx + 1));
            let short: String = if name.chars().count() > 22 {
                name.chars().take(21).collect::<String>() + "…"
            } else {
                name
            };
            format!("Kamera: {short}")
        };
        let mut open = false;
        egui::Area::new(Id::unique("fg-camera"))
            .anchor(egui::Align2::LEFT_TOP, egui::vec2(16.0, 16.0))
            .show(ctx, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                let r = widgets::chip(ui, &label, false)
                    .on_hover_text("Klicken: Handy-Erkennung an/aus, Kamera wählen");
                open = r.clicked();
            });
        if open && self.dialogs.is_empty() {
            self.open_camera();
        }
    }

    pub fn open_mega_apps(&mut self) {
        let p = self.ctl.settings.profile;
        let mut picker = dialogs::AppPicker::new(self.ctl.settings.mega_list(p));
        picker.open = !self.ctl.active(); // gleich die gefundenen Programme zeigen
        self.dialogs.push_back(Dialog::MegaApps(dialogs::MegaApps {
            profile: p,
            picker,
            readonly: self.ctl.active(),
        }));
    }

    pub fn open_sound(&mut self) {
        let (sound, secs) = (
            self.ctl.settings.finish_sound,
            self.ctl.settings.finish_secs,
        );
        self.dialogs.push_back(Dialog::Sound {
            sound,
            secs,
            clip: None,
        });
    }

    pub fn open_stats(&mut self) {
        let o = self
            .ctl
            .session
            .stats
            .data
            .overview(crate::session::now(), crate::stats::local_offset());
        self.dialogs.push_back(Dialog::Stats(Box::new(o)));
    }
    pub fn open_emergency(&mut self) {
        self.dialogs
            .push_back(Dialog::Emergency(Emergency::new(10)));
    }
    pub fn close_dialogs(&mut self) {
        self.dialogs.clear();
    }
    pub fn start(&mut self) {
        self.play();
    }
    pub fn controller(&mut self) -> &mut Controller {
        &mut self.ctl
    }
}

impl eframe::App for FocusApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        PAPER.to_normalized_gamma_f32()
    }
}

impl FocusApp {
    /// Logik ohne Zeichnen (läuft auch bei minimiertem Fenster).
    pub fn tick(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.start_hidden) && self.tray.is_some() && !self.ctl.active() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden = true;
        }
        self.ctl.poll();
        self.take_notices();
        let violating = self.ctl.violation_secs().is_some();
        if violating && !self.was_violating {
            // Fenster hochholen, damit die Warnung auch bei minimiertem Fenster erscheint
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        }
        self.was_violating = violating;
        if self.ctl.finished.is_some() && !self.finished_shown && self.hidden {
            self.show_window(ctx);
        }
        if self.ctl.finished.is_some() && !self.finished_shown {
            // Fokus vorbei: Fenster hochholen, damit die Fertig-Meldung sicher erscheint
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
        if self.ctl.settings.schedule_on {
            // Zeitplan: Fensterbeginn/-ende und Ablauf von Freigaben auch im Tray mitbekommen
            ctx.request_repaint_after(Duration::from_secs(10));
        }
        if self.ctl.finished.is_some() {
            // Fertig-Fenster hängt am Hauptfenster: das muss weiterzeichnen, auch wenn es im Tray versteckt
            // oder minimiert ist (sonst bleibt die Meldung ein weißes Rechteck)
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.ctl.active() || self.ctl.starting() {
            // auch minimiert weiterzeichnen: Warnfenster, Timer-Ende
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.tray_ui(ctx);
        // Schließen: mit Tray ins Tray verstecken (läuft weiter), ohne Tray im Fokus nur minimieren
        self.mega_window(ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.ctl.mega() && !self.updating {
                // Mega-Fokus: Fenster bleibt. Raus nur über Timer oder Notausstieg.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else if self.tray.is_some() && !self.quitting && !self.updating {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                self.hidden = true;
                if !self.tray_hint_shown {
                    self.tray_hint_shown = true;
                    if let Some(t) = &self.tray {
                        t.notify(
                            "Focus Guard läuft im Hintergrund",
                            "Unten rechts im Tray: Klick öffnet, Rechtsklick für Menü. Beenden geht auch dort.",
                        );
                    }
                }
            } else if (self.ctl.active() || self.ctl.starting()) && !self.updating && !self.quitting
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                self.ctl.notices.push(Notice::Info(
                    "Fokus läuft weiter".into(),
                    "Focus Guard bleibt in der Taskleiste. Beenden geht erst nach Ablauf.".into(),
                ));
            } else {
                self.ctl.shutdown();
            }
        }
    }

    /// Ein Frame Oberfläche.
    pub fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(PAPER)
                    .inner_margin(egui::Margin::same(24)),
            )
            .show(ui, |ui| {
                let full = ui.available_rect_before_wrap();
                // fester unterer Bereich: der Ring springt beim Wechsel Leerlauf <-> Fokus nicht
                // Mega-Fokus mit vielen Apps: Knöpfe brauchen mehr Zeilen, der Bereich wächst mit
                let extra_rows = if self.ctl.mega() {
                    let (_, labels) = self.mega_labels();
                    Self::mega_rows(ui, &labels, full.width())
                        .len()
                        .saturating_sub(1)
                } else {
                    0
                };
                let dock_h = 238.0 + 38.0 * extra_rows as f32;
                let ring_area = Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - dock_h));
                let dock =
                    Rect::from_min_max(pos2(full.min.x, full.max.y - dock_h + 8.0), full.max);
                self.play_button(ui, ring_area);
                let mut dock_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(dock)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                );
                if self.ctl.active() {
                    let paused = self.ctl.paused();
                    let label = if paused {
                        format!("Weiter {}", self.ctl.settings.profile.verb())
                    } else {
                        "Pause".to_string()
                    };
                    let space = !ctx.memory(|m| m.focused().is_some())
                        && ui.input(|i| i.key_pressed(Key::Space));
                    if (widgets::solid_button(&mut dock_ui, &label, true).clicked() || space)
                        && self.dialogs.is_empty()
                    {
                        if paused {
                            self.ctl.resume();
                        } else {
                            self.ctl.pause();
                        }
                    }
                    dock_ui.add_space(4.0);
                    dock_ui.label(
                        RichText::new(if paused {
                            "Seiten und Apps bleiben gesperrt, Kamera ist aus."
                        } else {
                            "Klo, Wasser holen: Timer anhalten (max. 15 Min.)"
                        })
                        .font(bold(13.0))
                        .color(MUTE),
                    );
                    if self.ctl.mega() {
                        dock_ui.add_space(10.0);
                        self.mega_bar(&mut dock_ui);
                    }
                    dock_ui.add_space(14.0);
                    if widgets::link(&mut dock_ui, "Notausstieg", true).clicked()
                        && self.dialogs.is_empty()
                    {
                        let mins = (self.ctl.session.remaining() / 60.0).ceil() as u32;
                        self.dialogs
                            .push_back(Dialog::Emergency(Emergency::new(mins.max(1))));
                    }
                } else if !self.ctl.starting() {
                    self.profile_switch(&mut dock_ui);
                    dock_ui.add_space(6.0);
                    self.duration_bar(&mut dock_ui);
                    dock_ui.add_space(4.0);
                    let (n, a) = (
                        self.ctl.settings.sites().len(),
                        self.ctl.settings.apps().len(),
                    );
                    let label = if a > 0 {
                        format!("Gesperrt: {n} Seiten, {a} Apps")
                    } else {
                        format!("Gesperrte Seiten ({n})")
                    };
                    if widgets::link(&mut dock_ui, &label, false).clicked()
                        && self.dialogs.is_empty()
                    {
                        self.open_sites();
                    }
                    dock_ui.add_space(2.0);
                    // Eine Zeile: Statistik · Fertig-Ton (· Mega-Apps), mittig. Untereinander passte es nicht ins Fenster.
                    let mut items: Vec<(&str, u8)> = vec![("Statistik", 0), ("Fertig-Ton", 1)];
                    if self.ctl.settings.mega {
                        items.push(("Mega-Apps", 2));
                    }
                    let gap = 22.0;
                    let total: f32 = items
                        .iter()
                        .map(|(t, _)| {
                            dock_ui
                                .painter()
                                .layout_no_wrap(t.to_string(), bold(15.0), INK)
                                .size()
                                .x
                        })
                        .sum::<f32>()
                        + gap * (items.len() - 1) as f32;
                    let w = dock_ui.available_width();
                    let mut clicked = None;
                    dock_ui.allocate_ui_with_layout(
                        vec2(w, 22.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add_space(((w - total) / 2.0).max(0.0));
                            ui.spacing_mut().item_spacing.x = gap;
                            for (t, k) in &items {
                                let r = widgets::link(ui, t, false);
                                let r = if *k == 2 {
                                    r.on_hover_text("Welche Apps im Mega-Fokus laufen dürfen")
                                } else {
                                    r
                                };
                                if r.clicked() {
                                    clicked = Some(*k);
                                }
                            }
                        },
                    );
                    if self.dialogs.is_empty() {
                        match clicked {
                            Some(0) => self.open_stats(),
                            Some(1) => self.open_sound(),
                            Some(2) => self.open_mega_apps(),
                            _ => {}
                        }
                    }
                }
                // Tastatur: Enter/Leertaste startet, Pfeile ändern die Dauer (nicht beim Tippen)
                let typing =
                    ctx.memory(|m| m.focused().is_some()) || std::mem::take(&mut self.swallow_keys);
                if !typing && self.dialogs.is_empty() && !self.ctl.active() && !self.ctl.starting()
                {
                    let (enter, up, down) = ui.input(|i| {
                        (
                            i.key_pressed(Key::Enter) || i.key_pressed(Key::Space),
                            i.key_pressed(Key::ArrowUp)
                                || i.key_pressed(Key::ArrowRight)
                                || i.key_pressed(Key::Plus),
                            i.key_pressed(Key::ArrowDown)
                                || i.key_pressed(Key::ArrowLeft)
                                || i.key_pressed(Key::Minus),
                        )
                    });
                    if enter {
                        self.play();
                    } else if up {
                        self.set_minutes(step_minutes(self.minutes, true));
                    } else if down {
                        self.set_minutes(step_minutes(self.minutes, false));
                    }
                }
            });
        self.update_ui(&ctx);
        self.camera_ui(&ctx);
        self.app_blocked_ui(&ctx);
        self.finished_ui(&ctx);
        self.dialog_ui(&ctx);
        self.toasts_ui(&ctx);
        self.overlay(&ctx);
    }

    /// "Ätsch"-Fenster, wenn eine gesperrte App geöffnet wurde: 5 s, immer im Vordergrund, mittig.
    fn app_blocked_ui(&mut self, ctx: &egui::Context) {
        let Some((app, since)) = self.ctl.app_blocked.clone() else {
            return;
        };
        if !self.ctl.active() || since.elapsed() > Duration::from_secs(5) {
            self.ctl.app_blocked = None;
            return;
        }
        let size = vec2(720.0, 400.0);
        let mut vb = egui::ViewportBuilder::default()
            .with_title("Focus Guard: Ätsch")
            .with_decorations(false)
            .with_inner_size(size)
            .with_resizable(false)
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
            .with_taskbar(false);
        if let Some(m) = ctx.input(|i| i.viewport().monitor_size) {
            vb = vb.with_position(pos2(
                ((m.x - size.x) / 2.0).max(0.0),
                ((m.y - size.y) / 2.0).max(0.0),
            ));
        }
        let mins = (self.ctl.session.remaining() / 60.0).ceil() as u32;
        let mut close = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("app-blocked"),
            vb,
            |ui, _| {
                let ctx = ui.ctx().clone();
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(PAPER)
                            .inner_margin(egui::Margin::symmetric(48, 40)),
                    )
                    .show(ui, |ui| {
                        ui.label(RichText::new("ÄTSCH!").font(black(96.0)).color(RED));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("{app} ist gesperrt."))
                                .font(black(30.0))
                                .color(INK),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Du musst noch {}. Noch {} im Fokus.",
                                self.ctl.settings.profile.verb(),
                                fmt_minutes(mins.max(1))
                            ))
                            .font(bold(18.0))
                            .color(MUTE),
                        );
                        ui.add_space(24.0);
                        if widgets::solid_button(ui, "Okay, weiter lernen", true).clicked() {
                            close = true;
                        }
                    });
                ctx.request_repaint_after(Duration::from_millis(250));
            },
        );
        if close {
            self.ctl.app_blocked = None;
        }
    }

    /// Fokus vorbei: eigenes Fenster im Vordergrund, bleibt bis zum Klick. Taskleiste blinkt.
    fn finished_ui(&mut self, ctx: &egui::Context) {
        let Some((title, text)) = self.ctl.finished.clone() else {
            return;
        };
        if !self.finished_shown {
            self.finished_shown = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
            #[cfg(target_os = "macos")]
            self.show_window(ctx); // Fertig steht im Hauptfenster: nach vorne holen
        }
        // Mac: kein zweites Fenster. Jedes eigene Fenster wartet dort extra auf den Bildschirm-Takt und wird bei
        // jedem Bild des Hauptfensters mitgezeichnet: das ruckelte. Stattdessen groß im Hauptfenster (vorne).
        #[cfg(target_os = "macos")]
        {
            let mut close = false;
            let screen = ctx.content_rect();
            egui::Area::new(Id::unique("finished-mac"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    ui.painter().rect_filled(screen, CornerRadius::ZERO, PAPER);
                    let inner = screen.shrink2(vec2(48.0, 40.0));
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                        |ui| {
                            ui.add_space((inner.height() * 0.25).max(0.0));
                            ui.label(RichText::new(&title).font(black(96.0)).color(INK));
                            ui.add_space(6.0);
                            ui.label(RichText::new(&text).font(bold(19.0)).color(MUTE));
                            ui.add_space(24.0);
                            if widgets::solid_button(ui, "Nice", true).clicked()
                                || ui.input(|i| {
                                    i.key_pressed(Key::Enter) || i.key_pressed(Key::Escape)
                                })
                            {
                                close = true;
                            }
                        },
                    );
                });
            if close {
                self.ctl.finished = None;
                self.finished_shown = false;
                if self.ctl.alarm.chiming {
                    self.ctl.alarm.stop();
                }
            }
            return;
        }
        #[allow(unreachable_code)]
        let size = vec2(680.0, 360.0);
        let mut vb = egui::ViewportBuilder::default()
            .with_title("Focus Guard: Fertig")
            .with_decorations(false)
            .with_inner_size(size)
            .with_resizable(false)
            .with_window_level(egui::WindowLevel::AlwaysOnTop);
        if let Some(m) = ctx.input(|i| i.viewport().monitor_size) {
            vb = vb.with_position(pos2(
                ((m.x - size.x) / 2.0).max(0.0),
                ((m.y - size.y) / 2.0).max(0.0),
            ));
        }
        let mut close = false;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("finished"), vb, |ui, _| {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(PAPER)
                        .inner_margin(egui::Margin::symmetric(48, 40)),
                )
                .show(ui, |ui| {
                    ui.label(RichText::new(&title).font(black(96.0)).color(INK));
                    ui.add_space(6.0);
                    ui.label(RichText::new(&text).font(bold(19.0)).color(MUTE));
                    ui.add_space(24.0);
                    if widgets::solid_button(ui, "Nice", true).clicked()
                        || ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Escape))
                    {
                        close = true;
                    }
                });
        });
        if close {
            self.ctl.finished = None;
            self.finished_shown = false;
            if self.ctl.alarm.chiming {
                self.ctl.alarm.stop(); // Fertig-Ton "bis ich klicke" / läuft noch
            }
        }
    }

    /// Update-Knopf oben rechts, nur außerhalb des Fokus.
    fn update_ui(&mut self, ctx: &egui::Context) {
        use crate::update::State;
        let state = self
            .update
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let State::Ready(exe) = &state {
            // Neue Version starten, diese beenden. --updated: wartet, bis diese Instanz ihre Sperre freigibt
            // Läuft ein Fokus, übernimmt die neue Version ihn nahtlos: session.json + Hosts-Sperre bleiben bestehen.
            match crate::update::relaunch(exe) {
                Ok(_) => {
                    self.updating = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(e) => {
                    self.ctl.notices.push(Notice::Error(
                        "Update".into(),
                        format!("Neustart fehlgeschlagen: {e}. Bitte Focus Guard neu öffnen."),
                    ));
                }
            }
            *self.update.lock().unwrap_or_else(|p| p.into_inner()) = State::Idle;
            return;
        }
        if let State::Failed(e) = &state {
            self.ctl
                .notices
                .push(Notice::Error("Update fehlgeschlagen".into(), e.clone()));
            *self.update.lock().unwrap_or_else(|p| p.into_inner()) = State::Idle;
            return;
        }
        let ver = crate::update::current_version();
        egui::Area::new(Id::unique("fg-update"))
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 16.0))
            .show(ctx, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                let wake = {
                    let c = ctx.clone();
                    Arc::new(move || c.request_repaint()) as Arc<dyn Fn() + Send + Sync>
                };
                match &state {
                    State::Available(r) => {
                        if widgets::solid_button(ui, &format!("Update auf {}", r.version), true)
                            .clicked()
                        {
                            crate::update::install_in_background(
                                r.clone(),
                                self.update.clone(),
                                wake,
                            );
                        }
                    }
                    State::Downloading(p) => {
                        widgets::solid_button(ui, &format!("Lädt … {:.0} %", p * 100.0), false);
                    }
                    other => {
                        let (text, tip) = match other {
                            State::Checking => (format!("v{ver} · sucht Updates …"), String::new()),
                            State::UpToDate => (
                                format!("v{ver} · aktuell"),
                                "Klicken: nochmal nach Updates suchen".to_string(),
                            ),
                            State::CheckFailed(e) => (
                                format!("v{ver} · Update-Suche fehlgeschlagen"),
                                format!("{e}\nKlicken: nochmal versuchen"),
                            ),
                            _ => (format!("v{ver} · nach Updates suchen"), String::new()),
                        };
                        let r = widgets::chip(ui, &text, false);
                        let r = if tip.is_empty() {
                            r
                        } else {
                            r.on_hover_text(tip)
                        };
                        if r.clicked() && !matches!(other, State::Checking) {
                            self.update_manual = true;
                            crate::update::check_in_background(self.update.clone(), wake);
                        }
                    }
                }
            });
        if self.update_manual && matches!(state, State::UpToDate) {
            self.update_manual = false;
            self.ctl.notices.push(Notice::Info(
                "Alles aktuell".into(),
                format!("Du hast die neueste Version ({ver})."),
            ));
        }
    }
}

impl Drop for FocusApp {
    fn drop(&mut self) {
        self.ctl.shutdown();
    }
}

/// Audiodatei wählen (echter Windows-/Mac-Dialog). Linux (nur Entwicklung): keiner.
fn pick_audio_file() -> Option<std::path::PathBuf> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        rfd::FileDialog::new()
            .set_title("Eigener Fertig-Ton")
            .add_filter(
                "Audio",
                &[
                    "mp3", "m4a", "aac", "wav", "aiff", "aif", "aifc", "flac", "ogg", "oga", "m4r",
                ],
            )
            .pick_file()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

/// Lange App-Namen auf Knöpfen kürzen (voller Name beim Drüberfahren).
fn short_label(s: &str) -> String {
    const MAX: usize = 22;
    if s.chars().count() > MAX {
        s.chars().take(MAX - 1).collect::<String>() + "…"
    } else {
        s.to_string()
    }
}
