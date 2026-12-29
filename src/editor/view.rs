//! Drawing and input for the custom editor. All screen positions use the
//! same visual rows for hit testing, navigation, painting and IME placement.

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, CornerRadius, Event, EventFilter, FontId, Id, ImeEvent, Key, Modifiers, Rect, Sense,
    Ui, pos2, vec2,
};

mod a11y;
pub mod composition;
pub mod modules;
mod popup;

use super::EditorCore;
use super::buffer::{Buffer, char_width, is_line_break};
use super::completion::Popup;
use super::decorations;
use super::layout::Row;
use super::selection::{self, Motion, Selection};
use crate::highlight::{self, Lang};
use crate::theme;
use egui_phosphor::regular as icon;

// ---- Look and feel of the caret and current line ----------------------
// Ackers signed these off on 2026-12-12 ("the cursor and highlighted line is
// lovely"). They are recorded in docs/2026-12-12-look-and-feel.md and locked
// by `look_and_feel_is_locked` below. Don't change them without asking.

/// Caret: a solid bar this many points wide, centred on the char edge, in
/// the accent colour (palette Cyan), full row height, square corners.
pub const CARET_WIDTH: f32 = 2.0;
/// The caret stays solid this long after typing or moving…
pub const CARET_SOLID_SECS: f64 = 0.5;
/// …then blinks with this period, visible for the first half of it.
pub const CARET_BLINK_PERIOD_SECS: f64 = 1.0;
/// How often to repaint while focused, so the blink stays smooth.
pub const CARET_REPAINT_MS: u64 = 250;
/// Corner radius of selection rectangles (accent fill).
pub const SELECTION_RADIUS: u8 = 2;

/// The gutter's lanes (#28), GoLand's spacing: line numbers, then a lane
/// for run icons and breakpoints (#30), the fold chevrons, and a thin lane
/// for change markers (#16, #25), then the text. In points from the
/// gutter's left edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gutter {
    /// Right edge of the line numbers.
    pub numbers_right: f32,
    pub run: (f32, f32),
    pub fold: (f32, f32),
    pub change: (f32, f32),
    /// Where the gutter's background ends (the text starts a cell later).
    pub width: f32,
}

impl Gutter {
    pub fn new(lines: usize, cw: f32) -> Self {
        let digits = lines.to_string().len().max(3) as f32;
        let n = (1.5 + digits) * cw;
        Self {
            numbers_right: n,
            run: (n + 0.3 * cw, n + 2.0 * cw),
            fold: (n + 2.0 * cw, n + 3.5 * cw),
            change: (n + 3.8 * cw, n + 4.15 * cw),
            width: n + 3.6 * cw,
        }
    }
}

/// The indentation width and whether the line contains only whitespace.
fn line_indent(buffer: &Buffer, line: usize, tab: usize) -> (usize, bool) {
    let mut width = 0;
    for ch in buffer.rope().line(line).chars() {
        match ch {
            ' ' | '\t' => width += char_width(ch, width, tab),
            ch if is_line_break(ch) => break,
            _ => return (width, false),
        }
    }
    (width, true)
}

/// Keep guides through blank lines where both surrounding lines are indented.
fn guide_indent(buffer: &Buffer, line: usize, tab: usize) -> (std::ops::Range<usize>, usize) {
    let (width, blank) = line_indent(buffer, line, tab);
    if !blank {
        return (line..line + 1, width);
    }
    let mut start = line;
    let mut end = line + 1;
    let mut before = 0;
    let mut after = 0;
    while start > 0 {
        let (width, blank) = line_indent(buffer, start - 1, tab);
        if !blank {
            before = width;
            break;
        }
        start -= 1;
    }
    while end < buffer.len_lines() {
        let (width, blank) = line_indent(buffer, end, tab);
        if !blank {
            after = width;
            break;
        }
        end += 1;
    }
    (start..end, before.min(after))
}

#[cfg(test)]
#[test]
fn nesting_guides_use_tab_stops_and_bridge_blank_lines() {
    let buffer = Buffer::from_str("outer\n\t  inner\n\n\t\tdeep\n\nouter");
    assert_eq!(guide_indent(&buffer, 1, 4), (1..2, 6));
    assert_eq!(guide_indent(&buffer, 2, 4), (2..3, 6));
    assert_eq!(guide_indent(&buffer, 3, 4), (3..4, 8));
    assert_eq!(guide_indent(&buffer, 4, 4), (4..5, 0));
    assert_eq!(guide_indent(&buffer, 3, 2), (3..4, 4));
}

/// Per-tab state the view keeps between frames.
#[derive(Default)]
pub struct ViewState {
    pub inline: super::inline::State,
    pub godoc: Option<crate::godoc::Service>,
    pub directory: Option<std::path::PathBuf>,
    popup: Option<Popup>,
    recent_completions: Vec<String>,
    popup_rect: Option<Rect>,
    last_frame: Option<u64>,
    reveal_cursor: bool,
    /// Longest line in cells, for the horizontal scroll range.
    width_key: Option<(u64, usize)>,
    cursor_visible: bool,
    max_width: usize,
    /// When the user last typed or moved, to keep the cursor solid.
    last_activity: f64,
    /// Text an input method is composing; not in the document until commit.
    pub preedit: Option<composition::Preedit>,
    /// Ask the OS to cancel composition next frame (we dropped it).
    interrupt_ime: bool,
    /// Text runs published to screen readers last frame.
    a11y_runs: a11y::Runs,
    /// Take keyboard focus next frame (after navigating here).
    focus_next: bool,
    /// Row height as a multiple of the font's own line height (Settings ›
    /// Editor › Line height). 0 (the default) means 1.0.
    pub line_height: f32,
    pub nesting_guides: bool,
    /// Find matches to highlight (sorted char ranges), while the find bar
    /// is open (#29).
    pub find_marks: Option<std::sync::Arc<Vec<std::ops::Range<usize>>>>,
    /// The project index (#13), for HTML and template completions.
    pub index: Option<crate::index::Shared>,
    /// Which of those are on (Settings › Languages).
    pub markup: super::markup::Options,
    /// gopls (#13), for Go completions, and the file it knows this tab as.
    pub gopls: Option<crate::lsp::Gopls>,
    pub path: Option<std::path::PathBuf>,
    pub package_path: Option<String>,
    /// The project folder, so completions can show project-relative paths.
    pub root: Option<std::path::PathBuf>,
    /// gopls diagnostics for this tab: char range, severity, message.
    pub diagnostics: Vec<(std::ops::Range<usize>, crate::lsp::Severity, String)>,
    /// Changes since the last commit (#16, #25), for the gutter markers.
    pub annotate: bool,
    pub attribution: Vec<String>,
    pub blame_message: Option<String>,
    pub changes: Vec<super::changes::Hunk>,
    /// The change marker clicked open: hunk index, and where to show it.
    hunk_popup: Option<(usize, egui::Pos2)>,
    /// Newer module versions in a go.mod or go.work (#94), set by the
    /// workspace each frame.
    pub modules: Option<modules::Marks>,
    /// The "!" clicked open: its line, and where to show the popup.
    mod_popup: Option<(usize, egui::Pos2)>,
    /// Where the text is scrolled to, as of the last frame (#50).
    pub scroll: egui::Vec2,
    /// When the scroll offset last changed (egui time), to show the bars.
    scrolled_at: f64,
    /// The project's function and method names, for the index version
    /// they came from: a field read naming one is coloured as a function.
    functions: (u64, std::rc::Rc<std::collections::HashSet<String>>),
    /// Scroll here on the next frame (a reopened tab, #50).
    pub restore_scroll: Option<egui::Vec2>,
    /// The line the debugger is paused on, in this file (#30).
    pub exec_line: Option<usize>,
    /// Something is being debugged, so variables can be watched.
    pub debugging: bool,
    /// What the right-click menu offers.
    menu: Option<Menu>,
    /// An AI prompt at work (#29).
    ai: Option<AiJob>,
    /// What AI prompts did, for the app to show.
    pub ai_notes: Vec<AiNote>,
    /// Your AI prompts, for Right-click › AI (#29).
    pub prompts: Vec<crate::ai_prompts::Prompt>,
    /// Your AI profiles, to find each prompt's.
    pub ai_setup: crate::ai_profiles::AiSetup,
    /// Every plugin, with why it can't run now, for Right-click › Plugins.
    pub plugins: Vec<crate::app::PluginRow>,
    /// The mouse went down on something in the gutter or on a popup: until
    /// the next press it doesn't select text or open links.
    gutter_press: bool,
}

/// The text's right-click menu: the word clicked on, for Definition, and
/// what to watch while debugging.
#[derive(Default)]
struct Menu {
    /// The line right-clicked, 0-based.
    line: usize,
    /// The file's outline, for Go To.
    outline: Vec<crate::outline::Entry>,
    definition: Option<usize>,
    /// The function clicked in, in chars.
    function: Option<std::ops::Range<usize>>,
    watch: Option<String>,
    /// In Go: what gopls was asked about the word.
    lookup: Option<Lookup>,
}

/// The word's definition and usages, from gopls.
struct Lookup {
    gopls: crate::lsp::Gopls,
    definition: Option<u64>,
    usages: Option<u64>,
    /// The clicked word, in chars.
    word: std::ops::Range<usize>,
    /// gopls says the word is where it's defined.
    is_definition: bool,
    /// None while gopls looks: each place, labelled and with its code.
    found: Option<Vec<Usage>>,
}

struct Usage {
    at: crate::lsp::Location,
    /// `main.go:6`.
    place: String,
    code: String,
}

impl Lookup {
    fn ask(
        gopls: &crate::lsp::Gopls,
        path: &std::path::Path,
        core: &EditorCore,
        at: usize,
    ) -> Self {
        let (version, rope) = (core.buffer.version(), core.buffer.rope());
        Self {
            gopls: gopls.clone(),
            definition: Some(gopls.definition(path, version, rope, at)),
            usages: Some(gopls.references(path, version, rope, at)),
            word: selection::word_at(&core.buffer, at),
            is_definition: false,
            found: None,
        }
    }

    /// Take in what gopls has answered.
    fn poll(
        &mut self,
        core: &EditorCore,
        path: Option<&std::path::Path>,
        root: Option<&std::path::Path>,
    ) {
        use crate::lsp::Answer;
        if let Some(ticket) = self.definition
            && let Answer::Ready(found) = self.gopls.definition_answer(ticket)
        {
            self.definition = None;
            self.is_definition = found.is_some_and(|loc| {
                path == Some(loc.path.as_path())
                    && self.word.contains(&crate::lsp::offset(
                        core.buffer.rope(),
                        loc.line,
                        loc.column,
                    ))
            });
        }
        if let Some(ticket) = self.usages
            && let Answer::Ready(found) = self.gopls.references_answer(ticket)
        {
            self.usages = None;
            let mut files: std::collections::HashMap<std::path::PathBuf, Vec<String>> =
                Default::default();
            let usages = found.into_iter().map(|at| {
                let code = if path == Some(at.path.as_path()) {
                    core.buffer.line_text(at.line)
                } else {
                    files
                        .entry(at.path.clone())
                        .or_insert_with(|| {
                            std::fs::read_to_string(&at.path)
                                .map(|t| t.lines().map(str::to_owned).collect())
                                .unwrap_or_default()
                        })
                        .get(at.line)
                        .cloned()
                        .unwrap_or_default()
                };
                let name = root
                    .and_then(|r| at.path.strip_prefix(r).ok())
                    .unwrap_or(&at.path)
                    .to_string_lossy()
                    .into_owned();
                Usage {
                    place: format!("{name}:{}", at.line + 1),
                    code: code.trim().chars().take(60).collect(),
                    at,
                }
            });
            self.found = Some(usages.collect());
        }
    }
}

/// An AI prompt asked: which, and what it was sent.
struct AiJob {
    answer: std::sync::mpsc::Receiver<Result<String, String>>,
    prompt: crate::ai_prompts::Prompt,
    sent: crate::ai_prompts::Sent,
    lang: Lang,
    /// The profile it was asked of, by id.
    profile: String,
}

/// What an AI prompt says, as a toast titled with the prompt's title.
#[derive(Clone, Debug, PartialEq)]
pub enum AiNote {
    Started {
        title: String,
        body: String,
    },
    Done {
        title: String,
        body: String,
    },
    Failed {
        title: String,
        body: String,
    },
    /// An answer for the AI panel.
    Answer(crate::panels::ai_panel::AiAnswer),
}

