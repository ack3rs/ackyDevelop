//! The command palette (#9): one box for commands, files and lines.
//!
//! ⇧⌘P (or ⇧⌘A) opens it in command mode: the text starts with `>`.
//! ⇧⌘O opens it for files, ⌘E for those shown lately; ⇧⇧ (Search Everywhere) mixes commands and
//! files. The text's first character picks the mode at any time: `>`
//! commands, `:` a line in the current file, `@` its symbols, `#` the
//! project's (#70, from the #13 index); anything else searches files (and commands too in
//! Search Everywhere). `main.go:12` opens a file at a line.
//!
//! Commands come from the registry (`commands.rs`), with their menu,
//! shortcut and availability; disabled ones stay listed, dimmed, with the
//! reason. Recently run commands come first when nothing is typed.
//!
//! Settings are found by name too (#39): once something is typed, command
//! mode and Search Everywhere also list matching settings ("Interface
//! font", Appearance); picking one opens Settings on its pane and flashes
//! the row.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use egui::text::{LayoutJob, TextFormat};
use egui::{Id, Key, TextEdit};

use super::settings_window::Pane;
use crate::commands::{self, Cmd};
use crate::index::Symbol;
use crate::{fuzzy, theme, widgets};

/// Most rows shown.
const MAX_ROWS: usize = 50;

/// What opened the palette, which sets what plain text searches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Commands,
    Files,
    /// Files shown lately (⌘E, #64).
    Recent,
    Everything,
}

/// One row.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A command, and why it can't run now (if it can't).
    Command {
        cmd: Cmd,
        disabled: Option<&'static str>,
        positions: Vec<usize>,
    },
    /// A project file (relative path), and a line to go to (1-based).
    File {
        path: PathBuf,
        line: Option<usize>,
        positions: Vec<usize>,
    },
    /// Go to this line (1-based) in the current file.
    Line(usize),
    /// A symbol to go to (#70), and its file, unless it's the current one.
    Symbol {
        symbol: Symbol,
        file: Option<PathBuf>,
        positions: Vec<usize>,
    },
    /// A plugin (#40), listed with the commands.
    Plugin {
        row: crate::app::PluginRow,
        positions: Vec<usize>,
    },
    /// A setting, found by its label (#39).
    Setting {
        pane: Pane,
        label: &'static str,
        positions: Vec<usize>,
    },
    /// Nothing to pick: a hint ("Type a line number").
    Hint(String),
}

impl Item {
    fn enabled(&self) -> bool {
        match self {
            Item::Command { disabled, .. } => disabled.is_none(),
            Item::Plugin { row, .. } => row.reason.is_none(),
            Item::File { .. } | Item::Line(_) | Item::Symbol { .. } | Item::Setting { .. } => true,
            Item::Hint(_) => false,
        }
    }
}

/// What the user picked.
#[derive(Debug, PartialEq, Eq)]
pub enum PaletteAction {
    Run(Cmd),
    /// Open a file (absolute path), at a line (1-based) if given.
    OpenFile(PathBuf, Option<usize>),
    GoToLine(usize),
    /// Open Settings on `pane` and flash the row labelled `label` (#39).
    OpenSetting(Pane, &'static str),
    /// Run a plugin (#40).
    RunPlugin(crate::plugins::Id),
}

/// The project's files (relative paths), listed on a thread when the
/// palette opens.
enum Files {
    Ready(Vec<PathBuf>),
}

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub query: String,
    pub scope: Scope,
    /// Index of the highlighted row.
    pub selected: usize,
    focus_field: bool,
    /// What had keyboard focus before, to give it back on close.
    restore: Option<Id>,
    root: Option<PathBuf>,
    files: Option<Files>,
    /// The file listing in progress.
    pending: Option<Receiver<Vec<PathBuf>>>,
    /// The last `#` search, and the index version it's for: a big project
    /// takes too long to search on every frame.
    symbols: Option<(String, u64, Vec<Item>)>,
    /// ⇧⇧ detection.
    pub double_shift: DoubleTap,
}

/// What the app looks like, for building rows.
pub struct Context<'a> {
    pub state: &'a commands::State,
    /// Recently run command ids, newest first.
    pub recent: &'a [String],
    /// Files shown lately, newest first, without the current one; only
    /// filled in for [`Scope::Recent`].
    pub recent_files: &'a [PathBuf],
    /// The plugins (#40).
    pub plugins: &'a [crate::app::PluginRow],
    /// The project's symbols, and the file showing (#70).
    pub index: Option<&'a crate::index::Index>,
    pub file: Option<&'a Path>,
}

