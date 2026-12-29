//! Newer module versions in go.mod and go.work (#94), as the editor shows
//! them: a "!" in the run lane, a faint hint after the line, and the
//! popup a click on the "!" opens. The workspace works out the [`Marks`];
//! clicks come back as a [`ModAction`].

use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, RichText, Stroke, Ui, vec2};
use egui_phosphor::regular as icon;

use crate::gomod::LineState;
use crate::gomod::version::Bump;
use crate::theme;

/// A line with something newer (or being updated).
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub line: usize,
    /// Only `// indirect` modules: drawn dim.
    pub indirect: bool,
    /// After the line, faint: `→ v0.31.0`, `5 updates`.
    pub hint: String,
    /// On hover.
    pub tip: String,
    /// What a screen reader says (and tests press).
    pub label: String,
    pub state: LineState,
    pub popup: MarkPopup,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MarkPopup {
    /// A `require` line of go.mod.
    Module {
        path: String,
        old: String,
        new: String,
        bump: Bump,
        /// When `new` was published (RFC 3339), if known.
        time: Option<String>,
    },
    /// A `use` line of go.work: its folder, module path, and each update
    /// (path, old, new, indirect).
    Workspace {
        dir: String,
        module: String,
        list: Vec<(String, String, String, bool)>,
    },
}

/// Everything to show for one go.mod or go.work tab.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub marks: Vec<Mark>,
    /// Which checks answered, and which failed.
    pub footer: String,
    /// The file has unsaved edits: nothing can be updated.
    pub dirty: bool,
    /// How many updates the file has in all.
    pub all: usize,
    /// The file is a go.work.
    pub workspace: bool,
}

impl Marks {
    pub fn at(&self, line: usize) -> Option<&Mark> {
        self.marks.iter().find(|m| m.line == line)
    }
}

/// What a click asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModAction {
    /// Update the module on this go.mod line.
    Update(usize),
    /// Every module in this go.mod.
    UpdateAll,
    /// Every module of the go.work's module on this line.
    UpdateUse(usize),
    /// Every module of every module in this go.work.
    UpdateWorkspace,
    /// Open the go.mod of the go.work's module on this line.
    OpenGoMod(usize),
    /// Check everything again.
    Check,
}

/// Draw `mark` centred at `centre`, `size` across. `hot`: its popup is open.
pub(super) fn draw(painter: &Painter, centre: Pos2, size: f32, mark: &Mark, hot: bool) {
    let c = theme::c();
    let r = size / 2.0;
    match &mark.state {
        LineState::Busy => {
            // A spinner, turning with time.
            let t = painter.ctx().input(|i| i.time) as f32;
            let start = t * 5.0;
            let points: Vec<Pos2> = (0..=16)
                .map(|k| {
                    let a = start + k as f32 / 16.0 * std::f32::consts::PI * 1.5;
                    centre + vec2(a.cos(), a.sin()) * (r - 1.0)
                })
                .collect();
            painter.circle_stroke(
                centre,
                r - 1.0,
                Stroke::new(1.5, c.cyan.gamma_multiply(0.25)),
            );
            painter.add(egui::Shape::line(points, Stroke::new(1.5, c.cyan)));
            painter.ctx().request_repaint();
        }
        LineState::Done => {
            painter.text(
                centre,
                Align2::CENTER_CENTER,
                icon::CHECK,
                FontId::proportional(size),
                c.green,
            );
        }
        LineState::Idle | LineState::Failed(_) => {
            let failed = matches!(mark.state, LineState::Failed(_));
            let tint = if failed { c.red } else { c.orange };
            let (fill, ink) = if hot {
                (tint, c.window_bg)
            } else if mark.indirect && !failed {
                (Color32::TRANSPARENT, c.text_dim)
            } else {
                (tint.gamma_multiply(0.18), tint)
            };
            painter.circle_filled(centre, r, fill);
            if mark.indirect && !hot && !failed {
                painter.circle_stroke(centre, r - 0.5, Stroke::new(1.0, c.control_edge));
            }
            painter.text(
                centre,
                Align2::CENTER_CENTER,
                "!",
                FontId::monospace(size * 0.72),
                ink,
            );
        }
    }
}