/// Put `text` on the lines after `original`, found again near `near`. False
/// when it can't be found.
pub fn insert_below(
    core: &mut EditorCore,
    original: &str,
    near: &std::ops::Range<usize>,
    version: u64,
    text: &str,
) -> bool {
    put_answer(core, true, near, version, original, text).is_ok()
}

/// Put an answer in place of `original` (found again near `was`), or on the
/// lines after it (`insert`). A whole-line original keeps its line break.
fn put_answer(
    core: &mut EditorCore,
    insert: bool,
    was: &std::ops::Range<usize>,
    version: u64,
    original: &str,
    answer: &str,
) -> Result<(), &'static str> {
    let range = find_again(core, was, version, original)
        .ok_or("The code changed while the answer was written, so nothing was changed")?;
    let whole_lines = original.ends_with('\n');
    if insert {
        let last = if whole_lines && range.end > range.start {
            core.buffer.line_of(range.end - 1)
        } else {
            core.buffer.line_of(range.end)
        };
        let end = core.buffer.line_end(last);
        core.replace_ranges(&[(end..end, format!("\n{answer}"))], None);
    } else {
        let mut text = answer.to_owned();
        if whole_lines && !text.ends_with('\n') {
            text.push('\n');
        }
        core.replace_ranges(&[(range, text)], None);
    }
    Ok(())
}

/// The right-click menu for char `at`.
fn menu_at(core: &mut EditorCore, view: &ViewState, lang: Lang, at: usize, on_text: bool) -> Menu {
    let definition = core
        .buffer
        .char_at(at)
        .filter(|c| on_text && super::buffer::is_word_char(*c))
        .map(|_| at);
    let outline = if crate::outline::supported(lang)
        && core.buffer.len_chars() <= highlight::MAX_HIGHLIGHT_BYTES
    {
        crate::outline::outline(lang, &core.buffer.rope().to_string())
    } else {
        Vec::new()
    };
    let watch = (view.debugging && lang == Lang::Go)
        .then(|| {
            // The selection if it's on it: `len(items)`.
            let chosen = core.selections.iter().map(|s| s.range());
            let chosen = chosen.filter(|r| r.contains(&at)).find_map(|r| {
                let text: String = r.filter_map(|i| core.buffer.char_at(i)).take(81).collect();
                let text = text.trim().to_owned();
                (!text.is_empty() && text.chars().count() <= 80 && !text.contains('\n'))
                    .then_some(text)
            });
            chosen.or_else(|| selection::variable_at(&core.buffer, at))
        })
        .flatten();
    let lookup = match (&view.gopls, &view.path, definition) {
        (Some(gopls), Some(path), Some(at)) => Some(Lookup::ask(gopls, path, core, at)),
        _ => None,
    };
    Menu {
        line: core.buffer.line_of(at),
        outline,
        definition,
        function: core.function_at(lang, at),
        watch,
        lookup,
    }
}

/// What prompt `p` would work on from this menu, or why it can't run.
fn prompt_target(
    view: &ViewState,
    menu: &Menu,
    p: &crate::ai_prompts::Prompt,
    config: &Result<(crate::settings::Suggestions, String), String>,
    selection: Option<std::ops::Range<usize>>,
    len: usize,
) -> Result<std::ops::Range<usize>, String> {
    use crate::ai_prompts::WorksOn;
    config.as_ref().map_err(Clone::clone)?;
    if view.ai.is_some() {
        return Err("Already running a prompt in this tab".into());
    }
    match p.works_on {
        WorksOn::Function => menu
            .function
            .clone()
            .ok_or_else(|| "Right-click inside a function".into()),
        WorksOn::Selection => selection.ok_or_else(|| "Select some code first".into()),
        WorksOn::File => Ok(0..len),
    }
}

/// Where `original` is now: at `range` if the text hasn't changed since
/// `version`, or else found once more after an edit moved it. Found more than once, it's None: which copy is
/// meant can't be told.
fn find_again(
    core: &EditorCore,
    range: &std::ops::Range<usize>,
    version: u64,
    original: &str,
) -> Option<std::ops::Range<usize>> {
    if core.buffer.version() == version
        && range.end <= core.buffer.len_chars()
        && core.buffer.slice(range.clone()) == original
    {
        return Some(range.clone());
    }
    if original.is_empty() {
        return None;
    }
    let all = core.buffer.rope().to_string();
    let mut found = all.match_indices(original).map(|(byte, _)| byte);
    let byte = found.next()?;
    if found.next().is_some() {
        return None;
    }
    let start = all[..byte].chars().count();
    Some(start..start + original.chars().count())
}

/// A highlight's colour for `name`: a field read (`authController.Login`)
/// that names one of the project's functions or methods is a function.
fn span_colour(
    highlight: Option<usize>,
    name: &str,
    functions: &std::collections::HashSet<String>,
    c: &theme::Colours,
) -> egui::Color32 {
    let member = highlight.is_some_and(|h| highlight::NAMES[h] == "variable.member");
    if member && functions.contains(name) {
        c.function
    } else {
        highlight::colour_of(highlight, c)
    }
}

/// Seconds the scroll bars stay after scrolling stops.
const SCROLL_BAR_LINGER: f64 = 1.0;

/// The code's scroll bars: hidden while the pointer is only over the code,
/// shown while scrolling (`recent`) or when pointed at.
fn scroll_bars(recent: bool) -> egui::style::ScrollStyle {
    let floating = egui::style::ScrollStyle::floating();
    if recent {
        return floating;
    }
    egui::style::ScrollStyle {
        active_background_opacity: 0.0,
        active_handle_opacity: 0.0,
        ..floating
    }
}

/// More room around the right-click menu's items.
/// The gutter icon for a line with a `BOOKMARK:`, `TODO:` or `LINK:`
/// comment, as in the Bookmarks panel.
fn marker_icon(line: &str) -> Option<(&'static str, egui::Color32)> {
    use crate::bookmarks::Kind;
    if !(line.contains("BOOKMARK:") || line.contains("TODO:") || line.contains("LINK:")) {
        return None;
    }
    let c = theme::c();
    match crate::bookmarks::parse_line(line)?.0 {
        Kind::Bookmark => Some((icon::BOOKMARK_SIMPLE, c.cyan)),
        Kind::Todo => Some((icon::CHECK_SQUARE, c.orange)),
        Kind::Link => Some((icon::LINK_SIMPLE, c.purple)),
    }
}

/// A row of the right-click menu: an icon in its own column, the label, and
/// the shortcut in grey on the right. Read out as just `label`.
fn menu_item(
    ui: &mut Ui,
    glyph: &str,
    colour: egui::Color32,
    label: &str,
    shortcut: &str,
    enabled: bool,
) -> egui::Response {
    let mut button = egui::Button::new((menu_icon(glyph, colour), label));
    if !shortcut.is_empty() {
        button = button.shortcut_text(egui::RichText::new(shortcut).color(theme::c().text_dim));
    }
    let response = ui.add_enabled(enabled, button);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response
}

/// A menu row that opens `add` to the side.
fn submenu(
    ui: &mut Ui,
    glyph: &str,
    colour: egui::Color32,
    label: &str,
    add: impl FnOnce(&mut Ui),
) {
    let response = ui
        .menu_button((menu_icon(glyph, colour), label), add)
        .response;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
}

/// A menu icon, the same width whatever the glyph.
fn menu_icon(glyph: &str, colour: egui::Color32) -> egui::Atom<'static> {
    use egui::AtomExt;
    egui::RichText::new(glyph.to_owned())
        .color(colour)
        .atom_size(vec2(16.0, 14.0))
}

/// One of the file's functions and types in Go To, like the Structure
/// panel's, with its line number on the right.
fn structure_item(ui: &mut Ui, entry: &crate::outline::Entry) -> egui::Response {
    let c = theme::c();
    use egui::AtomExt;
    // Nested entries step in, icon and all, as in the Structure panel.
    let indent = "".atom_size(vec2(entry.depth as f32 * 14.0, 0.0));
    let button = egui::Button::new((
        indent,
        menu_icon(entry.icon, c.text_dim),
        entry.name.as_str(),
    ))
    .shortcut_text(egui::RichText::new(format!("{}", entry.line + 1)).color(c.text_dim));
    let response = ui.add(button);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &entry.name));
    response
}

/// The right-click menu's spacing: compact rows, like GoLand's.
fn roomy(ui: &mut Ui) {
    ui.set_min_width(230.0);
    let spacing = ui.spacing_mut();
    spacing.button_padding = vec2(10.0, 4.0);
    spacing.item_spacing.y = 1.0;
}

impl ViewState {
    /// The title of the AI prompt at work in this tab.
    pub fn ai_running(&self) -> Option<&str> {
        self.ai.as_ref().map(|j| j.prompt.title.as_str())
    }

    /// Run prompt `p` on `target` (chars).
    fn run_prompt(
        &mut self,
        core: &EditorCore,
        lang: Lang,
        p: &crate::ai_prompts::Prompt,
        target: std::ops::Range<usize>,
        config: crate::settings::Suggestions,
        ctx: &egui::Context,
    ) {
        let path = match (&self.path, &self.root) {
            (Some(p), Some(r)) => p
                .strip_prefix(r)
                .unwrap_or(p)
                .to_string_lossy()
                .into_owned(),
            (Some(p), None) => p.to_string_lossy().into_owned(),
            _ => String::new(),
        };
        let title = p.title.clone();
        let sent = match crate::ai_prompts::gather(p, &core.buffer, lang, &path, target) {
            Ok(sent) => sent,
            Err(body) => {
                self.ai_notes.push(AiNote::Failed { title, body });
                return;
            }
        };
        let profile = self.ai_setup.profile_of(p).to_owned();
        let answer = crate::suggestions::ask(
            config,
            sent.system.clone(),
            path,
            sent.user.clone(),
            ctx.clone(),
        );
        let body = if p.reply() == crate::ai_prompts::Reply::Comments {
            format!("Writing comments for {}…", sent.name)
        } else {
            format!("Working on {}…", sent.name)
        };
        self.ai_notes.push(AiNote::Started { title, body });
        self.ai = Some(AiJob {
            answer,
            prompt: p.clone(),
            sent,
            lang,
            profile,
        });
    }

