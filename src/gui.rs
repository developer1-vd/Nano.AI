//! Graphical desktop window (egui/eframe).

use crate::config::Config;
use crate::message::{Message, Role};
use crate::pet::{Activity, Mood, Pet};
use crate::providers;
use anyhow::Result;
use eframe::egui;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// UI-independent chat state, so the logic is testable without a window.
pub struct ChatState {
    pub cfg: Config,
    pub history: Vec<Message>,
    pub error: Option<String>,
    rx: Option<Receiver<Result<String, String>>>,
}

impl ChatState {
    pub fn new(cfg: Config) -> Self {
        Self {
            cfg,
            history: Vec::new(),
            error: None,
            rx: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    pub fn clear(&mut self) {
        if !self.busy() {
            self.history.clear();
            self.error = None;
        }
    }

    /// Queue `text` and run `backend(system, history)` on a worker thread.
    /// Returns false (and does nothing) if the text is blank or a reply is pending.
    pub fn send_with<F>(&mut self, text: &str, backend: F) -> bool
    where
        F: FnOnce(Option<String>, Vec<Message>) -> Result<String> + Send + 'static,
    {
        let text = text.trim();
        if text.is_empty() || self.busy() {
            return false;
        }
        self.error = None;
        self.history.push(Message::user(text));
        let (system, history) = (self.cfg.system.clone(), self.history.clone());
        let (tx, rx) = channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(backend(system, history).map_err(|e| format!("{e:#}")));
        });
        true
    }

    /// Send using the configured provider.
    #[cfg(test)]
    pub fn send(&mut self, text: &str) -> bool {
        let cfg = self.cfg.clone();
        self.send_with(text, move |system, history| {
            providers::build(&cfg)?.chat(system.as_deref(), &history)
        })
    }

    /// Collect a finished reply, if any. Returns true when state changed.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("worker stopped unexpectedly".into()),
        };
        self.rx = None;
        match result {
            Ok(reply) => self.history.push(Message::assistant(reply)),
            Err(e) => {
                self.history.pop(); // keep history alternating; user can resend
                self.error = Some(e);
            }
        }
        true
    }
}

pub struct NanoApp {
    state: ChatState,
    input: String,
    /// Text of the last failed message, put back in the box.
    restore: Option<String>,
    /// Result of a background Google sign-in.
    signin: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    signin_msg: Option<String>,
    want_focus: bool,
    pet: Pet,
    replied_at: f64,
    /// In-flight microphone capture + transcription.
    listening: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    voice_msg: Option<String>,
}

const PROVIDERS: [(&str, &str); 7] = [
    ("claude", "Claude (API key)"),
    ("openai", "OpenAI (API key)"),
    ("gemini", "Gemini (API key)"),
    ("claude-account", "Claude account"),
    ("chatgpt-account", "ChatGPT account"),
    ("google-account", "Google account"),
    ("command", "Local LLM (command)"),
];

impl NanoApp {
    pub fn new(cfg: Config) -> Self {
        Self {
            state: ChatState::new(cfg),
            input: String::new(),
            restore: None,
            signin: None,
            signin_msg: None,
            want_focus: true,
            pet: Pet::new(0.0),
            replied_at: f64::NEG_INFINITY,
            listening: None,
            voice_msg: None,
        }
    }