impl Palette {
    /// Open in `scope`. `root` is the project (None on Welcome: commands
    /// only).
    pub fn open(&mut self, ctx: &egui::Context, scope: Scope, root: Option<&Path>) {
        if !self.open {
            self.restore = ctx.memory(|m| m.focused());
        }
        self.open = true;
        self.scope = scope;
        self.query = match scope {
            Scope::Commands => ">".to_owned(),
            Scope::Files | Scope::Recent | Scope::Everything => String::new(),
        };
        self.selected = 0;
        self.symbols = None;
        self.focus_field = true;
        if self.root.as_deref() != root {
            self.root = root.map(Path::to_path_buf);
            self.files = None;
        }
        // List again on every open (files come and go); the old list
        // shows until the new one arrives.
        self.pending = root.map(|root| {
            let (tx, rx) = mpsc::channel();
            let root = root.to_path_buf();
            let wake = ctx.clone();
            std::thread::spawn(move || {
                let mut files: Vec<PathBuf> = crate::project_files::walk(&root)
                    .into_iter()
                    .filter_map(|(p, _)| p.strip_prefix(&root).ok().map(Path::to_path_buf))
                    .collect();
                files.sort();
                let _ = tx.send(files);
                wake.request_repaint();
            });
            rx
        });
    }

    /// Close, giving keyboard focus back to what had it.
    pub fn close(&mut self, ctx: &egui::Context) {
        self.open = false;
        if let Some(id) = self.restore.take() {
            ctx.memory_mut(|m| m.request_focus(id));
        }
    }

    fn poll_files(&mut self) {
        if let Some(rx) = &self.pending
            && let Ok(files) = rx.try_recv()
        {
            self.files = Some(Files::Ready(files));
            self.pending = None;
        }
    }

    pub fn files_loading(&self) -> bool {
        self.pending.is_some() && self.files.is_none()
    }

    /// The rows for the current text.
    pub fn items(&mut self, cx: &Context) -> Vec<Item> {
        self.poll_files();
        let text = self.query.trim_start();
        if let Some(rest) = text.strip_prefix('>') {
            return commands_matching(rest.trim(), cx);
        }
        if let Some(rest) = text.strip_prefix(':') {
            return match rest.trim().parse::<usize>() {
                _ if !cx.state.has_doc => vec![Item::Hint("Open a file to go to a line".into())],
                Ok(n) if n > 0 => vec![Item::Line(n)],
                _ => vec![Item::Hint("Type a line number".into())],
            };
        }
        if let Some(rest) = text.strip_prefix('@') {
            return file_symbols(rest.trim(), cx);
        }
        if let Some(rest) = text.strip_prefix('#') {
            let query = rest.trim();
            let version = cx.index.filter(|i| i.ready).map(|i| i.version);
            if let Some((q, v, items)) = &self.symbols
                && q == query
                && Some(*v) == version
            {
                return items.clone();
            }
            let items = project_symbols(query, self.root.as_deref(), cx);
            self.symbols = version.map(|v| (query.to_owned(), v, items.clone()));
            return items;
        }
        let files = match &self.files {
            Some(Files::Ready(f)) => f.as_slice(),
            _ => &[],
        };
        match self.scope {
            Scope::Commands if !cx.state.workspace => commands_matching(text, cx),
            Scope::Everything => {
                let mut scored: Vec<(i32, Item)> = scored_actions(text.trim(), cx);
                if cx.state.workspace {
                    scored.extend(scored_files(text, files));
                }
                // Nothing typed: recent commands, then the rest.
                scored.sort_by_key(|(s, _)| -*s);
                scored.into_iter().take(MAX_ROWS).map(|(_, i)| i).collect()
            }
            _ => {
                if !cx.state.workspace {
                    return vec![Item::Hint("Open a project to search its files".into())];
                }
                let recent = self.scope == Scope::Recent;
                if recent && cx.recent_files.is_empty() {
                    let none = "No other files opened in this project yet";
                    return vec![Item::Hint(none.into())];
                }
                let files = if recent { cx.recent_files } else { files };
                let mut scored = scored_files(text, files);
                scored.sort_by_key(|(s, _)| -*s);
                scored.into_iter().take(MAX_ROWS).map(|(_, i)| i).collect()
            }
        }
    }
}

