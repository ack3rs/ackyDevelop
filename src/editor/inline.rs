//! Per-tab debounce, cancellation and stale-response checks for ghost text.
use super::EditorCore;
use crate::{
    settings::{Acceptance, Suggestions},
    suggestions::{Key, Request, Service},
};

#[derive(Default)]
pub struct State {
    config: Suggestions,
    service: Option<Service>,
    key: Option<Key>,
    due: Option<f64>,
    requested: bool,
    triggered: bool,
    pub text: Option<String>,
    pub error: Option<String>,
    reported_error: Option<String>,
    /// The model whose suggestion is showing, to count what happens to it (#35).
    shown_from: Option<String>,
    /// Everything this tab has counted, for tests.
    #[cfg(test)]
    counted: Acceptance,
}
impl State {
    pub fn configure(&mut self, config: &Suggestions) {
        if self.config != *config {
            self.config = config.clone();
            self.service = None;
            self.clear();
            self.key = None;
            self.error = None;
            self.reported_error = None;
        }
    }
    /// The settings in use (off for files never sent).
    pub fn config(&self) -> &Suggestions {
        &self.config
    }

    /// Count `n` for the model that made the suggestion on show.
    fn tally(&mut self, n: Acceptance) {
        if let Some(model) = &self.shown_from {
            crate::suggestions::tally(model, n);
            #[cfg(test)]
            self.counted.add(n);
        }
    }

    /// Esc, or typing on: a suggestion showing was turned down.
    pub fn dismiss(&mut self) {
        if self.text.is_some() {
            self.tally(Acceptance {
                dismissed: 1,
                ..Acceptance::default()
            });
        }
        self.clear();
    }

    /// What this tab has counted (tests).
    #[cfg(test)]
    pub fn counted(&self) -> Acceptance {
        self.counted
    }