    fn submit(&mut self, ctx: &egui::Context) {
        let text = std::mem::take(&mut self.input);
        let ctx = ctx.clone();
        let cfg = self.state.cfg.clone();
        let sent = self.state.send_with(&text, move |system, history| {
            let r = providers::build(&cfg).and_then(|p| p.chat(system.as_deref(), &history));
            ctx.request_repaint();
            r
        });
        if sent {
            self.restore = Some(text.trim().to_owned());
        } else {
            self.input = text;
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let busy = self.state.busy();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                let cur = PROVIDERS
                    .iter()
                    .find(|(k, _)| *k == self.state.cfg.provider)
                    .map(|(_, n)| *n)
                    .unwrap_or("Claude");
                egui::ComboBox::from_id_salt("provider")
                    .selected_text(cur)
                    .show_ui(ui, |ui| {
                        for (key, name) in PROVIDERS {
                            ui.selectable_value(
                                &mut self.state.cfg.provider,
                                key.to_string(),
                                name,
                            );
                        }
                    });
                if self.state.cfg.provider == "command" {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.state.cfg.command.run)
                            .hint_text("./my-rust-llm --flag")
                            .desired_width(200.0),
                    );
                }
                if self.state.cfg.provider == "google-account" {
                    if crate::auth::signed_in() {
                        if ui.button("Sign out").clicked() {
                            let _ = crate::auth::logout();
                        }
                    } else if self.signin.is_none() && ui.button("Sign in with Google").clicked() {
                        let (tx, rx) = channel();
                        let (g, ctx) = (self.state.cfg.google.clone(), ui.ctx().clone());
                        std::thread::spawn(move || {
                            let _ = tx.send(crate::auth::login(&g).map_err(|e| format!("{e:#}")));
                            ctx.request_repaint();
                        });
                        self.signin = Some(rx);
                        self.signin_msg = Some("Waiting for the browser…".into());
                    }
                }
                if ui.button("Open Servo").clicked() {
                    if let Err(e) = crate::plugins::launch(&self.state.cfg, "servo", &[]) {
                        self.signin_msg = Some(format!("{e:#}"));
                    }
                }
                if ui.button("New chat").clicked() {
                    self.state.clear();
                }
            });
        });
    }

    /// Bolt in a small strip with a speech bubble; click for a pat.
    fn bolt_strip(&mut self, ui: &mut egui::Ui, t: f32, working: bool) {
        use egui::{Color32, Stroke};
        let now = t as f64;
        let activity = if working {
            Activity::Working
        } else if self.state.error.is_some() {
            Activity::Error
        } else if now - self.replied_at < 5.0 {
            Activity::Done
        } else {
            Activity::Idle
        };
        self.pet.update(now, activity);
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 78.0), egui::Sense::click());
        if resp.clicked() {
            self.pet.poke(now);
        }
        let p = ui.painter_at(rect);
        draw_bolt(
            &p,
            egui::pos2(rect.left() + 40.0, rect.bottom() - 6.0),
            0.8,
            self.pet.mood(),
            t,
        );
        if self.pet.speaking(now) {
            let bx = rect.left() + 86.0;
            let galley = p.layout(
                self.pet.message().to_string(),
                egui::FontId::proportional(13.0),
                Color32::from_gray(225),
                (rect.right() - bx - 24.0).max(80.0),
            );
            let bub = egui::Rect::from_min_size(
                egui::pos2(bx, rect.center().y - galley.size().y / 2.0 - 8.0),
                galley.size() + egui::vec2(20.0, 16.0),
            );
            let fill = Color32::from_rgb(27, 27, 40);
            p.rect_filled(bub, 12.0, fill);
            p.rect_stroke(
                bub,
                12.0,
                Stroke::new(1.0, Color32::from_gray(60)),
                egui::StrokeKind::Inside,
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(bub.left() - 8.0, bub.center().y),
                    egui::pos2(bub.left() + 1.0, bub.center().y - 6.0),
                    egui::pos2(bub.left() + 1.0, bub.center().y + 6.0),
                ],
                fill,
                Stroke::NONE,
            ));
            p.galley(bub.min + egui::vec2(10.0, 8.0), galley, Color32::WHITE);
        }
    }

    fn messages(&self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if self.state.history.is_empty() && !self.state.busy() {
                    ui.add_space(70.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("Hi, I'm Nano.")
                                .size(30.0)
                                .color(egui::Color32::from_gray(235)),
                        );
                        ui.label(
                            egui::RichText::new("What can I help with?")
                                .size(17.0)
                                .color(egui::Color32::from_gray(130)),
                        );
                    });
                }
                for m in &self.state.history {
                    ui.add_space(10.0);
                    if m.role == Role::User {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&m.content)
                                        .size(15.0)
                                        .color(egui::Color32::from_gray(140)),
                                )
                                .selectable(true),
                            );
                        });
                    } else {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&m.content)
                                    .size(21.0)
                                    .color(egui::Color32::from_gray(240)),
                            )
                            .selectable(true),
                        );
                    }
                }
                if let Some(e) = &self.state.error {
                    ui.add_space(10.0);
                    ui.colored_label(egui::Color32::from_rgb(255, 120, 120), e);
                }
            });
    }
}