/// Commands for `query`, best first; recent first when it's empty.
fn commands_matching(query: &str, cx: &Context) -> Vec<Item> {
    let mut scored = scored_actions(query, cx);
    scored.sort_by_key(|(s, _)| -*s);
    scored.into_iter().map(|(_, i)| i).collect()
}

/// Commands, plugins, and (once something is typed) settings.
fn scored_actions(query: &str, cx: &Context) -> Vec<(i32, Item)> {
    let mut out = scored_commands(query, cx);
    out.extend(scored_plugins(query, cx));
    out.extend(scored_settings(query));
    out
}

/// Plugins whose name matches; all of them (after the commands) when
/// nothing is typed.
fn scored_plugins(query: &str, cx: &Context) -> Vec<(i32, Item)> {
    cx.plugins
        .iter()
        .enumerate()
        .filter_map(|(order, row)| {
            let m = fuzzy::score(query, &row.label)?;
            let score = if query.is_empty() {
                -5_000 - order as i32
            } else {
                m.score - 6 - 4 * i32::from(row.reason.is_some())
            };
            Some((
                score,
                Item::Plugin {
                    row: row.clone(),
                    positions: m.positions,
                },
            ))
        })
        .collect()
}

/// Settings whose label (or help, more weakly) matches `query`. Nothing
/// when it's empty, so the plain command list stays short.
fn scored_settings(query: &str) -> Vec<(i32, Item)> {
    if query.is_empty() {
        return Vec::new();
    }
    super::settings_window::index()
        .iter()
        .filter_map(|e| {
            // The label wins; a match only in the help text counts less
            // and highlights nothing. Commands win close calls.
            if let Some(m) = fuzzy::score(query, e.label) {
                return Some((
                    m.score - 4,
                    Item::Setting {
                        pane: e.pane,
                        label: e.label,
                        positions: m.positions,
                    },
                ));
            }
            // Help text is long: only a plain run of the typed letters
            // counts (scattered letters would match almost anything).
            let want = query.to_lowercase();
            (want.chars().count() >= 3 && e.help.to_lowercase().contains(&want)).then(|| {
                (
                    -40,
                    Item::Setting {
                        pane: e.pane,
                        label: e.label,
                        positions: Vec::new(),
                    },
                )
            })
        })
        .collect()
}

fn scored_commands(query: &str, cx: &Context) -> Vec<(i32, Item)> {
    let mut out = Vec::new();
    for (order, c) in commands::COMMANDS.iter().enumerate() {
        let title = commands::palette_title(c.cmd);
        let Some(m) = fuzzy::score(query, &title) else {
            continue;
        };
        let disabled = commands::available(c.cmd, cx.state).err();
        let recent = cx.recent.iter().position(|id| id == c.id);
        let mut score = if query.is_empty() {
            // Registry order.
            -(order as i32)
        } else {
            m.score
        };
        if let Some(r) = recent {
            score += if query.is_empty() {
                10_000 - r as i32
            } else {
                12 - (r as i32).min(10)
            };
        }
        if disabled.is_some() && !query.is_empty() {
            score -= 8;
        }
        out.push((
            score,
            Item::Command {
                cmd: c.cmd,
                disabled,
                positions: m.positions,
            },
        ));
    }
    out
}

/// Score `shown`, whose name starts at byte `name`: a match in the name
/// beats one spread over what's before it.
fn score_name(query: &str, shown: &str, name: usize) -> Option<fuzzy::Match> {
    if let Some(mut m) = fuzzy::score(query, &shown[name..]) {
        if !query.trim().is_empty() {
            let before = shown[..name].chars().count();
            m.score += 40;
            m.positions.iter_mut().for_each(|p| *p += before);
        }
        return Some(m);
    }
    fuzzy::score(query, shown)
}

fn score_symbol(query: &str, symbol: &Symbol) -> Option<(String, fuzzy::Match)> {
    let title = symbol.title();
    let m = score_name(query, &title, title.len() - symbol.name.len())?;
    Some((title, m))
}