/// A button read out as just `label`.
fn button(ui: &mut Ui, glyph: &str, label: &str, primary: bool, enabled: bool) -> egui::Response {
    let c = theme::c();
    let text = format!("{glyph} {label}");
    let button = if primary {
        egui::Button::new(RichText::new(text).color(c.window_bg)).fill(c.cyan)
    } else {
        egui::Button::new(text)
    };
    let response = ui.add_enabled(enabled, button);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The popup's contents. Returns what was asked for, and whether to close.
pub(super) fn popup(
    ui: &mut Ui,
    mark: &Mark,
    marks: &Marks,
    font: &FontId,
) -> (Option<ModAction>, bool) {
    let c = theme::c();
    let mut action = None;
    let mut close = false;
    let busy = mark.state == LineState::Busy;
    let save_first = "Save go.mod first";
    ui.set_max_width(620.0);
    match &mark.popup {
        MarkPopup::Module {
            path,
            old,
            new,
            bump,
            time,
        } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::ARROW_CIRCLE_UP).color(c.orange));
                ui.label(RichText::new(path).font(font.clone()).strong());
                let (chip, colour) = match bump {
                    Bump::Patch => ("PATCH", c.green),
                    Bump::Minor => ("MINOR", c.yellow),
                    Bump::Major => ("MAJOR", c.red),
                };
                egui::Frame::new()
                    .fill(colour.gamma_multiply(0.15))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(egui::Margin::symmetric(5, 1))
                    .show(ui, |ui| ui.label(RichText::new(chip).small().color(colour)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::widgets::icon_button(ui, icon::X, false, "Close (Esc)").clicked() {
                        close = true;
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(old).font(font.clone()).color(c.text_dim));
                ui.label(RichText::new(icon::ARROW_RIGHT).color(c.text_dim));
                ui.label(
                    RichText::new(new)
                        .font(font.clone())
                        .color(c.green)
                        .strong(),
                );
                if let Some(time) = time {
                    ui.label(crate::widgets::dim(format!(
                        "released {}",
                        &time[..time.len().min(10)]
                    )));
                }
            });
            if let LineState::Failed(why) = &mark.state {
                ui.label(RichText::new(why).color(c.red));
            }
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let enabled = !marks.dirty && !busy;
                let update = button(ui, icon::ARROW_UP, "Update", true, enabled)
                    .on_disabled_hover_text(save_first);
                if update.clicked() {
                    action = Some(ModAction::Update(mark.line));
                }
                let all = format!("Update all ({})", marks.all);
                if button(ui, icon::ARROWS_DOWN_UP, &all, false, enabled)
                    .on_disabled_hover_text(save_first)
                    .clicked()
                {
                    action = Some(ModAction::UpdateAll);
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(crate::widgets::dim(format!(
                    "Runs go get {path}@{new} then go mod tidy"
                )));
                ui.hyperlink_to("pkg.go.dev ↗", format!("https://pkg.go.dev/{path}@{new}"));
            });
        }
        MarkPopup::Workspace { dir, module, list } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::ARROW_CIRCLE_UP).color(c.orange));
                ui.label(RichText::new(dir).font(font.clone()).strong());
                ui.label(crate::widgets::dim(module));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::widgets::icon_button(ui, icon::X, false, "Close (Esc)").clicked() {
                        close = true;
                    }
                });
            });
            ui.label(crate::widgets::dim(format!(
                "{} newer versions",
                plural(list.len(), "module has", "modules have")
            )));
            egui::Grid::new("module_updates")
                .num_columns(4)
                .spacing(vec2(12.0, 4.0))
                .show(ui, |ui| {
                    for (path, old, new, indirect) in list {
                        let ink = if *indirect { c.text_dim } else { c.text };
                        ui.label(RichText::new(path).font(font.clone()).color(ink));
                        ui.label(RichText::new(old).font(font.clone()).color(c.text_dim));
                        ui.label(RichText::new("→").color(c.text_dim));
                        ui.label(RichText::new(new).font(font.clone()).color(c.green));
                        ui.end_row();
                    }
                });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let enabled = !marks.dirty && !busy;
                if button(ui, icon::ARROW_UP, &format!("Update {dir}"), true, enabled)
                    .on_disabled_hover_text(save_first)
                    .clicked()
                {
                    action = Some(ModAction::UpdateUse(mark.line));
                }
                let all = format!("Update workspace ({})", marks.all);
                if button(ui, icon::ARROWS_DOWN_UP, &all, false, enabled)
                    .on_disabled_hover_text(save_first)
                    .clicked()
                {
                    action = Some(ModAction::UpdateWorkspace);
                }
                if button(ui, icon::PACKAGE, "Open go.mod", false, true).clicked() {
                    action = Some(ModAction::OpenGoMod(mark.line));
                }
            });
            ui.separator();
            ui.label(crate::widgets::dim(format!(
                "Updates {dir}/go.mod with go get, then go mod tidy"
            )));
        }
    }
    if !marks.footer.is_empty() {
        ui.label(RichText::new(&marks.footer).small().color(c.text_dim));
    }
    if action.is_some() {
        close = true;
    }
    (action, close)
}

/// A short name for a module in the right-click menu: `pgx/v5`, `text`.
pub fn short(path: &str) -> String {
    let mut parts = path.rsplit('/');
    let last = parts.next().unwrap_or(path);
    let major =
        last.len() > 1 && last.starts_with('v') && last[1..].bytes().all(|b| b.is_ascii_digit());
    match parts.next() {
        Some(before) if major => format!("{before}/{last}"),
        _ => last.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_keep_the_major_version() {
        assert_eq!(short("github.com/jackc/pgx/v5"), "pgx/v5");
        assert_eq!(short("golang.org/x/text"), "text");
        assert_eq!(short("example.com/v2"), "example.com/v2");
    }
}
