//! Drawing a terminal session in egui and routing input to it.
//!
//! The grid comes from Ghostty's render state each frame: per cell the
//! grapheme, resolved colours and style. Runs of plain narrow text with the
//! same colours are drawn as one string; wide or non-ASCII cells are drawn
//! on their own so the grid stays aligned.

use std::ops::Range;

use egui::{
    Align2, Color32, CornerRadius, Event, EventFilter, FontId, Id, ImeEvent, Key, Rect, Sense,
    Stroke, Ui, pos2, vec2,
};
use ghostty_vt::render::CursorVisualStyle;
use ghostty_vt::screen::CellWide;
use ghostty_vt::style::{RgbColor, Underline};
use ghostty_vt::terminal::ScrollViewport;

use super::mouse::{self, Geometry};
use super::session::{Effect, Session};
use crate::editor::buffer::visual_width;
use crate::editor::view::composition::Preedit;
use crate::theme;

/// A cell position in the viewport (column, row).
pub type CellPos = (u16, u16);

/// Per-tab view state.
#[derive(Default)]
pub struct ViewState {
    /// Drag selection in viewport cells, anchor then head.
    pub selection: Option<(CellPos, CellPos)>,
    /// Fractional scroll from the trackpad, in rows.
    scroll_rows: f32,
    /// A button pressed inside the grid while the program tracks the mouse,
    /// so its release (and drags) are reported even outside the grid.
    held: Option<egui::PointerButton>,
    /// egui time of the last scroll, to show the scroll bar briefly.
    scrolled_at: f64,
    /// Dragging the scroll bar: where on the thumb it was grabbed.
    bar_drag: Option<f32>,
    /// What an input method is composing (#71).
    preedit: Option<Preedit>,
    /// Ask the system to give up composing next frame (we dropped it).
    interrupt_ime: bool,
    /// The last frame it was drawn in: not the one before if its tab was
    /// hidden.
    last_frame: Option<u64>,
    /// Where the grid was drawn last frame.
    pub rect: Option<Rect>,
}

fn rgb(c: RgbColor) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

/// The selection as an ordered (start, end) inclusive range of cells.
fn ordered(sel: (CellPos, CellPos)) -> (CellPos, CellPos) {
    let ((ac, ar), (hc, hr)) = sel;
    if (ar, ac) <= (hr, hc) {
        ((ac, ar), (hc, hr))
    } else {
        ((hc, hr), (ac, ar))
    }
}

fn selected(sel: Option<(CellPos, CellPos)>, col: u16, row: u16) -> bool {
    let Some(sel) = sel else { return false };
    let ((sc, sr), (ec, er)) = ordered(sel);
    (row, col) >= (sr, sc) && (row, col) <= (er, ec)
}

/// The selected text, lines joined with newlines, trailing spaces trimmed.
pub fn selection_text(lines: &[Vec<String>], sel: (CellPos, CellPos)) -> String {
    let ((sc, sr), (ec, er)) = ordered(sel);
    let mut out = Vec::new();
    for row in sr..=er {
        let Some(line) = lines.get(row as usize) else {
            break;
        };
        let chars = line;
        let from = if row == sr { sc as usize } else { 0 };
        let to = if row == er {
            ec as usize + 1
        } else {
            chars.len()
        };
        let piece: String = chars
            .get(from.min(chars.len())..to.min(chars.len()))
            .unwrap_or_default()
            .concat();
        out.push(piece.trim_end().to_owned());
    }
    out.join("\n")
}

/// A character being composed, with its marks, and the cells it takes.
struct Composed {
    text: String,
    /// Where its characters are in the composition.
    chars: Range<usize>,
    col: u16,
    row: u16,
    width: u16,
}

/// Marks that go on the character before them.
fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF |
        0x3099..=0x309A | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0x200D)
}

/// Lay a composition out in the grid from the cursor, wrapping as the
/// terminal would, and moved up if it would run off the bottom.
fn compose(text: &str, at: CellPos, cols: u16, rows: u16) -> Vec<Composed> {
    let (mut col, mut row) = at;
    let mut cells: Vec<Composed> = Vec::new();
    for (i, c) in text.chars().enumerate() {
        if is_mark(c)
            && let Some(last) = cells.last_mut()
        {
            last.text.push(c);
            last.chars.end = i + 1;
            continue;
        }
        let width = visual_width(std::iter::once(c), 1).max(1) as u16;
        if col + width > cols {
            (col, row) = (0, row + 1);
        }
        cells.push(Composed {
            text: c.to_string(),
            chars: i..i + 1,
            col,
            row,
            width,
        });
        col += width;
    }
    let over = row.saturating_sub(rows.saturating_sub(1));
    for cell in &mut cells {
        cell.row = cell.row.saturating_sub(over);
    }
    cells
}