/// `@`: the current file's symbols, in file order until something is typed.
fn file_symbols(query: &str, cx: &Context) -> Vec<Item> {
    let (Some(index), Some(file)) = (cx.index, cx.file) else {
        return vec![Item::Hint("Open a file to go to its symbols".into())];
    };
    let symbols = index.in_file(file);
    if symbols.is_empty() {
        return vec![Item::Hint("No symbols in this file".into())];
    }
    let mut found: Vec<_> = symbols
        .into_iter()
        .filter_map(|s| Some((score_symbol(query, s)?.1, s)))
        .collect();
    found.sort_by_key(|(m, _)| -m.score);
    let item = |(m, s): (fuzzy::Match, &Symbol)| Item::Symbol {
        symbol: s.clone(),
        file: None,
        positions: m.positions,
    };
    found.into_iter().map(item).collect()
}

/// `#`: the project's symbols, best first, then by name and file.
fn project_symbols(query: &str, root: Option<&Path>, cx: &Context) -> Vec<Item> {
    let (Some(index), Some(root)) = (cx.index, root) else {
        return vec![Item::Hint("Open a project to search its symbols".into())];
    };
    if !index.ready && index.in_project(root).is_empty() {
        return vec![Item::Hint("Reading the project’s files…".into())];
    }
    let mut found: Vec<_> = index
        .in_project(root)
        .into_iter()
        .filter_map(|s| {
            let (title, m) = score_symbol(query, s)?;
            Some((-m.score, title.to_lowercase(), &s.path, s.line, m, s))
        })
        .collect();
    found.sort_by(|a, b| (a.0, &a.1, a.2, a.3).cmp(&(b.0, &b.1, b.2, b.3)));
    found.truncate(MAX_ROWS);
    found
        .into_iter()
        .map(|(.., m, s)| Item::Symbol {
            symbol: s.clone(),
            file: Some(s.path.strip_prefix(root).unwrap_or(&s.path).to_path_buf()),
            positions: m.positions,
        })
        .collect()
}

/// Split "main.go:12" into ("main.go", Some(12)).
fn path_and_line(text: &str) -> (&str, Option<usize>) {
    if let Some((path, line)) = text.rsplit_once(':')
        && let Ok(n) = line.trim().parse::<usize>()
    {
        return (path, Some(n.max(1)));
    }
    (text, None)
}

fn scored_files(text: &str, files: &[PathBuf]) -> Vec<(i32, Item)> {
    let (query, line) = path_and_line(text.trim());
    let mut out = Vec::new();
    for (order, path) in files.iter().enumerate() {
        let shown = path.to_string_lossy();
        let name_start = shown.rfind('/').map_or(0, |i| i + 1);
        let Some(mut m) = score_name(query, &shown, name_start) else {
            continue;
        };
        if query.is_empty() {
            m.score = -1_000 - order as i32;
        }
        out.push((
            m.score,
            Item::File {
                path: path.clone(),
                line,
                positions: m.positions,
            },
        ));
    }
    out
}

/// Detects ⇧⇧: Shift pressed and released twice, quickly, with nothing
/// else pressed or typed in between.
#[derive(Default)]
pub struct DoubleTap {
    down: bool,
    /// Nothing else happened while Shift was held.
    clean: bool,
    last_tap: Option<f64>,
}

/// Longest gap between the two taps, in seconds.
const DOUBLE_TAP: f64 = 0.4;

impl DoubleTap {
    /// Feed one frame: whether Shift is held, whether any other key, text
    /// or click arrived, and the time. True on the second tap.
    pub fn update(&mut self, shift: bool, other: bool, time: f64) -> bool {
        let mut fired = false;
        if shift && !self.down {
            self.clean = !other;
        } else if shift && other {
            self.clean = false;
        } else if !shift && self.down {
            if self.clean && !other {
                match self.last_tap {
                    Some(t) if time - t <= DOUBLE_TAP => {
                        fired = true;
                        self.last_tap = None;
                    }
                    _ => self.last_tap = Some(time),
                }
            } else {
                self.last_tap = None;
            }
        } else if other {
            self.last_tap = None;
        }
        self.down = shift;
        fired
    }
}

