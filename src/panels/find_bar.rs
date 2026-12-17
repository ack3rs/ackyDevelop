//! The find bar above the editor (#29): ⌘F finds, ⌥⌘F finds and replaces.
//!
//! Matches update as you type (cached per tab and text version), the
//! current one is selected and scrolled to without taking focus from the
//! field, and all of them are highlighted in the text and beside the scroll
//! bar. Enter / ⇧Enter (or ⌘G / ⇧⌘G) move between them; Esc closes the bar
//! and puts the cursor back in the text at the current match. Replace All
//! is one undo step.
//!
//! The same bar searches a terminal's scrollback (#37) through Ghostty's
//! search: plain text only (ASCII letters ignore case), so the options and
//! the replace row are hidden there, and "next" goes up into older output.

use std::ops::Range;
use std::sync::Arc;

use egui::{Key, RichText, TextEdit, Ui};
use egui_phosphor::regular as icon;

use super::editor::Doc;
use crate::find::{self, Query};
use crate::terminal::session::Session;
use crate::theme;
use crate::widgets;

/// Sorted match ranges (chars), or why the pattern is invalid.
type Matches = Result<Arc<Vec<Range<usize>>>, String>;

#[derive(Default)]
pub struct FindBar {
    pub open: bool,
    /// The replace row is showing.
    pub replace: bool,
    pub query: Query,
    pub replacement: String,
    /// Put the cursor in the search field next frame.
    focus_field: bool,
    /// The search field's id, once drawn (to tell when it has focus).
    pub field_id: Option<egui::Id>,
    /// Matches for (tab, text version, query).
    cache: Option<(u64, u64, Query, Matches)>,
}

impl FindBar {
    /// Open the bar (⌘F, or ⌥⌘F with `replace`). A one-line selection
    /// becomes the search text.
    pub fn open(&mut self, doc: Option<&Doc>, replace: bool) {
        self.open = true;
        self.replace = replace;
        self.focus_field = true;
        if let Some(doc) = doc {
            let sel = doc.selection();
            if !sel.is_empty() && sel.len() <= 256 {
                let text: String = doc.text.chars().skip(sel.start).take(sel.len()).collect();
                if !text.contains('\n') {
                    self.query.text = text;
                }
            }
        }
    }

    /// Open the bar over a terminal: plain text only, no replace row. A
    /// one-line selection becomes the search text.
    pub fn open_plain(&mut self, selected: Option<String>) {
        self.open = true;
        self.replace = false;
        self.focus_field = true;
        if let Some(text) = selected.filter(|t| !t.is_empty() && !t.contains('\n')) {
            self.query.text = text;
        }
    }

    /// The search field has keyboard focus.
    pub fn has_focus(&self, ctx: &egui::Context) -> bool {
        self.open
            && self
                .field_id
                .is_some_and(|id| ctx.memory(|m| m.has_focus(id)))
    }

    pub fn close(&mut self, doc: Option<&mut Doc>) {
        self.open = false;
        if let Some(doc) = doc {
            doc.set_find_marks(None);
            doc.focus();
        }
    }

    /// Matches in `doc` (sorted char ranges), or the pattern's error.
    pub fn matches(&mut self, doc: &Doc) -> Matches {
        let key = (doc.id, doc.version());
        if let Some((id, version, query, result)) = &self.cache
            && (*id, *version) == key
            && *query == self.query
        {
            return result.clone();
        }
        let result = self.query.compile().map(|m| {
            Arc::new(m.map_or_else(Vec::new, |m| {
                m.find_all(&doc.text).into_iter().map(|h| h.chars).collect()
            }))
        });
        self.cache = Some((key.0, key.1, self.query.clone(), result.clone()));
        result
    }

    /// Index of the match that is selected now, if one is.
    fn current(&mut self, doc: &Doc) -> Option<usize> {
        let hits = self.matches(doc).ok()?;
        let sel = doc.selection();
        hits.binary_search_by(|h| h.start.cmp(&sel.start).then(h.end.cmp(&sel.end)))
            .ok()
    }

    /// Select the next (or previous) match, wrapping around.
    pub fn go(&mut self, doc: &mut Doc, forward: bool) {
        let Ok(hits) = self.matches(doc) else { return };
        // Forward from the end of the selection, so the current match is
        // skipped; backward from its start.
        let sel = doc.selection();
        let from = if forward { sel.end } else { sel.start };
        if let Some(i) = find::next_from(&hits, from, forward) {
            doc.select_and_show(hits[i].clone());
        }
    }

    /// After the query changes: select the first match at or after the
    /// selection's start, so typing more extends the same match.
    fn search_from_here(&mut self, doc: &mut Doc) {
        let Ok(hits) = self.matches(doc) else { return };
        if let Some(i) = find::next_from(&hits, doc.selection().start, true) {
            doc.select_and_show(hits[i].clone());
        }
    }