    pub fn clear(&mut self) {
        if let Some(service) = &self.service {
            service.request(None);
        }
        self.requested = false;
        self.triggered = false;
        self.text = None;
        self.due = None;
    }
    /// `path` is the file relative to the project, for the model's context.
    pub fn update(
        &mut self,
        ui: &egui::Ui,
        core: &EditorCore,
        eligible: bool,
        language: &str,
        path: &str,
    ) {
        let now = ui.input(|i| i.time);
        let triggered = std::mem::take(&mut self.triggered);
        let key = Key {
            version: core.buffer.version(),
            caret: core.primary().head,
        };
        let changed = self.key != Some(key);
        let edited = self.key.is_some_and(|old| old.version != key.version);
        if changed {
            // Typing or moving on past a suggestion turns it down.
            self.dismiss();
            self.key = Some(key);
            if edited && self.config.automatic {
                self.due = Some(now + f64::from(self.config.delay_ms.min(10_000)) / 1000.0);
                self.error = None;
            }
        }
        if triggered {
            self.due = Some(now);
        }
        if !eligible || !self.config.enabled {
            self.clear();
            return;
        }
        if let Some(missing) = self.config.missing() {
            self.clear();
            self.error = Some(missing);
            return;
        }
        if let Err(e) = shortcut(&self.config.trigger_shortcut) {
            self.clear();
            self.error = Some(e);
            return;
        }
        if let Some(due) = self.due {
            if now < due {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(due - now));
            } else {
                self.due = None;
                let window = context(
                    core.buffer.rope(),
                    key.caret,
                    self.config.lines_before as usize,
                    self.config.lines_after as usize,
                    language,
                );
                let service = self
                    .service
                    .get_or_insert_with(|| Service::new(self.config.clone(), ui.ctx().clone()));
                self.requested = true;
                service.request(Some(Request {
                    key,
                    language: language.into(),
                    path: path.into(),
                    header: window.header,
                    before: window.before,
                    after: window.after,
                }));
            }
        }
        // Out while its replies are read, so counting can borrow `self`.
        if let Some(service) = self.service.take() {
            while let Ok(reply) = service.replies.try_recv() {
                if self.requested && reply.key == key {
                    self.requested = false;
                    match reply.result {
                        Ok(text) => {
                            let (before, after, below) = line_around(core, key.caret);
                            let text = fit(&text, &before, &after, &below);
                            self.text = (!text.trim().is_empty()).then_some(text);
                            if self.text.is_some() {
                                self.shown_from = self.config.model_label();
                                self.tally(Acceptance {
                                    shown: 1,
                                    ..Acceptance::default()
                                });
                            }
                            self.error = None;
                            self.reported_error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
            }
            self.service = Some(service);
        }
    }
    pub fn trigger(&mut self, event: &egui::Event, now: f64) -> bool {
        if !self.config.enabled {
            return false;
        }
        let Ok(Some(shortcut)) = shortcut(&self.config.trigger_shortcut) else {
            return false;
        };
        if let egui::Event::Key {
            key,
            physical_key,
            modifiers,
            pressed: true,
            repeat: false,
        } = event
            && shortcut_pressed(shortcut, *key, *physical_key, *modifiers)
        {
            self.clear();
            self.due = Some(now);
            self.triggered = true;
            return true;
        }
        false
    }

    pub fn take_error(&mut self) -> Option<String> {
        if !self.config.enabled {
            return None;
        }
        let error = self.error.as_ref()?;
        if self.reported_error.as_ref() == Some(error) {
            return None;
        }
        self.reported_error = Some(error.clone());
        Some(error.clone())
    }

    pub fn accept(&mut self, core: &mut EditorCore) -> bool {
        if self.key
            != Some(Key {
                version: core.buffer.version(),
                caret: core.primary().head,
            })
            || core.selections.len() != 1
            || !core.primary().is_empty()
        {
            self.clear();
            return false;
        }
        let Some(text) = self.text.take() else {
            return false;
        };
        self.tally(Acceptance {
            accepted: 1,
            ..Acceptance::default()
        });
        self.clear();
        let at = core.primary().head;
        core.replace_ranges(&[(at..at, text)], Some(0));
        true
    }
}

/// While a suggestion of several lines shows (#24), the rows after the
/// caret's are drawn lower by its extra lines.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Shift {
    /// The caret's row: rows after it move.
    pub after: usize,
    /// How many rows they move: the suggestion's lines less one.
    pub rows: usize,
}
impl Shift {
    pub fn new(caret_row: usize, ghost: Option<&str>) -> Self {
        Self {
            after: caret_row,
            rows: ghost.map_or(0, |g| g.matches('\n').count()),
        }
    }
    /// Rows `index` is drawn lower by.
    pub fn of(self, index: usize) -> usize {
        if index > self.after { self.rows } else { 0 }
    }
    /// The row drawn at `at` rows from the top: the suggestion's own rows
    /// belong to the caret's.
    pub fn row_at(self, at: f32) -> usize {
        let at = at.floor().max(0.0) as usize;
        if at <= self.after {
            at
        } else if at <= self.after + self.rows {
            self.after
        } else {
            at - self.rows
        }
    }
}

/// The trigger shortcut from Settings: None when empty. It must use Cmd,
/// Ctrl or Alt, or it would fire while typing.
fn shortcut(text: &str) -> Result<Option<egui::KeyboardShortcut>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let shortcut = crate::commands::egui_shortcut(text).ok_or_else(|| {
        format!("Suggestion shortcut “{text}” isn't a shortcut; try Cmd+? or Cmd+Alt+Space")
    })?;
    let m = shortcut.modifiers;
    if !(m.command || m.mac_cmd || m.ctrl || m.alt) {
        return Err(format!(
            "Suggestion shortcut “{text}” needs Cmd, Ctrl or Alt, or it would fire while you type"
        ));
    }
    Ok(Some(shortcut))
}

/// Whether a key press is `shortcut`. Shifted punctuation is reported
/// either as itself or as its unshifted key with Shift, depending on the
/// platform and other modifiers: Cmd+? may arrive as Cmd+Shift+/.
fn shortcut_pressed(
    shortcut: egui::KeyboardShortcut,
    key: egui::Key,
    physical: Option<egui::Key>,
    modifiers: egui::Modifiers,
) -> bool {
    use egui::Key;
    if !modifiers.matches_logically(shortcut.modifiers) {
        return false;
    }
    let shifted = |k: Key| match k {
        Key::Questionmark => Some(Key::Slash),
        Key::Plus => Some(Key::Equals),
        Key::Colon => Some(Key::Semicolon),
        Key::Pipe => Some(Key::Backslash),
        _ => None,
    };
    key == shortcut.logical_key
        || shifted(shortcut.logical_key)
            .is_some_and(|base| modifiers.shift && (key == base || physical == Some(base)))
}