/// Draw `session` filling the rest of `ui` and handle its input. Relative
/// paths in its output are looked for in `folders` after the shell's own
/// (#148). Returns what the program or a click asked for.
pub fn show(
    ui: &mut Ui,
    id: Id,
    session: &mut Session,
    view: &mut ViewState,
    font_size: f32,
    folders: &[std::path::PathBuf],
) -> Vec<Effect> {
    let font = FontId::new(font_size, crate::theme::terminal_font().family);
    let (cw, rh) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
    let rect = ui.available_rect_before_wrap();
    view.rect = Some(rect);
    let cols = ((rect.width() / cw).floor() as u16).max(2);
    let rows = ((rect.height() / rh).floor() as u16).max(1);
    let ppp = ui.ctx().pixels_per_point();
    session.resize(cols, rows, (cw * ppp) as u32, (rh * ppp) as u32);

    let response = ui.interact(rect, id, Sense::click_and_drag());
    ui.allocate_rect(rect, Sense::hover());
    // ⌘ over a link (#148): it's underlined, and a click opens it.
    let command = ui.input(|i| i.modifiers.command);
    let link = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| command && response.hovered() && rect.contains(*p))
        .and_then(|p| {
            let col = ((p.x - rect.left()) / cw)
                .floor()
                .clamp(0.0, cols as f32 - 1.0) as u16;
            let row = ((p.y - rect.top()) / rh)
                .floor()
                .clamp(0.0, rows as f32 - 1.0) as u16;
            let mut all: Vec<_> = session.cwd().into_iter().collect();
            all.extend(folders.iter().cloned());
            session.link_at(col, row, &all)
        });
    if link.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    let focused = ui.memory(|m| m.has_focus(id));
    let mut effects = Vec::new();
    if let Some(link) = &link
        && response.clicked()
    {
        effects.push(Effect::Open(link.target.clone()));
    }

    // ---- mouse -----------------------------------------------------------
    let cell_at = |p: egui::Pos2| -> CellPos {
        let col = ((p.x - rect.left()) / cw)
            .floor()
            .clamp(0.0, cols as f32 - 1.0) as u16;
        let row = ((p.y - rect.top()) / rh)
            .floor()
            .clamp(0.0, rows as f32 - 1.0) as u16;
        (col, row)
    };
    let geo = Geometry {
        width: (cols as f32 * cw * ppp) as u32,
        height: (rows as f32 * rh * ppp) as u32,
        cell_width: (cw * ppp) as u32,
        cell_height: (rh * ppp) as u32,
    };
    let px = |p: egui::Pos2| ((p.x - rect.left()) * ppp, (p.y - rect.top()) * ppp);
    // The program gets the mouse when it asked; Shift keeps our selection.
    let shift = ui.input(|i| i.modifiers.shift);
    // ⌘ keeps clicks for links.
    let report = session.mouse_tracking() && !shift && !command;
    if report {
        view.selection = None;
        let events = ui.input(|i| i.events.clone());
        let mut out = Vec::new();
        for event in events {
            match event {
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let action = if pressed {
                        if !rect.contains(pos) {
                            continue;
                        }
                        view.held = Some(button);
                        ghostty_vt::mouse::Action::Press
                    } else {
                        if view.held != Some(button) {
                            continue;
                        }
                        view.held = None;
                        ghostty_vt::mouse::Action::Release
                    };
                    let b = Some(mouse::button(button));
                    out.extend(session.mouse_bytes(action, b, modifiers, px(pos), geo, pressed));
                }
                Event::PointerMoved(pos) if view.held.is_some() || rect.contains(pos) => {
                    let m = ui.input(|i| i.modifiers);
                    let b = view.held.map(mouse::button);
                    let held = view.held.is_some();
                    let action = ghostty_vt::mouse::Action::Motion;
                    out.extend(session.mouse_bytes(action, b, m, px(pos), geo, held));
                }
                _ => {}
            }
        }
        session.write(&out);
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
    } else {
        view.held = None;
        if response.drag_started()
            && let Some(p) = response.interact_pointer_pos()
        {
            response.request_focus();
            let at = cell_at(p);
            view.selection = Some((at, at));
        } else if response.dragged()
            && let (Some(p), Some((anchor, _))) = (response.interact_pointer_pos(), view.selection)
        {
            view.selection = Some((anchor, cell_at(p)));
        } else if response.clicked() {
            response.request_focus();
            view.selection = None;
        }
    }
    if response.hovered() {
        let (dy, m, hover) =
            ui.input(|i| (i.smooth_scroll_delta.y, i.modifiers, i.pointer.hover_pos()));
        if dy != 0.0 {
            view.scroll_rows += -dy / rh;
            let whole = view.scroll_rows.trunc();
            if whole != 0.0 {
                view.scroll_rows -= whole;
                let at = px(hover.unwrap_or(rect.min));
                // Full-screen programs get the wheel; otherwise scrollback.
                match session
                    .wheel_bytes(whole as i32, m, at, geo)
                    .filter(|_| !shift)
                {
                    Some(bytes) => session.write(&bytes),
                    None => {
                        session.scroll(ScrollViewport::Delta(whole as isize));
                        view.scrolled_at = ui.input(|i| i.time);
                    }
                }
            }
        }
    }

    // ---- keyboard ---------------------------------------------------------
    effects.extend(session.pump());
    // Going elsewhere drops anything half composed, as in the editor.
    let frame = ui.ctx().cumulative_frame_nr();
    let last = view.last_frame.replace(frame);
    let hidden = last.is_some_and(|last| frame > last + 1);
    if (hidden || !focused || ui.input(|i| !i.focused || i.pointer.any_pressed()))
        && view.preedit.take().is_some()
    {
        view.interrupt_ime = true;
    }
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                Event::Ime(ImeEvent::Preedit {
                    text,
                    active_range_chars,
                }) => {
                    view.preedit = Preedit::new(&text, active_range_chars);
                    if view.preedit.is_some() {
                        session.scroll(ScrollViewport::Bottom);
                        view.selection = None;
                    }
                }
                Event::Ime(ImeEvent::Commit(text)) => {
                    view.preedit = None;
                    let text: String = text.chars().filter(|c| !c.is_control()).collect();
                    session.scroll(ScrollViewport::Bottom);
                    session.write(text.as_bytes());
                    view.selection = None;
                }
                // The input method's, not the program's.
                Event::Text(_) | Event::Key { .. } if view.preedit.is_some() => {}
                Event::Text(text) if !text.chars().any(char::is_control) => {
                    session.scroll(ScrollViewport::Bottom);
                    session.write(text.as_bytes());
                    view.selection = None;
                }
                Event::Paste(text) => {
                    session.paste(&text);
                    view.selection = None;
                }
                Event::Copy => {
                    if let Some(sel) = view.selection {
                        let text = selection_text(&session.screen_cells(), sel);
                        effects.push(Effect::Copy(text));
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } => {
                    if let Some(bytes) = session.key_bytes(key, modifiers, repeat) {
                        session.scroll(ScrollViewport::Bottom);
                        session.write(&bytes);
                        view.selection = None;
                    }
                }
                _ => {}
            }
        }
        // Keys that egui would otherwise use for its own focus moves.
        ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, Key::Tab);
        });
    }

    let cursor = paint(ui, rect, session, view, &font, cw, rh, focused);
    if let Some(link) = &link {
        let y = rect.top() + (link.row as f32 + 1.0) * rh - 1.0;
        let x = |col: u16| rect.left() + col as f32 * cw;
        let line = Stroke::new(1.0, theme::c().accent);
        ui.painter_at(rect)
            .hline(x(link.cols.start)..=x(link.cols.end), y, line);
    }
    if focused {
        let at = cursor.unwrap_or_default();
        let cell = |col: u16, row: u16, cells: u16| {
            let corner = rect.min + vec2(col as f32 * cw, row as f32 * rh);
            Rect::from_min_size(corner, vec2(cells as f32 * cw, rh))
        };
        let mut caret = cell(at.0, at.1, 1);
        if let Some(preedit) = &view.preedit {
            let cells = compose(&preedit.text, at, cols, rows);
            let whole = 0..preedit.text.chars().count();
            let active = preedit.active.clone().unwrap_or(whole);
            let c = theme::c();
            let painter = ui.painter_at(rect);
            for part in &cells {
                let area = cell(part.col, part.row, part.width);
                painter.rect_filled(area, CornerRadius::ZERO, c.island_bg);
                paint_glyph(&painter, area, &part.text, &font, c.text);
                // Thicker under the part being converted.
                let now = active.contains(&part.chars.start);
                let line = Stroke::new(if now { 2.0 } else { 1.0 }, c.text);
                painter.hline(area.x_range(), area.bottom() - 1.0, line);
            }
            // After the active part; before everything if that's where it is.
            let before = cells.iter().rev().find(|p| p.chars.end <= active.end);
            caret = match (before, cells.first()) {
                (Some(p), _) => cell(p.col + p.width, p.row, 0),
                (None, Some(p)) => cell(p.col, p.row, 0),
                (None, None) => caret,
            };
            caret.set_width(2.0);
            painter.rect_filled(caret, CornerRadius::ZERO, c.accent);
        }
        let interrupt = std::mem::take(&mut view.interrupt_ime);
        ui.output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Terminal,
                rect,
                cursor_rect: caret,
                should_interrupt_composition: interrupt,
            });
        });
    }
    scroll_bar(ui, id, rect, session, view, response.hovered());
    effects
}

