//! The Debug tool window (#30): Resume / Pause, Step Over / Into / Out,
//! Stop; the stopped goroutine's call stack (click a frame to see its
//! variables and go to its line); the variables, expanding on demand;
//! watches, worked out at each stop; and a link to the terminal the program runs in (#60).

use std::path::PathBuf;

use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

use super::side_panel::{empty, header};
use crate::dap::{Debugger, Run, Variable};
use crate::{theme, widgets};

/// The project's watches (#60).
#[derive(Default)]
pub struct Watches {
    pub list: Vec<String>,
    /// What's being typed in the field.
    adding: String,
}

impl Watches {
    pub fn new(list: Vec<String>) -> Self {
        Self {
            list,
            adding: String::new(),
        }
    }

    /// Watch `expr`, unless it's there already.
    pub fn add(&mut self, expr: &str) {
        let expr = expr.trim();
        if !expr.is_empty() && !self.list.iter().any(|w| w == expr) {
            self.list.push(expr.to_owned());
        }
    }
}

/// What the panel asks the app to do.
pub enum DebugAction {
    /// Show this file at this line (a frame was picked).
    Open(PathBuf, usize),
    /// Show the terminal the program is running in (#60).
    Terminal,
}

/// Draw the panel for the debug session, if there is one. `terminal` is
/// the tab its program runs in, where its output is.
pub fn show(
    ui: &mut Ui,
    debugger: Option<&Debugger>,
    name: &str,
    terminal: Option<&str>,
    watches: &mut Watches,
) -> Option<DebugAction> {
    let c = theme::c();
    let mut action = None;
    let Some(d) = debugger else {
        empty(
            ui,
            "Start debugging with the bug button in the title bar, or run `make debug` in a terminal.",
        );
        return None;
    };
    let run = d.run();
    let stopped = matches!(run, Run::Stopped { .. });
    let running = run == Run::Running;
    let ended = matches!(run, Run::Ended(_));
    header(ui, |ui| {
        ui.label(widgets::dim(name));
        ui.add_space(8.0);
        let button = |ui: &mut Ui, glyph: &str, tip: &str, on: bool| {
            ui.add_enabled(on, egui::Button::new(glyph).frame_when_inactive(false))
                .on_hover_text(tip)
                .on_disabled_hover_text(tip)
                .clicked()
        };
        if button(ui, icon::PLAY, "Resume", stopped) {
            d.continue_();
        }
        if button(ui, icon::PAUSE, "Pause", running) {
            d.pause();
        }
        if button(ui, icon::ARROW_BEND_DOWN_RIGHT, "Step Over", stopped) {
            d.step_over();
        }
        if button(ui, icon::ARROW_DOWN, "Step Into", stopped) {
            d.step_into();
        }
        if button(ui, icon::ARROW_UP, "Step Out", stopped) {
            d.step_out();
        }
        if button(ui, icon::STOP, "Stop", !ended) {
            d.stop();
        }
        ui.add_space(8.0);
        let (text, colour) = match &run {
            Run::Starting => ("Starting…".to_owned(), c.text_dim),
            Run::Running => ("Running".to_owned(), c.green),
            Run::Stopped { reason, .. } => {
                let at = d
                    .position()
                    .map(|(p, l)| {
                        format!(
                            " at {}:{}",
                            p.file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                            l + 1
                        )
                    })
                    .unwrap_or_default();
                (format!("Paused{at} ({reason})"), c.orange)
            }
            Run::Ended(why) => (why.clone(), c.text_dim),
        };
        if matches!(run, Run::Starting) {
            ui.add(egui::Spinner::new().size(12.0));
        }
        ui.label(RichText::new(text).color(colour));
        if let Some(tab) = terminal {
            ui.add_space(8.0);
            let link =
                egui::Button::new(RichText::new(format!("Output in “{tab}”")).color(c.accent))
                    .frame_when_inactive(false);
            if ui
                .add(link)
                .on_hover_text("Show the terminal the program is running in")
                .clicked()
            {
                action = Some(DebugAction::Terminal);
            }
        }
    });
    ui.columns(3, |cols| {
        // Frames.
        let ui = &mut cols[0];
        ui.label(RichText::new("Frames").small().color(c.text_dim));
        egui::ScrollArea::vertical()
            .id_salt("debug_frames")
            .auto_shrink(false)
            .show(ui, |ui| {
                if let Run::Stopped { thread, .. } = run {
                    let goroutine = d
                        .goroutines()
                        .into_iter()
                        .find(|g| g.id == thread)
                        .map(|g| g.name)
                        .unwrap_or_else(|| format!("Goroutine {thread}"));
                    ui.label(widgets::dim(goroutine));
                }
                let current = d.frame();
                for f in d.frames() {
                    let file = f
                        .path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let label = format!("{}  {file}:{}", f.name, f.line + 1);
                    if ui.selectable_label(current == Some(f.id), label).clicked() {
                        d.select_frame(f.id);
                        if let Some(p) = f.path.clone() {
                            action = Some(DebugAction::Open(p, f.line));
                        }
                    }
                }
            });
        // Variables.
        let mut add = None;
        let ui = &mut cols[1];
        ui.label(RichText::new("Variables").small().color(c.text_dim));
        egui::ScrollArea::vertical()
            .id_salt("debug_vars")
            .auto_shrink(false)
            .show(ui, |ui| match d.locals() {
                Some(vars) if vars.is_empty() => {
                    ui.label(widgets::dim("No local variables"));
                }
                Some(vars) => {
                    for v in &vars {
                        variable(ui, d, v, 0, &mut add);
                    }
                }
                None if stopped => {
                    ui.add(egui::Spinner::new().size(12.0));
                }
                None => {
                    ui.label(widgets::dim("Pause to see variables"));
                }
            });
        if let Some(expr) = add {
            watches.add(&expr);
        }
        // Watches.
        let ui = &mut cols[2];
        ui.label(RichText::new("Watches").small().color(c.text_dim));
        egui::ScrollArea::vertical()
            .id_salt("debug_watches")
            .auto_shrink(false)
            .show(ui, |ui| show_watches(ui, d, watches, stopped));
    });
    action
}

