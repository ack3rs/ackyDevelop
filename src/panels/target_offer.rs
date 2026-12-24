//! The offer to add a target to the Makefile (#60): the lines it would add,
//! and which program they're for when that isn't clear.

use super::dialog::{self, Button, Tone};
use std::path::Path;

use egui::{CornerRadius, RichText, Ui};

use crate::makefile::{self, Addition};
use crate::theme;

/// The target that's wanted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Run,
    Debug,
}

impl Wanted {
    pub fn name(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Debug => "debug",
        }
    }
}

/// An offer waiting for a yes.
pub struct Offer {
    pub wanted: Wanted,
    /// The Makefile as it was when asked; None: there isn't one.
    makefile: Option<String>,
    /// The programs to choose from; the Makefile's own `go run` wins.
    packages: Vec<String>,
    package: usize,
    /// Run the target once it's added.
    pub start: bool,
}

impl Offer {
    pub fn new(wanted: Wanted, root: &Path, makefile: Option<String>, start: bool) -> Self {
        let known = makefile.as_deref().is_some_and(|m| {
            // Its package, arguments and flags are the ones to debug with.
            makefile::go_run(m).is_some()
        });
        Self {
            packages: if known {
                Vec::new()
            } else {
                makefile::main_packages(root)
            },
            wanted,
            makefile,
            package: 0,
            start,
        }
    }

    fn package(&self) -> &str {
        self.packages.get(self.package).map_or(".", |p| p)
    }

    /// What to add to `makefile` (as it is now).
    pub fn addition(&self, root: &Path, makefile: &str) -> Addition {
        match self.wanted {
            Wanted::Run => makefile::run_addition(makefile, self.package()),
            Wanted::Debug => {
                makefile::debug_addition(makefile, self.package(), &makefile::app_name(root))
            }
        }
    }

    /// The Makefile to create when there isn't one.
    pub fn whole(&self, root: &Path) -> String {
        makefile::go_template(root, self.package())
    }
}

/// Draw the offer. Some(true) adds the target, Some(false) closes it.
pub fn show(ctx: &egui::Context, offer: &mut Offer, root: &Path) -> Option<bool> {
    let c = theme::c();
    let mut answer = None;
    let modal = dialog::show(ctx, "target_offer", 620.0, |ui| {
        let (title, lines) = match &offer.makefile {
            Some(m) => {
                let add = offer.addition(root, m);
                let title = format!("Add a “{}” target to the Makefile?", add.name);
                (title, add.text)
            }
            None => ("Create a Makefile?".to_owned(), offer.whole(root)),
        };
        let glyph = match offer.wanted {
            Wanted::Run => egui_phosphor::regular::PLAY,
            Wanted::Debug => dialog::icon::DEBUG,
        };
        dialog::header(ui, glyph, Tone::Ask, title);
        dialog::text(
            ui,
            match &offer.makefile {
                Some(_) if offer.wanted == Wanted::Run => "It runs the program in a terminal.",
                Some(_) => {
                    "It runs the program under Delve in a terminal, and the Debug window opens."
                }
                None => {
                    "The project has no Makefile. This one has some starter targets, with one for \
                 debugging."
                }
            },
        );
        if offer.packages.len() > 1 {
            dialog::caption(ui, "Which program?");
            egui::ScrollArea::vertical()
                .id_salt("programs")
                .max_height(110.0)
                .show(ui, |ui| {
                    for (i, package) in offer.packages.iter().enumerate() {
                        ui.radio_value(&mut offer.package, i, package);
                    }
                });
        }
        ui.add_space(6.0);
        preview(ui, lines.trim(), c.green);
        ui.add_space(6.0);
        let verb = if offer.makefile.is_some() {
            "Add"
        } else {
            "Create"
        };
        let verb = if offer.start {
            match offer.wanted {
                Wanted::Run => format!("{verb} and Run"),
                Wanted::Debug => format!("{verb} and Debug"),
            }
        } else {
            verb.to_owned()
        };
        dialog::footer(ui, |ui| {
            if dialog::button(ui, &verb, Button::Main, true).clicked() {
                answer = Some(true);
            }
            if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                answer = Some(false);
            }
        });
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            answer = Some(true);
        }
    });
    if modal.should_close() {
        answer.get_or_insert(false);
    }
    answer
}

/// The lines, as they'd be in the file.
fn preview(ui: &mut Ui, lines: &str, colour: egui::Color32) {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    egui::Frame::new()
        .fill(colour.gamma_multiply(0.12))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::both()
                .id_salt("lines")
                .max_height(320.0)
                .show(ui, |ui| {
                    let text = RichText::new(lines.replace('\t', "    "))
                        .font(font)
                        .color(theme::c().text);
                    ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend));
                });
        });
}

/// The offer to install Delve. Some(true) runs the command in a terminal.
pub fn show_delve(ctx: &egui::Context) -> Option<bool> {
    let mut answer = None;
    let modal = dialog::show(ctx, "install_delve", 520.0, |ui| {
        dialog::header(ui, dialog::icon::DEBUG, Tone::Ask, "Install Delve?");
        dialog::text(
            ui,
            "Debugging needs Delve (dlv), Go's debugger, and it wasn't found. If you have it \
             somewhere else, set its path in Settings › Go, HTML & HTMX.",
        );
        ui.add_space(6.0);
        preview(ui, crate::dap::INSTALL, theme::c().green);
        dialog::footer(ui, |ui| {
            if dialog::button(ui, "Install in Terminal", Button::Main, true).clicked() {
                answer = Some(true);
            }
            if dialog::button(ui, "Cancel", Button::Plain, true).clicked() {
                answer = Some(false);
            }
        });
    });
    if modal.should_close() {
        answer.get_or_insert(false);
    }
    answer
}
