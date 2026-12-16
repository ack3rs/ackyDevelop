//! The preview of a YAML fix (#52): the lines before and after, then one
//! undoable edit.

use egui::{CornerRadius, RichText, Ui};

use crate::{theme, widgets};

/// Lines shown of each side.
const MAX_LINES: usize = 10;

/// A fix waiting for a yes.
pub struct Preview {
    /// The tab, and the text version the edits are for.
    pub doc: u64,
    pub version: u64,
    pub fix: crate::yaml_check::Fix,
    /// What's wrong.
    pub what: String,
    /// Changed lines: 1-based number, before, after.
    pub lines: Vec<(usize, String, String)>,
}

impl Preview {
    pub fn new(doc: u64, version: u64, rope: &ropey::Rope, f: &crate::yaml_check::Finding) -> Self {
        let fix = f.fix.clone().expect("only findings with a fix");
        let mut after = rope.clone();
        for (r, with) in fix.edits.iter().rev() {
            after.remove(r.clone());
            after.insert(r.start, with);
        }
        // Fixes never add or remove lines.
        let mut numbers: Vec<usize> = fix
            .edits
            .iter()
            .map(|(r, _)| rope.char_to_line(r.start))
            .collect();
        numbers.dedup();
        let line = |rope: &ropey::Rope, n| rope.line(n).to_string().trim_end().to_owned();
        Self {
            doc,
            version,
            what: f.message.lines().next().unwrap_or_default().to_owned(),
            lines: numbers
                .iter()
                .map(|&n| (n + 1, line(rope, n), line(&after, n)))
                .collect(),
            fix,
        }
    }
}

/// Draw the preview. Some(true) applies it, Some(false) closes it.
pub fn show(ui: &Ui, p: &Preview) -> Option<bool> {
    let c = theme::c();
    let mut answer = None;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let modal = egui::Modal::new(egui::Id::unique("yaml_fix")).show(ui.ctx(), |ui| {
        ui.set_width(520.0);
        ui.label(crate::theme::title(p.fix.label.clone()));
        ui.label(widgets::dim(p.what.as_str()));
        ui.add_space(6.0);
        let side = |ui: &mut Ui, sign: &str, colour: egui::Color32, after: bool| {
            let mut text: Vec<String> = p
                .lines
                .iter()
                .take(MAX_LINES)
                .map(|(n, old, new)| {
                    // Tabs show as arrows, or there'd be nothing to see.
                    let line = if after { new } else { old }.replace('\t', "→   ");
                    format!("{sign} {n:>4}  {line}")
                })
                .collect();
            if p.lines.len() > MAX_LINES {
                text.push(format!("  and {} more lines", p.lines.len() - MAX_LINES));
            }
            egui::Frame::new()
                .fill(colour.gamma_multiply(0.12))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(text.join("\n"))
                            .font(font.clone())
                            .color(c.text),
                    );
                });
        };
        side(ui, "−", c.red, false);
        side(ui, "+", c.green, true);
        ui.add_space(6.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .button("Apply Fix")
                .on_hover_text("Enter (⌘Z undoes it)")
                .clicked()
            {
                answer = Some(true);
            }
            if ui.button("Cancel").clicked() {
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
