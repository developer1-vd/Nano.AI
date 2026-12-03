//! Graphical desktop window (egui/eframe).

use crate::config::Config;
use crate::message::{Message, Role};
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
                if ui.button("New chat").clicked() {
                    self.state.clear();
                }
            });
        });
    }

    fn messages(&self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if self.state.history.is_empty() && !self.state.busy() {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.heading("Hi, I'm Nano.");
                        ui.label("Ask me anything.");
                    });
                }
                for m in &self.state.history {
                    let mine = m.role == Role::User;
                    let layout = if mine {
                        egui::Layout::right_to_left(egui::Align::TOP)
                    } else {
                        egui::Layout::left_to_right(egui::Align::TOP)
                    };
                    ui.with_layout(layout, |ui| {
                        let fill = if mine {
                            ui.visuals().selection.bg_fill
                        } else {
                            ui.visuals().faint_bg_color
                        };
                        egui::Frame::group(ui.style()).fill(fill).show(ui, |ui| {
                            ui.set_max_width(ui.available_width() * 0.8);
                            ui.add(egui::Label::new(&m.content).selectable(true).wrap());
                        });
                    });
                    ui.add_space(4.0);
                }
                if self.state.busy() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("thinking…");
                    });
                }
                if let Some(e) = &self.state.error {
                    ui.colored_label(ui.visuals().error_fg_color, format!("Error: {e}"));
                }
            });
    }
}

impl eframe::App for NanoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.state.poll() {
            if self.state.error.is_some() {
                if let Some(t) = self.restore.take() {
                    self.input = t;
                }
            } else {
                self.restore = None;
            }
        }
        if let Some(rx) = &self.signin {
            if let Ok(r) = rx.try_recv() {
                self.signin = None;
                self.signin_msg = r.err().map(|e| format!("Sign-in failed: {e}"));
            }
        }
        let ctx = ui.ctx().clone();
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            if let Some(m) = &self.signin_msg {
                ui.label(m);
            }
            ui.add_space(4.0);
        });
        egui::Panel::bottom("input").show(ui, |ui| {
            ui.add_space(6.0);
            let mut send = false;
            ui.horizontal(|ui| {
                let w = ui.available_width() - 70.0;
                let r = ui.add_enabled(
                    !self.state.busy(),
                    egui::TextEdit::multiline(&mut self.input)
                        .hint_text("Message Nano — Enter to send, Shift+Enter for newline")
                        .desired_rows(2)
                        .desired_width(w),
                );
                let enter = r.has_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                if enter {
                    // drop the newline the text box just inserted
                    while self.input.ends_with('\n') {
                        self.input.pop();
                    }
                }
                send = enter
                    || ui
                        .add_enabled(!self.state.busy(), egui::Button::new("Send"))
                        .clicked();
            });
            if send {
                self.submit(&ctx);
            }
            ui.add_space(6.0);
        });
        egui::CentralPanel::default().show(ui, |ui| self.messages(ui));
    }
}

pub fn run(cfg: Config) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Nano.AI")
            .with_inner_size([480.0, 640.0])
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
