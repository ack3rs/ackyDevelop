//! The AI panel (#29): a bottom tab with this window's answers from AI
//! prompts, newest first, each with Copy, Insert below and Ask again.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use egui::{RichText, Ui};

use crate::{theme, widgets};

/// One answer, and how to ask for it again.
#[derive(Clone, Debug, PartialEq)]
pub struct AiAnswer {
    /// The prompt's title.
    pub title: String,
    /// What it was run on: "add.go › func Add(…)".
    pub place: String,
    pub text: String,
    /// The file it was run in.
    pub path: Option<PathBuf>,
    /// The code it was sent, and where it was (chars), to find where
    /// Insert below goes.
    pub original: String,
    pub range: std::ops::Range<usize>,
    /// The file's version when it was sent.
    pub version: u64,
    /// What was sent: system prompt, user message and the file's path from
    /// the project.
    pub system: String,
    pub user: serde_json::Value,
    pub sent_path: String,
    /// The AI profile it came from, by id: Ask again asks it again, as it
    /// is set up now.
    pub profile: String,
}

/// What a click in the panel asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelAction {
    Copy(usize),
    InsertBelow(usize),
    AskAgain(usize),
}

#[derive(Default)]
pub struct AiPanel {
    pub answers: Vec<AiAnswer>,
    pub selected: usize,
    /// Ask again at work: which answer, and the reply on its way.
    pending: Option<(usize, Receiver<Result<String, String>>)>,
}

impl AiPanel {
    /// A new answer goes first and is shown.
    pub fn add(&mut self, answer: AiAnswer) {
        self.answers.insert(0, answer);
        self.selected = 0;
        if let Some((i, _)) = &mut self.pending {
            *i += 1;
        }
    }

    /// Ask for answer `i` again.
    pub fn ask_again(
        &mut self,
        i: usize,
        setup: &crate::ai_profiles::AiSetup,
        ctx: &egui::Context,
    ) {
        let Some(a) = self.answers.get(i) else {
            return;
        };
        let asked = crate::ai_prompts::Prompt {
            profile: a.profile.clone(),
            ..Default::default()
        };
        let reply = match setup.resolve(&asked) {
            Ok((config, _)) => crate::suggestions::ask(
                config,
                a.system.clone(),
                a.sent_path.clone(),
                a.user.clone(),
                ctx.clone(),
            ),
            Err(why) => {
                let (send, reply) = std::sync::mpsc::channel();
                let _ = send.send(Err(why));
                reply
            }
        };
        self.pending = Some((i, reply));
    }

    /// Ask again's answer, when it has come: Err is shown as a toast.
    pub fn poll(&mut self) -> Option<Result<(), (String, String)>> {
        let (i, rx) = self.pending.as_ref()?;
        let reply = rx.try_recv().ok()?;
        let i = *i;
        self.pending = None;
        let answer = self.answers.get_mut(i)?;
        Some(match reply {
            Ok(text) => {
                answer.text = text.trim().to_owned();
                Ok(())
            }
            Err(e) => Err((answer.title.clone(), e)),
        })
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<PanelAction> {
        let c = theme::c();
        if self.answers.is_empty() {
            ui.add_space(12.0);
            ui.label(widgets::dim(
                "Answers from your AI prompts show here. Right-click in the editor › AI.",
            ));
            return None;
        }
        self.selected = self.selected.min(self.answers.len() - 1);
        let mut action = None;
        let asking = self.pending.as_ref().map(|(i, _)| *i);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(240.0);
                egui::ScrollArea::vertical()
                    .id_salt("ai_answers")
                    .show(ui, |ui| {
                        for (i, a) in self.answers.iter().enumerate() {
                            let text = format!("{}\n{}", a.title, a.place);
                            if ui.selectable_label(self.selected == i, text).clicked() {
                                self.selected = i;
                            }
                        }
                    });
            });
            ui.separator();
            ui.vertical(|ui| {
                let i = self.selected;
                let a = &self.answers[i];
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&a.title).strong());
                    ui.label(widgets::dim(&a.place));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let again = if asking == Some(i) {
                            "Asking…"
                        } else {
                            "Ask again"
                        };
                        if ui
                            .add_enabled(asking.is_none(), egui::Button::new(again))
                            .clicked()
                        {
                            action = Some(PanelAction::AskAgain(i));
                        }
                        if ui
                            .add_enabled(a.path.is_some(), egui::Button::new("Insert below"))
                            .clicked()
                        {
                            action = Some(PanelAction::InsertBelow(i));
                        }
                        if ui.button("Copy").clicked() {
                            action = Some(PanelAction::Copy(i));
                        }
                    });
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("ai_answer")
                    .show(ui, |ui| {
                        ui.label(RichText::new(&a.text).color(c.text));
                    });
            });
        });
        action
    }
}
