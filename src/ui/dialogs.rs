//! Dialoge: Notausstieg (3 Schritte), gesperrte Seiten, https-Einrichtung, Meldungen.

use eframe::egui::{
    self, pos2, vec2, Align, Color32, CornerRadius, Event, Key, Layout, RichText, Stroke, TextEdit,
    Ui,
};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::theme::*;
use super::widgets::{ghost_button, solid_button};

pub const PHRASE: &str = "ICH BRECHE MEINEN FOKUS AB";
pub const MIN_REASON: usize = 10;
pub const COUNTDOWN_S: f32 = 30.0;

pub const HTTPS_CONSENT: &str = "Damit auf https-Seiten (YouTube, Instagram, ...) \"NEIN, NOCH NICHT! WEITER LERNEN!\" \
erscheint, installiert Focus Guard ein Zertifikat (Windows: Zertifikatsspeicher, Mac: Schlüsselbund, \
der Mac fragt dabei einmal nach deinem Passwort).\n\n\
•  Es gilt NUR für die Seiten aus deiner Liste. Für alles andere (Banking, Google, ...) ist es wertlos.\n\
•  Der Schlüssel der Zertifikatsstelle wird gleich nach dem Ausstellen gelöscht.\n\
•  Du kannst es unter \"Gesperrt\" jederzeit wieder entfernen.\n\n\
Ohne das zeigt der Browser bei YouTube & Co. nur \"Verbindung abgelehnt\". Gesperrt ist es trotzdem.";

pub enum Outcome<T> {
    Open,
    Cancel,
    Done(T),
}

// ---------- Notausstieg ----------

pub struct Emergency {
    pub step: u8,
    pub reason: String,
    pub phrase: String,
    countdown_from: Option<Instant>,
    pub remaining_min: u32,
}

impl Emergency {
    pub fn new(remaining_min: u32) -> Self {
        Emergency {
            step: 0,
            reason: String::new(),
            phrase: String::new(),
            countdown_from: None,
            remaining_min,
        }
    }

    fn left(&self) -> f32 {
        self.countdown_from
            .map(|t| (COUNTDOWN_S - t.elapsed().as_secs_f32()).max(0.0))
            .unwrap_or(COUNTDOWN_S)
    }

    /// Done(reason) = Fokus beenden.
    pub fn ui(&mut self, ui: &mut Ui) -> Outcome<String> {
        ui.set_width(width(ui, 560.0));
        ui.label(
            RichText::new(format!("Schritt {} von 3", self.step + 1))
                .font(bold(14.0))
                .color(MUTE),
        );
        super::widgets::rule(ui, 3.0);
        ui.add_space(6.0);
        let ok = match self.step {
            0 => {
                ui.label(RichText::new("Warum brichst du ab?").font(black(28.0)));
                ui.label(format!(
                    "Noch {} Min. Nur echte Notfälle: ein Anruf, den du annehmen musst, oder dass du etwas \
                     Gesperrtes jetzt wirklich brauchst. Schreib den Grund auf.",
                    self.remaining_min
                ));
                let r = ui.add(
                    TextEdit::multiline(&mut self.reason)
                        .hint_text(format!("Mindestens {MIN_REASON} Zeichen"))
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(12, 10)),
                );
                if self.reason.is_empty() && !r.has_focus() {
                    r.request_focus();
                }
                self.reason.trim().chars().count() >= MIN_REASON
            }
            1 => {
                ui.label(RichText::new("Tipp diesen Satz.").font(black(28.0)));
                ui.label("Einfügen geht nicht. Du musst ihn selbst tippen.");
                ui.label(RichText::new(PHRASE).font(black(22.0)));
                // Einfügen (Strg+V, Umschalt+Einfg) gar nicht erst ankommen lassen
                ui.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Paste(_))));
                let r = ui.add(
                    TextEdit::singleline(&mut self.phrase)
                        .desired_width(f32::INFINITY)
                        .font(bold(18.0))
                        .margin(egui::Margin::symmetric(12, 10)),
                );
                if self.phrase.is_empty() && !r.has_focus() {
                    r.request_focus();
                }
                self.phrase.trim().to_uppercase() == PHRASE
            }
            _ => {
                ui.label(RichText::new("Letzte Bremse.").font(black(28.0)));
                let left = self.left();
                if left > 0.0 {
                    ui.label(format!(
                        "Noch {} Sekunden. Überleg kurz, ob das wirklich nötig ist. Danach kannst du beenden.",
                        left.ceil() as u32
                    ));
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(50));
                } else {
                    ui.label(
                        "Jetzt kannst du den Fokus beenden. Die Seiten werden sofort freigegeben.",
                    );
                }
                super::widgets::progress(ui, 1.0 - left / COUNTDOWN_S);
                left <= 0.0
            }
        };
        ui.add_space(10.0);
        let mut out = Outcome::Open;
        ui.horizontal(|ui| {
            if ghost_button(ui, "Zurück zum Fokus", true).clicked() {
                out = Outcome::Cancel;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.step == 2 {
                    "Fokus beenden"
                } else {
                    "Weiter"
                };
                let enter = ok
                    && self.step < 2
                    && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
                if solid_button(ui, label, ok).clicked() || enter {
                    match self.step {
                        0 => self.step = 1,
                        1 => {
                            self.step = 2;
                            self.countdown_from = Some(Instant::now());
                        }
                        _ => out = Outcome::Done(self.reason.trim().to_string()),
                    }
                }
            });
        });
        out
    }
}

