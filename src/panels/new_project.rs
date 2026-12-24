//! The Welcome screen's Clone Repository and New Project dialogs (#69).

use std::path::PathBuf;

use egui::{RichText, TextEdit, Ui};

use crate::git::clone;
use crate::new_project::{self, Job, Plan};
use crate::{theme, widgets};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Clone,
    New,
}

pub struct Dialog {
    kind: Kind,
    pub address: String,
    /// The project's folder; empty when cloning takes the repository's name.
    pub name: String,
    /// The folder it goes in.
    pub folder: String,
    go: bool,
    /// Empty for one made from the name.
    module: String,
    git: bool,
    job: Option<Job>,
    error: Option<String>,
    /// Put the cursor in the first field next frame.
    focus: bool,
}

pub enum Answer {
    /// Ask for the folder to put it in.
    Browse,
    Open(PathBuf),
    Close,
}

impl Dialog {
    pub fn new(kind: Kind, folder: String) -> Self {
        Self {
            kind,
            address: String::new(),
            name: String::new(),
            folder,
            go: false,
            module: String::new(),
            git: true,
            job: None,
            error: None,
            focus: true,
        }
    }

    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    fn name(&self) -> String {
        match (self.kind, self.name.trim()) {
            (Kind::Clone, "") => new_project::clone_name(&self.address),
            (_, name) => name.to_owned(),
        }
    }

    fn module(&self) -> String {
        match self.module.trim() {
            "" => new_project::module_path(self.name.trim()),
            module => module.to_owned(),
        }
    }

    fn plan(&self) -> Result<Plan, String> {
        if self.kind == Kind::Clone {
            clone::check_address(&self.address)?;
        }
        let to = new_project::destination(&self.folder, &self.name())?;
        Ok(match self.kind {
            Kind::Clone => Plan::Clone {
                address: self.address.trim().to_owned(),
                to,
            },
            Kind::New => Plan::New {
                to,
                module: match self.go {
                    true => {
                        let module = self.module();
                        new_project::check_module(&module)?;
                        Some(module)
                    }
                    false => None,
                },
                git: self.git,
            },
        })
    }

    /// Nothing typed yet, so nothing to complain about.
    fn blank(&self) -> bool {
        match self.kind {
            Kind::Clone => self.address.trim().is_empty(),
            Kind::New => self.name.trim().is_empty(),
        }
    }
}

pub fn show(ctx: &egui::Context, d: &mut Dialog) -> Option<Answer> {
    if let Some(result) = d.job.as_ref().and_then(Job::poll) {
        d.job = None;
        match result {
            Ok(path) => return Some(Answer::Open(path)),
            Err(e) => d.error = Some(e),
        }
    }
    let mut answer = None;
    let modal = super::dialog::show(ctx, "new_project", 480.0, |ui| {
        use super::dialog::{self, Tone};
        let (glyph, title) = match d.kind {
            Kind::Clone => (egui_phosphor::regular::DOWNLOAD_SIMPLE, "Clone Repository"),
            Kind::New => (dialog::icon::NEW_PROJECT, "New Project"),
        };
        dialog::header(ui, glyph, Tone::Ask, title);
        let idle = d.job.is_none();
        let enter = ui
            .add_enabled_ui(idle, |ui| fields(ui, d, &mut answer))
            .inner;
        let plan = d.plan();
        ui.add_space(6.0);
        if let Some(job) = &d.job {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(12.0));
                let line = job.progress();
                let line = if line.is_empty() {
                    "Starting…"
                } else {
                    &line
                };
                ui.add(egui::Label::new(widgets::dim(line)).truncate());
            });
        } else if let Some(e) = &d.error {
            egui::ScrollArea::vertical()
                .max_height(140.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(e).color(theme::c().red));
                });
        } else if let Err(e) = &plan
            && !d.blank()
        {
            ui.label(RichText::new(e).color(theme::c().red));
        }
        super::dialog::footer(ui, |ui| {
            use super::dialog::{self, Button};
            let label = match d.kind {
                Kind::Clone => "Clone",
                Kind::New => "Create",
            };
            let ready = d.job.is_none() && plan.is_ok();
            let clicked = dialog::button(ui, label, Button::Main, ready).clicked();
            if let Ok(plan) = plan
                && ready
                && (clicked || enter)
            {
                d.error = None;
                let ctx = ui.ctx().clone();
                d.job = Some(Job::start(plan, move || ctx.request_repaint()));
            }
            if dialog::button(ui, "Cancel", Button::Plain, true).clicked() && d.job.take().is_none()
            {
                answer = Some(Answer::Close);
            }
        });
    });
    // Only Cancel stops one that's running, not a stray click outside.
    if modal.should_close() && d.job.is_none() {
        answer = Some(Answer::Close);
    }
    answer
}

/// The form. True if Enter was pressed in one of its fields.
fn fields(ui: &mut Ui, d: &mut Dialog, answer: &mut Option<Answer>) -> bool {
    let mut left = false;
    let mut folder_left = false;
    let before = (d.address.clone(), d.name.clone(), d.folder.clone());
    egui::Grid::new("new_project_fields")
        .num_columns(2)
        .spacing([10.0, 8.0])
        .show(ui, |ui| {
            let mut field = |ui: &mut Ui, label: &str, text: &mut String, hint: String, width| {
                let label = ui.label(label);
                let edit = TextEdit::singleline(text)
                    .hint_text(hint)
                    .desired_width(width);
                let edit = ui.add(edit).labelled_by(label.id);
                left |= edit.lost_focus();
                edit
            };
            let mut first = None;
            if d.kind == Kind::Clone {
                let hint = "https://… or git@…".to_owned();
                first = Some(field(ui, "Address", &mut d.address, hint, 360.0));
                ui.end_row();
            }
            let hint = match d.kind {
                Kind::Clone => new_project::clone_name(&d.address),
                Kind::New => String::new(),
            };
            let name = field(ui, "Name", &mut d.name, hint, 360.0);
            if std::mem::take(&mut d.focus) {
                first.unwrap_or(name).request_focus();
            }
            ui.end_row();
            let label = ui.label("Folder");
            ui.horizontal(|ui| {
                let edit = TextEdit::singleline(&mut d.folder).desired_width(280.0);
                folder_left = ui.add(edit).labelled_by(label.id).lost_focus();
                if ui.button("Choose…").clicked() {
                    *answer = Some(Answer::Browse);
                }
            });
            ui.end_row();
            if d.kind == Kind::Clone {
                return;
            }
            ui.label("Type");
            ui.horizontal(|ui| {
                ui.radio_value(&mut d.go, false, "Empty");
                ui.radio_value(&mut d.go, true, "Go module")
                    .on_hover_text("go.mod, main.go, a Makefile and .gitignore");
            });
            ui.end_row();
            if d.go {
                let hint = new_project::module_path(d.name.trim());
                field(ui, "Module path", &mut d.module, hint, 360.0);
                ui.end_row();
            }
            ui.label("");
            widgets::checkbox(
                ui,
                egui::Checkbox::new(&mut d.git, "Make it a Git repository"),
            );
            ui.end_row();
        });
    if d.kind == Kind::Clone {
        ui.label(widgets::dim(
            "Git signs in the way it does in a terminal. Nothing is asked for or kept here.",
        ));
    }
    // What went wrong was about what was there before.
    if before != (d.address.clone(), d.name.clone(), d.folder.clone()) {
        d.error = None;
    }
    (left || folder_left) && ui.input(|i| i.key_pressed(egui::Key::Enter))
}