/// Soft, drifting multicolour glow in the style of Siri's orb.
/// Bolt, the little servo-bot, drawn at `base` (its feet) scaled by `sc`.
fn draw_bolt(p: &egui::Painter, base: egui::Pos2, sc: f32, mood: Mood, t: f32) {
    use egui::{vec2, Color32, Stroke};
    const ORANGE: Color32 = Color32::from_rgb(255, 140, 40);
    const STEEL: Color32 = Color32::from_rgb(120, 128, 142);
    const GREEN: Color32 = Color32::from_rgb(80, 220, 130);
    let v = |x: f32, y: f32| vec2(x * sc, y * sc);
    let dy = match mood {
        Mood::Happy => -(t * 9.0).sin().abs() * 14.0,
        Mood::Busy => (t * 14.0).sin() * 1.5,
        Mood::Content => (t * 2.0).sin() * 2.0,
        Mood::Sad => 2.0,
        Mood::Sleepy => (t * 1.0).sin() * 1.5,
    };
    let c = base + v(0.0, dy - 24.0);
    p.rect_filled(
        egui::Rect::from_center_size(base + v(0.0, 6.0), v(46.0 * (1.0 + dy / 90.0), 6.0)),
        3.0 * sc,
        Color32::from_black_alpha(90),
    );
    // antenna
    let top = c + v((t * 3.0).sin() * 2.0, -34.0);
    p.line_segment([c + v(0.0, -22.0), top], Stroke::new(2.0 * sc, STEEL));
    let glow = match mood {
        Mood::Happy => GREEN,
        Mood::Sad => Color32::from_rgb(110, 150, 255),
        Mood::Sleepy => Color32::from_gray(80),
        _ => ORANGE,
    };
    let pulse = 0.6 + 0.4 * (t * if mood == Mood::Busy { 10.0 } else { 3.0 }).sin();
    p.circle_filled(top, 7.0 * sc, glow.gamma_multiply(0.25 * pulse));
    p.circle_filled(top, 3.5 * sc, glow);
    // arms
    let up = if mood == Mood::Happy {
        -10.0 - (t * 9.0).sin().abs() * 4.0
    } else {
        6.0
    };
    for s in [-1.0f32, 1.0] {
        p.line_segment(
            [c + v(27.0 * s, 4.0), c + v(36.0 * s, up)],
            Stroke::new(4.0 * sc, STEEL),
        );
        p.circle_filled(c + v(36.0 * s, up), 4.0 * sc, STEEL);
    }
    // body + face plate
    let body = egui::Rect::from_center_size(c, v(56.0, 46.0));
    p.rect_filled(body, 14.0 * sc, ORANGE);
    p.rect_stroke(
        body,
        14.0 * sc,
        Stroke::new(2.0 * sc, Color32::from_rgb(200, 100, 20)),
        egui::StrokeKind::Inside,
    );
    let face = egui::Rect::from_center_size(c + v(0.0, -2.0), v(44.0, 28.0));
    p.rect_filled(face, 10.0 * sc, Color32::from_rgb(20, 22, 28));
    // eyes
    let blink = (t % 4.0) < 0.12;
    for dx in [-9.0f32, 9.0] {
        let e = face.center() + v(dx, -3.0);
        let w = Stroke::new(2.5 * sc, GREEN);
        match mood {
            Mood::Happy => {
                p.line_segment([e + v(-4.5, 2.5), e + v(0.0, -2.5)], w);
                p.line_segment([e + v(0.0, -2.5), e + v(4.5, 2.5)], w);
            }
            Mood::Sleepy => {
                p.line_segment([e + v(-4.0, 1.0), e + v(4.0, 1.0)], w);
            }
            _ if blink => {
                p.line_segment([e + v(-4.0, 0.0), e + v(4.0, 0.0)], w);
            }
            Mood::Busy => {
                let look = (t * 3.0).sin() * 2.5;
                p.rect_filled(
                    egui::Rect::from_center_size(e + v(look, 0.0), v(6.0, 6.0)),
                    1.5 * sc,
                    GREEN,
                );
            }
            Mood::Sad => {
                p.circle_filled(e + v(0.0, 1.0), 3.5 * sc, Color32::from_rgb(140, 170, 255));
                p.line_segment(
                    [
                        e + v(-5.0 * dx.signum(), -7.0),
                        e + v(4.0 * dx.signum(), -4.0),
                    ],
                    Stroke::new(1.5 * sc, STEEL),
                );
            }
            Mood::Content => {
                p.circle_filled(e, 3.5 * sc, GREEN);
            }
        }
    }
    // mouth
    let m = face.center() + v(0.0, 8.0);
    let line = Stroke::new(2.0 * sc, GREEN);
    let curve = |half: f32, f: &dyn Fn(f32) -> f32| -> Vec<egui::Pos2> {
        (0..=8)
            .map(|i| {
                let x = -half + 2.0 * half * i as f32 / 8.0;
                m + v(x, f(x))
            })
            .collect()
    };
    match mood {
        Mood::Happy => {
            p.add(egui::Shape::line(curve(7.0, &|x| 1.5 - x * x / 14.0), line));
        }
        Mood::Sad => {
            p.add(egui::Shape::line(curve(5.0, &|x| x * x / 10.0), line));
        }
        Mood::Sleepy => {
            p.circle_stroke(m, 2.0 * sc, line);
        }
        Mood::Busy => {
            p.line_segment([m + v(-4.0, 0.0), m + v(4.0, 0.0)], line);
        }
        Mood::Content => {
            p.add(egui::Shape::line(curve(5.0, &|x| 1.0 - x * x / 12.0), line));
        }
    }
    // extras
    match mood {
        Mood::Happy => {
            for k in 0..2 {
                let ph = (t * 0.9 + k as f32 * 0.5) % 1.0;
                let pos = c + v(
                    24.0 + k as f32 * 14.0 + (ph * 6.0).sin() * 4.0,
                    -30.0 - ph * 30.0,
                );
                p.text(
                    pos,
                    egui::Align2::CENTER_CENTER,
                    "<3",
                    egui::FontId::monospace(13.0 * sc),
                    Color32::from_rgb(255, 110, 150).gamma_multiply(1.0 - ph),
                );
            }
        }
        Mood::Sleepy => {
            for k in 0..3 {
                let ph = (t * 0.5 + k as f32 / 3.0) % 1.0;
                p.text(
                    c + v(30.0 + ph * 18.0, -20.0 - ph * 26.0),
                    egui::Align2::CENTER_CENTER,
                    "z",
                    egui::FontId::monospace((10.0 + k as f32 * 3.0) * sc),
                    STEEL.gamma_multiply(1.0 - ph),
                );
            }
        }
        Mood::Sad => {
            let ph = (t * 0.8) % 1.0;
            p.circle_filled(
                face.center() + v(-14.0, 4.0 + ph * 12.0),
                1.8 * sc,
                Color32::from_rgb(140, 170, 255).gamma_multiply(1.0 - ph),
            );
        }
        _ => {}
    }
}