/// What's sent around the caret.
#[derive(Debug, PartialEq)]
pub(crate) struct Window {
    pub(crate) header: String,
    pub(crate) before: String,
    pub(crate) after: String,
}

/// At most this many characters of each part, whatever the line counts
/// (a minified line or a generated file can't blow the budget).
const MAX_BEFORE: usize = 12_000;
const MAX_AFTER: usize = 4_000;
const MAX_HEADER: usize = 4_000;

/// `lines_before` whole lines up to the caret (plus the caret line's start),
/// the rest of the caret line and `lines_after` lines after it, and the
/// file's package and imports when they're above that window.
pub(crate) fn context(
    text: &ropey::Rope,
    caret: usize,
    lines_before: usize,
    lines_after: usize,
    language: &str,
) -> Window {
    let line = text.char_to_line(caret);
    let first = line.saturating_sub(lines_before);
    let last = (line + lines_after).min(text.len_lines().saturating_sub(1));
    let start = text.line_to_char(first);
    let end = text.line_to_char(last) + text.line(last).len_chars();
    let tail = |s: String, max: usize| {
        let n = s.chars().count();
        if n > max {
            s.chars().skip(n - max).collect()
        } else {
            s
        }
    };
    let head = |s: String, max: usize| s.chars().take(max).collect::<String>();
    Window {
        header: head(header(text, first, language), MAX_HEADER),
        before: tail(text.slice(start..caret).to_string(), MAX_BEFORE),
        after: head(text.slice(caret..end).to_string(), MAX_AFTER),
    }
}

/// The file's package clause and imports (Go), or import lines
/// (JavaScript, Python), from the lines above `until`. Empty for other
/// languages and when the window already starts at the top.
pub(crate) fn header(text: &ropey::Rope, until: usize, language: &str) -> String {
    let go = language == "Go";
    let js = language == "JavaScript";
    let py = language == "Python";
    if until == 0 || !(go || js || py) {
        return String::new();
    }
    let mut out = String::new();
    let mut in_block = false;
    for line in text.lines().take(until.min(400)) {
        let line = line.to_string();
        let t = line.trim();
        let keep = if in_block {
            if ((go || py) && t.starts_with(')'))
                || (js && (t.contains(" from ") || t.ends_with(';')))
            {
                in_block = false;
            }
            true
        } else if t.is_empty()
            || t.starts_with("//")
            || t.starts_with("/*")
            || t.starts_with('*')
            || (py && t.starts_with('#'))
        {
            false
        } else if py && (t.starts_with("import ") || t.starts_with("from ")) {
            in_block = t.ends_with('(');
            true
        } else if go && t.starts_with("package ") {
            true
        } else if go && t.starts_with("import") {
            in_block = t.ends_with('(');
            true
        } else if js && t.starts_with("import") {
            in_block = !(t.contains(" from ")
                || t.ends_with(';')
                || t.starts_with("import \"")
                || t.starts_with("import '"));
            true
        } else if js && (t.starts_with("\"use strict") || t.starts_with("'use strict")) {
            false
        } else {
            // The first real code: the header is over.
            break;
        };
        if keep {
            out.push_str(&line);
        }
    }
    out
}