/// Width of the strip on the right that grabs the scroll bar.
const BAR_GRAB: f32 = 10.0;

/// The thumb's top for a scroll offset (pure, for tests).
fn thumb_rect(rect: Rect, total: u64, offset: u64, len: u64) -> Rect {
    let h = rect.height();
    let thumb = (h * len as f32 / total as f32).max(16.0).min(h);
    let range = (total - len).max(1) as f32;
    let top = rect.top() + (h - thumb) * offset as f32 / range;
    Rect::from_min_max(
        pos2(rect.right() - 6.0, top),
        pos2(rect.right() - 2.0, top + thumb),
    )
}

/// The scroll offset that puts the thumb's top at `thumb_top`.
fn offset_for(rect: Rect, total: u64, len: u64, thumb_top: f32) -> u64 {
    let h = rect.height();
    let thumb = (h * len as f32 / total as f32).max(16.0).min(h);
    let span = (h - thumb).max(1.0);
    let frac = ((thumb_top - rect.top()) / span).clamp(0.0, 1.0);
    (frac * (total - len) as f32).round() as u64
}

/// The scroll bar on the right: shown while scrolled back into history,
/// while hovering and briefly after scrolling; drag the thumb (or click
/// the track) to move through the scrollback.
fn scroll_bar(
    ui: &Ui,
    id: Id,
    rect: Rect,
    session: &mut Session,
    view: &mut ViewState,
    hovered: bool,
) {
    let Some((total, offset, len)) = session.scrollbar() else {
        return;
    };
    if total <= len || total == 0 || session.alt_screen() {
        view.bar_drag = None;
        return;
    }
    let thumb = thumb_rect(rect, total, offset, len);
    // Registered after the grid, so it takes drags that start on it.
    let strip = Rect::from_min_max(pos2(rect.right() - BAR_GRAB, rect.top()), rect.max);
    let bar = ui.interact(strip, id.with("scroll_bar"), Sense::click_and_drag());
    if bar.hovered() || bar.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
    }
    let pointer = bar.interact_pointer_pos();
    if bar.drag_started()
        && let Some(p) = pointer
    {
        // Grab the thumb where it was clicked; on the track, centre it.
        let grab = if thumb.y_range().contains(p.y) {
            p.y - thumb.top()
        } else {
            thumb.height() / 2.0
        };
        view.bar_drag = Some(grab);
    }
    let target = if bar.dragged() {
        view.bar_drag.zip(pointer).map(|(grab, p)| p.y - grab)
    } else if bar.clicked() {
        pointer.map(|p| p.y - thumb.height() / 2.0)
    } else {
        None
    };
    if bar.drag_stopped() {
        view.bar_drag = None;
    }
    if let Some(top) = target {
        session.scroll(ScrollViewport::Row(
            offset_for(rect, total, len, top) as usize
        ));
        view.scrolled_at = ui.input(|i| i.time);
    }

    let active = bar.hovered() || bar.dragged();
    let recent = ui.input(|i| i.time) - view.scrolled_at < 1.0;
    if !(hovered || active || recent || !session.at_bottom()) {
        return;
    }
    let (total, offset, len) = session.scrollbar().unwrap_or((total, offset, len));
    let mut thumb = thumb_rect(rect, total, offset, len);
    if active {
        thumb.min.x -= 2.0;
    }
    let alpha = if active { 0.8 } else { 0.5 };
    let colour = theme::c().text_dim.gamma_multiply(alpha);
    ui.painter()
        .rect_filled(thumb, CornerRadius::same(3), colour);
    if recent {
        ui.ctx().request_repaint();
    }
}