fn draw_orb(painter: &egui::Painter, c: egui::Pos2, r: f32, t: f32, busy: bool) {
    const BLOBS: [([u8; 3], f32, f32, f32); 5] = [
        ([60, 200, 255], 0.9, 0.0, 0.34),
        ([150, 90, 255], 1.1, 1.4, 0.38),
        ([255, 80, 170], 0.8, 2.9, 0.32),
        ([255, 150, 60], 1.0, 4.2, 0.30),
        ([70, 110, 255], 1.2, 5.3, 0.36),
    ];
    let (speed, pulse) = if busy {
        (3.0, 1.0 + 0.07 * (t * 6.0).sin())
    } else {
        (1.0, 1.0 + 0.02 * (t * 1.5).sin())
    };
    let r = r * pulse;
    // outer halo
    for k in 0..14 {
        let f = k as f32 / 14.0;
        let a = (10.0 * (1.0 - f)) as u8;
        painter.circle_filled(
            c,
            r * (1.55 - 0.55 * f),
            egui::Color32::from_rgba_unmultiplied(120, 120, 255, a),
        );
    }
    for (rgb, s, ph, orbit) in BLOBS {
        let ang = t * s * speed * 0.8 + ph;
        let p = c + egui::vec2(ang.cos(), (ang * 1.3).sin()) * r * orbit;
        for k in 0..12 {
            let f = k as f32 / 12.0;
            let rad = r * (0.78 - 0.5 * f);
            painter.circle_filled(
                p,
                rad,
                egui::Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 16),
            );
        }
    }
    for k in 0..8 {
        let f = k as f32 / 8.0;
        painter.circle_filled(
            c,
            r * (0.38 - 0.3 * f),
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 18),
        );
    }
}