/// The caret's line, the text before the caret and after it, and the
/// lines below it (as many as a suggestion can have).
fn line_around(core: &EditorCore, caret: usize) -> (String, String, String) {
    let rope = core.buffer.rope();
    let line = rope.char_to_line(caret);
    let start = rope.line_to_char(line);
    let end = start + rope.line(line).len_chars();
    let after: String = rope
        .slice(caret..end)
        .chars()
        .take_while(|c| *c != '\n' && *c != '\r')
        .collect();
    let last = (line + MAX_LINES).min(rope.len_lines());
    let below = rope.slice(end..rope.line_to_char(last)).to_string();
    (rope.slice(start..caret).to_string(), after, below)
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Fit a model's answer to the caret: models often repeat what's already
/// typed ("environment.VERSION = VERSION" after "environment.VER") or the
/// closing text after the caret. Drop the longest start of the answer that
/// repeats the end of the line before the caret, when that repeat starts
/// on a word boundary (the current word, or more); and drop an end of the
/// answer that repeats punctuation already after the caret.
fn fit(answer: &str, before: &str, after: &str, below: &str) -> String {
    let (first, rest) = answer.split_once('\n').unwrap_or((answer, ""));
    // Text after the caret that isn't just closing it: one line, as before.
    let mid_line = !after
        .chars()
        .all(|c| c.is_whitespace() || CLOSERS.contains(&c));
    if mid_line || rest.is_empty() {
        return fit_line(first.trim_end_matches('\r'), before, after);
    }
    let first = fit_line(first.trim_end_matches('\r'), before, "");
    let base = indent(before);
    let opened = format!("{before}{first}")
        .trim_end()
        .ends_with(['{', '(', '[', ':']);
    let mut lines = vec![first];
    for line in rest.lines() {
        if lines.len() == MAX_LINES {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        let depth = indent(line);
        if depth < base {
            break;
        }
        lines.push(line.trim_end().to_owned());
        if depth == base && opened && trimmed.starts_with([')', ']', '}']) {
            break;
        }
    }
    while lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    // Lines that write out again what's below the caret.
    // Indentation counts: `\t}` closing its own block isn't the `}` below.
    let following: Vec<&str> = below.lines().map(str::trim_end).collect();
    for k in (1..lines.len()).rev() {
        let tail = &lines[lines.len() - k..];
        if k <= following.len()
            && tail
                .iter()
                .map(String::as_str)
                .eq(following[..k].iter().copied())
        {
            lines.truncate(lines.len() - k);
            break;
        }
    }
    // Its own close of what's after the caret on the line: that follows.
    let closing = after.trim();
    if lines.len() > 1
        && !closing.is_empty()
        && let Some(last) = lines.last_mut()
        && last.trim() == closing
    {
        let depth = last.len() - last.trim_start().len();
        last.truncate(depth);
    }
    lines.join("\n")
}

/// Characters that close what the caret is inside.
const CLOSERS: [char; 8] = [')', ']', '}', '"', '\'', '`', ';', ','];
/// The most lines a suggestion shows.
const MAX_LINES: usize = 12;

/// A line's indentation, a tab counting as four spaces.
fn indent(line: &str) -> usize {
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

/// Fit one line of an answer to the caret's line.
fn fit_line(answer: &str, before: &str, after: &str) -> String {
    let answer_chars: Vec<char> = answer.chars().collect();
    let line: Vec<char> = before.chars().collect();
    let mut skip = 0;
    for k in (1..=answer_chars.len().min(line.len())).rev() {
        let start = line.len() - k;
        let at_boundary = start == 0 || !word_char(line[start - 1]) || !word_char(line[start]);
        if at_boundary && line[start..] == answer_chars[..k] {
            skip = k;
            break;
        }
    }
    // Indented answers repeating the whole line, indentation and all, are
    // covered above; an answer that repeats it without the indentation
    // is too.
    if skip == 0 {
        let trimmed: Vec<char> = before.trim_start().chars().collect();
        if !trimmed.is_empty() && answer_chars.starts_with(&trimmed) {
            skip = trimmed.len();
        }
    }
    let rest: Vec<char> = answer_chars[skip..].to_vec();
    let tail: Vec<char> = after.chars().collect();
    let mut cut = 0;
    for k in (1..=rest.len().min(tail.len())).rev() {
        let repeated = &tail[..k];
        if rest[rest.len() - k..] == *repeated && repeated.iter().all(|c| !word_char(*c)) {
            cut = k;
            break;
        }
    }
    rest[..rest.len() - cut].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{
        selection::Selection,
        view::{self, ViewState},
    };
    use egui::{Event, Key, Modifiers};
    pub(super) fn frame(
        ctx: &egui::Context,
        core: &mut EditorCore,
        state: &mut ViewState,
        time: f64,
        events: Vec<Event>,
    ) {
        let input = egui::RawInput {
            time: Some(time),
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(500., 300.),
            )),
            ..Default::default()
        };
        ctx.run_ui(input, |ui| {
            view::show(
                ui,
                901,
                core,
                state,
                crate::highlight::Lang::Plain,
                egui::FontId::monospace(13.),
                true,
            );
        })
        .drop_without_applying_deltas();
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
    #[test]
    fn http_ghost_does_not_edit_until_tab_and_undo_restores_caret() {
        let (endpoint, wire, server) = crate::suggestions::tests::mock();
        let ctx = egui::Context::default();
        let mut core = EditorCore::new("αtail", Default::default());
        core.set_cursor(Selection::cursor(1), false);
        let mut state = ViewState::default();
        state.inline.configure(&Suggestions {
            enabled: true,
            endpoint,
            api_key: "fixture-key".into(),
            model: "fixture-model".into(),
            ..Default::default()
        });
        frame(&ctx, &mut core, &mut state, 0., vec![]);
        frame(&ctx, &mut core, &mut state, 0.1, vec![]);
        frame(
            &ctx,
            &mut core,
            &mut state,
            0.2,
            vec![Event::Text(" ".into())],
        );
        assert!(wire.try_recv().is_err(), "debounced");
        frame(&ctx, &mut core, &mut state, 1., vec![]);
        let request = wire
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        assert_eq!(request["model"], "fixture-model");
        let context: serde_json::Value =
            serde_json::from_str(request["messages"][1]["content"].as_str().unwrap()).unwrap();
        assert_eq!(context["before_caret"], "α ");
        assert_eq!(context["after_caret"], "tail");
        for i in 0..100 {
            frame(&ctx, &mut core, &mut state, 1.1 + i as f64 * 0.01, vec![]);
            if state.inline.text.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        server.join().unwrap();
        assert_eq!(state.inline.text.as_deref(), Some("suggested()"));
        assert_eq!(core.text(), "α tail");
        assert_eq!(
            state.inline.shown_from.as_deref(),
            Some("OpenAI-compatible · fixture-model")
        );
        assert_eq!(state.inline.counted().shown, 1);
        frame(&ctx, &mut core, &mut state, 3., vec![key(Key::Tab)]);
        assert_eq!(core.text(), "α suggested()tail");
        assert_eq!(
            state.inline.counted(),
            Acceptance {
                shown: 1,
                accepted: 1,
                dismissed: 0
            },
            "accepting isn't also a dismissal when the text changes"
        );
        core.undo();
        assert_eq!(core.text(), "α tail");
        assert_eq!(core.primary().head, 2);
    }
    /// Type `typed` into an empty tab, let the mock endpoint answer with
    /// `answer`, press Tab and return the text.
    fn accept_answer(typed: &str, after: &str, answer: &str) -> String {
        let (ctx, mut core, mut state) = show_answer(typed, after, answer);
        frame(&ctx, &mut core, &mut state, 5., vec![key(Key::Tab)]);
        core.text()
    }

    #[test]
    fn several_lines_go_in_with_one_tab_and_one_undo() {
        let (ctx, mut core, mut state) = show_answer("if ok {", "\n}\n", "\n\tgo()\n\tstop()\n}");
        assert_eq!(
            state.inline.text.as_deref(),
            Some("\n\tgo()\n\tstop()"),
            "the brace below isn't written twice"
        );
        assert_eq!(core.text(), "if ok {\n}\n", "not in the file until Tab");
        frame(&ctx, &mut core, &mut state, 5., vec![key(Key::Tab)]);
        assert_eq!(core.text(), "if ok {\n\tgo()\n\tstop()\n}\n");
        assert_eq!(
            core.primary().head,
            "if ok {\n\tgo()\n\tstop()".chars().count()
        );
        core.undo();
        assert_eq!(core.text(), "if ok {\n}\n");
    }

    #[test]
    fn esc_puts_several_lines_away() {
        let (ctx, mut core, mut state) = show_answer("if ok {", "\n}\n", "\n\tgo()\n}");
        assert!(state.inline.text.is_some());
        frame(&ctx, &mut core, &mut state, 5., vec![key(Key::Escape)]);
        assert!(state.inline.text.is_none());
        assert_eq!(core.text(), "if ok {\n}\n");
        assert_eq!(state.inline.counted().dismissed, 1);
    }

    #[test]
    fn rows_below_a_suggestion_move_down() {
        // Three lines suggested at row 4: two rows more after it.
        let shift = Shift::new(4, Some("a\nb\nc"));
        assert_eq!(shift.rows, 2);
        assert_eq!(shift.of(3), 0);
        assert_eq!(shift.of(4), 0);
        assert_eq!(shift.of(5), 2, "the next row is drawn two lower");
        // Back from where a click lands to the row there.
        assert_eq!(shift.row_at(3.5), 3);
        assert_eq!(shift.row_at(4.5), 4);
        assert_eq!(shift.row_at(5.5), 4, "on the suggestion: its row");
        assert_eq!(shift.row_at(6.9), 4);
        assert_eq!(shift.row_at(7.2), 5);
        assert_eq!(Shift::new(4, Some("one line")).rows, 0);
        assert_eq!(Shift::new(4, None).row_at(9.0), 9);
    }

    /// Type `typed` into a tab holding `after` and wait for the mock
    /// endpoint's `answer` to show.
    fn show_answer(
        typed: &str,
        after: &str,
        answer: &str,
    ) -> (egui::Context, EditorCore, ViewState) {
        let (endpoint, _wire, server) = crate::suggestions::tests::mock_reply(answer);
        let ctx = egui::Context::default();
        let mut core = EditorCore::new(after, Default::default());
        let mut state = ViewState::default();
        state.inline.configure(&Suggestions {
            enabled: true,
            endpoint,
            api_key: "fixture-key".into(),
            model: "fixture-model".into(),
            ..Default::default()
        });
        frame(&ctx, &mut core, &mut state, 0., vec![]);
        frame(
            &ctx,
            &mut core,
            &mut state,
            0.1,
            vec![Event::Text(typed.into())],
        );
        for i in 0..200 {
            frame(&ctx, &mut core, &mut state, 1.0 + i as f64 * 0.01, vec![]);
            if state.inline.text.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        server.join().unwrap();
        (ctx, core, state)
    }

    #[test]
    fn a_model_repeating_what_was_typed_inserts_only_the_rest() {
        // Ackers' case: "environment.VER" with the whole line suggested.
        assert_eq!(
            accept_answer("environment.VER", "", "environment.VERSION = VERSION"),
            "environment.VERSION = VERSION"
        );
        // Just the word being typed repeated.
        assert_eq!(
            accept_answer("environment.VER", "", "VERSION = VERSION"),
            "environment.VERSION = VERSION"
        );
        // A clean answer is left alone.
        assert_eq!(
            accept_answer("environment.VER", "", "SION = VERSION"),
            "environment.VERSION = VERSION"
        );
    }

    #[test]
    fn trigger_shortcuts_need_a_modifier_and_match_shifted_keys() {
        assert_eq!(shortcut(""), Ok(None));
        assert!(shortcut("?").unwrap_err().contains("needs Cmd"));
        assert!(shortcut("cmd+nonsense").is_err());
        let s = shortcut("cmd+?").unwrap().unwrap();
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        // As "?" or as Shift+/; plain "?" while typing never matches.
        assert!(shortcut_pressed(s, Key::Questionmark, None, cmd_shift));
        assert!(shortcut_pressed(s, Key::Slash, Some(Key::Slash), cmd_shift));
        assert!(!shortcut_pressed(
            s,
            Key::Questionmark,
            None,
            Modifiers::SHIFT
        ));
        assert!(!shortcut_pressed(s, Key::Slash, None, Modifiers::COMMAND));
    }

    #[test]
    fn manual_only_waits_for_the_shortcut() {
        let (endpoint, wire, server) = crate::suggestions::tests::mock();
        let ctx = egui::Context::default();
        let mut core = EditorCore::new("", Default::default());
        let mut state = ViewState::default();
        state.inline.configure(&Suggestions {
            enabled: true,
            automatic: false,
            endpoint,
            api_key: "fixture-key".into(),
            model: "fixture-model".into(),
            delay_ms: 0,
            trigger_shortcut: "cmd+?".into(),
            ..Default::default()
        });
        frame(&ctx, &mut core, &mut state, 0., vec![]);
        frame(
            &ctx,
            &mut core,
            &mut state,
            0.1,
            vec![Event::Text("x".into())],
        );
        frame(&ctx, &mut core, &mut state, 2., vec![]);
        assert!(wire.try_recv().is_err(), "no automatic request");
        frame(
            &ctx,
            &mut core,
            &mut state,
            2.1,
            vec![Event::Key {
                key: Key::Slash,
                physical_key: Some(Key::Slash),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
            }],
        );
        wire.recv_timeout(std::time::Duration::from_secs(3))
            .expect("the shortcut asks");
        server.join().unwrap();
    }

    #[test]
    fn context_is_lines_around_the_caret_plus_the_header() {
        let mut go = String::from("package main\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\n");
        for i in 0..50 {
            go.push_str(&format!("// line {i}\n"));
        }
        let text = ropey::Rope::from_str(&go);
        // The caret mid "// line 30".
        let line = 7 + 30;
        let caret = text.line_to_char(line) + 4;
        let w = context(&text, caret, 5, 2, "Go");
        assert_eq!(w.header, "package main\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n");
        assert!(w.before.starts_with("// line 25\n"), "{:?}", w.before);
        assert!(w.before.ends_with("// l"), "{:?}", w.before);
        assert_eq!(w.after, "ine 30\n// line 31\n// line 32\n");
        // A window from the top already has the header: not sent twice.
        assert_eq!(context(&text, caret, 100, 0, "Go").header, "");
        // Other languages have no header; JavaScript keeps its imports.
        assert_eq!(context(&text, caret, 5, 2, "Plain Text").header, "");
        let js = ropey::Rope::from_str(
            "import a from \"a\";\nimport {\n  b,\n} from \"b\";\nconst x = 1;\nx;\nx;\n",
        );
        assert_eq!(
            context(&js, js.line_to_char(6), 1, 0, "JavaScript").header,
            "import a from \"a\";\nimport {\n  b,\n} from \"b\";\n"
        );
        // Huge lines are capped.
        let wide = ropey::Rope::from_str(&"x".repeat(50_000));
        let w = context(&wide, 50_000, 80, 20, "Go");
        assert_eq!(w.before.chars().count(), MAX_BEFORE);
    }

    #[test]
    fn fitting_answers_to_the_line() {
        let fit = |a, b, c| fit(a, b, c, "");
        // The whole line again, with or without its indentation.
        assert_eq!(fit("\tx := f(a)", "\tx := f(", ""), "a)");
        assert_eq!(fit("x := f(a)", "\tx := f(", ""), "a)");
        // Closing text already after the caret isn't doubled.
        assert_eq!(fit("\"hi\")", "fmt.Println(", ")"), "\"hi\"");
        // A repeat that starts mid-word is a real continuation: "VER" +
        // "ERSION" isn't "VER" repeated.
        assert_eq!(fit("ERSION", "VER", ""), "ERSION");
        // Letters after the caret are never trimmed from the answer.
        assert_eq!(fit("name", "", "e"), "name");
        assert_eq!(fit("", "abc", ""), "");
    }

    #[test]
    fn several_lines_finish_a_block() {
        // After `{`: the body and its closing brace, and no further.
        assert_eq!(
            fit(
                "\n\t\treturn err\n\t}\n\tx := 1\n",
                "\tif err != nil {",
                "",
                "\treturn nil\n}\n"
            ),
            "\n\t\treturn err\n\t}"
        );
        // Statements at the caret's level go on until one dedents past it.
        assert_eq!(
            fit("a := 1\n\tb := 2\n}\n\nfunc next() {", "\t", "", ""),
            "a := 1\n\tb := 2"
        );
        // Blank lines inside are kept; trailing ones aren't.
        assert_eq!(fit("a()\n\n\tb()\n\n", "\t", "", ""), "a()\n\n\tb()");
    }

    #[test]
    fn several_lines_lose_what_already_follows() {
        // The model wrote out the lines below the caret again.
        assert_eq!(
            fit(
                "\n\t\treturn err\n\t}",
                "\tif err != nil {",
                "",
                "\t}\n\treturn nil\n"
            ),
            "\n\t\treturn err"
        );
        assert_eq!(fit("a()\nb()\nc()", "", "", "b()\nc()\n"), "a()");
        // A brace closing its own block isn't the one below, further out.
        assert_eq!(
            fit("x()\n\tif ok {\n\t\ty()\n\t}", "\tfmt", "", "}\n"),
            "x()\n\tif ok {\n\t\ty()\n\t}"
        );
    }

    #[test]
    fn text_after_the_caret_keeps_it_to_one_line() {
        assert_eq!(fit("a, b)\nnext()", "f(", "x)", ""), "a, b)");
        // Only closing punctuation after the caret: still several lines.
        // Its own closing brace gives way to the one already there, which
        // ends up on a line of its own.
        assert_eq!(fit("\n\tok()\n}", "func f() {", "}", ""), "\n\tok()\n");
    }

    #[test]
    fn several_lines_stop_at_twelve() {
        let many: String = (0..30).map(|i| format!("a{i}()\n")).collect();
        assert_eq!(fit(&many, "", "", "").lines().count(), 12);
    }

    #[test]
    fn optional_shortcut_requests_without_waiting_for_delay() {
        let (endpoint, wire, server) = crate::suggestions::tests::mock();
        let ctx = egui::Context::default();
        let mut core = EditorCore::new("", Default::default());
        let mut state = ViewState::default();
        state.inline.configure(&Suggestions {
            enabled: true,
            endpoint,
            api_key: "fixture-key".into(),
            model: "fixture-model".into(),
            delay_ms: 10_000,
            trigger_shortcut: "Cmd+Alt+Space".into(),
            ..Default::default()
        });
        frame(&ctx, &mut core, &mut state, 0., vec![]);
        frame(&ctx, &mut core, &mut state, 0.1, vec![]);
        frame(
            &ctx,
            &mut core,
            &mut state,
            0.2,
            vec![Event::Text(" ".into())],
        );
        frame(&ctx, &mut core, &mut state, 1., vec![]);
        assert!(wire.try_recv().is_err());
        frame(
            &ctx,
            &mut core,
            &mut state,
            1.1,
            vec![Event::Key {
                key: Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND | Modifiers::ALT,
            }],
        );
        wire.recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        server.join().unwrap();
        assert_eq!(core.text(), " ");
    }

    #[test]
    fn dismiss_and_configuration_changes_discard_preview() {
        let mut core = EditorCore::new("x", Default::default());
        let mut state = State {
            key: Some(crate::suggestions::Key {
                version: core.buffer.version(),
                caret: core.primary().head,
            }),
            text: Some("y".into()),
            ..Default::default()
        };
        state.clear();
        assert!(!state.accept(&mut core));
        assert_eq!(core.text(), "x");
        state.text = Some("old".into());
        state.configure(&Suggestions {
            enabled: true,
            model: "other".into(),
            ..Default::default()
        });
        assert!(state.text.is_none());
    }
}

#[cfg(test)]
mod acceptance_tests {
    use super::*;
    use crate::editor::view::ViewState;

    /// A tab showing `text`, made by model "m", at the caret.
    fn showing(core: &EditorCore, text: &str) -> State {
        State {
            key: Some(Key {
                version: core.buffer.version(),
                caret: core.primary().head,
            }),
            text: Some(text.into()),
            shown_from: Some("m".into()),
            ..Default::default()
        }
    }

    #[test]
    fn esc_dismisses_and_switching_away_counts_neither() {
        let core = EditorCore::new("x", Default::default());
        let mut state = showing(&core, "y");
        state.dismiss();
        assert_eq!(state.counted().dismissed, 1);
        state.dismiss();
        assert_eq!(state.counted().dismissed, 1, "nothing was showing");

        let mut state = showing(&core, "y");
        state.clear();
        assert_eq!(state.counted(), Acceptance::default());
    }

    #[test]
    fn tab_accepts() {
        let mut core = EditorCore::new("x", Default::default());
        let mut state = showing(&core, "y");
        assert!(state.accept(&mut core));
        assert_eq!(state.counted().accepted, 1);
        assert_eq!(state.counted().dismissed, 0);
    }

    #[test]
    fn typing_on_dismisses() {
        let ctx = egui::Context::default();
        let mut core = EditorCore::new("x", Default::default());
        let mut view = ViewState::default();
        // A first frame focuses the editor and settles its key.
        super::tests::frame(&ctx, &mut core, &mut view, 0., vec![]);
        view.inline = showing(&core, "y");
        super::tests::frame(
            &ctx,
            &mut core,
            &mut view,
            0.1,
            vec![egui::Event::Text("z".into())],
        );
        assert!(view.inline.text.is_none());
        assert_eq!(view.inline.counted().dismissed, 1);
    }
}

#[cfg(test)]
mod stale_tests {
    use super::*;
    #[test]
    fn edits_and_movement_refuse_old_text() {
        let mut core = EditorCore::new("first", Default::default());
        let mut state = State {
            key: Some(Key {
                version: core.buffer.version(),
                caret: core.primary().head,
            }),
            text: Some("old answer".into()),
            ..Default::default()
        };
        core.insert("new");
        assert!(!state.accept(&mut core));
        assert!(!core.text().contains("old answer"));
    }
}