/// Draw the palette (if open) and handle its keys.
pub fn show(ctx: &egui::Context, p: &mut Palette, cx: &Context) -> Option<PaletteAction> {
    if !p.open {
        return None;
    }
    let c = theme::c();
    let items = p.items(cx);
    if p.selected >= items.len() {
        p.selected = items.len().saturating_sub(1);
    }
    let mut action = None;
    let mut close = false;
    let mut pick: Option<usize> = None;

    // Keys first: the field keeps focus, so ↑/↓/Enter/Esc come here.
    let (up, down, enter, esc) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
            i.consume_key(egui::Modifiers::NONE, Key::Enter),
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
        )
    });
    if down && !items.is_empty() {
        p.selected = (p.selected + 1) % items.len();
    }
    if up && !items.is_empty() {
        p.selected = (p.selected + items.len() - 1) % items.len();
    }
    if enter {
        pick = Some(p.selected);
    }
    if esc {
        close = true;
    }

    // Dimmed backdrop over everything (panels, modals); clicking it closes.
    // The box itself goes one layer up, so it is always on top of it.
    let screen = ctx.content_rect();
    let backdrop = egui::Area::new(Id::unique("palette_backdrop"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(90));
            response
        });
    if backdrop.inner.clicked() {
        close = true;
    }

    let width = 580.0_f32.min(screen.width() - 32.0);
    egui::Area::new(Id::unique("command_palette"))
        .order(egui::Order::Tooltip)
        .fixed_pos(egui::pos2(
            screen.center().x - width / 2.0,
            screen.top() + 64.0,
        ))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(c.island_bg)
                .stroke(egui::Stroke::new(1.0, c.hairline))
                .corner_radius(egui::CornerRadius::same(8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 24,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(80),
                })
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(width - 16.0);
                    let hint = match p.scope {
                        Scope::Commands => "Type a command",
                        Scope::Files => "Go to file (> commands, @ # symbols, : line)",
                        Scope::Recent => "Recent files",
                        Scope::Everything => "Search commands and files",
                    };
                    let field = ui.add(
                        TextEdit::singleline(&mut p.query)
                            .id_salt("palette_field")
                            .hint_text(hint)
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Body),
                    );
                    if field.changed() {
                        p.selected = 0;
                    }
                    if std::mem::take(&mut p.focus_field) {
                        field.request_focus();
                        // Cursor at the end, after the ">".
                        if let Some(mut state) = TextEdit::load_state(ui.ctx(), field.id) {
                            let end = egui::text::CCursor::new(p.query.chars().count());
                            state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::one(end)));
                            state.store(ui.ctx(), field.id);
                        }
                    }
                    ui.add_space(6.0);
                    if items.is_empty() {
                        let empty = if p.files_loading() {
                            "Listing files…"
                        } else {
                            "No matches"
                        };
                        ui.label(widgets::dim(empty));
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("palette_rows")
                        .max_height(380.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (i, item) in items.iter().enumerate() {
                                let selected = i == p.selected;
                                let row = row(ui, item, selected, &c);
                                if selected && (up || down) {
                                    row.scroll_to_me(None);
                                }
                                if row.clicked() {
                                    pick = Some(i);
                                }
                            }
                        });
                });
        });

    if let Some(i) = pick
        && let Some(item) = items.get(i)
    {
        // A disabled command or a hint: nothing happens.
        if item.enabled() {
            action = match item {
                Item::Command { cmd, .. } => Some(PaletteAction::Run(*cmd)),
                Item::File { path, line, .. } => p
                    .root
                    .as_ref()
                    .map(|root| PaletteAction::OpenFile(root.join(path), *line)),
                Item::Line(n) => Some(PaletteAction::GoToLine(*n)),
                Item::Symbol { symbol, .. } => Some(PaletteAction::OpenFile(
                    symbol.path.clone(),
                    Some(symbol.line + 1),
                )),
                Item::Setting { pane, label, .. } => Some(PaletteAction::OpenSetting(*pane, label)),
                Item::Plugin { row, .. } => Some(PaletteAction::RunPlugin(row.id.clone())),
                Item::Hint(_) => None,
            };
            close = true;
        }
    }
    if close {
        p.close(ctx);
    }
    action
}