// ---------- Gesperrte Seiten ----------

/// Zeitplan-Einstellungen (nur im Lernen-Dialog)
pub struct SchedEdit {
    pub on: bool,
    pub from: String,
    pub to: String,
    /// Zeitplan sperrt gerade: dann nicht änderbar (sonst wäre es ein Schlupfloch)
    pub locked: bool,
    pub until: String,
}

pub struct Sites {
    /// "Lernen" / "Schneiden": welche Liste hier bearbeitet wird
    pub profile: &'static str,
    pub sched: Option<SchedEdit>,
    pub text: String,
    pub apps: AppPicker,
    /// gemerkte Fehlalarme
    pub learned: usize,
    pub msg: String,
    pub readonly: bool,
}

pub enum SitesAction {
    None,
    /// Seiten, Apps, Zeitplan (an, von, bis in Minuten) falls dieser Dialog ihn zeigt
    Save(Vec<String>, Vec<String>, Option<(bool, u32, u32)>),
    Cancel,
    HttpsOn(Vec<String>),
    HttpsOff,
    HttpsTest,
    Forget,
}

impl Sites {
    pub fn new(list: &[String], apps: &[String], readonly: bool) -> Self {
        Self::for_profile("Lernen", list, apps, readonly)
    }

    pub fn for_profile(
        profile: &'static str,
        list: &[String],
        apps: &[String],
        readonly: bool,
    ) -> Self {
        Sites {
            profile,
            sched: None,
            text: list.join("\n"),
            apps: AppPicker::new(apps),
            learned: crate::learn::count(),
            msg: if readonly {
                "Während des Fokus gesperrt. Das ist Absicht.".into()
            } else {
                String::new()
            },
            readonly,
        }
    }

    fn domains(&mut self) -> Option<Vec<String>> {
        let lines: Vec<&str> = self.text.lines().filter(|l| !l.trim().is_empty()).collect();
        let domains = crate::config::normalize_blocklist(&lines);
        let bad: Vec<&str> = lines
            .iter()
            .filter(|l| crate::config::normalize_domain(l).is_none())
            .map(|l| l.trim())
            .collect();
        if domains.is_empty() {
            self.msg = "Trag mindestens einen gültigen Link ein, z.B. youtube.com.".into();
            return None;
        }
        self.msg = if bad.is_empty() {
            String::new()
        } else {
            format!("Keine Domain, wird ignoriert: {}", bad.join(", "))
        };
        Some(domains)
    }