impl eframe::App for NanoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.state.poll() {
            self.want_focus = true;
            if self.state.error.is_some() {
                if let Some(t) = self.restore.take() {
                    self.input = t;
                }
            } else {
                self.restore = None;
                self.replied_at = ui.input(|i| i.time);
                let cfg = self.state.cfg.clone();
                if cfg.voice.enabled && cfg.voice.speak {
                    if let Some(m) = self.state.history.last() {
                        let text = m.content.clone();
                        std::thread::spawn(move || {
                            let _ = crate::voice::speak(&cfg, &text);
                        });
                    }
                }
            }
        }
        let ctx0 = ui.ctx().clone();
        let heard = self.listening.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(r) = heard {
            self.listening = None;
            match r {
                Ok(text) => {
                    self.voice_msg = None;
                    self.input = text;
                    self.submit(&ctx0);
                }
                Err(e) => self.voice_msg = Some(e),
            }
        }
        if let Some(rx) = &self.signin {
            if let Ok(r) = rx.try_recv() {
                self.signin = None;
                self.signin_msg = r.err().map(|e| format!("Sign-in failed: {e}"));
            }
        }
        let ctx = ui.ctx().clone();
        let time = ui.input(|i| i.time) as f32;
        ctx.request_repaint(); // keep the orb animating
        let bg = egui::Color32::from_rgb(10, 10, 18);
        let busy = self.state.busy();
        let listening = self.listening.is_some();

        egui::Panel::bottom("dock")
            .frame(egui::Frame::new().fill(bg).inner_margin(14.0))
            .show_separator_line(false)
            .show(ui, |ui| {
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 150.0),
                    egui::Sense::hover(),
                );
                draw_orb(
                    &ui.painter_at(rect),
                    rect.center(),
                    40.0,
                    time,
                    busy || listening,
                );
                ui.add_space(6.0);
                ui.visuals_mut().extreme_bg_color = egui::Color32::from_rgb(24, 24, 38);
                let wd = &mut ui.visuals_mut().widgets;
                for w in [&mut wd.inactive, &mut wd.hovered, &mut wd.active] {
                    w.corner_radius = egui::CornerRadius::same(24);
                }
                ui.visuals_mut().selection.stroke.color = egui::Color32::from_rgb(120, 140, 255);
                let r = ui.add_enabled(
                    !busy,
                    egui::TextEdit::singleline(&mut self.input)
                        .hint_text("Ask Nano…")
                        .font(egui::FontId::proportional(17.0))
                        .margin(egui::Margin::symmetric(16, 10))
                        .desired_width(f32::INFINITY),
                );
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.submit(&ctx);
                    self.want_focus = true;
                }
                if self.want_focus && !busy {
                    r.request_focus();
                    self.want_focus = false;
                }
                if self.state.cfg.voice.enabled {
                    ui.add_space(4.0);
                    ui.vertical_centered(|ui| {
                        let label = if listening {
                            format!("Listening… ({}s)", self.state.cfg.voice.seconds)
                        } else {
                            "Speak".to_string()
                        };
                        if ui
                            .add_enabled(!busy && !listening, egui::Button::new(label))
                            .clicked()
                        {
                            let (tx, rx) = channel();
                            let (cfg, ctx) = (self.state.cfg.clone(), ctx.clone());
                            std::thread::spawn(move || {
                                let _ = tx
                                    .send(crate::voice::listen(&cfg).map_err(|e| format!("{e:#}")));
                                ctx.request_repaint();
                            });
                            self.listening = Some(rx);
                            self.voice_msg = None;
                        }
                        if let Some(m) = &self.voice_msg {
                            ui.colored_label(egui::Color32::from_rgb(255, 120, 120), m);
                        }
                    });
                }
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(bg)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        ui.menu_button("Settings", |ui| {
                            ui.set_min_width(260.0);
                            self.top_bar(ui);
                            if let Some(m) = &self.signin_msg {
                                ui.label(m);
                            }
                        });
                    });
                });
                self.bolt_strip(ui, time, busy || listening);
                self.messages(ui);
            });
    }
}