    /// Replace the current match and move to the next.
    /// If the selection isn't a match yet, just selects the next one.
    pub fn replace_one(&mut self, doc: &mut Doc) {
        let Ok(Some(m)) = self.query.compile() else {
            return;
        };
        let sel = doc.selection();
        let hits = m.find_all(&doc.text);
        if let Some(hit) = hits.iter().find(|h| h.chars == sel) {
            let text = m.replacement(&doc.text, hit, &self.replacement);
            doc.replace_ranges(&[(hit.chars.clone(), text)], Some(0));
        }
        self.go(doc, true);
    }

    /// Replace every match as one undo step. Returns how many.
    pub fn replace_all(&mut self, doc: &mut Doc) -> usize {
        let Ok(Some(m)) = self.query.compile() else {
            return 0;
        };
        let edits: Vec<(Range<usize>, String)> = m
            .find_all(&doc.text)
            .iter()
            .map(|h| {
                (
                    h.chars.clone(),
                    m.replacement(&doc.text, h, &self.replacement),
                )
            })
            .collect();
        doc.replace_ranges(&edits, None);
        edits.len()
    }
}

/// How the bar looks for what it searches.
struct Look {
    /// The count, "No results" or the pattern's error.
    status: Option<RichText>,
    /// Match case / whole word / regex and the replace row (the editor);
    /// the terminal searches plain text only.
    full: bool,
    /// There are matches to replace.
    can_replace: bool,
    /// Searching a terminal: "next" goes up into older output.
    terminal: bool,
}

/// What the user did in the bar this frame.
#[derive(Default)]
struct Input {
    close: bool,
    /// Some(true) for Enter / ⌘G, Some(false) for ⇧Enter / ⇧⌘G.
    nav: Option<bool>,
    query_changed: bool,
    replace_one: bool,
    replace_all: bool,
}

fn draw(ui: &mut Ui, bar: &mut FindBar, look: Look) -> Input {
    let c = theme::c();
    let mut input = Input::default();
    egui::Frame::new()
        .fill(c.group_bg)
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if look.full {
                    let toggle = ui
                        .add(
                            egui::Button::new("")
                                .frame_when_inactive(false)
                                .small()
                                .min_size(egui::vec2(16.0, 16.0)),
                        )
                        .on_hover_text("Replace (⌥⌘F)");
                    // Named apart from the Replace button beside the field.
                    toggle.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "Show Replace")
                    });
                    crate::widgets::disclosure(
                        ui.painter(),
                        toggle.rect.center(),
                        bar.replace,
                        c.text_dim,
                    );
                    if toggle.clicked() {
                        bar.replace = !bar.replace;
                    }
                }
                let field = ui.add(
                    TextEdit::singleline(&mut bar.query.text)
                        .id_salt("find_field")
                        .hint_text(if look.terminal {
                            "Find in the scrollback"
                        } else {
                            "Find"
                        })
                        .desired_width(240.0),
                );
                bar.field_id = Some(field.id);
                if std::mem::take(&mut bar.focus_field) {
                    field.request_focus();
                    // Select what's there so typing replaces it.
                    if let Some(mut state) = TextEdit::load_state(ui.ctx(), field.id) {
                        let all = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(bar.query.text.chars().count()),
                        );
                        state.cursor.set_char_range(Some(all));
                        state.store(ui.ctx(), field.id);
                    }
                }
                input.query_changed |= field.changed();
                if field.has_focus() || field.lost_focus() {
                    // Shift from the Enter event itself, not the held-keys state.
                    let (enter, esc) = ui.input(|i| {
                        let enter = i.events.iter().find_map(|e| match e {
                            egui::Event::Key {
                                key: Key::Enter,
                                pressed: true,
                                modifiers,
                                ..
                            } => Some(modifiers.shift),
                            _ => None,
                        });
                        (enter, i.key_pressed(Key::Escape))
                    });
                    if let Some(shift) = enter {
                        input.nav = Some(!shift);
                        field.request_focus();
                    }
                    if esc {
                        input.close = true;
                    }
                }
                if look.full {
                    for (on, label, tip) in [
                        (&mut bar.query.match_case, "Aa", "Match case"),
                        (&mut bar.query.whole_word, "W", "Whole word"),
                        (&mut bar.query.regex, ".*", "Regex"),
                    ] {
                        if ui
                            .selectable_label(*on, RichText::new(label).monospace())
                            .on_hover_text(tip)
                            .clicked()
                        {
                            *on = !*on;
                            input.query_changed = true;
                        }
                    }
                }
                ui.add_space(6.0);
                if let Some(status) = look.status.clone() {
                    ui.label(status);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::icon_button(ui, icon::X, false, "Close (Esc)").clicked() {
                        input.close = true;
                    }
                    // In a terminal "next" (Enter, ⌘G) goes up, to older output.
                    let (down, up) = if look.terminal {
                        ((false, "Newer (⇧⌘G)"), (true, "Older (⌘G)"))
                    } else {
                        ((true, "Next (⌘G)"), (false, "Previous (⇧⌘G)"))
                    };
                    if widgets::icon_button(ui, icon::ARROW_DOWN, false, down.1).clicked() {
                        input.nav = Some(down.0);
                    }
                    if widgets::icon_button(ui, icon::ARROW_UP, false, up.1).clicked() {
                        input.nav = Some(up.0);
                    }
                });
            });
            if look.full && bar.replace {
                ui.horizontal(|ui| {
                    ui.add_space(22.0);
                    let field = ui.add(
                        TextEdit::singleline(&mut bar.replacement)
                            .id_salt("replace_field")
                            .hint_text(if bar.query.regex {
                                "Replace ($1 for groups)"
                            } else {
                                "Replace"
                            })
                            .desired_width(240.0),
                    );
                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        input.replace_one = true;
                        field.request_focus();
                    }
                    if (field.has_focus() || field.lost_focus())
                        && ui.input(|i| i.key_pressed(Key::Escape))
                    {
                        input.close = true;
                    }
                    let can = look.can_replace;
                    if ui.add_enabled(can, egui::Button::new("Replace")).clicked() {
                        input.replace_one = true;
                    }
                    if ui
                        .add_enabled(can, egui::Button::new("Replace All"))
                        .on_hover_text("One ⌘Z undoes it")
                        .clicked()
                    {
                        input.replace_all = true;
                    }
                });
            }
        });
    ui.add_space(4.0);
    if input.close {
        // The Escape that closed the bar mustn't also reach the editor or
        // terminal (the editor would drop the selected match).
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    }
    input
}