    pub fn ui(&mut self, ui: &mut Ui, https: HttpsState) -> SitesAction {
        ui.set_width(width(ui, 560.0));
        // App-Auswahl als eigene Seite: zusammen mit Liste und Zeitplan wäre der Dialog höher als das Fenster
        if self.apps.open {
            ui.label(RichText::new("Apps zum Sperren").font(black(28.0)));
            super::widgets::rule(ui, 3.0);
            ui.label(
                RichText::new(format!(
                    "Antippen zum An- und Abwählen. Gilt beim {}.",
                    self.profile
                ))
                .color(MUTE),
            );
            self.apps.ui(ui, self.readonly, "");
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if solid_button(ui, "Fertig", true).clicked() {
                    self.apps.open = false;
                }
            });
            return SitesAction::None;
        }
        ui.label(RichText::new(format!("Gesperrt beim {}", self.profile)).font(black(28.0)));
        super::widgets::rule(ui, 3.0);
        ui.label(
            RichText::new(
                "Ein Link pro Zeile. Ganze Adressen gehen auch, Focus Guard nimmt die Domain. www., m. und gängige \
                 Subdomains werden mitgesperrt.",
            )
            .color(MUTE),
        );
        // mit Zeitplan-Bereich etwas niedriger, damit der Dialog ins Fenster passt
        let list_h = if self.sched.is_some() { 130.0 } else { 200.0 };
        egui::ScrollArea::vertical()
            .id_salt("sites")
            .max_height(list_h)
            .show(ui, |ui| {
                ui.add_enabled(
                    !self.readonly,
                    TextEdit::multiline(&mut self.text)
                        .hint_text("https://www.youtube.com\ninstagram.com\ntiktok.com")
                        .desired_rows(if self.sched.is_some() { 5 } else { 7 })
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(12, 10)),
                );
            });
        ui.add_space(6.0);
        ui.label(RichText::new("Gesperrte Apps").font(bold(17.0)));
        ui.label(
            RichText::new("Werden im Fokus sofort beendet. Antippen zum Entfernen.").color(MUTE),
        );
        self.apps
            .ui(ui, self.readonly, "Apps zum Sperren auswählen …");
        if !self.msg.is_empty() {
            ui.label(RichText::new(&self.msg).font(bold(14.0)).color(RED));
        }
        let mut act = SitesAction::None;
        if self.learned > 0 {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(format!("Gelernte Fehlalarme: {}", self.learned));
                if ghost_button(ui, "Vergessen", !self.readonly).clicked() {
                    act = SitesAction::Forget;
                    self.learned = 0;
                }
            });
        }
        if let Some(sc) = &mut self.sched {
            super::widgets::rule(ui, 2.0);
            ui.label(RichText::new("Zeitplan").font(bold(17.0)));
            if sc.locked {
                ui.label(
                    RichText::new(format!(
                        "Läuft gerade bis {} Uhr. Liste und Zeitplan lassen sich danach ändern.",
                        sc.until
                    ))
                    .color(MUTE),
                );
            } else {
                ui.label(
                    RichText::new("Diese Seiten auch ohne Fokus täglich sperren. Auf der Sperrseite gibt es sie mit Grund kurz frei.")
                        .color(MUTE),
                );
            }
            ui.add_enabled_ui(!sc.locked && !self.readonly, |ui| {
                ui.horizontal(|ui| {
                    if super::widgets::chip(ui, if sc.on { "An" } else { "Aus" }, sc.on).clicked() {
                        sc.on = !sc.on;
                    }
                    ui.label("täglich von");
                    ui.add(
                        TextEdit::singleline(&mut sc.from)
                            .desired_width(76.0)
                            .hint_text("9:00"),
                    );
                    ui.label("bis");
                    ui.add(
                        TextEdit::singleline(&mut sc.to)
                            .desired_width(76.0)
                            .hint_text("21:00"),
                    );
                    ui.label("Uhr");
                });
            });
        }
        super::widgets::rule(ui, 2.0);
        match https {
            HttpsState::Unsupported => {
                ui.label("Sperrseite bei https: nur unter Windows und macOS. Bei http erscheint sie immer.");
            }
            HttpsState::Busy => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Zertifikat wird bearbeitet ...");
                });
            }
            HttpsState::On => {
                ui.label(
                    "Sperrseite bei https: eingerichtet. Das Zertifikat gilt nur für deine Liste.",
                );
                ui.horizontal(|ui| {
                    if ghost_button(ui, "Zertifikat entfernen", !self.readonly).clicked() {
                        act = SitesAction::HttpsOff;
                    }
                    if ghost_button(ui, "Testen", true).clicked() {
                        act = SitesAction::HttpsTest;
                    }
                });
            }
            HttpsState::Off => {
                ui.label(
                    "Sperrseite bei https: NICHT eingerichtet. Bei YouTube & Co. zeigt der Browser dann nur \
                     \"Verbindung abgelehnt\" statt der Nachricht. Gesperrt ist es trotzdem.",
                );
                // auch im Fokus erlaubt: macht die Sperre nur sichtbarer, nie schwächer
                if ghost_button(ui, "Für https einrichten", true).clicked() {
                    if let Some(d) = self.domains() {
                        act = SitesAction::HttpsOn(d);
                    }
                }
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let close = if self.readonly {
                "Schließen"
            } else {
                "Abbrechen"
            };
            if ghost_button(ui, close, true).clicked() {
                act = SitesAction::Cancel;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if solid_button(ui, "Speichern", !self.readonly).clicked() {
                    if let Some(d) = self.domains() {
                        let sched = match &self.sched {
                            Some(sc) if !sc.locked => {
                                match (parse_clock(&sc.from), parse_clock(&sc.to)) {
                                    (Some(f), Some(t)) if f != t => Some(Some((sc.on, f, t))),
                                    _ => None,
                                }
                            }
                            _ => Some(None),
                        };
                        if sched.is_none() {
                            self.msg = "Uhrzeiten so eintragen: 9:00 und 21:00.".into();
                        } else {
                            act = SitesAction::Save(d, self.apps.selected.clone(), sched.flatten());
                        }
                    }
                }
            });
        });
        act
    }
}

// ---------- Ausschnitt des eigenen Tons ----------

/// "1:02"
fn mmss(s: f32) -> String {
    let s = s.max(0.0).round() as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

type Loaded = Arc<Mutex<Option<Result<Arc<crate::alarm::ClipSource>, String>>>>;

/// Wellenform mit verschiebbarem Fenster (wie die Track-Vorschau bei Spotify).
pub struct ClipEditor {
    pub name: String,
    loaded: Loaded,
    peaks: Vec<f32>,
    pub start: f32,
    pub len: f32,
    /// Start noch nicht gesetzt: beim Laden den lautesten Teil vorschlagen
    suggest: bool,
    grab: Option<f32>,
}

pub enum ClipAction {
    None,
    Preview,
    Save,
    Cancel,
}

impl ClipEditor {
    /// Datei im Hintergrund einlesen. `start` None = lautesten Teil vorschlagen.
    pub fn open(
        path: std::path::PathBuf,
        name: String,
        start: Option<f32>,
        len: f32,
        ctx: &egui::Context,
    ) -> Self {
        let loaded: Loaded = Arc::new(Mutex::new(None));
        let slot = loaded.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = crate::alarm::ClipSource::load(&path).map(Arc::new);
            if let Ok(mut g) = slot.lock() {
                *g = Some(r);
            }
            ctx.request_repaint();
        });
        ClipEditor {
            name,
            loaded,
            peaks: Vec::new(),
            start: start.unwrap_or(0.0),
            len,
            suggest: start.is_none(),
            grab: None,
        }
    }

    pub fn source(&self) -> Option<Arc<crate::alarm::ClipSource>> {
        self.loaded
            .lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|r| r.as_ref().ok().cloned()))
    }
}