pub fn run(cfg: Config) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Nano.AI")
            .with_app_id("io.github.developer1_vd.NanoAI")
            .with_inner_size([440.0, 640.0])
            .with_min_inner_size([320.0, 360.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Nano.AI",
        options,
        Box::new(|_| Ok(Box::new(NanoApp::new(cfg)))),
    )
    .map_err(|e| anyhow::anyhow!("GUI error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait(s: &mut ChatState) {
        let end = Instant::now() + Duration::from_secs(5);
        while !s.poll() {
            assert!(Instant::now() < end, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn reply_is_appended() {
        let mut s = ChatState::new(Config::default());
        assert!(s.send_with("  hello ", |_, h| Ok(format!("echo {}", h[0].content))));
        assert!(s.busy());
        wait(&mut s);
        assert!(!s.busy());
        assert_eq!(
            s.history,
            vec![Message::user("hello"), Message::assistant("echo hello")]
        );
    }

    #[test]
    fn blank_and_concurrent_sends_are_ignored() {
        let mut s = ChatState::new(Config::default());
        assert!(!s.send_with("   ", |_, _| Ok("x".into())));
        assert!(s.send_with("a", |_, _| {
            std::thread::sleep(Duration::from_millis(50));
            Ok("b".into())
        }));
        assert!(!s.send_with("c", |_, _| Ok("d".into())));
        wait(&mut s);
        assert_eq!(s.history.len(), 2);
    }

    #[test]
    fn failure_rolls_back_and_reports() {
        let mut s = ChatState::new(Config::default());
        s.send_with("hi", |_, _| Err(anyhow::anyhow!("boom")));
        wait(&mut s);
        assert!(s.history.is_empty());
        assert_eq!(s.error.as_deref(), Some("boom"));
    }

    #[test]
    fn local_command_end_to_end() {
        let mut cfg = Config::default();
        cfg.provider = "command".into();
        cfg.command.run = "sh -c 'cat >/dev/null; echo local reply'".into();
        let mut s = ChatState::new(cfg);
        assert!(s.send("hi"));
        wait(&mut s);
        assert_eq!(s.history[1].content, "local reply");
    }

    #[test]
    fn clear_resets_when_idle() {
        let mut s = ChatState::new(Config::default());
        s.send_with("hi", |_, _| Ok("yo".into()));
        wait(&mut s);
        s.clear();
        assert!(s.history.is_empty());
    }
}