/// The watches with their values, and a field to add one.
fn show_watches(ui: &mut Ui, d: &Debugger, watches: &mut Watches, stopped: bool) {
    let c = theme::c();
    let hint = if watches.list.is_empty() && stopped {
        "Add a watch: user.Name, len(items)…"
    } else {
        "Add a watch"
    };
    let field = ui.add(
        egui::TextEdit::singleline(&mut watches.adding)
            .hint_text(hint)
            .font(egui::TextStyle::Monospace)
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Add a watch"));
    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        let expr = std::mem::take(&mut watches.adding);
        watches.add(&expr);
        field.request_focus();
    }
    let mut remove = None;
    let mut add = None;
    for (i, expr) in watches.list.iter().enumerate() {
        ui.horizontal_top(|ui| {
            let close = ui.add(
                egui::Button::new(icon::X)
                    .small()
                    .frame_when_inactive(false),
            );
            let label = format!("Remove {expr}");
            close
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
            if close.on_hover_text(label.as_str()).clicked() {
                remove = Some(i);
            }
            ui.vertical(|ui| match d.watch(expr) {
                Some(Ok(v)) => variable(ui, d, &v, 0, &mut add),
                other => {
                    let note = match other {
                        Some(Err(why)) => format!("{expr}   {why}"),
                        _ => expr.clone(),
                    };
                    ui.add(
                        egui::Label::new(RichText::new(note).monospace().color(c.text_dim)).wrap(),
                    );
                }
            });
        });
    }
    if let Some(i) = remove {
        watches.list.remove(i);
    }
    if let Some(expr) = add {
        watches.add(&expr);
    }
}

/// `text` in at most `room` characters.
fn shorten(text: &str, room: usize) -> String {
    if text.chars().count() <= room {
        return text.to_owned();
    }
    let kept = text.chars().take(room.saturating_sub(1));
    kept.chain(['…']).collect()
}

/// Left of a variable for its fold arrow.
const ARROW: f32 = 18.0;

/// One variable, with its children under a fold. It's cut to the column;
/// hovering shows all of it. Its right-click menu puts what to watch in
/// `add`.
fn variable(ui: &mut Ui, d: &Debugger, v: &Variable, depth: usize, add: &mut Option<String>) {
    let c = theme::c();
    let mut job = egui::text::LayoutJob::default();
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let glyph = ui.fonts_mut(|f| f.glyph_width(&font, ' '));
    let room = ((ui.available_width() - ARROW - 14.0) / glyph).max(8.0) as usize;
    let full = format!("{} = {}  {}", v.name, v.value, v.kind);
    let name = shorten(&v.name, room * 2 / 3);
    let left = room.saturating_sub(name.chars().count() + 3);
    let value = shorten(&v.value, left);
    let left = left.saturating_sub(value.chars().count() + 2);
    let kind = shorten(&v.kind, left);
    let cut = name != v.name || value != v.value || kind != v.kind;
    job.append(&name, 0.0, egui::TextFormat::simple(font.clone(), c.purple));
    job.append(
        " = ",
        0.0,
        egui::TextFormat::simple(font.clone(), c.text_dim),
    );
    job.append(&value, 0.0, egui::TextFormat::simple(font.clone(), c.text));
    if !kind.is_empty() && left > 1 {
        job.append(
            &format!("  {kind}"),
            0.0,
            egui::TextFormat::simple(font, c.text_dim),
        );
    }
    let shown = if v.children > 0 && depth < 8 {
        egui::CollapsingHeader::new(job)
            .id_salt(("debug_var", v.children))
            .show(ui, |ui| {
                d.expand(v.children);
                match d.children(v.children) {
                    Some(kids) => {
                        for k in &kids {
                            variable(ui, d, k, depth + 1, add);
                        }
                    }
                    None => {
                        ui.add(egui::Spinner::new().size(10.0));
                    }
                }
            })
            .header_response
    } else {
        ui.horizontal(|ui| {
            ui.add_space(ARROW);
            ui.add(
                egui::Label::new(job)
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .sense(egui::Sense::click()),
            )
        })
        .inner
    };
    if !v.expr.is_empty() {
        shown.context_menu(|ui| {
            if ui.button("Add to Watches").clicked() {
                *add = Some(v.expr.clone());
                ui.close();
            }
        });
    }
    if cut {
        shown.on_hover_text(full);
    }
}