/// `playing`: läuft gerade die Vorschau? (Knopf zeigt dann "Stopp")
pub fn clip_editor(ui: &mut Ui, e: &mut ClipEditor, playing: bool) -> ClipAction {
    // Leertaste = Anhören/Stopp. Vorher abfangen, sonst löst sie zusätzlich den fokussierten Knopf aus.
    let space = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Space));
    if playing {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
    ui.set_width(width(ui, 560.0));
    ui.label(RichText::new("Ausschnitt wählen").font(black(26.0)));
    super::widgets::rule(ui, 3.0);
    ui.label(RichText::new(&e.name).font(bold(14.0)));
    ui.label(
        RichText::new(
            "Zieh das helle Fenster auf die Stelle, die spielen soll, wenn der Fokus fertig ist. Leertaste: anhören / stoppen.",
        )
        .color(MUTE),
    );
    ui.add_space(8.0);
    let mut act = ClipAction::None;
    let state = e.loaded.lock().ok().and_then(|g| {
        g.as_ref()
            .map(|r| r.as_ref().map(|s| s.clone()).map_err(|m| m.clone()))
    });
    let src = match state {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Datei wird gelesen …").color(MUTE));
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(150));
            None
        }
        Some(Err(m)) => {
            ui.label(RichText::new(m).font(bold(14.0)).color(RED));
            None
        }
        Some(Ok(s)) => Some(s),
    };
    if let Some(src) = &src {
        let total = src.secs();
        if e.peaks.is_empty() {
            e.peaks = src.peaks(160);
            if e.suggest {
                e.start = src.loudest(e.len);
                e.suggest = false;
            }
            (e.start, e.len) = src.clamp(e.start, e.len);
        }
        // Wellenform
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 96.0), egui::Sense::click_and_drag());
        let to_s = |x: f32| ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) * total;
        let to_x = |s: f32| rect.left() + s / total.max(0.001) * rect.width();
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = to_s(pos.x);
            if resp.drag_started() || resp.clicked() {
                // Im Fenster gegriffen: mitziehen; daneben: Fenster dorthin (Mitte unter den Zeiger)
                e.grab = Some(if t >= e.start && t <= e.start + e.len {
                    t - e.start
                } else {
                    e.len / 2.0
                });
            }
            if let Some(g) = e.grab {
                e.start = src.clamp(t - g, e.len).0;
            }
        }
        if resp.drag_stopped() || resp.clicked() {
            e.grab = None;
        }
        let p = ui.painter_at(rect);
        let n = e.peaks.len().max(1);
        let bw = rect.width() / n as f32;
        let (wa, wb) = (to_x(e.start), to_x(e.start + e.len));
        for (i, v) in e.peaks.iter().enumerate() {
            let x = rect.left() + (i as f32 + 0.5) * bw;
            let h = (v * (rect.height() - 8.0)).max(2.0);
            let inside = x >= wa && x <= wb;
            let col = if inside { INK } else { LINE };
            p.line_segment(
                [
                    pos2(x, rect.center().y - h / 2.0),
                    pos2(x, rect.center().y + h / 2.0),
                ],
                Stroke::new((bw * 0.6).max(1.0), col),
            );
        }
        let win = egui::Rect::from_min_max(pos2(wa, rect.top()), pos2(wb, rect.bottom()));
        p.rect_filled(win, CornerRadius::same(8), INK.gamma_multiply(0.10));
        p.rect_stroke(
            win,
            CornerRadius::same(8),
            Stroke::new(2.0, INK),
            egui::StrokeKind::Inside,
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(if e.grab.is_some() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(mmss(e.start)).font(bold(14.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(mmss(e.start + e.len)).font(bold(14.0)));
                ui.label(RichText::new(format!("von {}", mmss(total))).color(MUTE));
            });
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Länge").font(bold(14.0)));
            for l in crate::alarm::CLIP_LENGTHS {
                let lf = l as f32;
                // länger als das Lied geht auch: dann eben bis zum Ende
                let on = (e.len - lf.min(total)).abs() < 0.05;
                let label = if l < 60 {
                    format!("{l} s")
                } else {
                    format!("{} Min.", l / 60)
                };
                let r = super::widgets::chip(ui, &label, on);
                if r.clicked() {
                    let mid = e.start + e.len / 2.0;
                    (e.start, e.len) = src.clamp(mid - lf / 2.0, lf);
                }
            }
        });
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if ghost_button(ui, "Abbrechen", true).clicked() {
            act = ClipAction::Cancel;
        }
        if ghost_button(ui, if playing { "Stopp" } else { "Anhören" }, src.is_some()).clicked()
            || (space && src.is_some())
        {
            act = ClipAction::Preview;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if solid_button(ui, "Übernehmen", src.is_some()).clicked() {
                act = ClipAction::Save;
            }
        });
    });
    act
}

// ---------- App-Auswahl ----------

/// Längste Chip-Beschriftung; längere Namen werden gekürzt (ganzer Name als Hinweis beim Drüberfahren)
const SHORT: usize = 26;

