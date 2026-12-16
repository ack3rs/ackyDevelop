//! Screen-reader support (#18): publish the editor to AccessKit as a
//! multi-line text input with one text run per visual row, plus the
//! selection, the same shape egui's `TextEdit` uses. VoiceOver then reads
//! the text, follows the caret and selection, and can insert text.

use std::collections::HashMap;

use egui::{Id, Rect, Sense, Ui, UiBuilder, accesskit, pos2};

use crate::editor::EditorCore;
use crate::editor::buffer::{char_width, is_word_char};
use crate::editor::selection::Selection;

/// AccessKit `word_starts` are `u8`, so a run holds at most this many chars.
const MAX_RUN: usize = 255;

/// Rows published around the caret in very long files.
const MAX_ROWS: usize = 3000;

/// Geometry of the drawn editor, in screen points.
pub struct Geometry {
    pub text_left: f32,
    pub top: f32,
    pub cell: f32,
    pub row_height: f32,
}

/// Node id and char index of a document offset in the published runs.
fn position(id: Id, core: &EditorCore, offset: usize) -> accesskit::TextPosition {
    let buf = &core.buffer;
    let index = core.layout.row_index(buf, Selection::cursor(offset));
    let row = core.layout.row(buf, index);
    let column = offset.clamp(row.chars.start, row.chars.end) - row.chars.start;
    // Exactly on a chunk boundary means the end of the previous chunk.
    let chunk = if column > 0 && column.is_multiple_of(MAX_RUN) {
        column / MAX_RUN - 1
    } else {
        column / MAX_RUN
    };
    accesskit::TextPosition {
        node: id.with(index).with(chunk).accesskit_id(),
        character_index: column - chunk * MAX_RUN,
    }
}

/// Published text runs: node → (visual row, chunk), to map positions that a
/// screen reader sends back (moving the caret) to document offsets.
pub type Runs = HashMap<accesskit::NodeId, (usize, usize)>;

/// The document offset for a position a screen reader sent.
pub fn offset_of(core: &EditorCore, runs: &Runs, pos: &accesskit::TextPosition) -> Option<usize> {
    let &(index, chunk) = runs.get(&pos.node)?;
    let row = core.layout.row(&core.buffer, index);
    Some((row.chars.start + chunk * MAX_RUN + pos.character_index).min(row.chars.end))
}

/// Publish the editor. Cheap when no assistive technology is listening:
/// egui then returns `None` for the first node and we stop.
pub fn publish(
    ui: &mut Ui,
    id: Id,
    label: &str,
    core: &EditorCore,
    g: &Geometry,
    runs_out: &mut Runs,
) {
    let on = ui
        .ctx()
        .accesskit_node_builder(id, |node| {
            node.set_role(accesskit::Role::MultilineTextInput);
            node.set_label(label);
            node.add_action(accesskit::Action::ReplaceSelectedText);
            node.add_action(accesskit::Action::SetTextSelection);
        })
        .is_some();
    runs_out.clear();
    if !on {
        return;
    }

    let buf = &core.buffer;
    let layout = &core.layout;
    let tab = core.config.tab_width;
    let rows = layout.len(buf);
    let caret_row = layout.row_index(buf, core.primary());
    let published = if rows <= MAX_ROWS {
        0..rows
    } else {
        let start = caret_row.saturating_sub(MAX_ROWS / 2);
        start..(start + MAX_ROWS).min(rows)
    };

    // Runs are children of the editor node via this child Ui.
    let runs = ui.new_child(UiBuilder::new().accessibility_parent(id));
    for index in published.clone() {
        let row = layout.row(buf, index);
        let mut value = String::new();
        let mut lengths = Vec::new();
        let mut positions = Vec::new();
        let mut widths = Vec::new();
        let mut word_starts = Vec::new();
        let mut was_word_end = row.column > 0;
        let mut x = row.column;
        for ch in buf.rope().slice(row.chars.clone()).chars() {
            let w = char_width(ch, x, tab);
            if is_word_char(ch) && was_word_end {
                word_starts.push(lengths.len());
            }
            was_word_end = !is_word_char(ch);
            value.push(ch);
            lengths.push(ch.len_utf8() as u8);
            positions.push((x - row.column) as f32 * g.cell);
            widths.push(w as f32 * g.cell);
            x += w;
        }
        if row.last && row.line + 1 < buf.len_lines() {
            value.push('\n');
            lengths.push(1);
            positions.push((x - row.column) as f32 * g.cell);
            widths.push(0.0);
        }

        let y = g.top + index as f32 * g.row_height;
        let total = lengths.len();
        let chunks = total.div_ceil(MAX_RUN).max(1);
        let mut byte = 0;
        for chunk in 0..chunks {
            let chars = chunk * MAX_RUN..((chunk + 1) * MAX_RUN).min(total);
            let bytes: usize = lengths[chars.clone()].iter().map(|&l| l as usize).sum();
            let text = value[byte..byte + bytes].to_owned();
            byte += bytes;
            let offset = positions.get(chars.start).copied().unwrap_or(0.0);
            let right = chars
                .end
                .checked_sub(1)
                .map_or(offset, |last| positions[last] + widths[last]);
            let rect = Rect::from_min_max(
                pos2(g.text_left + offset, y),
                pos2(g.text_left + right.max(offset + 1.0), y + g.row_height),
            );
            let run_id = id.with(index).with(chunk);
            runs_out.insert(run_id.accesskit_id(), (index, chunk));
            runs.interact(rect, run_id, Sense::hover());
            ui.ctx().accesskit_node_builder(run_id, |node| {
                node.set_role(accesskit::Role::TextRun);
                node.set_text_direction(accesskit::TextDirection::LeftToRight);
                node.set_bounds(accesskit::Rect {
                    x0: rect.min.x.into(),
                    y0: rect.min.y.into(),
                    x1: rect.max.x.into(),
                    y1: rect.max.y.into(),
                });
                node.set_value(text);
                node.set_character_lengths(lengths[chars.clone()].to_vec());
                node.set_character_positions(
                    positions[chars.clone()]
                        .iter()
                        .map(|p| p - offset)
                        .collect::<Vec<_>>(),
                );
                node.set_character_widths(widths[chars.clone()].to_vec());
                node.set_word_starts(
                    word_starts
                        .iter()
                        .filter(|&&w| chars.contains(&w))
                        .map(|&w| (w - chars.start) as u8)
                        .collect::<Vec<_>>(),
                );
            });
        }
    }

    let sel = core.primary();
    let in_range = |offset| published.contains(&layout.row_index(buf, Selection::cursor(offset)));
    if in_range(sel.anchor) && in_range(sel.head) {
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_text_selection(accesskit::TextSelection {
                anchor: position(id, core, sel.anchor),
                focus: position(id, core, sel.head),
            });
        });
    }
}