/// Draw one grapheme (wide, non-ASCII, emoji, combining) inside its cells:
/// centred, and shrunk if the font's glyph is wider than the cells, so a
/// fallback glyph never spills onto its neighbour.
fn paint_glyph(painter: &egui::Painter, cells: Rect, text: &str, font: &FontId, fg: Color32) {
    let galley = painter.layout_no_wrap(text.to_owned(), font.clone(), fg);
    let galley = match fit_size(galley.size().x, cells.width(), font.size) {
        Some(size) => {
            painter.layout_no_wrap(text.to_owned(), FontId::new(size, font.family.clone()), fg)
        }
        None => galley,
    };
    let size = galley.size();
    let at = pos2(
        cells.left() + (cells.width() - size.x) / 2.0,
        cells.top() + (cells.height() - size.y) / 2.0,
    );
    painter.galley(at, galley, fg);
}

/// A smaller font size when a glyph `width` wide overflows `room`.
fn fit_size(width: f32, room: f32, size: f32) -> Option<f32> {
    (width > room + 0.5).then(|| (size * room / width).max(4.0))
}

/// Draw the grid. Returns the cursor's cell, if it's in view (even if the
/// program has hidden it: that's still where typing goes).
#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &Ui,
    rect: Rect,
    session: &mut Session,
    view: &ViewState,
    font: &FontId,
    cw: f32,
    rh: f32,
    focused: bool,
) -> Option<CellPos> {
    let c = theme::c();
    let painter = ui.painter_at(rect);
    // Find matches first: the render snapshot borrows the session.
    let marks_now = session.find_marks();
    let Ok(snapshot) = session.render.update(&session.term) else {
        return None;
    };
    let colours = snapshot.colors().ok();
    let default_fg = colours.as_ref().map_or(c.text, |k| rgb(k.foreground));
    let default_bg = colours.as_ref().map_or(c.island_bg, |k| rgb(k.background));
    let cursor = snapshot.cursor().ok();
    let at = cursor.as_ref().and_then(|c| c.viewport.as_ref());
    let at = at.map(|at| (at.x, at.y));
    let Ok(mut rows) = session.rows.update(&snapshot) else {
        return at;
    };

    let marks = marks_now;
    let mut row_index: u16 = 0;
    while let Some(row) = rows.next() {
        let y = rect.top() + row_index as f32 * rh;
        let Ok(mut cells) = session.cells.update(row) else {
            row_index += 1;
            continue;
        };
        // Pending run of plain text: (start column, text, colour, bold).
        let mut run: Option<(u16, String, Color32, bool)> = None;
        let flush = |run: &mut Option<(u16, String, Color32, bool)>| {
            if let Some((col, text, colour, bold)) = run.take() {
                let at = pos2(rect.left() + col as f32 * cw, y);
                painter.text(at, Align2::LEFT_TOP, &text, font.clone(), colour);
                if bold {
                    painter.text(
                        at + vec2(0.5, 0.0),
                        Align2::LEFT_TOP,
                        &text,
                        font.clone(),
                        colour,
                    );
                }
            }
        };
        let mut col: u16 = 0;
        while let Some(cell) = cells.next() {
            let x = rect.left() + col as f32 * cw;
            let wide = cell
                .raw_cell()
                .and_then(|r| r.wide())
                .unwrap_or(CellWide::Narrow);
            if wide == CellWide::SpacerTail || wide == CellWide::SpacerHead {
                col += 1;
                continue;
            }
            let width = if wide == CellWide::Wide { 2.0 } else { 1.0 };
            let style = cell.style().unwrap_or_default();
            let mut fg = cell.fg_color().ok().flatten().map_or(default_fg, rgb);
            let mut bg = cell.bg_color().ok().flatten().map(rgb);
            if style.inverse {
                let old_fg = fg;
                fg = bg.unwrap_or(default_bg);
                bg = Some(old_fg);
            }
            if style.faint {
                fg = fg.gamma_multiply(0.6);
            }
            let cell_rect = Rect::from_min_size(pos2(x, y), vec2(cw * width, rh));
            if let Some(bg) = bg.filter(|b| *b != default_bg) {
                flush(&mut run);
                painter.rect_filled(cell_rect, CornerRadius::ZERO, bg);
            }
            if let Some(m) = marks
                .iter()
                .find(|m| m.row == row_index && (m.start..=m.end).contains(&col))
            {
                flush(&mut run);
                let alpha = if m.selected { 0.75 } else { 0.3 };
                painter.rect_filled(
                    cell_rect,
                    CornerRadius::ZERO,
                    c.orange.gamma_multiply(alpha),
                );
            }
            if selected(view.selection, col, row_index) {
                flush(&mut run);
                painter.rect_filled(cell_rect, CornerRadius::ZERO, c.accent_fill);
            }
            let text: String = if style.invisible {
                String::new()
            } else {
                cell.graphemes().unwrap_or_default().into_iter().collect()
            };
            let plain = wide == CellWide::Narrow && text.len() == 1 && text.is_ascii();
            if plain {
                match &mut run {
                    Some((_, s, colour, bold)) if *colour == fg && *bold == style.bold => {
                        s.push_str(&text)
                    }
                    _ => {
                        flush(&mut run);
                        run = Some((col, text.clone(), fg, style.bold));
                    }
                }
            } else {
                flush(&mut run);
                if !text.trim().is_empty() {
                    paint_glyph(&painter, cell_rect, &text, font, fg);
                }
            }
            if style.underline != Underline::None {
                let base = y + rh - 2.0;
                painter.line_segment(
                    [pos2(x, base), pos2(x + cw * width, base)],
                    Stroke::new(1.0, fg),
                );
            }
            // A wide cell's second column is the spacer cell that follows.
            col += 1;
        }
        flush(&mut run);
        row_index += 1;
    }

    // Cursor.
    if let Some(cursor) = cursor
        && cursor.visible
        && view.preedit.is_none()
        && let Some(at) = cursor.viewport
    {
        let x = rect.left() + at.x as f32 * cw;
        let y = rect.top() + at.y as f32 * rh;
        let cell = Rect::from_min_size(pos2(x, y), vec2(cw, rh));
        let colour = colours
            .as_ref()
            .and_then(|k| k.cursor)
            .map_or(c.accent, rgb);
        if !focused {
            painter.rect_stroke(
                cell,
                CornerRadius::ZERO,
                Stroke::new(1.0, colour),
                egui::StrokeKind::Inside,
            );
        } else {
            match cursor.visual_style {
                CursorVisualStyle::Bar => {
                    painter.rect_filled(
                        Rect::from_min_size(pos2(x, y), vec2(2.0, rh)),
                        CornerRadius::ZERO,
                        colour,
                    );
                }
                CursorVisualStyle::Underline => {
                    painter.rect_filled(
                        Rect::from_min_size(pos2(x, y + rh - 2.0), vec2(cw, 2.0)),
                        CornerRadius::ZERO,
                        colour,
                    );
                }
                CursorVisualStyle::BlockHollow => {
                    painter.rect_stroke(
                        cell,
                        CornerRadius::ZERO,
                        Stroke::new(1.0, colour),
                        egui::StrokeKind::Inside,
                    );
                }
                _ => {
                    painter.rect_filled(cell, CornerRadius::ZERO, colour.gamma_multiply(0.85));
                }
            }
        }
    }
    let _ = snapshot.clean();
    at
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_text_spans_lines_in_either_direction() {
        let lines = ["hello world", "second line", "third"];
        let lines = lines.map(|l| l.chars().map(String::from).collect::<Vec<_>>());
        assert_eq!(selection_text(&lines, ((6, 0), (10, 0))), "world");
        assert_eq!(selection_text(&lines, ((6, 0), (5, 1))), "world\nsecond");
        assert_eq!(
            selection_text(&lines, ((5, 1), (6, 0))),
            "world\nsecond",
            "dragged backwards"
        );
        assert_eq!(
            selection_text(&lines, ((0, 2), (40, 2))),
            "third",
            "past the end"
        );
    }

    #[test]
    fn scroll_bar_thumb_and_drag_agree() {
        let rect = Rect::from_min_size(pos2(0.0, 100.0), vec2(400.0, 200.0));
        // 1000 rows, 20 visible.
        let top = thumb_rect(rect, 1000, 0, 20);
        assert_eq!(top.top(), 100.0);
        assert!(top.height() >= 16.0);
        let bottom = thumb_rect(rect, 1000, 980, 20);
        assert_eq!(bottom.bottom(), 300.0);
        assert_eq!(offset_for(rect, 1000, 20, 100.0), 0);
        assert_eq!(offset_for(rect, 1000, 20, bottom.top()), 980);
        assert_eq!(offset_for(rect, 1000, 20, 1e6), 980, "clamped");
        let mid = thumb_rect(rect, 1000, 490, 20);
        assert_eq!(offset_for(rect, 1000, 20, mid.top()), 490, "round trip");
    }

    #[test]
    fn glyphs_wider_than_their_cells_shrink_to_fit() {
        assert_eq!(fit_size(7.0, 8.0, 13.0), None);
        assert_eq!(fit_size(16.0, 8.0, 13.0), Some(6.5));
        assert_eq!(fit_size(8.3, 8.0, 13.0), None, "rounding slack");
    }

    #[test]
    fn selected_cells() {
        let sel = Some(((3, 0), (1, 1)));
        assert!(selected(sel, 3, 0));
        assert!(selected(sel, 39, 0));
        assert!(selected(sel, 0, 1));
        assert!(!selected(sel, 2, 0));
        assert!(!selected(sel, 2, 1));
    }

    // ---- input methods (#71) ------------------------------------------------

    use crate::terminal::session::tests::spec;
    use egui::{ImeEvent, Modifiers, RawInput};
    use std::time::{Duration, Instant};

    struct Harness {
        ctx: egui::Context,
        session: Session,
        view: ViewState,
        /// Whether the terminal has the keyboard.
        focused: bool,
        ime: Option<egui::output::IMEOutput>,
        /// Text painted in the last frame, with its left edge and top.
        painted: Vec<(String, f32, f32)>,
        /// Where relative paths are looked for.
        folders: Vec<std::path::PathBuf>,
        /// What the frames so far asked for.
        effects: Vec<Effect>,
    }

    impl Harness {
        /// A program that repeats each line. The terminal echoes control keys
        /// as `^[` and so on.
        fn new() -> Self {
            let command = "printf 'ready>'; cat";
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx, &Default::default());
            let mut h = Self {
                ctx,
                session: Session::spawn(&spec(Some(command)), || {}).unwrap(),
                view: ViewState::default(),
                focused: true,
                ime: None,
                painted: Vec::new(),
                folders: Vec::new(),
                effects: Vec::new(),
            };
            h.until("ready>");
            h
        }

        fn frame(&mut self, events: Vec<Event>) {
            let id = Id::unique("terminal");
            self.ctx.memory_mut(|m| match self.focused {
                // Asking again would reset which keys it keeps.
                true if m.has_focus(id) => {}
                true => m.request_focus(id),
                false => m.surrender_focus(id),
            });
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(330., 130.))),
                events,
                ..Default::default()
            };
            let out = self.ctx.run_ui(input, |ui| {
                let (session, view) = (&mut self.session, &mut self.view);
                let effects = show(ui, id, session, view, 13.0, &self.folders);
                self.effects.extend(effects);
            });
            self.ime = out.platform_output.ime;
            self.painted.clear();
            for shape in &out.shapes {
                if let egui::Shape::Text(t) = &shape.shape {
                    let text = t.galley.text().to_owned();
                    self.painted.push((text, t.pos.x, t.pos.y));
                }
            }
            out.drop_without_applying_deltas();
        }

        fn screen(&mut self) -> String {
            self.session.screen_lines().join("\n")
        }

        fn until(&mut self, text: &str) {
            let start = Instant::now();
            loop {
                self.frame(vec![]);
                if self.screen().contains(text) {
                    return;
                }
                let screen = self.screen();
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "{text}: {screen}"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn at(&self, text: &str) -> Option<(f32, f32)> {
            let found = self.painted.iter().find(|(t, ..)| t == text);
            found.map(|(_, x, y)| (*x, *y))
        }
    }

    fn preedit(text: &str, active: Option<std::ops::Range<usize>>) -> Event {
        Event::Ime(ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: active,
        })
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    /// #148: ⌘ over `file:line` underlines it; ⌘-click opens it. A plain
    /// click doesn't.
    #[test]
    fn command_click_opens_a_path_the_program_printed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("links_148.go"), "package x\n").unwrap();
        let mut h = Harness::new();
        h.folders = vec![dir.path().to_path_buf()];
        h.frame(vec![]);
        h.frame(vec![Event::Text("links_148.go:3".into()), key(Key::Enter)]);
        h.until("links_148.go:3\nlinks_148.go:3");
        // cat's copy, on a row of its own.
        let (x, y) = h.at("links_148.go:3").unwrap();
        let on = pos2(x + 20.0, y + 4.0);
        let click = |pressed, modifiers| Event::PointerButton {
            pos: on,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        h.frame(vec![Event::PointerMoved(on)]);
        h.frame(vec![
            click(true, Modifiers::NONE),
            click(false, Modifiers::NONE),
        ]);
        assert!(
            !h.effects.iter().any(|e| matches!(e, Effect::Open(_))),
            "a plain click"
        );

        h.frame(vec![
            Event::ModifiersChanged(Modifiers::COMMAND),
            Event::PointerMoved(on),
        ]);
        h.frame(vec![
            click(true, Modifiers::COMMAND),
            click(false, Modifiers::COMMAND),
        ]);
        h.frame(vec![]);
        let opened: Vec<_> = h
            .effects
            .iter()
            .filter(|e| matches!(e, Effect::Open(_)))
            .collect();
        let want = Effect::Open(crate::terminal::links::Target::File {
            path: dir.path().join("links_148.go"),
            line: Some(3),
            column: None,
        });
        assert_eq!(opened, [&want]);
    }

    #[test]
    fn only_finished_text_reaches_the_program() {
        let mut h = Harness::new();
        h.frame(vec![]);
        let plain = h.ime.expect("input methods are on").cursor_rect;
        h.frame(vec![preedit("にほ", Some(0..2))]);
        // Keys used to choose and convert stay out of it.
        let keys = [Key::ArrowDown, Key::Enter, Key::Escape, Key::Backspace];
        h.frame(keys.map(key).to_vec());
        h.frame(vec![Event::Text("x".into())]);
        let (x, _) = h.at("に").expect("drawn");
        let (next, _) = h.at("ほ").expect("drawn");
        assert!(next > x);
        let caret = h.ime.unwrap().cursor_rect;
        assert!(caret.left() > plain.left(), "the candidates follow it");
        h.frame(vec![
            preedit("", None),
            Event::Ime(ImeEvent::Commit("日本".into())),
        ]);
        h.until("ready>日本");
        // Enter is the program's again, and shows all that it was sent.
        h.frame(vec![key(Key::Enter)]);
        h.until("\n日本");
        assert_eq!(h.screen().trim_end(), "ready>日本\n日本");
        assert!(h.at("に").is_none());
    }

    #[test]
    fn cancelling_sends_nothing() {
        let mut h = Harness::new();
        h.frame(vec![preedit("ni", None)]);
        h.frame(vec![preedit("", None)]);
        assert!(h.view.preedit.is_none());
        // Nor does going elsewhere, which drops it.
        h.frame(vec![preedit("ni", None)]);
        h.focused = false;
        h.frame(vec![]);
        assert!(h.view.preedit.is_none() && h.ime.is_none());
        h.focused = true;
        h.frame(vec![]);
        assert!(h.ime.unwrap().should_interrupt_composition);
        h.frame(vec![Event::Text("ok".into()), key(Key::Enter)]);
        h.until("\nok");
        assert_eq!(h.screen().trim_end(), "ready>ok\nok");
    }

    #[test]
    fn dead_key_accents_arrive_whole() {
        let mut h = Harness::new();
        h.frame(vec![preedit("´", None)]);
        h.frame(vec![
            preedit("", None),
            Event::Ime(ImeEvent::Commit("é".into())),
        ]);
        h.frame(vec![key(Key::Enter)]);
        h.until("\n");
        h.until("ready>é");
    }

    #[test]
    fn a_composition_fits_the_grid() {
        // (text, column, row, cells)
        let place = |text, at, cols, rows| {
            let cells = compose(text, at, cols, rows).into_iter();
            cells
                .map(|c| (c.text, c.col, c.row, c.width))
                .collect::<Vec<_>>()
        };
        let cell = |t: &str, col, row, width| (t.to_owned(), col, row, width);
        assert_eq!(
            place("か\u{3099}a", (3, 1), 10, 5),
            [cell("か\u{3099}", 3, 1, 2), cell("a", 5, 1, 1)],
            "marks stay with their letter"
        );
        // A wide one that doesn't fit goes on the next line.
        assert_eq!(
            place("ab日本", (6, 0), 9, 5),
            [
                cell("a", 6, 0, 1),
                cell("b", 7, 0, 1),
                cell("日", 0, 1, 2),
                cell("本", 2, 1, 2)
            ]
        );
        // Off the bottom: it moves up to stay in sight.
        assert_eq!(
            place("日本", (8, 4), 10, 5),
            [cell("日", 8, 3, 2), cell("本", 0, 4, 2)]
        );
    }

    #[test]
    fn wide_text_is_copied_without_gaps() {
        let mut h = Harness::new();
        h.frame(vec![Event::Ime(ImeEvent::Commit("日本 go".into()))]);
        h.until("日本 go");
        let cells = h.session.screen_cells();
        assert_eq!(selection_text(&cells, ((6, 0), (12, 0))), "日本 go");
    }
}