fn short(s: &str) -> String {
    if s.chars().count() > SHORT {
        s.chars().take(SHORT - 1).collect::<String>() + "…"
    } else {
        s.to_string()
    }
}

/// Apps anhaken statt Namen abtippen: gefundene Programme (installiert + laufend), Suche, eigene Namen.
pub struct AppPicker {
    /// Einträge der Liste (normalisiert, z. B. "whatsapp")
    pub selected: Vec<String>,
    found: Arc<Mutex<Option<Vec<crate::installed::Found>>>>,
    scanning: bool,
    /// Auswahl aufgeklappt (Liste der gefundenen Programme sichtbar)
    pub open: bool,
    query: String,
    own: String,
    msg: String,
}

impl AppPicker {
    pub fn new(selected: &[String]) -> Self {
        AppPicker {
            selected: selected.to_vec(),
            found: Arc::new(Mutex::new(None)),
            scanning: false,
            open: false,
            query: String::new(),
            own: String::new(),
            msg: String::new(),
        }
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        let slot = self.found.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let list = crate::installed::scan();
            if let Ok(mut g) = slot.lock() {
                *g = Some(list);
            }
            ctx.request_repaint();
        });
    }

    fn label_of(&self, id: &str) -> String {
        self.found
            .lock()
            .ok()
            .and_then(|g| {
                g.as_ref()
                    .and_then(|v| v.iter().find(|f| f.id == id).map(|f| f.label.clone()))
            })
            .unwrap_or_else(|| crate::apps::display_name(id))
    }

    pub fn ui(&mut self, ui: &mut Ui, readonly: bool, open_label: &str) {
        // gewählte Apps als Chips, antippen entfernt
        let mut remove: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            if self.selected.is_empty() {
                ui.label(RichText::new("Keine.").color(MUTE));
            }
            for (i, id) in self.selected.iter().enumerate() {
                // Chip direkt (kein Unterbereich): nur so bricht die Zeile um, statt den Dialog breiter als das Fenster zu machen
                let label = short(&self.label_of(id));
                let text = if readonly {
                    label
                } else {
                    format!("{label}  ×")
                };
                let r = super::widgets::chip(ui, &text, true);
                if !readonly && r.on_hover_text("Entfernen").clicked() {
                    remove = Some(i);
                }
            }
        });
        if let Some(i) = remove {
            self.selected.remove(i);
        }
        if readonly {
            return;
        }
        if !self.open {
            ui.add_space(4.0);
            if ghost_button(ui, open_label, true).clicked() {
                self.open = true;
                self.start_scan(ui.ctx());
            }
            return;
        }
        self.start_scan(ui.ctx());
        ui.add(
            TextEdit::singleline(&mut self.query)
                .hint_text("Suchen …")
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(12, 8)),
        );
        let found = self.found.lock().ok().and_then(|g| g.clone());
        match found {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Suche Programme …").color(MUTE));
                });
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(200));
            }
            Some(list) => {
                let q = self.query.trim().to_lowercase();
                let hits: Vec<_> = list
                    .iter()
                    .filter(|f| {
                        q.is_empty() || f.label.to_lowercase().contains(&q) || f.id.contains(&q)
                    })
                    .collect();
                egui::ScrollArea::vertical()
                    .id_salt("app-picker")
                    .max_height(170.0)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if hits.is_empty() {
                                ui.label(
                                    RichText::new("Nichts gefunden. Unten selbst eintragen.")
                                        .color(MUTE),
                                );
                            }
                            for f in hits {
                                let on = self.selected.contains(&f.id);
                                let r = super::widgets::chip(ui, &short(&f.label), on);
                                let r = if f.label.chars().count() > SHORT {
                                    r.on_hover_text(&f.label)
                                } else {
                                    r
                                };
                                if r.clicked() {
                                    if on {
                                        self.selected.retain(|x| x != &f.id);
                                    } else {
                                        self.selected.push(f.id.clone());
                                    }
                                }
                            }
                        });
                    });
            }
        }
        ui.horizontal(|ui| {
            let r = ui.add(
                TextEdit::singleline(&mut self.own)
                    .hint_text("Name selbst eintragen, z. B. Discord")
                    .desired_width(220.0),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ghost_button(ui, "Hinzufügen", !self.own.trim().is_empty()).clicked() || enter)
                && !self.own.trim().is_empty()
            {
                match crate::apps::normalize_app(&self.own) {
                    Some(id) => {
                        if !self.selected.contains(&id) {
                            self.selected.push(id);
                        }
                        self.own.clear();
                        self.msg.clear();
                    }
                    None => {
                        self.msg = format!(
                        "\"{}\" kann nicht gesperrt werden (Systemprogramm oder ungültiger Name).",
                        self.own.trim()
                    )
                    }
                }
            }
        });
        if !self.msg.is_empty() {
            ui.label(RichText::new(&self.msg).font(bold(13.0)).color(RED));
        }
    }
}

/// Mega-Fokus: welche Apps laufen dürfen (pro Fokus-Art).
pub struct MegaApps {
    pub profile: crate::config::Profile,
    pub picker: AppPicker,
    pub readonly: bool,
}