    /// Deal with the answer to the prompt at work, when it has come.
    /// True when the text changed.
    fn poll_prompt(&mut self, core: &mut EditorCore, ctx: &egui::Context) -> bool {
        let Some(job) = &self.ai else {
            return false;
        };
        let Ok(answer) = job.answer.try_recv() else {
            return false;
        };
        let job = self.ai.take().expect("checked above");
        let title = job.prompt.title.clone();
        let answer = match answer {
            Ok(a) => a,
            Err(body) => {
                self.ai_notes.push(AiNote::Failed { title, body });
                return false;
            }
        };
        use crate::ai_prompts::Reply;
        let reply = job.prompt.reply();
        let code = crate::ai_prompts::strip_fences(&answer)
            .trim_end_matches(['\n', '\r'])
            .to_owned();
        let done = |view: &mut Self, body: String| {
            view.ai_notes.push(AiNote::Done {
                title: title.clone(),
                body,
            });
        };
        match reply {
            Reply::Comments => self.put_comments(core, &job, &answer),
            Reply::Copy => {
                ctx.copy_text(answer.trim().to_owned());
                done(self, "Copied the answer to the clipboard".into());
                false
            }
            Reply::Replace | Reply::Insert => {
                let insert = reply == Reply::Insert;
                if let Err(body) = put_answer(
                    core,
                    insert,
                    &job.sent.range,
                    job.sent.version,
                    &job.sent.code,
                    &code,
                ) {
                    self.ai_notes.push(AiNote::Failed {
                        title: title.clone(),
                        body: body.to_owned(),
                    });
                    return false;
                }
                let name = &job.sent.name;
                if insert {
                    done(
                        self,
                        format!("Inserted below {name}. Undo (⌘Z) takes it out."),
                    );
                } else {
                    done(self, format!("Replaced {name}. Undo (⌘Z) puts it back."));
                }
                true
            }
            Reply::Panel => {
                let file = self
                    .path
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .map_or_else(
                        || "Untitled".to_owned(),
                        |f| f.to_string_lossy().into_owned(),
                    );
                let sent_path = job.sent.user["path"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                self.ai_notes
                    .push(AiNote::Answer(crate::panels::ai_panel::AiAnswer {
                        title,
                        place: format!("{file} › {}", job.sent.name),
                        text: answer.trim().to_owned(),
                        path: self.path.clone(),
                        original: job.sent.code.clone(),
                        range: job.sent.range.clone(),
                        version: job.sent.version,
                        system: job.sent.system.clone(),
                        user: job.sent.user.clone(),
                        sent_path,
                        profile: job.profile.clone(),
                    }));
                false
            }
        }
    }

    /// Put in the comments the model wrote, if they only add comments and
    /// the function is still as it was.
    fn put_comments(&mut self, core: &mut EditorCore, job: &AiJob, answer: &str) -> bool {
        let title = job.prompt.title.clone();
        let Some(prefix) = super::ai_comments::comment_prefix(job.lang) else {
            return false;
        };
        let original = &job.sent.code;
        let checked = super::ai_comments::check(original, answer, prefix).and_then(|text| {
            let range = find_again(core, &job.sent.range, job.sent.version, original).ok_or(
                "The function changed while the comments were written, so nothing was changed",
            )?;
            Ok((range, text))
        });
        match checked {
            Ok((range, text)) => {
                let added = text.lines().count() - original.lines().count();
                core.replace_ranges(&[(range, text)], None);
                self.ai_notes.push(AiNote::Done {
                    title,
                    body: format!(
                        "Added {added} comment line{} to {}. Undo (⌘Z) takes them out.",
                        if added == 1 { "" } else { "s" },
                        job.sent.name
                    ),
                });
                true
            }
            Err(body) => {
                self.ai_notes.push(AiNote::Failed {
                    title,
                    body: body.to_string(),
                });
                false
            }
        }
    }

    /// Scroll the main caret into view and focus the editor next frame.
    pub fn reveal(&mut self) {
        self.reveal_cursor = true;
        self.focus_next = true;
    }

    /// Scroll the main caret into view without taking focus.
    pub fn scroll_to_cursor(&mut self) {
        self.reveal_cursor = true;
    }

    #[cfg(test)]
    pub fn completion_items(&self) -> Vec<String> {
        self.popup
            .as_ref()
            .map(|p| p.list.items.iter().map(|i| i.text.clone()).collect())
            .unwrap_or_default()
    }
}

pub struct Output {
    /// The text changed this frame.
    pub changed: bool,
    /// ⌘-click asked for the definition of what's at this offset (#13).
    pub definition: Option<usize>,
    /// A click on a line number or in the run lane toggled a breakpoint on
    /// this line (#30).
    pub breakpoint: Option<usize>,
    /// The right-click menu asked to watch this.
    pub watch: Option<String>,
    /// A usage chosen in the right-click menu, to open.
    pub open: Option<crate::lsp::Location>,
    /// A click on a `LINK:` comment's destination (#58): its line and text.
    pub link: Option<(usize, String)>,
    /// Right-click › AI › Edit AI Prompts… (#29).
    pub edit_prompts: bool,
    /// A plugin picked in Right-click › Plugins, to run.
    pub run_plugin: Option<crate::plugins::Id>,
    /// Right-click › Plugins › Plugin Editor….
    pub edit_plugins: bool,
    /// A "!" popup or the right-click menu asked to update modules (#94).
    pub module: Option<modules::ModAction>,
}

/// What a key press did.
enum Effect {
    None,
    Moved,
    Changed,
}

pub fn show(
    ui: &mut Ui,
    doc_id: u64,
    core: &mut EditorCore,
    view: &mut ViewState,
    lang: Lang,
    font: FontId,
    wrap: bool,
) -> Output {
    let c = theme::c();
    let (cw, text_h) = ui.fonts_mut(|f| (f.glyph_width(&font, ' '), f.row_height(&font)));
    // Rows can be taller than the text (line height setting); text, caret,
    // numbers and underlines are centred vertically in the row.
    let spacing = if view.line_height > 0.0 {
        view.line_height
    } else {
        1.0
    };
    let rh = (text_h * spacing).round().max(text_h);
    let pad = ((rh - text_h) / 2.0).round();
    let id = Id::unique(("code_editor", doc_id));
    let tab = core.config.tab_width;

    if std::mem::take(&mut view.focus_next) {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let focused = ui.memory(|m| m.has_focus(id));
    if !focused && ui.memory(|m| m.focused().is_none()) {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let frame = ui.ctx().cumulative_frame_nr();
    let switched = view
        .last_frame
        .replace(frame)
        .is_some_and(|last| frame > last + 1);
    let popup_press = ui.input(|i| {
        i.pointer.primary_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| view.popup_rect.is_some_and(|rect| rect.contains(p)))
    });
    if switched
        || !focused
        || ui.input(|i| !i.focused || (i.pointer.any_pressed() && !popup_press))
        || view.popup.as_ref().is_some_and(|p| !p.valid(core, lang))
    {
        view.popup = None;
    }
    // Leaving the editor (other tab, click, focus loss) drops any half-made
    // composition rather than carrying it somewhere else.
    if (switched || !focused || ui.input(|i| !i.focused || i.pointer.any_pressed()))
        && view.preedit.take().is_some()
    {
        view.interrupt_ime = true;
    }
    if switched || !focused || ui.input(|i| !i.focused || i.pointer.any_pressed()) {
        view.inline.clear();
    }
    view.popup_rect = None;
    let mut changed = false;
    let mut definition = None;
    let mut breakpoint = None;
    let mut watch = None;
    let mut edit_prompts = false;
    let mut run_plugin = None;
    let mut edit_plugins = false;
    let mut module = None;
    let mut open = None;
    let mut link = None;
    let now = ui.input(|i| i.time);
    let scroll = if wrap {
        egui::ScrollArea::vertical().horizontal_scroll_offset(0.0)
    } else {
        egui::ScrollArea::both()
    };
    // A reopened tab goes back to where it was scrolled (#50).
    let scroll = match view.restore_scroll.take() {
        Some(offset) => scroll.scroll_offset(offset),
        None => scroll,
    };
    // The project's functions, when the index has changed.
    if let Some(index) = &view.index
        && let Ok(index) = index.read()
        && index.version != view.functions.0
    {
        use crate::index::Kind;
        let names = [Kind::Function, Kind::Method]
            .into_iter()
            .flat_map(|k| index.names(k))
            .map(|s| s.name.clone())
            .collect();
        view.functions = (index.version, std::rc::Rc::new(names));
    }
    let functions = view.functions.1.clone();
    // Bars only while scrolling (and a moment after) or pointed at.
    let recent = now - view.scrolled_at < SCROLL_BAR_LINGER;
    if recent {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(
                SCROLL_BAR_LINGER - (now - view.scrolled_at),
            ));
    }
    let style = std::mem::replace(&mut ui.spacing_mut().scroll, scroll_bars(recent));
    let scrolled = scroll
        .id_salt(("code_scroll", doc_id))
        .auto_shrink(false)
        .show_viewport(ui, |ui, viewport| {
            let blame_w=if view.annotate {22.*cw}else{0.};
            let gutter_width = |core: &EditorCore| Gutter::new(core.buffer.len_lines(), cw).width+blame_w;
            // Leave a cell on either side of the text, including cursor room.
            let columns = |core: &EditorCore| {
                wrap.then(|| {
                    ((viewport.width() - gutter_width(core)) / cw - 2.0)
                        .floor()
                        .max(1.0) as usize
                })
            };
            let mut scroll_to_cursor = core.reflow(columns(core)) && view.cursor_visible;
            scroll_to_cursor |= std::mem::take(&mut view.reveal_cursor);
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
                popup::refresh(core, view, lang);
                let page = (viewport.height() / rh).max(1.0) as usize;
                let events = ui.input(|i| i.events.clone());
                for event in events {
                    // IME composition and screen-reader requests first.
                    match &event {
                        Event::Ime(ImeEvent::Preedit {
                            text,
                            active_range_chars,
                        }) => {
                            view.preedit =
                                composition::Preedit::new(text, active_range_chars.clone());
                            view.last_activity = now;
                            scroll_to_cursor = true;
                            continue;
                        }
                        Event::Ime(ImeEvent::Commit(_)) => view.preedit = None,
                        Event::Ime(ImeEvent::DeleteSurrounding {
                            before_chars,
                            after_chars,
                        }) => {
                            let head = core.primary().head;
                            let end = (head + after_chars).min(core.buffer.len_chars());
                            core.select(head.saturating_sub(*before_chars)..end);
                            core.backspace();
                            changed = true;
                            continue;
                        }
                        Event::AccessKitActionRequest(request)
                            if request.action == egui::accesskit::Action::ReplaceSelectedText
                                && request.target_node == id.accesskit_id() =>
                        {
                            if let Some(egui::accesskit::ActionData::Value(text)) = &request.data {
                                core.insert(text);
                                changed = true;
                                scroll_to_cursor = true;
                            }
                            continue;
                        }
                        Event::AccessKitActionRequest(request)
                            if request.action == egui::accesskit::Action::SetTextSelection =>
                        {
                            // VoiceOver moving the caret or selecting.
                            if let Some(egui::accesskit::ActionData::SetTextSelection(sel)) =
                                &request.data
                                && let (Some(anchor), Some(focus)) = (
                                    a11y::offset_of(core, &view.a11y_runs, &sel.anchor),
                                    a11y::offset_of(core, &view.a11y_runs, &sel.focus),
                                )
                            {
                                core.select(anchor..focus);
                                scroll_to_cursor = true;
                            }
                            continue;
                        }
                        // While composing, keys and text belong to the IME.
                        Event::Key { .. } | Event::Text(_) if view.preedit.is_some() => continue,
                        _ => {}
                    }
                    if view.inline.trigger(&event, now) { continue; }
                    if let Event::Key { key, pressed: true, modifiers, .. } = &event {
                        if *key == Key::Escape && !modifiers.any() {
                            view.inline.dismiss();
                        }
                        if *key == Key::Tab && !modifiers.any() && view.popup.is_none()
                            && view.inline.accept(core)
                        {
                            changed = true;
                            scroll_to_cursor = true;
                            core.reflow(columns(core));
                            continue;
                        }
                    }
                    let effect = popup::handle(ui, core, view, lang, event, page);
                    match effect {
                        Effect::None => {}
                        Effect::Moved => scroll_to_cursor = true,
                        Effect::Changed => {
                            scroll_to_cursor = true;
                            changed = true;
                            // A movement can follow an edit in the same input batch.
                            core.reflow(columns(core));
                        }
                    }
                    if !matches!(effect, Effect::None) {
                        view.last_activity = now;
                    }
                }
            }

            let can_suggest = focused && ui.input(|i| i.focused) && view.preedit.is_none()
                && core.selections.len() == 1 && core.primary().is_empty();
            let path = view.path.as_deref().map_or_else(String::new, |p| {
                view.root
                    .as_deref()
                    .and_then(|r| p.strip_prefix(r).ok())
                    .unwrap_or(p)
                    .to_string_lossy()
                    .into_owned()
            });
            view.inline.update(ui, core, can_suggest, lang.name(), &path);
            let version = core.buffer.version();
            if !wrap && view.width_key != Some((version, tab)) {
                view.max_width = core.max_line_width();
                view.width_key = Some((version, tab));
            }

            let gutter_w = gutter_width(core);
            let rows = core.layout.len(&core.buffer);
            // A suggestion of several lines (#24) moves the rows below it.
            let ghost = if view.popup.is_none() && view.preedit.is_none() && focused {
                view.inline.text.clone()
            } else {
                None
            };
            let caret_row = core.layout.row_index(&core.buffer, core.primary());
            let shift = super::inline::Shift::new(caret_row, ghost.as_deref());
            let width = if wrap {
                viewport.width()
            } else {
                gutter_w + (view.max_width as f32 + 5.0) * cw
            };
            // Room below the last line: a quarter of the view (#47; was
            // half). A file that fits doesn't scroll at all.
            let lines_h = (rows + shift.rows) as f32 * rh;
            let height = if lines_h <= viewport.height() {
                viewport.height()
            } else {
                lines_h + viewport.height() / 4.0
            };
            let size = vec2(width, height).max(viewport.size());
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let response = ui.interact(rect, id, Sense::click_and_drag());
            let origin = rect.min;
            let text_left = origin.x + gutter_w + cw;

            // ---- mouse --------------------------------------------------
            let mods = ui.input(|i| i.modifiers);
            let gutter = Gutter::new(core.buffer.len_lines(), cw);
            let gutter_left = origin.x + viewport.min.x + blame_w;
            // A fold's `…` placeholder: after the header's text.
            let placeholder = |core: &EditorCore, row: &Row, y: f32| {
                let x =
                    text_left + row.cell(&core.buffer, row.chars.end, tab) as f32 * cw + cw * 0.15;
                Rect::from_min_size(pos2(x, y + pad), vec2(cw * 3.0, text_h))
            };
            let mut fold_click = None;
            let mut hunk_click = false;
            if !popup_press
                && ui.input(|i| i.pointer.primary_pressed())
                && let Some(p) = response.interact_pointer_pos()
            {
                let index = shift.row_at((p.y - origin.y) / rh).min(rows - 1);
                let row = core.layout.row(&core.buffer, index);
                let in_lane = (gutter_left + gutter.fold.0..gutter_left + gutter.fold.1)
                    .contains(&p.x)
                    && row.column == 0;
                let on_placeholder = row.last
                    && core.folds.at(row.line).is_some()
                    && placeholder(core, &row, origin.y + (index + shift.of(index)) as f32 * rh)
                        .contains(p);
                if in_lane || on_placeholder {
                    fold_click = Some(row.line);
                }
                // The line number or the run lane after it (#30): toggle a
                // breakpoint, Go only.
                let in_run = (gutter_left..gutter_left + gutter.run.1).contains(&p.x);
                if lang == Lang::Go && row.column == 0 && in_run && !in_lane {
                    breakpoint = Some(row.line);
                    hunk_click = true;
                }
                if row.column == 0
                    && in_run
                    && view.modules.as_ref().is_some_and(|m| m.at(row.line).is_some())
                {
                    hunk_click = true;
                }
                // The change lane: from the fold chevrons to the text.
                let in_changes = (gutter_left + gutter.fold.1..text_left - cw * 0.5).contains(&p.x);
                if in_changes
                    && !in_lane
                    && let Some(h) = super::changes::at_line(&view.changes, row.line).or_else(|| {
                        (row.last && row.line+1==core.buffer.len_lines()).then(||super::changes::at_line(&view.changes,row.line+1)).flatten()
                    })
                {
                    view.hunk_popup = Some((
                        h,
                        pos2(
                            text_left,
                            origin.y + (index + 1 + shift.of(index)) as f32 * rh + 2.0,
                        ),
                    ));
                    hunk_click = true;
                }
                view.gutter_press = hunk_click || fold_click.is_some();
            } else if popup_press {
                view.gutter_press = true;
            }
            if response.secondary_clicked()
                && let Some(p) = response.interact_pointer_pos()
            {
                // Anywhere: on the text, past a line's end, below the last
                // line, or in the gutter (the line's start).
                let index = shift.row_at((p.y - origin.y) / rh).min(rows - 1);
                let row = core.layout.row(&core.buffer, index);
                let cell = ((p.x - text_left) / cw).max(0.0) as usize;
                let on_text = p.x >= text_left && cell < row.cell(&core.buffer, row.chars.end, tab);
                let at = if p.x < text_left {
                    row.chars.start
                } else {
                    row.hit(&core.buffer, cell, tab).head
                };
                // Outside the selection, the caret moves to the click.
                let inside = core.selections.iter().any(|s| {
                    let r = s.range();
                    !r.is_empty() && r.start <= at && at <= r.end
                });
                if !inside {
                    core.set_cursor(Selection::cursor(at), false);
                }
                view.menu = Some(menu_at(core, view, lang, at, on_text));
            }
            changed |= view.poll_prompt(core, ui.ctx());
            if let Some(mut menu) = view.menu.take() {
                if let Some(lookup) = &mut menu.lookup {
                    lookup.poll(core, view.path.as_deref(), view.root.as_deref());
                }
                let mut focus_editor = false;
                response.context_menu(|ui| {
                    roomy(ui);
                    let c = theme::c();
                    let comments = super::lines::can_comment(lang);
                    let no_comments = "This kind of file has no comments";
                    for (glyph, colour, label, tag) in [
                        (icon::BOOKMARK_SIMPLE, c.cyan, "Add Bookmark", "BOOKMARK:"),
                        (icon::CHECK_SQUARE, c.orange, "Add TODO", "TODO:"),
                    ] {
                        if menu_item(ui, glyph, colour, label, "", comments)
                            .on_disabled_hover_text(no_comments)
                            .clicked()
                        {
                            changed |= core.add_marker(lang, menu.line, tag);
                            focus_editor = true;
                            ui.close();
                        }
                    }
                    ui.separator();
                    let selected = core.selections.iter().any(|s| !s.range().is_empty());
                    if menu_item(ui, icon::SCISSORS, c.text_dim, "Cut", "⌘X", selected)
                        .on_disabled_hover_text("Select some text first")
                        .clicked()
                    {
                        ui.ctx().copy_text(core.cut());
                        changed = true;
                        focus_editor = true;
                        ui.close();
                    }
                    if menu_item(ui, icon::COPY, c.text_dim, "Copy", "⌘C", selected)
                        .on_disabled_hover_text("Select some text first")
                        .clicked()
                    {
                        ui.ctx().copy_text(core.copy());
                        focus_editor = true;
                        ui.close();
                    }
                    if menu_item(ui, icon::CLIPBOARD_TEXT, c.text_dim, "Paste", "⌘V", true).clicked() {
                        if let Some(text) = crate::app::clipboard_text() {
                            core.paste(&text);
                            changed = true;
                        }
                        focus_editor = true;
                        ui.close();
                    }
                    ui.separator();
                    if let Some(marks) = &view.modules {
                        // Newer module versions (#94).
                        if let Some(modules::Mark {
                            popup: modules::MarkPopup::Module { path, new, .. },
                            ..
                        }) = marks.at(menu.line)
                        {
                            let label = format!("Update {} to {new}", modules::short(path));
                            let item = menu_item(ui, icon::ARROW_UP, c.orange, &label, "", !marks.dirty)
                                .on_disabled_hover_text("Save go.mod first");
                            if item.clicked() {
                                module = Some(modules::ModAction::Update(menu.line));
                                ui.close();
                            }
                        }
                        if marks.all > 0 {
                            let (label, action) = if marks.workspace {
                                (format!("Update workspace ({})", marks.all), modules::ModAction::UpdateWorkspace)
                            } else {
                                (format!("Update all modules ({})", marks.all), modules::ModAction::UpdateAll)
                            };
                            let item = menu_item(ui, icon::ARROWS_DOWN_UP, c.orange, &label, "", !marks.dirty)
                                .on_disabled_hover_text("Save go.mod first");
                            if item.clicked() {
                                module = Some(action);
                                ui.close();
                            }
                        }
                        if menu_item(ui, icon::ARROWS_CLOCKWISE, c.cyan, "Check for newer versions", "", true)
                            .clicked()
                        {
                            module = Some(modules::ModAction::Check);
                            ui.close();
                        }
                        ui.separator();
                    }
                    submenu(ui, icon::NAVIGATION_ARROW, c.text_dim, "Go To", |ui| {
                        roomy(ui);
                        let here = menu.lookup.as_ref().is_some_and(|l| l.is_definition);
                        if menu_item(
                            ui,
                            icon::SIGN_IN,
                            c.text_dim,
                            "Definition",
                            "⌘I",
                            menu.definition.is_some() && !here,
                        )
                        .on_disabled_hover_text(if here {
                            "This is the definition"
                        } else {
                            "Right-click a name"
                        })
                        .clicked()
                            && let Some(at) = menu.definition
                        {
                            core.set_cursor(Selection::cursor(at), false);
                            definition = Some(at);
                            ui.close();
                        }
                        if let Some(lookup) = &menu.lookup {
                            submenu(ui, icon::LIST_MAGNIFYING_GLASS, c.text_dim, "Usages", |ui| {
                                roomy(ui);
                                match &lookup.found {
                                    None => {
                                        ui.add_enabled(false, egui::Button::new("Looking…"));
                                    }
                                    Some(found) if found.is_empty() => {
                                        ui.add_enabled(false, egui::Button::new("No usages"));
                                    }
                                    Some(found) => {
                                        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                                            for usage in found {
                                                if usage_row(ui, usage).clicked() {
                                                    open = Some(usage.at.clone());
                                                    ui.close();
                                                }
                                            }
                                        });
                                    }
                                }
                            });
                        }
                        if !menu.outline.is_empty() {
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .id_salt("go-to-structure")
                                .max_height(420.0)
                                .show(ui, |ui| {
                                    for entry in &menu.outline {
                                        if structure_item(ui, entry).clicked() {
                                            let at = core.buffer.line_start(entry.line);
                                            core.set_cursor(Selection::cursor(at), false);
                                            view.reveal();
                                            ui.close();
                                        }
                                    }
                                });
                        }
                    });
                    let selection = core
                        .selections
                        .first()
                        .map(|s| s.range())
                        .filter(|r| !r.is_empty());
                    let len = core.buffer.len_chars();
                    submenu(ui, icon::SPARKLE, c.green, "AI", |ui| {
                        roomy(ui);
                        let prompts = view.prompts.clone();
                        for p in &prompts {
                            let config = view.ai_setup.resolve(p);
                            let target =
                                prompt_target(view, &menu, p, &config, selection.clone(), len);
                            let beside = match &config {
                                Ok((_, name)) => format!("{} · {name}", p.works_on.short()),
                                Err(_) => p.works_on.short().to_owned(),
                            };
                            let mut button = ui.add_enabled(
                                target.is_ok(),
                                egui::Button::new(p.title.as_str())
                                    .right_text(crate::widgets::dim(&beside).small()),
                            );
                            // Read out as its title; what's beside it is its value.
                            let enabled = target.is_ok();
                            button.widget_info(|| {
                                let mut info =
                                    egui::WidgetInfo::labeled(egui::Role::Button, enabled, &p.title);
                                info.current_text_value = Some(beside.clone());
                                info
                            });
                            if !p.description.is_empty() {
                                button = button.on_hover_text(p.description.as_str());
                            }
                            if let Err(why) = &target {
                                button = button.on_disabled_hover_text(why.as_str());
                            }
                            if button.clicked()
                                && let (Ok(target), Ok((config, _))) = (target, config)
                            {
                                view.run_prompt(core, lang, p, target, config, ui.ctx());
                                ui.close();
                            }
                        }
                        if !prompts.is_empty() {
                            ui.separator();
                        }
                        if menu_item(ui, icon::PENCIL_SIMPLE, c.text_dim, "Edit AI Prompts…", "", true)
                            .clicked()
                        {
                            edit_prompts = true;
                            ui.close();
                        }
                    });
                    submenu(ui, icon::PUZZLE_PIECE, c.purple, "Plugins", |ui| {
                        roomy(ui);
                        for row in &view.plugins {
                            // Here they work on what's selected; file
                            // plugins run from the ⋮ menu or a shortcut.
                            let why = if row.mode == crate::plugins::Mode::File {
                                Some("Works on the whole file: run it from the ⋮ menu")
                            } else {
                                row.reason.as_deref()
                            };
                            let glyph = crate::panels::plugin_icons::glyph(&row.icon);
                            let mut item = menu_item(
                                ui,
                                glyph,
                                row.colour,
                                &row.label,
                                &crate::commands::shortcut_label(&row.shortcut),
                                why.is_none(),
                            );
                            if let Some(why) = why {
                                item = item.on_disabled_hover_text(why);
                            }
                            if item.clicked() {
                                run_plugin = Some(row.id.clone());
                                ui.close();
                            }
                        }
                        if view.plugins.is_empty() {
                            ui.add_enabled(false, egui::Button::new("No plugins yet"));
                        }
                        ui.separator();
                        if menu_item(ui, icon::PENCIL_SIMPLE, c.text_dim, "Plugin Editor…", "", true)
                            .clicked()
                        {
                            edit_plugins = true;
                            ui.close();
                        }
                    });
                    ui.separator();
                    if menu_item(
                        ui,
                        icon::BRACKETS_CURLY,
                        c.text_dim,
                        "Select Function",
                        "",
                        menu.function.is_some(),
                    )
                    .on_disabled_hover_text("Right-click inside a function")
                    .clicked()
                        && let Some(range) = menu.function.clone()
                    {
                        ui.ctx().copy_text(core.buffer.slice(range.clone()));
                        core.select(range);
                        ui.close();
                    }
                    if let Some(expr) = &menu.watch {
                        let label = format!("Add “{expr}” to Watches");
                        if menu_item(ui, icon::EYE, c.text_dim, &label, "", true).clicked() {
                            watch = Some(expr.clone());
                            ui.close();
                        }
                    }
                });
                if focus_editor {
                    response.request_focus();
                }
                view.menu = Some(menu);
            }
            if let Some(line) = fold_click {
                core.toggle_fold(line, lang);
                core.reflow(columns(core));
                response.request_focus();
            } else if hunk_click {
                response.request_focus();
            } else if !popup_press
                && !view.gutter_press
                && let Some(p) = response.interact_pointer_pos()
            {
                let rows = core.layout.len(&core.buffer);
                let index = shift.row_at((p.y - origin.y) / rh).min(rows - 1);
                let cell = ((p.x - text_left) / cw).round().max(0.0) as usize;
                let hit = core
                    .layout
                    .row(&core.buffer, index)
                    .hit(&core.buffer, cell, tab);
                let pressed = ui.input(|i| i.pointer.primary_pressed());
                if pressed {
                    response.request_focus();
                    if mods.command && !mods.shift && !mods.alt {
                        // ⌘-click: go to the definition (#13).
                        core.set_cursor(hit, false);
                        definition = Some(hit.head);
                    } else if mods.alt {
                        core.add_cursor(hit);
                    } else {
                        core.set_cursor(hit, mods.shift);
                    }
                    view.last_activity = now;
                } else if response.dragged() {
                    core.set_cursor(hit, true);
                    scroll_to_cursor = true;
                }
                if response.triple_clicked() {
                    core.select(selection::line_at(&core.buffer, hit.head));
                } else if response.double_clicked() {
                    core.select(selection::word_at(&core.buffer, hit.head));
                }
            }
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }

            // Fold chevrons: on every foldable line while the pointer is
            // over the gutter, always on folded ones.
            let gutter_hovered = ui
                .input(|i| i.pointer.hover_pos())
                .is_some_and(|p| response.hovered() && p.x < gutter_left + gutter.width);
            let headers: Vec<usize> = if gutter_hovered {
                core.fold_regions(lang).iter().map(|r| r.line).collect()
            } else {
                Vec::new()
            };
            let rows = core.layout.len(&core.buffer);
            let bounds = viewport.translate(origin.to_vec2());
            let painter = ui.painter_at(bounds);
            let buf = &core.buffer;
            let layout = &core.layout;
            let cur_line = buf.line_of(core.primary().head);
            let y_of = |index: usize| origin.y + (index + shift.of(index)) as f32 * rh;
            let x_of = |row: &Row, at| text_left + row.cell(buf, at, tab) as f32 * cw;
            let caret = |sel: Selection| {
                let index = layout.row_index(buf, sel);
                let x = x_of(&layout.row(buf, index), sel.head);
                // Text height, centred in the row (the signed-off caret).
                Rect::from_min_size(
                    pos2(x - CARET_WIDTH / 2.0, y_of(index) + pad),
                    vec2(CARET_WIDTH, text_h),
                )
            };
            let cursor_rect = caret(core.primary());
            // With a composition, text after the caret shifts right by its
            // width and the caret sits inside it.
            let preedit = view.preedit.clone();
            // The suggestion, a galley a line: the first after the caret,
            // the rest from the text's left edge on the rows below.
            let ghost_galleys: Vec<_> = ghost
                .as_deref()
                .map(|text| {
                    text.split('\n')
                        .map(|line| {
                            ui.fonts_mut(|f| {
                                f.layout_no_wrap(
                                    line.replace('\t', &" ".repeat(tab)),
                                    font.clone(),
                                    c.text_dim,
                                )
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            // Where the rest of the caret's row goes: right of a
            // composition or a one-line suggestion, or after the last line
            // of a longer one.
            let split = preedit
                .as_ref()
                .map(|p| (cursor_rect.left() + 1.0, vec2(p.cells(tab) as f32 * cw, 0.0)))
                .or_else(|| {
                    let x = cursor_rect.left() + 1.0;
                    match ghost_galleys.as_slice() {
                        [] => None,
                        [one] => Some((x, vec2(one.size().x, 0.0))),
                        [.., last] => Some((
                            x,
                            vec2(
                                text_left + last.size().x - x,
                                shift.rows as f32 * rh,
                            ),
                        )),
                    }
                });
            let ime_caret = preedit.as_ref().map_or(cursor_rect, |p| {
                cursor_rect.translate(vec2(p.caret_cells(tab) as f32 * cw, 0.0))
            });
            view.cursor_visible = bounds.intersects(cursor_rect);
            if scroll_to_cursor {
                let mut target = cursor_rect.expand2(vec2(cw * 4.0, rh));
                target.min.x -= gutter_w;
                ui.scroll_to_rect(target, None);
            }

            let first = shift.row_at(viewport.min.y / rh).min(rows);
            let last = ((viewport.max.y / rh).ceil() as usize).min(rows);
            if first < last {
                let start = layout.row(buf, first).chars.start;
                let end = layout.row(buf, last - 1).chars.end;
                let visible = buf.rope().char_to_byte(start)..buf.rope().char_to_byte(end);
                core.syntax.update(buf, lang, visible);
            }
            // `LINK:` destinations (#58). After the colours above, which say
            // whether one is an example in a string.
            let under_pointer = ui
                .input(|i| i.pointer.latest_pos())
                .filter(|p| response.hovered() && p.x >= text_left && p.y >= origin.y)
                .and_then(|p| {
                    let index = shift.row_at((p.y - origin.y) / rh);
                    let row = (index < rows).then(|| layout.row(buf, index))?;
                    let cell = ((p.x - text_left) / cw) as usize;
                    if cell >= row.cell(buf, row.chars.end, tab) {
                        return None;
                    }
                    let at = row.hit(buf, cell, tab).head;
                    let range = link_on(core, row.line).filter(|r| r.contains(&at))?;
                    Some((row.line, range))
                });
            if let Some((line, range)) = under_pointer {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                // Selecting, ⇧ and ⌥ clicks are about the text.
                if response.clicked()
                    && !response.double_clicked()
                    && !response.triple_clicked()
                    && !view.gutter_press
                    && !mods.shift
                    && !mods.alt
                {
                    link = Some((line, buf.slice(range)));
                }
            }
            let visible_left = origin.x + viewport.min.x;
            let visible_right = origin.x + viewport.max.x;
            let highlight_line = core.selections.iter().all(Selection::is_empty);
            let occurrences = decorations::Occurrences::new(buf, &core.selections);
            let cells =
                (viewport.left() / cw).floor() as usize..(viewport.right() / cw).ceil() as usize;
            let mut numbers = Vec::new();
            // The link on the line being drawn, which can be several rows.
            let mut links = (0..0, None);
            let mut guide_lines = 0..0;
            let mut indent = 0;
            let guide_stroke = egui::Stroke::new(1.0, c.text_dim.gamma_multiply(0.22));
            let tab = tab.max(1);
            for index in first..last {
                let row = layout.row(buf, index);
                let y = y_of(index);
                if row.column == 0 {
                    numbers.push((row.line, y));
                }
                if highlight_line
                    && core
                        .selections
                        .iter()
                        .any(|sel| buf.line_of(sel.head) == row.line)
                {
                    let band = Rect::from_x_y_ranges(visible_left..=visible_right, y..=y + rh);
                    painter.rect_filled(band, CornerRadius::ZERO, c.group_bg);
                }
                // The paused line (#30), over the current-line band.
                if view.exec_line == Some(row.line) {
                    let band = Rect::from_x_y_ranges(visible_left..=visible_right, y..=y + rh);
                    painter.rect_filled(band, CornerRadius::ZERO, c.orange.gamma_multiply(0.18));
                }
                if let Some(marks) = &view.find_marks {
                    for hit in crate::find::overlapping(marks, row.chars.start..row.chars.end + 1) {
                        let from = hit.start.max(row.chars.start);
                        let to = hit.end.min(row.chars.end);
                        if from >= to {
                            continue;
                        }
                        let mark =
                            Rect::from_x_y_ranges(x_of(&row, from)..=x_of(&row, to), y..=y + rh);
                        painter.rect(
                            mark,
                            2,
                            c.orange.gamma_multiply(0.22),
                            egui::Stroke::new(1., c.orange.gamma_multiply(0.7)),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                if let Some(query) = &occurrences {
                    for hit in query.in_row(buf, &row, tab, cells.clone()) {
                        let mark = Rect::from_x_y_ranges(
                            x_of(&row, hit.start)..=x_of(&row, hit.end),
                            y..=y + rh,
                        );
                        painter.rect(
                            mark,
                            2,
                            c.hover_bg,
                            egui::Stroke::new(1., c.text_dim),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                for sel in core.selections.iter().filter(|s| !s.is_empty()) {
                    let range = sel.range();
                    let from = range.start.max(row.chars.start);
                    let to = range.end.min(row.chars.end);
                    // Only a real selected line ending gets an extra cell.
                    let newline = row.last && range.end > row.chars.end;
                    if from > to || (from == to && !newline) {
                        continue;
                    }
                    let right = x_of(&row, to) + if newline { cw } else { 0.0 };
                    let rect = Rect::from_x_y_ranges(x_of(&row, from)..=right, y..=y + rh);
                    painter.rect_filled(rect, CornerRadius::same(SELECTION_RADIUS), c.accent_fill);
                }

                if view.nesting_guides {
                    if !guide_lines.contains(&row.line) {
                        (guide_lines, indent) = guide_indent(buf, row.line, tab);
                    }
                    // A wrapped row starts at its own logical column. Draw
                    // only the guides that still fall in its whitespace.
                    let first_stop = row.column.div_ceil(tab);
                    for column in (first_stop * tab..indent).step_by(tab) {
                        let x = text_left + (column - row.column) as f32 * cw;
                        if x > visible_right {
                            break;
                        }
                        if x >= visible_left + gutter_w {
                            painter.line_segment([pos2(x, y), pos2(x, y + rh)], guide_stroke);
                        }
                    }
                }

                let split = split.filter(|_| index == caret_row);
                if !links.0.contains(&row.line) {
                    links = (row.line..row.line + 1, link_on(core, row.line));
                }
                layout_row(core, &row, links.1.as_ref(), &font, &c, &functions, |cell, job| {
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    let at = pos2(text_left + cell as f32 * cw, y + pad);
                    match split {
                        None => painter.galley(at, galley, c.text),
                        Some((x, moved)) => {
                            let left = Rect::from_x_y_ranges(bounds.left()..=x, bounds.y_range());
                            let right = Rect::from_x_y_ranges(
                                (x + moved.x).min(bounds.right())..=bounds.right(),
                                bounds.y_range(),
                            );
                            painter.with_clip_rect(left.intersect(bounds)).galley(
                                at,
                                galley.clone(),
                                c.text,
                            );
                            painter.with_clip_rect(right.intersect(bounds)).galley(
                                at + moved,
                                galley,
                                c.text,
                            );
                        }
                    }
                });
                if let (Some((x, _)), Some(p)) = (split, &preedit) {
                    let job = LayoutJob::simple_singleline(p.text.clone(), font.clone(), c.text);
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    painter.galley(pos2(x, y + pad), galley, c.text);
                    let base = y + pad + text_h - 1.0;
                    let all = p.cells(tab) as f32 * cw;
                    painter.line_segment(
                        [pos2(x, base), pos2(x + all, base)],
                        egui::Stroke::new(1.0, c.text_dim),
                    );
                    let active = p.active_cells(tab);
                    painter.line_segment(
                        [
                            pos2(x + active.start as f32 * cw, base),
                            pos2(x + active.end as f32 * cw, base),
                        ],
                        egui::Stroke::new(2.0, c.accent),
                    );
                }
                if index == caret_row {
                    for (k, galley) in ghost_galleys.iter().enumerate() {
                        let x = if k == 0 { cursor_rect.left() + 1.0 } else { text_left };
                        let at = pos2(x, y + pad + k as f32 * rh);
                        painter.galley(at, galley.clone(), c.text_dim);
                    }
                }
                if row.last
                    && let Some(mark) = view.modules.as_ref().and_then(|m| m.at(row.line))
                    && !mark.hint.is_empty()
                {
                    let end = text_left + row.cell(&core.buffer, row.chars.end, tab) as f32 * cw;
                    painter.text(
                        pos2(end + cw * 2.0, y + pad),
                        Align2::LEFT_TOP,
                        &mark.hint,
                        font.clone(),
                        c.comment,
                    );
                }
                if row.last
                    && let Some(fold) = core.folds.at(row.line)
                {
                    let pill = placeholder(core, &row, y);
                    painter.rect_filled(pill, CornerRadius::same(3), c.hover_bg);
                    painter.text(
                        pill.center(),
                        Align2::CENTER_CENTER,
                        "…",
                        font.clone(),
                        c.text_dim,
                    );
                    if fold.tail {
                        let tail = buf.line_text(fold.hide.end - 1);
                        painter.text(
                            pos2(pill.right() + cw * 0.15, y + pad),
                            Align2::LEFT_TOP,
                            tail.trim(),
                            font.clone(),
                            c.text,
                        );
                    }
                }
                // Syntax errors, then gopls diagnostics (#13): red for
                // errors, orange for warnings, dim for hints.
                let squiggles = core.syntax.errors.iter().map(|r| (r, c.red)).chain(
                    view.diagnostics.iter().map(|(r, severity, _)| {
                        let colour = match severity {
                            crate::lsp::Severity::Error => c.red,
                            crate::lsp::Severity::Warning => c.orange,
                            crate::lsp::Severity::Info => c.text_dim,
                        };
                        (r, colour)
                    }),
                );
                for (range, colour) in squiggles {
                    let Some(error) = decorations::on_row(range, &row) else {
                        continue;
                    };
                    let x = x_of(&row, error.start);
                    let end = x_of(&row, error.end).max(x + cw).min(visible_right);
                    let start = x.max(visible_left + gutter_w);
                    if start < end {
                        let steps = ((end - start) / 2.).ceil() as usize;
                        let points = (0..=steps)
                            .map(|i| {
                                pos2(
                                    (start + 2. * i as f32).min(end),
                                    y + pad + text_h - if i % 2 == 0 { 1. } else { 3. },
                                )
                            })
                            .collect();
                        painter.add(egui::Shape::line(points, egui::Stroke::new(1., colour)));
                    }
                }
            }

            // The message of a diagnostic under the pointer.
            if !view.diagnostics.is_empty()
                && response.hovered()
                && let Some(p) = ui.input(|i| i.pointer.hover_pos())
                && p.x > text_left
            {
                let index = shift.row_at((p.y - origin.y) / rh);
                if index < rows {
                    let row = layout.row(buf, index);
                    let cell = ((p.x - text_left) / cw).floor().max(0.0) as usize;
                    let at = row.hit(buf, cell, tab).head;
                    let messages: Vec<&str> = view
                        .diagnostics
                        .iter()
                        .filter(|(r, _, _)| {
                            r.contains(&at)
                                || (r.is_empty() && r.start == at)
                                || (r.end == at && r.start < at)
                        })
                        .map(|(_, _, m)| m.as_str())
                        .collect();
                    if !messages.is_empty() {
                        egui::Tooltip::always_open(
                            ui.ctx().clone(),
                            ui.layer_id(),
                            id.with("diagnostic"),
                            egui::PopupAnchor::Pointer,
                        )
                        .show(|ui| {
                            ui.set_max_width(420.0);
                            for m in messages {
                                ui.label(m);
                            }
                        });
                    }
                }
            }

            // Cursors: solid while typing, then blinking.
            if focused {
                let since = now - view.last_activity;
                let visible = since < CARET_SOLID_SECS
                    || (since % CARET_BLINK_PERIOD_SECS) < CARET_BLINK_PERIOD_SECS / 2.0;
                if visible {
                    for sel in &core.selections {
                        let rect = if *sel == core.primary() {
                            ime_caret
                        } else {
                            caret(*sel)
                        };
                        painter.rect_filled(rect, CornerRadius::ZERO, c.accent);
                    }
                }
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(CARET_REPAINT_MS));
                ui.output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput {
                        purpose: egui::IMEPurpose::Normal,
                        rect: bounds,
                        cursor_rect: ime_caret,
                        should_interrupt_composition: std::mem::take(&mut view.interrupt_ime),
                    });
                });
            }

            // Gutter, pinned to the left edge and drawn over scrolled text.
            let gutter = Rect::from_x_y_ranges(
                visible_left..=visible_left + gutter_w,
                origin.y + viewport.min.y..=origin.y + viewport.max.y,
            );
            painter.rect_filled(gutter, CornerRadius::ZERO, c.island_bg);
            let lanes = Gutter::new(buf.len_lines(), cw);
            let mut mod_clicked = false;
            for (line, y) in numbers {
                if view.annotate && (line + 1 < buf.len_lines() || buf.rope().line(line).len_chars() > 0) {
                    let base = super::changes::head_line(&view.changes, line);
                    let author = base.and_then(|n| view.attribution.get(n)).map(String::as_str);
                    let label = view.blame_message.as_deref().or(author).unwrap_or("Uncommitted");
                    let clip = Rect::from_min_max(pos2(visible_left, y), pos2(visible_left + blame_w, y + rh));
                    painter.with_clip_rect(clip.intersect(painter.clip_rect())).text(
                        pos2(visible_left + cw * 0.5, y + pad), Align2::LEFT_TOP, label, font.clone(), c.text_dim,
                    );
                    ui.interact(clip,id.with(("blame",line)),Sense::hover()).on_hover_text(label);
                }
                let colour = if line == cur_line { c.text } else { c.text_dim };
                painter.text(
                    pos2(visible_left + blame_w + lanes.numbers_right, y + pad),
                    Align2::RIGHT_TOP,
                    (line + 1).to_string(),
                    font.clone(),
                    colour,
                );
                // Breakpoints and the paused line in the run lane (#30).
                let run_centre = pos2(
                    visible_left + blame_w + (lanes.run.0 + lanes.run.1) / 2.0,
                    y + rh / 2.0,
                );
                if let Some(mark) = view.modules.as_ref().and_then(|m| m.at(line)).cloned() {
                    // A newer module version (#94): click for its popup.
                    let size = (rh * 0.62).min(16.0);
                    let hot = view.mod_popup.is_some_and(|(l, _)| l == line);
                    modules::draw(&painter, run_centre, size, &mark, hot);
                    let hit = Rect::from_center_size(run_centre, vec2(size + 6.0, rh));
                    let label = mark.label.clone();
                    let response = ui
                        .interact(hit, id.with(("module", line)), Sense::click())
                        .on_hover_text(&mark.tip);
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
                    if response.clicked() {
                        view.mod_popup = Some((line, pos2(text_left, y + rh + 2.0)));
                        mod_clicked = true;
                    }
                } else if core.breakpoints.lines.contains(&line) {
                    painter.circle_filled(run_centre, (rh * 0.28).min(5.5), c.red);
                } else if view.exec_line != Some(line)
                    && let Some((glyph, colour)) = marker_icon(&buf.line_text(line))
                {
                    // A BOOKMARK: or TODO: comment, as in the menu and the
                    // Bookmarks panel.
                    painter.text(
                        run_centre,
                        Align2::CENTER_CENTER,
                        glyph,
                        FontId::proportional(font.size * 0.85),
                        colour,
                    );
                }
                if view.exec_line == Some(line) {
                    // Dark on the red dot, orange on its own.
                    let colour = if core.breakpoints.lines.contains(&line) { c.window_bg } else { c.orange };
                    painter.text(
                        run_centre,
                        Align2::CENTER_CENTER,
                        egui_phosphor::regular::CARET_RIGHT,
                        FontId::proportional(font.size * 0.9),
                        colour,
                    );
                }
                let folded = core.folds.at(line).is_some();
                if folded || headers.binary_search(&line).is_ok() {
                    let icon = if folded {
                        egui_phosphor::regular::CARET_RIGHT
                    } else {
                        egui_phosphor::regular::CARET_DOWN
                    };
                    let centre = (lanes.fold.0 + lanes.fold.1) / 2.0;
                    painter.text(
                        pos2(visible_left + blame_w + centre, y + rh / 2.0),
                        Align2::CENTER_CENTER,
                        icon,
                        FontId::proportional(font.size * 0.8),
                        c.text_dim,
                    );
                }
            }
            // Change markers (#16, #25): a bar per run of changed lines in
            // the change lane, green for added, orange for modified; a grey
            // notch where lines were deleted. A folded header shows changes
            // hidden inside it.
            if !view.changes.is_empty() {
                use super::changes::Kind;
                let lane = (visible_left + blame_w + lanes.change.0)..=(visible_left + blame_w + lanes.change.1);
                let mut segments: Vec<(usize, Kind, f32, f32)> = Vec::new();
                for index in first..last {
                    let row = layout.row(buf, index);
                    let y = y_of(index);
                    let folded = core.folds.at(row.line).filter(|_| row.last);
                    let hunk = super::changes::at_line(&view.changes, row.line)
                        .filter(|h| !view.changes[*h].new.is_empty())
                        .or_else(|| {
                            let hide = folded?.hide.clone();
                            view.changes.iter().position(|h| {
                                h.new.start < hide.end && hide.start < h.new.end.max(h.new.start + 1)
                            })
                        });
                    if let Some(h) = hunk {
                        let kind = if folded.is_some() && !view.changes[h].new.contains(&row.line) {
                            Kind::Modified
                        } else {
                            view.changes[h].kind()
                        };
                        match segments.last_mut() {
                            Some(last) if last.0 == h && (last.3 - y).abs() < 0.5 => last.3 = y + rh,
                            _ => segments.push((h, kind, y, y + rh)),
                        }
                    }
                    // Deleted lines: a notch at the top of the line after.
                    if let Some(h) = view.changes.iter().find(|h| h.new.is_empty() &&
                            ((row.column==0 && h.new.start==row.line) || (row.last && h.new.start==buf.len_lines() && h.new.start==row.line+1))) {
                        let y=if h.new.start==row.line {y} else {y+rh};
                        let x = *lane.start();
                        let notch = [
                            pos2(x - 1.0, y - 3.0),
                            pos2(x + 4.0, y),
                            pos2(x - 1.0, y + 3.0),
                        ];
                        painter.add(egui::Shape::convex_polygon(
                            notch.to_vec(),
                            c.text_dim,
                            egui::Stroke::NONE,
                        ));
                    }
                }
                for (_, kind, top, bottom) in segments {
                    let colour = match kind {
                        Kind::Added => c.green,
                        Kind::Modified => c.orange,
                        Kind::Deleted => c.text_dim,
                    };
                    let bar = Rect::from_x_y_ranges(lane.clone(), top + 1.0..=bottom - 1.0);
                    painter.rect_filled(bar, CornerRadius::same(2), colour);
                }
            }

            // The clicked change: the text at HEAD, and Rollback.
            if let Some((h, at)) = view.hunk_popup {
                match view.changes.get(h).cloned() {
                    Some(hunk) => {
                        let mut close = ui.input(|i| i.key_pressed(Key::Escape));
                        let mut rollback = false;
                        let area = egui::Area::new(id.with("hunk_popup"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(at)
                            .show(ui.ctx(), |ui| {
                                egui::Frame::popup(ui.style()).show(ui, |ui| {
                                    ui.set_max_width(560.0);
                                    ui.horizontal(|ui| {
                                        let what = match hunk.kind() {
                                            super::changes::Kind::Added => "Added since the last commit",
                                            super::changes::Kind::Modified => "Changed since the last commit",
                                            super::changes::Kind::Deleted => "Deleted since the last commit",
                                        };
                                        ui.label(crate::widgets::dim(what));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if crate::widgets::icon_button(
                                                    ui,
                                                    egui_phosphor::regular::X,
                                                    false,
                                                    "Close (Esc)",
                                                )
                                                .clicked()
                                                {
                                                    close = true;
                                                }
                                                if ui
                                                    .button(format!(
                                                        "{} Rollback",
                                                        egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE
                                                    ))
                                                    .on_hover_text("Put these lines back as they were at the last commit (⌘Z undoes it)")
                                                    .clicked()
                                                {
                                                    rollback = true;
                                                }
                                            },
                                        );
                                    });
                                    if !hunk.old_text.is_empty() {
                                        let text = hunk.old_text.trim_end_matches('\n');
                                        egui::Frame::new()
                                            .fill(c.red.gamma_multiply(0.12))
                                            .corner_radius(CornerRadius::same(4))
                                            .inner_margin(egui::Margin::same(6))
                                            .show(ui, |ui| {
                                                egui::ScrollArea::both()
                                                    .max_height(240.0)
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            egui::RichText::new(text)
                                                                .font(font.clone())
                                                                .color(c.text),
                                                        );
                                                    });
                                            });
                                    }
                                });
                            });
                        // A click elsewhere closes it.
                        if ui.input(|i| i.pointer.any_pressed())
                            && !hunk_click
                            && ui
                                .input(|i| i.pointer.interact_pos())
                                .is_some_and(|p| !area.response.rect.contains(p))
                        {
                            close = true;
                        }
                        if rollback {
                            let (range, with) = super::changes::rollback(&hunk, core.buffer.rope());
                            core.replace_ranges(&[(range, with)], None);
                            changed = true;
                            close = true;
                        }
                        if close {
                            view.hunk_popup = None;
                        }
                    }
                    None => view.hunk_popup = None,
                }
            }

            // A "!" clicked open (#94): what's newer, and Update.
            if let Some((line, at)) = view.mod_popup {
                let mark = view.modules.as_ref().and_then(|m| m.at(line)).cloned();
                match (mark, view.modules.clone()) {
                    (Some(mark), Some(marks)) => {
                        let mut close = ui.input(|i| i.key_pressed(Key::Escape));
                        let area = egui::Area::new(id.with("module_popup"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(at)
                            .show(ui.ctx(), |ui| {
                                egui::Frame::popup(ui.style())
                                    .show(ui, |ui| modules::popup(ui, &mark, &marks, &font))
                                    .inner
                            });
                        let (action, closed) = area.inner;
                        close |= closed;
                        if action.is_some() {
                            module = action;
                        }
                        if ui.input(|i| i.pointer.any_pressed())
                            && !mod_clicked
                            && ui
                                .input(|i| i.pointer.interact_pos())
                                .is_some_and(|p| !area.response.rect.contains(p))
                        {
                            close = true;
                        }
                        if close {
                            view.mod_popup = None;
                        }
                    }
                    _ => view.mod_popup = None,
                }
            }

            if let Some(menu) = &mut view.popup
                && !menu.list.items.is_empty()
            {
                if view.cursor_visible {
                    let (rect, clicked) = popup::show(ui, id, menu, cursor_rect, bounds);
                    view.popup_rect = Some(rect);
                    if clicked {
                        changed |= popup::accept(core, view, lang);
                        view.reveal_cursor = true;
                        response.request_focus();
                        ui.ctx().request_repaint();
                    } else if rect == Rect::NOTHING {
                        view.popup = None;
                    }
                } else if !scroll_to_cursor {
                    view.popup = None;
                }
            }

            a11y::publish(
                ui,
                id,
                &format!("{} editor", lang.name()),
                core,
                &a11y::Geometry {
                    text_left,
                    top: origin.y,
                    cell: cw,
                    row_height: rh,
                },
                &mut view.a11y_runs,
            );
        });

    ui.spacing_mut().scroll = style;
    let offset = scrolled.state.clamped_offset();
    if offset != view.scroll {
        view.scrolled_at = now;
    }
    view.scroll = offset;

    // Where find matches are, as ticks beside the scroll bar.
    if let Some(marks) = &view.find_marks {
        let rect = scrolled.inner_rect;
        let lines = core.buffer.len_lines().max(1) as f32;
        let mut last_y = f32::NEG_INFINITY;
        for hit in marks.iter() {
            let line = core.buffer.line_of(hit.start) as f32;
            let y = rect.top() + rect.height() * line / lines;
            if y - last_y < 2.0 {
                continue; // one tick per couple of pixels is plenty
            }
            last_y = y;
            let tick = Rect::from_min_size(pos2(rect.right() - 4.0, y), vec2(4.0, 2.0));
            ui.painter().rect_filled(tick, 0.0, c.orange);
        }
    }

    Output {
        changed,
        definition,
        breakpoint,
        watch,
        open,
        link,
        edit_prompts,
        run_plugin,
        edit_plugins,
        module,
    }
}

/// One usage in the right-click menu: where, then its code, dimmed.
fn usage_row(ui: &mut Ui, usage: &Usage) -> egui::Response {
    let c = theme::c();
    let font = egui::TextStyle::Button.resolve(ui.style());
    let mut job = LayoutJob::default();
    job.append(
        &usage.place,
        0.0,
        TextFormat::simple(font.clone(), ui.visuals().text_color()),
    );
    job.append(&usage.code, 12.0, TextFormat::simple(font, c.text_dim));
    let response = ui.add(egui::Button::new(job).wrap_mode(egui::TextWrapMode::Truncate));
    let place = usage.place.clone();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &place));
    response
}

/// Where the destination of the `LINK:` comment on `line` is, in chars (#58).
/// One in a string is an example. Uses the colours last worked out.
fn link_on(core: &EditorCore, line: usize) -> Option<std::ops::Range<usize>> {
    // A path, not a minified file.
    const LONGEST: usize = 4096;
    let buf = &core.buffer;
    let first = buf.rope().line(line).chars().find(|c| !c.is_whitespace())?;
    if !matches!(first, '/' | '#' | '<') || buf.line_len(line) > LONGEST {
        return None;
    }
    let text = buf.line_text(line);
    let bytes = crate::bookmarks::link_span(&text)?;
    let start = buf.line_start(line) + text[..bytes.start].chars().count();
    let chars = start..start + text[bytes].chars().count();
    let within = buf.rope().char_to_byte(chars.start)..buf.rope().char_to_byte(chars.end);
    let in_string = core
        .syntax
        .spans()
        .iter()
        .any(|(r, h)| r.start < within.end && within.start < r.end && highlight::is_string(*h));
    (!in_string).then_some(chars)
}

/// One visual row as a coloured layout, with tabs expanded to spaces.
fn layout_row(
    core: &EditorCore,
    row: &Row,
    link: Option<&std::ops::Range<usize>>,
    font: &FontId,
    c: &theme::Colours,
    functions: &std::collections::HashSet<String>,
    mut paint: impl FnMut(usize, LayoutJob),
) {
    let tab = core.config.tab_width;
    let rope = core.buffer.rope();
    let text = rope.slice(row.chars.clone());
    let line_byte = rope.char_to_byte(row.chars.start);
    let mut job = LayoutJob::default();
    let spans = core.syntax.spans();
    let mut span = spans.partition_point(|(r, _)| r.end <= line_byte);
    let mut run = String::new();
    let mut run_colour = c.text;
    let mut span_memo: Option<(usize, egui::Color32)> = None;
    // A link's destination: in the accent colour, underlined.
    let mut run_link = false;
    let format = |colour, link: bool| TextFormat {
        underline: if link {
            egui::Stroke::new(1.0, colour)
        } else {
            egui::Stroke::NONE
        },
        ..TextFormat::simple(font.clone(), colour)
    };
    let mut x = row.column;
    let mut start = x;
    let mut byte = line_byte;
    for (i, ch) in text.chars().enumerate() {
        while span < spans.len() && spans[span].0.end <= byte {
            span += 1;
        }
        let colour = match spans.get(span).filter(|(r, _)| r.start <= byte) {
            None => c.text,
            Some((r, h)) => match &span_memo {
                Some((at, colour)) if *at == span => *colour,
                _ => {
                    let name = rope.byte_slice(r.clone()).to_string();
                    let colour = span_colour(*h, &name, functions, c);
                    span_memo = Some((span, colour));
                    colour
                }
            },
        };
        let in_link = link.is_some_and(|l| l.contains(&(row.chars.start + i)));
        let colour = if in_link { c.accent } else { colour };
        if (colour, in_link) != (run_colour, run_link) && !run.is_empty() {
            job.append(&run, 0.0, format(run_colour, run_link));
            run.clear();
        }
        run_colour = colour;
        run_link = in_link;
        let w = char_width(ch, x, tab);
        if ch == '\t' {
            run.extend(std::iter::repeat_n(' ', w));
        } else {
            run.push(ch);
        }
        x += w;
        byte += ch.len_utf8();
        // A fallback font can draw a wide glyph with a different advance.
        // Start the following text at the same cell used for hit testing.
        if ch != '\t' && w == 2 {
            job.append(&run, 0.0, format(run_colour, run_link));
            paint(start - row.column, std::mem::take(&mut job));
            run.clear();
            start = x;
        }
    }
    if !run.is_empty() {
        job.append(&run, 0.0, format(run_colour, run_link));
        paint(start - row.column, job);
    }
}

fn handle_event(ui: &Ui, core: &mut EditorCore, event: Event, page: usize) -> Effect {
    match event {
        Event::Text(text) if !text.chars().any(char::is_control) => {
            core.insert(&text);
            Effect::Changed
        }
        Event::Ime(ImeEvent::Commit(text)) if !text.is_empty() => {
            core.insert(&text);
            Effect::Changed
        }
        Event::Paste(text) => {
            core.paste(&text);
            Effect::Changed
        }
        Event::Copy => {
            ui.ctx().copy_text(core.copy());
            Effect::None
        }
        Event::Cut => {
            ui.ctx().copy_text(core.cut());
            Effect::Changed
        }
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => handle_key(core, key, modifiers, page),
        _ => Effect::None,
    }
}

fn handle_key(core: &mut EditorCore, key: Key, m: Modifiers, page: usize) -> Effect {
    let shift = m.shift;
    let mv = |core: &mut EditorCore, motion: Motion| {
        core.move_cursors(motion, shift);
        Effect::Moved
    };
    match key {
        Key::ArrowLeft if m.command => mv(core, Motion::LineStart),
        Key::ArrowRight if m.command => mv(core, Motion::LineEnd),
        Key::ArrowLeft if m.alt => mv(core, Motion::WordLeft),
        Key::ArrowRight if m.alt => mv(core, Motion::WordRight),
        Key::ArrowLeft => mv(core, Motion::Left),
        Key::ArrowRight => mv(core, Motion::Right),
        Key::ArrowUp if m.command => mv(core, Motion::DocStart),
        Key::ArrowDown if m.command => mv(core, Motion::DocEnd),
        Key::ArrowUp => mv(core, Motion::Up),
        Key::ArrowDown => mv(core, Motion::Down),
        Key::Home => mv(core, Motion::LineStart),
        Key::End => mv(core, Motion::LineEnd),
        Key::PageUp => mv(core, Motion::PageUp(page)),
        Key::PageDown => mv(core, Motion::PageDown(page)),
        Key::Backspace if m.command => {
            core.delete_to_line_start();
            Effect::Changed
        }
        Key::Backspace if m.alt => {
            core.delete_word_back();
            Effect::Changed
        }
        Key::Backspace => {
            core.backspace();
            Effect::Changed
        }
        Key::Delete => {
            core.delete();
            Effect::Changed
        }
        Key::Enter => {
            core.newline();
            Effect::Changed
        }
        Key::Tab if shift => {
            core.outdent();
            Effect::Changed
        }
        Key::Tab => {
            core.tab();
            Effect::Changed
        }
        Key::A if m.command => {
            core.select_all();
            Effect::Moved
        }
        Key::Z if m.command && shift => {
            core.redo();
            Effect::Changed
        }
        Key::Z if m.command => {
            core.undo();
            Effect::Changed
        }
        Key::Escape if core.selections.len() > 1 || !core.primary().is_empty() => {
            let mut cursor = core.primary();
            cursor.anchor = cursor.head;
            core.set_cursor(cursor, false);
            Effect::Moved
        }
        _ => Effect::None,
    }
}

#[cfg(test)]
mod ime_tests {
    //! #18: IME composition and screen-reader output, driven headlessly.
    use super::*;
    use crate::editor::selection::Selection;
    use egui::{RawInput, accesskit};

    /// What a frame told the platform, kept after its output is dropped.
    struct Frame {
        ime: Option<egui::output::IMEOutput>,
        nodes: Vec<accesskit::Node>,
    }

    struct Harness {
        ctx: egui::Context,
        core: EditorCore,
        view: ViewState,
        /// egui time, 0.1 s on per frame, so animations (scrolling back
        /// past the end) settle.
        time: f64,
    }

    impl Harness {
        fn new(text: &str, cursor: usize) -> Self {
            let mut core = EditorCore::new(text, Default::default());
            core.set_cursor(Selection::cursor(cursor), false);
            let mut h = Self {
                ctx: egui::Context::default(),
                core,
                view: ViewState::default(),
                time: 0.0,
            };
            h.frame(vec![]);
            h.frame(vec![]);
            h
        }

        fn frame(&mut self, events: Vec<Event>) -> Frame {
            self.time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(400., 200.))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let out = self.ctx.run_ui(input, |ui| {
                show(
                    ui,
                    7,
                    &mut self.core,
                    &mut self.view,
                    Lang::Go,
                    FontId::monospace(13.),
                    false,
                );
            });
            let frame = Frame {
                ime: out.platform_output.ime,
                nodes: out
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .map(|u| u.nodes.iter().map(|(_, n)| n.clone()).collect())
                    .unwrap_or_default(),
            };
            out.drop_without_applying_deltas();
            frame
        }

        fn ime_caret(&mut self, events: Vec<Event>) -> Rect {
            self.frame(events).ime.unwrap().cursor_rect
        }
    }

    fn preedit(text: &str, active: Option<std::ops::Range<usize>>) -> Event {
        Event::Ime(ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: active,
        })
    }

    fn commit(text: &str) -> Event {
        Event::Ime(ImeEvent::Commit(text.into()))
    }

    #[test]
    fn composition_stays_out_of_the_document_until_commit() {
        let mut h = Harness::new("ab", 1);
        let plain = h.ime_caret(vec![]);
        let caret = h.ime_caret(vec![preedit("にほ", Some(0..2))]);
        assert_eq!(h.core.text(), "ab");
        assert!(!h.core.is_dirty());
        assert!(
            caret.left() > plain.left() + 1.0,
            "IME window follows the composition"
        );
        let caret = h.ime_caret(vec![preedit("日本", Some(0..2))]);
        assert!(caret.left() > plain.left());
        h.frame(vec![commit("日本")]);
        assert_eq!(h.core.text(), "a日本b");
        assert!(h.view.preedit.is_none());
    }

    #[test]
    fn cancelling_leaves_text_selection_and_undo_alone() {
        let mut h = Harness::new("hello", 5);
        h.core.select(1..3);
        let before = h.core.selections.clone();
        h.frame(vec![preedit("x", None)]);
        h.frame(vec![preedit("", None)]); // Esc in the IME
        assert_eq!(h.core.text(), "hello");
        assert_eq!(h.core.selections, before);
        assert!(!h.core.is_dirty());
        assert!(!h.core.history.can_undo());
    }

    #[test]
    fn keys_belong_to_the_ime_while_composing() {
        let mut h = Harness::new("ab", 2);
        h.frame(vec![
            preedit("k", None),
            Event::Text("k".into()),
            Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ]);
        assert_eq!(h.core.text(), "ab");
    }

    /// Scroll as far down as the view allows; returns the blank space
    /// below the last line, in points (the view is 200 points tall).
    fn space_below_the_end(h: &mut Harness) -> f32 {
        let last = h.core.buffer.len_chars();
        h.core.set_cursor(Selection::cursor(last), false);
        h.view.restore_scroll = Some(vec2(0.0, 1.0e6));
        for _ in 0..40 {
            h.frame(vec![]);
        }
        let caret = h.ime_caret(vec![]);
        200.0 - caret.bottom()
    }

    #[test]
    fn a_quarter_of_the_view_is_left_below_the_last_line() {
        // #47: was half the view.
        let long: String = (0..100).map(|i| format!("line {i}\n")).collect();
        let mut h = Harness::new(&long, 0);
        let row = {
            let a = h.ime_caret(vec![]);
            h.core.set_cursor(Selection::cursor(7), false);
            h.ime_caret(vec![]).top() - a.top()
        };
        let space = space_below_the_end(&mut h);
        assert!(
            (space - 50.0).abs() <= row,
            "{space} points below the end; want about 50 (a quarter of 200)"
        );

        // A file that fits doesn't scroll at all.
        let mut h = Harness::new("a\nb\n", 0);
        space_below_the_end(&mut h);
        assert_eq!(h.view.scroll.y, 0.0);

        // Shrinking a file while scrolled to the end pulls the view back.
        let mut h = Harness::new(&long, 0);
        space_below_the_end(&mut h);
        assert!(h.view.scroll.y > 1000.0);
        let all = h.core.buffer.len_chars();
        h.core.set_cursor(Selection::cursor(0), false);
        h.core.replace_ranges(&[(0..all, "a\nb".into())], Some(0));
        for _ in 0..40 {
            h.frame(vec![]);
        }
        assert_eq!(h.view.scroll.y, 0.0, "nothing left to scroll");
    }

    #[test]
    fn line_height_spaces_rows_but_keeps_the_caret_at_text_height() {
        // 100%: rows are as tall as the caret.
        let mut h = Harness::new("a\nb", 0);
        h.view.line_height = 1.0;
        let first = h.ime_caret(vec![]);
        h.core.set_cursor(Selection::cursor(2), false);
        let step = h.ime_caret(vec![]).top() - first.top();
        assert!((step - first.height()).abs() < 0.5);

        // 150%: rows spread out; the caret stays text height, centred.
        let mut h = Harness::new("a\nb", 0);
        h.view.line_height = 1.5;
        let first = h.ime_caret(vec![]);
        h.core.set_cursor(Selection::cursor(2), false);
        let second = h.ime_caret(vec![]);
        let step = second.top() - first.top();
        assert!(
            step > first.height() * 1.4,
            "row {step} vs caret {}",
            first.height()
        );
        assert!((second.height() - first.height()).abs() < 0.01);
    }

    #[test]
    fn dead_key_accent_inserts_once() {
        let mut h = Harness::new("", 0);
        h.frame(vec![preedit("´", None)]);
        h.frame(vec![commit("é")]);
        h.frame(vec![commit("😀")]);
        assert_eq!(h.core.text(), "é😀");
    }

    #[test]
    fn commit_replaces_selection_in_one_undo_step() {
        let mut h = Harness::new("cat dog", 0);
        h.core.select(4..7);
        h.frame(vec![preedit("いぬ", None)]);
        h.frame(vec![commit("犬")]);
        assert_eq!(h.core.text(), "cat 犬");
        h.core.undo();
        assert_eq!(h.core.text(), "cat dog");
        assert_eq!(h.core.primary().range(), 4..7, "original selection back");
    }

    #[test]
    fn switching_away_drops_the_composition() {
        let mut h = Harness::new("ab", 1);
        h.frame(vec![preedit("か", None)]);
        assert!(h.view.preedit.is_some());
        // Skip frames, as when another tab was shown.
        h.ctx
            .run_ui(RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        // Unfocused for a frame: no IME output, so the OS ends composition.
        let out = h.frame(vec![]);
        assert!(h.view.preedit.is_none());
        assert!(out.ime.is_none());
        // Focused again: it also asks the OS to cancel, once.
        assert!(h.frame(vec![]).ime.unwrap().should_interrupt_composition);
        assert!(!h.frame(vec![]).ime.unwrap().should_interrupt_composition);
        assert_eq!(h.core.text(), "ab");
    }

    #[test]
    fn screen_readers_get_text_runs_and_selection() {
        let mut h = Harness::new("héllo 😀\nworld", 2);
        h.ctx.enable_accesskit();
        h.frame(vec![]);
        h.core.select(1..9);
        let nodes = h.frame(vec![]).nodes;
        let editor = nodes
            .iter()
            .find(|n| n.role() == accesskit::Role::MultilineTextInput)
            .expect("editor node");
        assert!(editor.text_selection().is_some());
        let text: String = nodes
            .iter()
            .filter(|n| n.role() == accesskit::Role::TextRun)
            .filter_map(|n| n.value())
            .collect();
        assert_eq!(text, "héllo 😀\nworld");
    }

    #[test]
    fn screen_reader_can_insert_text() {
        let mut h = Harness::new("ab", 1);
        h.ctx.enable_accesskit();
        h.frame(vec![]);
        let id = Id::unique(("code_editor", 7u64));
        h.frame(vec![Event::AccessKitActionRequest(
            accesskit::ActionRequest {
                action: accesskit::Action::ReplaceSelectedText,
                target_tree: accesskit::TreeId::ROOT,
                target_node: id.accesskit_id(),
                data: Some(accesskit::ActionData::Value("X".into())),
            },
        )]);
        assert_eq!(h.core.text(), "aXb");
    }

    #[test]
    fn screen_reader_can_move_the_caret_and_select() {
        let mut h = Harness::new(
            "first
second line",
            0,
        );
        h.ctx.enable_accesskit();
        h.frame(vec![]);
        h.frame(vec![]);
        // Second row's run, as VoiceOver would address it.
        let run = Id::unique(("code_editor", 7u64)).with(1usize).with(0usize);
        let at = |i| accesskit::TextPosition {
            node: run.accesskit_id(),
            character_index: i,
        };
        let id = Id::unique(("code_editor", 7u64));
        h.frame(vec![Event::AccessKitActionRequest(
            accesskit::ActionRequest {
                action: accesskit::Action::SetTextSelection,
                target_tree: accesskit::TreeId::ROOT,
                target_node: id.accesskit_id(),
                data: Some(accesskit::ActionData::SetTextSelection(
                    accesskit::TextSelection {
                        anchor: at(0),
                        focus: at(6),
                    },
                )),
            },
        )]);
        assert_eq!(h.core.primary().range(), 6..12);
        assert_eq!(h.core.copy(), "second");
    }
}

#[cfg(test)]
mod look_and_feel {
    //! Locks the caret and current-line look Ackers signed off (2026-12-12).
    //! If this fails, a change altered that look: ask before updating it.
    use super::*;
    use crate::settings::Palette;
    use crate::theme::Colours;
    use egui::Color32;

    #[test]
    fn look_and_feel_is_locked() {
        assert_eq!(CARET_WIDTH, 2.0);
        assert_eq!(CARET_SOLID_SECS, 0.5);
        assert_eq!(CARET_BLINK_PERIOD_SECS, 1.0);
        assert_eq!(CARET_REPAINT_MS, 250);
        assert_eq!(SELECTION_RADIUS, 2);
        // Line height: 110% by default (Ackers, 2026-12-12); the caret stays
        // at text height (see line_height_spaces_rows_… in ime_tests).
        assert_eq!(crate::settings::Editor::default().line_height, 1.1);

        // With the signed-off palette (the defaults, as in Ackers' settings).
        let c = Colours::from_palette(&Palette::default());
        let hex = |c: Color32| format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
        assert_eq!(hex(c.accent), "#78DCE8", "caret");
        assert_eq!(hex(c.island_bg), "#2D2A2E", "editor background");
        assert_eq!(hex(c.group_bg), "#353236", "current-line band");
        assert_eq!(hex(c.accent_fill), "#38454A", "selection");
        assert_eq!(hex(c.hover_bg), "#3E3B3E", "matching-word box fill");
        assert_eq!(hex(c.text), "#FCFCFA", "text, current line number");
        assert_eq!(
            hex(c.text_dim),
            "#9F9E9E",
            "other line numbers, match outline"
        );
    }
}

#[cfg(test)]
mod scroll_bar_tests {
    use super::*;

    #[test]
    fn a_field_read_naming_a_project_function_is_coloured_as_one() {
        let c = theme::Colours::from_palette(&crate::settings::Palette::default());
        let member = highlight::NAMES
            .iter()
            .position(|n| *n == "variable.member");
        let functions: std::collections::HashSet<String> = ["Login".to_owned()].into();
        // `authController.Login`: Login is a method in the project.
        assert_eq!(span_colour(member, "Login", &functions, &c), c.function);
        // `s.listenAddr`: a field.
        assert_eq!(span_colour(member, "listenAddr", &functions, &c), c.text);
        // Other highlights don't look at the name.
        let string = highlight::NAMES.iter().position(|n| *n == "string");
        assert_eq!(span_colour(string, "Login", &functions, &c), c.pink);
    }

    #[test]
    fn scroll_bars_hide_until_scrolling_or_pointed_at() {
        let quiet = scroll_bars(false);
        assert_eq!(quiet.dormant_handle_opacity, 0.0);
        assert_eq!(
            quiet.active_handle_opacity, 0.0,
            "hovering the code shows nothing"
        );
        assert_eq!(quiet.active_background_opacity, 0.0);
        assert!(
            quiet.interact_handle_opacity > 0.0,
            "pointing at the bar shows it"
        );
        let scrolling = scroll_bars(true);
        assert!(scrolling.active_handle_opacity > 0.0, "scrolling shows it");
        assert!(scrolling.floating);
    }
}

#[cfg(test)]
mod ai_answers {
    use super::*;

    fn core(text: &str) -> EditorCore {
        EditorCore::new(text, Default::default())
    }

    #[test]
    fn moved_code_found_once_is_found() {
        let mut c = core("a\nX\nb\n");
        let v = c.buffer.version();
        c.replace_ranges(&[(0..0, "new\n".to_owned())], None);
        assert_eq!(find_again(&c, &(2..3), v, "X"), Some(6..7));
    }

    #[test]
    fn moved_code_found_twice_is_refused_not_guessed() {
        let mut c = core("a\nX\nb\nX\n");
        let v = c.buffer.version();
        c.replace_ranges(&[(0..0, "new\n".to_owned())], None);
        // The first copy is now where the second was.
        assert!(put_answer(&mut c, false, &(6..7), v, "X", "Y").is_err());
        assert_eq!(c.text(), "new\na\nX\nb\nX\n");
    }

    #[test]
    fn insert_below_goes_after_the_copy_it_was_sent() {
        let mut c = core("X\nb\nX\nc\n");
        let v = c.buffer.version();
        assert!(insert_below(&mut c, "X", &(4..5), v, "Y"));
        assert_eq!(c.text(), "X\nb\nX\nY\nc\n");
    }

    #[test]
    fn whole_line_selections_keep_their_line_break() {
        // "b\n" selected as a whole line.
        let mut c = core("a\nb\nc\n");
        let v = c.buffer.version();
        assert!(put_answer(&mut c, false, &(2..4), v, "b\n", "B").is_ok());
        assert_eq!(c.text(), "a\nB\nc\n");
        let mut c = core("a\nb\nc\n");
        let v = c.buffer.version();
        assert!(put_answer(&mut c, true, &(2..4), v, "b\n", "B").is_ok());
        assert_eq!(c.text(), "a\nb\nB\nc\n");
    }
}