/// One row: icon, title with matched letters bold, then the category or
/// folder and the shortcut (or why it's disabled) on the right.
fn row(ui: &mut egui::Ui, item: &Item, selected: bool, c: &theme::Colours) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let (title, positions, detail, right, enabled): (String, &[usize], String, String, bool) =
        match item {
            Item::Command {
                cmd,
                disabled,
                positions,
            } => {
                let shortcut = commands::get(*cmd)
                    .shortcut
                    .map(commands::shortcut_label)
                    .unwrap_or_default();
                (
                    commands::palette_title(*cmd).into_owned(),
                    positions,
                    commands::category(*cmd).to_owned(),
                    disabled.map_or(shortcut, str::to_owned),
                    disabled.is_none(),
                )
            }
            Item::File {
                path,
                line,
                positions,
            } => {
                let shown = path.to_string_lossy().into_owned();
                let right = line.map(|l| format!("line {l}")).unwrap_or_default();
                (shown, positions, String::new(), right, true)
            }
            Item::Line(n) => (
                format!("Go to line {n}"),
                &[],
                String::new(),
                String::new(),
                true,
            ),
            Item::Symbol {
                symbol,
                file,
                positions,
            } => (
                symbol.title(),
                positions,
                symbol.kind.label().to_owned(),
                match file {
                    Some(file) => file.display().to_string(),
                    None => format!("line {}", symbol.line + 1),
                },
                true,
            ),
            Item::Plugin { row, positions } => (
                row.label.clone(),
                positions,
                if row.project {
                    "Plugin · project"
                } else {
                    "Plugin"
                }
                .to_owned(),
                row.reason.clone().unwrap_or_else(|| {
                    if row.shortcut.is_empty() {
                        String::new()
                    } else {
                        commands::shortcut_label(&row.shortcut)
                    }
                }),
                row.reason.is_none(),
            ),
            Item::Setting {
                pane,
                label,
                positions,
            } => (
                (*label).to_owned(),
                positions,
                format!("Settings › {}", pane.title()),
                String::new(),
                true,
            ),
            Item::Hint(text) => (text.clone(), &[], String::new(), String::new(), false),
        };
    let text_colour = if enabled { c.text } else { c.text_dim };
    let mut job = LayoutJob::default();
    let plain = TextFormat::simple(font.clone(), text_colour);
    let mut strong = plain.clone();
    strong.color = if enabled { c.accent } else { c.text_dim };
    strong.underline = egui::Stroke::new(1.0, strong.color);
    for (i, ch) in title.chars().enumerate() {
        let format = if positions.contains(&i) {
            strong.clone()
        } else {
            plain.clone()
        };
        job.append(&ch.to_string(), 0.0, format);
    }
    if !detail.is_empty() {
        job.append(
            &format!("   {detail}"),
            0.0,
            TextFormat::simple(font.clone(), c.text_dim),
        );
    }
    let height = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    // For VoiceOver (and tests): the title, and why it's disabled.
    let label = match item {
        Item::Setting { pane, .. } => format!("Open Settings › {} › {title}", pane.title()),
        Item::Plugin { .. } => format!("Run plugin {title}"),
        Item::Symbol { .. } => format!("{title}, {detail}, {right}"),
        _ if enabled || right.is_empty() => title.clone(),
        _ => format!("{title} ({right})"),
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label.clone()));
    if selected || response.hovered() {
        let fill = if selected { c.accent_fill } else { c.hover_bg };
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(4), fill);
    }
    let icon = match item {
        Item::Command { .. } => egui_phosphor::regular::TERMINAL_WINDOW,
        Item::File { path, .. } => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            crate::file_icons::paint(
                ui.painter(),
                egui::pos2(rect.left() + 14.0, rect.center().y),
                13.0,
                crate::file_icons::for_file(&name),
            );
            ""
        }
        Item::Line(_) => egui_phosphor::regular::ARROW_DOWN_RIGHT,
        Item::Symbol { symbol, .. } => symbol.kind.icon(),
        Item::Setting { .. } => egui_phosphor::regular::GEAR,
        Item::Plugin { .. } => egui_phosphor::regular::PUZZLE_PIECE,
        Item::Hint(_) => egui_phosphor::regular::INFO,
    };
    if !icon.is_empty() {
        ui.painter().text(
            egui::pos2(rect.left() + 14.0, rect.center().y),
            egui::Align2::CENTER_CENTER,
            icon,
            font.clone(),
            c.text_dim,
        );
    }
    let galley = ui.painter().layout_job(job);
    let text_pos = egui::pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_pos, galley, text_colour);
    if !right.is_empty() {
        ui.painter().text(
            egui::pos2(rect.right() - 8.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            right,
            font,
            if enabled { c.text_dim } else { c.orange },
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(workspace: bool, has_doc: bool) -> commands::State {
        commands::State {
            workspace,
            has_doc,
            ..Default::default()
        }
    }

    fn titles(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                Item::Command { cmd, .. } => commands::palette_title(*cmd).into_owned(),
                Item::File { path, .. } => path.to_string_lossy().into_owned(),
                Item::Line(n) => format!(":{n}"),
                Item::Symbol { symbol, .. } => symbol.title(),
                Item::Setting { pane, label, .. } => format!("{} › {label}", pane.title()),
                Item::Plugin { row, .. } => format!("Plugin: {}", row.label),
                Item::Hint(h) => h.clone(),
            })
            .collect()
    }

    #[test]
    fn commands_by_fuzzy_title_once_each() {
        let st = state(true, true);
        let cx = Context {
            state: &st,
            recent: &[],
            recent_files: &[],
            plugins: &[],
            index: None,
            file: None,
        };
        let mut p = Palette {
            query: ">svall".into(),
            ..Default::default()
        };
        assert_eq!(titles(&p.items(&cx))[0], "Save All");
        p.query = ">tgterm".into();
        assert_eq!(titles(&p.items(&cx)), ["Toggle Terminal"]);
        p.query = ">".into();
        let all = p.items(&cx);
        assert_eq!(all.len(), commands::COMMANDS.len(), "each command once");
    }

    #[test]
    fn recent_commands_come_first_and_unknown_ids_are_ignored() {
        let st = state(true, true);
        let recent = ["go.no_longer_exists".to_owned(), "view.terminal".to_owned()];
        let cx = Context {
            state: &st,
            recent: &recent,
            recent_files: &[],
            plugins: &[],
            index: None,
            file: None,
        };
        let mut p = Palette {
            query: ">".into(),
            ..Default::default()
        };
        assert_eq!(titles(&p.items(&cx))[0], "Toggle Terminal");
    }

    #[test]
    fn symbols_in_the_file_and_the_project() {
        let st = state(true, true);
        let mut index = crate::index::Index::default();
        let store = Path::new("/p/store.go");
        index.set_buffer(store, 1, || {
            "package p\n\nfunc zebra() {}\n\nfunc (s *Store) Get() {}\n\nfunc budget() {}\n".into()
        });
        index.set_buffer(Path::new("/p/web/getter.go"), 1, || {
            "package web\n\nfunc Render() {}\n\nfunc Budget() {}\n".into()
        });
        let mut cx = Context {
            state: &st,
            recent: &[],
            recent_files: &[],
            plugins: &[],
            index: Some(&index),
            file: Some(store),
        };
        let mut p = Palette {
            root: Some("/p".into()),
            ..Default::default()
        };
        let mut ask = |query: &str, cx: &Context| {
            p.query = query.into();
            p.items(cx)
        };
        // File order until something is typed, then the best first.
        assert_eq!(titles(&ask("@", &cx)), ["zebra", "Store.Get", "budget"]);
        assert_eq!(titles(&ask("@ get", &cx)), ["Store.Get", "budget"]);
        assert!(ask("@nothing", &cx).is_empty());
        // The project's: by name, then file, whatever order it was read in.
        assert_eq!(
            titles(&ask("#", &cx)),
            ["budget", "Budget", "Render", "Store.Get", "zebra"]
        );
        let found = ask("#render", &cx);
        let Item::Symbol { symbol, file, .. } = &found[0] else {
            panic!("{found:?}");
        };
        assert_eq!((symbol.kind.label(), symbol.line), ("function", 2));
        assert_eq!(file.as_deref(), Some(Path::new("web/getter.go")));
        // Edits show up in a search already on screen.
        let mut edited = crate::index::Index::default();
        edited.apply(Default::default());
        for (version, name) in [(1, "Old"), (2, "New")] {
            edited.set_buffer(store, version, || {
                format!("package p\nfunc {name}() {{}}\n")
            });
            let cx = Context {
                index: Some(&edited),
                ..cx
            };
            assert_eq!(titles(&ask("#", &cx)), [name]);
            assert_eq!(titles(&ask("#", &cx)), [name], "and again, kept");
        }
        // Why there's nothing to list.
        let hint = |items: Vec<Item>| match items.as_slice() {
            [Item::Hint(h)] => h.clone(),
            other => panic!("{other:?}"),
        };
        cx.file = Some(Path::new("/p/notes.txt"));
        assert_eq!(hint(ask("@", &cx)), "No symbols in this file");
        cx.file = None;
        assert_eq!(hint(ask("@", &cx)), "Open a file to go to its symbols");
        cx.index = None;
        assert_eq!(hint(ask("#", &cx)), "Open a project to search its symbols");
        let empty = crate::index::Index::default();
        cx.index = Some(&empty);
        assert_eq!(hint(ask("#", &cx)), "Reading the project’s files…");
    }

    #[test]
    fn settings_are_found_by_name_once_something_is_typed() {
        let st = state(true, true);
        let cx = Context {
            state: &st,
            recent: &[],
            recent_files: &[],
            plugins: &[],
            index: None,
            file: None,
        };
        let mut p = Palette {
            query: ">interface font".into(),
            ..Default::default()
        };
        let items = p.items(&cx);
        assert!(
            matches!(
                &items[0],
                Item::Setting {
                    pane: Pane::Appearance,
                    label: "Interface font",
                    ..
                }
            ),
            "{:?}",
            titles(&items)
        );
        assert_eq!(titles(&items)[0], "Appearance › Interface font");
        assert!(items[0].enabled());
        // Search Everywhere finds them too; plain file search doesn't.
        p.scope = Scope::Everything;
        p.query = "wrap long".into();
        assert!(titles(&p.items(&cx)).contains(&"Editor › Wrap long lines".to_owned()));
        p.scope = Scope::Files;
        assert!(!titles(&p.items(&cx)).iter().any(|t| t.contains('›')));
        // Nothing typed: just the commands.
        p.scope = Scope::Commands;
        p.query = ">".into();
        assert!(
            !p.items(&cx)
                .iter()
                .any(|i| matches!(i, Item::Setting { .. }))
        );
        // A command beats a setting for its own name.
        p.query = ">toggle terminal".into();
        assert!(matches!(&p.items(&cx)[0], Item::Command { .. }));
        // The help text finds a setting when its label doesn't: tabs and
        // gofmt.
        p.query = ">gofmt".into();
        assert!(titles(&p.items(&cx)).contains(&"Editor › Insert spaces for tabs".to_owned()));
    }

    #[test]
    fn disabled_commands_say_why() {
        let st = state(false, false);
        let cx = Context {
            state: &st,
            recent: &[],
            recent_files: &[],
            plugins: &[],
            index: None,
            file: None,
        };
        let mut p = Palette {
            query: ">save".into(),
            ..Default::default()
        };
        let items = p.items(&cx);
        let Item::Command { cmd, disabled, .. } = &items[0] else {
            panic!("{items:?}")
        };
        assert_eq!(*cmd, Cmd::Save);
        assert_eq!(*disabled, Some("No file open"));
        assert!(!items[0].enabled());
    }

    #[test]
    fn prefixes_pick_the_mode() {
        let st = state(true, true);
        let cx = Context {
            state: &st,
            recent: &[],
            recent_files: &[],
            plugins: &[],
            index: None,
            file: None,
        };
        let mut p = Palette {
            query: ":42".into(),
            scope: Scope::Files,
            files: Some(Files::Ready(vec![
                "main.go".into(),
                "internal/http/server.go".into(),
            ])),
            ..Default::default()
        };
        assert_eq!(p.items(&cx), [Item::Line(42)]);
        p.query = "@Handle".into();
        assert!(matches!(&p.items(&cx)[0], Item::Hint(_)));
        p.query = "srv:12".into();
        let items = p.items(&cx);
        assert_eq!(titles(&items), ["internal/http/server.go"]);
        assert!(matches!(&items[0], Item::File { line: Some(12), .. }));
        p.query = String::new();
        assert_eq!(titles(&p.items(&cx)).len(), 2, "every file when empty");
        p.scope = Scope::Everything;
        p.query = "main".into();
        let both = titles(&p.items(&cx));
        assert!(both.contains(&"main.go".to_owned()));
    }

    #[test]
    fn double_shift_needs_two_clean_quick_taps() {
        let mut t = DoubleTap::default();
        let tap = |t: &mut DoubleTap, at: f64| {
            let a = t.update(true, false, at);
            let b = t.update(false, false, at + 0.05);
            a || b
        };
        assert!(!tap(&mut t, 0.0));
        assert!(tap(&mut t, 0.2), "second quick tap fires");
        assert!(!tap(&mut t, 0.3), "and resets");
        // Too slow.
        let mut t = DoubleTap::default();
        assert!(!tap(&mut t, 0.0));
        assert!(!tap(&mut t, 1.0));
        // Shift used for a capital letter doesn't count.
        let mut t = DoubleTap::default();
        t.update(true, false, 0.0);
        t.update(true, true, 0.02); // typed "A"
        t.update(false, false, 0.05);
        assert!(!tap(&mut t, 0.1));
    }
}