/// Some(true) = speichern, Some(false) = abbrechen
pub fn mega_apps(ui: &mut Ui, m: &mut MegaApps) -> Option<bool> {
    ui.set_width(width(ui, 560.0));
    ui.label(RichText::new(format!("Mega-Fokus beim {}", m.profile.name())).font(black(26.0)));
    super::widgets::rule(ui, 3.0);
    ui.label(
        RichText::new(
            "Nur diese Apps dürfen im Mega-Fokus laufen, alles andere wird geschlossen. Focus Guard und die \
             Systemeinstellungen (WLAN, Bluetooth) laufen immer.",
        )
        .color(MUTE),
    );
    if m.readonly {
        ui.label(
            RichText::new("Während des Fokus gesperrt. Das ist Absicht.")
                .font(bold(14.0))
                .color(RED),
        );
    }
    ui.add_space(4.0);
    m.picker.ui(ui, m.readonly, "Apps auswählen …");
    ui.add_space(10.0);
    let mut r = None;
    ui.horizontal(|ui| {
        if ghost_button(
            ui,
            if m.readonly {
                "Schließen"
            } else {
                "Abbrechen"
            },
            true,
        )
        .clicked()
        {
            r = Some(false);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if solid_button(ui, "Speichern", !m.readonly).clicked() {
                r = Some(true);
            }
        });
    });
    r
}

#[derive(Clone, Copy, PartialEq)]
pub enum HttpsState {
    Unsupported,
    Busy,
    On,
    Off,
}

// ---------- einfache Meldungen ----------

/// Ja/Nein-Frage. Some(true) = Ja.
pub fn ask(ui: &mut Ui, title: &str, text: &str, yes: &str, no: &str) -> Option<bool> {
    ui.set_width(width(ui, 540.0));
    ui.label(RichText::new(title).font(black(24.0)));
    super::widgets::rule(ui, 3.0);
    ui.label(text);
    ui.add_space(8.0);
    let mut r = None;
    ui.horizontal(|ui| {
        if ghost_button(ui, no, true).clicked() {
            r = Some(false);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if solid_button(ui, yes, true).clicked() {
                r = Some(true);
            }
        });
    });
    r
}

pub fn message(ui: &mut Ui, title: &str, text: &str, error: bool) -> bool {
    ui.set_width(width(ui, 500.0));
    ui.label(
        RichText::new(title)
            .font(black(24.0))
            .color(if error { RED } else { INK }),
    );
    super::widgets::rule(ui, 3.0);
    ui.label(text);
    ui.add_space(8.0);
    let mut close = false;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let r = solid_button(ui, "OK", true);
            close = r.clicked() || ui.input(|i| i.key_pressed(Key::Enter));
        });
    });
    close
}

/// Dialogbreite: passt sich kleinen Fenstern an, nie breiter als `max`.
fn width(ui: &Ui, max: f32) -> f32 {
    (ui.ctx().content_rect().width() - 2.0 * 32.0 - 48.0).clamp(260.0, max)
}

pub fn modal_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PAPER)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(22))
        .inner_margin(egui::Margin::symmetric(32, 28))
        .shadow(egui::Shadow {
            offset: [0, 12],
            blur: 48,
            spread: 0,
            color: Color32::from_black_alpha(190),
        })
}

// ---------- Statistik ----------

/// "9", "9:30", "09.30", "21" -> Minuten nach Mitternacht
pub fn parse_clock(t: &str) -> Option<u32> {
    let t = t.trim().trim_end_matches("Uhr").trim().replace('.', ":");
    let (h, m) = t.split_once(':').unwrap_or((&t, "0"));
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h <= 24 && m < 60 && h * 60 + m <= 24 * 60).then_some(h * 60 + m)
}

/// Dauer lesbar: "45 min", "2 h", "1 h 20 min".
pub fn fmt_hm(min: f64) -> String {
    let m = min.max(0.0).round() as u64;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

fn tile(ui: &mut Ui, w: f32, value: &str, label: &str, alert: bool) {
    egui::Frame::new()
        .fill(FIELD)
        .corner_radius(CornerRadius::same(R))
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(w - 28.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(value).font(black(22.0)).color(if alert {
                    RED
                } else {
                    INK
                }));
                ui.label(RichText::new(label).font(bold(12.0)).color(MUTE));
            });
        });
}