/// Draw the bar for `doc` and handle its keys. Updates the doc's
/// highlights.
pub fn show(ui: &mut Ui, bar: &mut FindBar, doc: &mut Doc) {
    if !bar.open {
        doc.set_find_marks(None);
        return;
    }
    let c = theme::c();
    let result = bar.matches(doc);
    doc.set_find_marks(result.as_ref().ok().cloned());
    let status = match &result {
        Err(e) => Some(RichText::new(e).color(c.red)),
        Ok(_) if bar.query.text.is_empty() => None,
        Ok(hits) => {
            let current = bar.current(doc);
            let colour = if hits.is_empty() { c.red } else { c.text_dim };
            Some(RichText::new(find::count_label(hits.len(), current)).color(colour))
        }
    };
    let look = Look {
        status,
        full: true,
        can_replace: matches!(&result, Ok(h) if !h.is_empty()),
        terminal: false,
    };
    let input = draw(ui, bar, look);

    if input.query_changed {
        bar.search_from_here(doc);
    }
    if let Some(forward) = input.nav {
        bar.go(doc, forward);
    }
    if input.replace_one {
        bar.replace_one(doc);
    }
    if input.replace_all {
        bar.replace_all(doc);
    }
    if input.close {
        bar.close(Some(doc));
    } else if input.nav.is_some() || input.replace_one || input.replace_all || input.query_changed {
        doc.set_find_marks(bar.matches(doc).ok());
    }
}

/// Draw the bar for a terminal session (#37): Ghostty searches the
/// scrollback and the screen, the view highlights what's visible. Returns
/// true when the bar closed (the caller puts focus back in the terminal).
pub fn show_terminal(ui: &mut Ui, bar: &mut FindBar, session: &mut Session) -> bool {
    if !bar.open {
        return false;
    }
    let c = theme::c();
    // The same needle keeps Ghostty's results, so this is cheap each frame
    // and follows tab switches.
    session.find(&bar.query.text);
    let (total, selected) = session.find_count();
    let status = if bar.query.text.is_empty() {
        None
    } else if session.find_busy() && total == 0 {
        Some(widgets::dim("Searching…"))
    } else {
        let colour = if total == 0 { c.red } else { c.text_dim };
        Some(RichText::new(find::count_label(total, selected)).color(colour))
    };
    let look = Look {
        status,
        full: false,
        can_replace: false,
        terminal: true,
    };
    let input = draw(ui, bar, look);
    if input.query_changed {
        session.find(&bar.query.text);
        // Typing selects the newest match, nearest the prompt.
        if session.find_count().0 > 0 {
            session.find_go(true);
        }
    }
    if let Some(older) = input.nav {
        session.find_go(older);
    }
    if session.find_busy() {
        ui.ctx().request_repaint();
    }
    if input.close {
        bar.open = false;
        session.find("");
    }
    input.close
}