/// Wochenübersicht. true = schließen.
pub fn stats(ui: &mut Ui, o: &crate::stats::Overview) -> bool {
    ui.set_width(width(ui, 520.0));
    let w = ui.available_width();
    ui.label(RichText::new("Deine Woche").font(black(24.0)));
    super::widgets::rule(ui, 3.0);
    if o.total_sessions == 0 {
        ui.add_space(6.0);
        ui.label("Noch keine Session. Drück Play und leg los, hier siehst du dann, wie viel du gelernt hast.");
    } else {
        ui.add_space(4.0);
        ui.label(
            RichText::new(fmt_hm(o.week_min))
                .font(black(40.0))
                .color(INK),
        );
        let diff = o.week_min - o.prev_week_min;
        let cmp = if o.prev_week_min < 1.0 {
            "gelernt in den letzten 7 Tagen".to_string()
        } else if diff.abs() < 1.0 {
            "genauso viel wie die 7 Tage davor".to_string()
        } else if diff > 0.0 {
            format!("{} mehr als die 7 Tage davor", fmt_hm(diff))
        } else {
            format!("{} weniger als die 7 Tage davor", fmt_hm(-diff))
        };
        ui.label(RichText::new(cmp).font(bold(13.0)).color(MUTE));
        ui.add_space(14.0);

        // Balken: Lernzeit pro Tag
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 150.0), egui::Sense::hover());
        let p = ui.painter();
        let top = o.days.iter().map(|d| d.minutes).fold(60.0, f64::max);
        let slot = w / 7.0;
        let bar_w = (slot * 0.56).min(44.0);
        let chart_h = rect.height() - 40.0;
        for (i, d) in o.days.iter().enumerate() {
            let cx = rect.left() + slot * (i as f32 + 0.5);
            let base = rect.top() + 18.0 + chart_h;
            let h = (d.minutes / top) as f32 * chart_h;
            let col = if d.today {
                INK
            } else {
                INK.gamma_multiply(0.45)
            };
            if d.minutes >= 0.5 {
                let r = egui::Rect::from_min_max(
                    egui::pos2(cx - bar_w / 2.0, base - h.max(6.0)),
                    egui::pos2(cx + bar_w / 2.0, base),
                );
                p.rect_filled(r, CornerRadius::same(8), col);
                let v = if d.minutes < 60.0 {
                    format!("{:.0}", d.minutes)
                } else {
                    format!(
                        "{:.0}:{:02.0}",
                        (d.minutes / 60.0).floor(),
                        d.minutes % 60.0
                    )
                };
                p.text(
                    egui::pos2(cx, r.top() - 3.0),
                    egui::Align2::CENTER_BOTTOM,
                    v,
                    bold(12.0),
                    col,
                );
            } else {
                p.rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(cx - bar_w / 2.0, base - 3.0),
                        egui::pos2(cx + bar_w / 2.0, base),
                    ),
                    CornerRadius::same(2),
                    LINE,
                );
            }
            p.text(
                egui::pos2(cx, base + 8.0),
                egui::Align2::CENTER_TOP,
                d.label,
                bold(13.0),
                if d.today { INK } else { MUTE },
            );
        }
        ui.add_space(10.0);

        // Kacheln
        let tw = (w - 10.0) / 2.0;
        let streak = match o.streak {
            1 => "1 Tag".to_string(),
            n => format!("{n} Tage"),
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            tile(ui, tw, &streak, "in Folge gelernt", false);
            tile(
                ui,
                tw,
                &format!("{} von {}", o.done_week, o.sessions_week),
                "Sessions durchgezogen",
                false,
            );
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            tile(
                ui,
                tw,
                &format!("{}×", o.phone_week),
                "am Handy erwischt",
                o.phone_week > 0,
            );
            tile(
                ui,
                tw,
                &o.emergencies_week.to_string(),
                "Notausstiege",
                o.emergencies_week > 0,
            );
        });
        ui.add_space(10.0);
        if o.cut_min_week >= 1.0 {
            ui.label(
                RichText::new(format!(
                    "Diese Woche: {} gelernt, {} geschnitten",
                    fmt_hm(o.week_min - o.cut_min_week),
                    fmt_hm(o.cut_min_week)
                ))
                .font(bold(13.0))
                .color(INK),
            );
        }
        ui.label(
            RichText::new(format!(
                "Insgesamt {} in {} Sessions · Längste: {} · Pausen diese Woche: {} · Fehlalarme: {} · Freigaben mit Grund: {}",
                fmt_hm(o.total_min),
                o.total_sessions,
                fmt_hm(o.best_min),
                fmt_hm(o.paused_min_week),
                o.false_week,
                o.unlocks_week
            ))
            .font(bold(12.0))
            .color(MUTE),
        );
    }
    ui.add_space(10.0);
    let mut close = false;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close = solid_button(ui, "Schließen", true).clicked()
                || ui.input(|i| i.key_pressed(Key::Enter));
        });
    });
    close
}

// ---------- Kamera wählen ----------

/// Kameraliste. Some(true) = übernehmen, Some(false) = abbrechen.
pub fn camera(ui: &mut Ui, names: &[String], sel: &mut u32, on: &mut bool) -> Option<bool> {
    ui.set_width(width(ui, 460.0));
    ui.label(RichText::new("Kamera").font(black(24.0)));
    super::widgets::rule(ui, 3.0);
    ui.label(RichText::new("Handy-Erkennung").font(bold(15.0)));
    ui.horizontal(|ui| {
        if super::widgets::chip(ui, "An", *on).clicked() {
            *on = true;
        }
        if super::widgets::chip(ui, "Aus", !*on).clicked() {
            *on = false;
        }
    });
    ui.label(
        RichText::new(if *on {
            "Schlägt Alarm, wenn du im Fokus am Handy hängst."
        } else {
            "Fokus ohne Kamera: Seiten und Apps sind gesperrt, das Handy wird nicht überwacht."
        })
        .font(bold(13.0))
        .color(MUTE),
    );
    ui.add_space(10.0);
    if !*on {
        // Kameraliste ausblenden, wenn sie eh nicht benutzt wird
    } else if names.is_empty() {
        ui.label("Keine Kamera gefunden. Ist eine angeschlossen? Nach dem Anstecken dieses Fenster neu öffnen.");
    } else {
        ui.label(
            RichText::new("Die Kamera muss dich und deine Hände sehen.")
                .font(bold(13.0))
                .color(MUTE),
        );
        ui.add_space(6.0);
        for (i, n) in names.iter().enumerate() {
            if super::widgets::chip(ui, n, *sel == i as u32).clicked() {
                *sel = i as u32;
            }
            ui.add_space(2.0);
        }
    }
    ui.add_space(10.0);
    let mut r = None;
    ui.horizontal(|ui| {
        if ghost_button(ui, "Abbrechen", true).clicked() {
            r = Some(false);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if solid_button(ui, "Übernehmen", !*on || !names.is_empty()).clicked() {
                r = Some(true);
            }
        });
    });
    r
}

// ---------- Fertig-Ton ----------

pub enum SoundAction {
    None,
    /// Ton zum Anhören abspielen
    Preview(crate::alarm::Sound),
    /// Eigene Audiodatei auswählen
    PickFile,
    /// Ausschnitt des eigenen Tons ändern
    EditClip,
    /// Fenster zu; true = übernehmen
    Close(bool),
}

pub fn sound(
    ui: &mut Ui,
    sel: &mut crate::alarm::Sound,
    secs: &mut u32,
    custom_name: &str,
) -> SoundAction {
    use crate::alarm::{Sound, DURATIONS};
    ui.set_width(width(ui, 460.0));
    ui.label(RichText::new("Fertig-Ton").font(black(24.0)));
    super::widgets::rule(ui, 3.0);
    let mut act = SoundAction::None;
    ui.label(RichText::new("Welcher Ton").font(bold(15.0)));
    ui.label(
        RichText::new("Klicken zum Anhören.")
            .font(bold(13.0))
            .color(MUTE),
    );
    ui.add_space(4.0);
    let has_custom = crate::alarm::has_custom();
    ui.horizontal_wrapped(|ui| {
        for s in Sound::ALL {
            if s == Sound::Eigen && !has_custom {
                continue; // erst nach dem Auswählen einer Datei
            }
            let r = super::widgets::chip(ui, s.name(), *sel == s);
            let r = if s == Sound::Eigen && !custom_name.is_empty() {
                r.on_hover_text(custom_name)
            } else {
                r
            };
            if r.clicked() {
                *sel = s;
                act = SoundAction::Preview(s);
            }
        }
    });
    ui.add_space(6.0);
    if cfg!(any(windows, target_os = "macos")) {
        ui.horizontal_wrapped(|ui| {
            if ghost_button(
                ui,
                if has_custom {
                    "Andere Datei …"
                } else {
                    "Eigene Datei …"
                },
                true,
            )
            .clicked()
            {
                act = SoundAction::PickFile;
            }
            if has_custom
                && crate::alarm::source_path().is_some()
                && ghost_button(ui, "Ausschnitt ändern …", true).clicked()
            {
                act = SoundAction::EditClip;
            }
        });
        // eigene Zeile: lange Dateinamen sollen umbrechen, nicht den Dialog breiter machen
        let hint = if has_custom && !custom_name.is_empty() {
            format!("Eigener Ton: {custom_name}")
        } else {
            "MP3, M4A, WAV, AIFF, FLAC, OGG. Danach wählst du den Ausschnitt.".to_string()
        };
        ui.add(egui::Label::new(RichText::new(hint).font(bold(13.0)).color(MUTE)).wrap());
    }
    ui.add_space(12.0);
    ui.add_enabled_ui(*sel != Sound::Aus, |ui| {
        ui.label(RichText::new("Wie lange").font(bold(15.0)));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (v, label) in DURATIONS {
                if super::widgets::chip(ui, label, *secs == v).clicked() {
                    *secs = v;
                }
            }
        });
        ui.label(
            RichText::new(if *secs == 0 {
                "Spielt einmal."
            } else {
                "Wiederholt sich so lange. Fenster \"Fertig\" wegklicken macht ihn sofort aus."
            })
            .font(bold(13.0))
            .color(MUTE),
        );
    });
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if ghost_button(ui, "Abbrechen", true).clicked() {
            act = SoundAction::Close(false);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if solid_button(ui, "Übernehmen", true).clicked() {
                act = SoundAction::Close(true);
            }
        });
    });
    act
}

#[cfg(test)]
mod stats_tests {
    #[test]
    fn clock_times_parse() {
        assert_eq!(super::parse_clock("9"), Some(540));
        assert_eq!(super::parse_clock("21:00"), Some(1260));
        assert_eq!(super::parse_clock("9.30 Uhr"), Some(570));
        assert_eq!(super::parse_clock("25"), None);
        assert_eq!(super::parse_clock("x"), None);
    }

    #[test]
    fn durations_read_naturally() {
        assert_eq!(super::fmt_hm(45.0), "45 min");
        assert_eq!(super::fmt_hm(120.0), "2 h");
        assert_eq!(super::fmt_hm(80.4), "1 h 20 min");
    }
}
