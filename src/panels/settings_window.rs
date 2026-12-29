//! The Settings window, styled after macOS System Settings: a search field
//! and coloured category list on the left, grouped rounded sections of
//! "label left, control right" rows on the right. Changes apply live; the
//! app saves them (see `app.rs`).

use egui::{
    Align, Color32, Frame, Key, KeyboardShortcut, Layout, Margin, Modifiers, RichText, Sense, Ui,
    ViewportBuilder, ViewportCommand, ViewportId, vec2,
};
use egui_phosphor::regular as icon;

use crate::design;
use crate::settings::{BUNDLED_FONT, DEFAULT_THEME, Palette, Settings, Theme};
use crate::theme;
use crate::widgets;

mod ai_profiles;
pub mod ai_prompts;
mod appearance;
mod github;
mod suggestions;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Appearance,
    Editor,
    Terminal,
    Languages,
    AiProfiles,
    Suggestions,
    AiPrompts,
    Mcp,
    Plugins,
    VersionControl,
    GitHub,
    About,
}

impl Pane {
    pub const ALL: [Self; 12] = [
        Self::Appearance,
        Self::Editor,
        Self::Terminal,
        Self::Languages,
        Self::AiProfiles,
        Self::Suggestions,
        Self::AiPrompts,
        Self::Mcp,
        Self::Plugins,
        Self::VersionControl,
        Self::GitHub,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Editor => "Editor",
            Self::Terminal => "Terminal",
            Self::Languages => "Go, HTML & HTMX",
            Self::VersionControl => "Version Control",
            Self::AiProfiles => "AI Profiles",
            Self::Suggestions => "Code Suggestions",
            Self::AiPrompts => "AI Prompts",
            Self::Mcp => "MCP Server",
            Self::Plugins => "Plugins",
            Self::GitHub => "GitHub",
            Self::About => "About",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Appearance => icon::PALETTE,
            Self::Editor => icon::CODE,
            Self::Terminal => icon::TERMINAL_WINDOW,
            Self::Languages => icon::BRACKETS_CURLY,
            Self::VersionControl => icon::GIT_BRANCH,
            Self::AiProfiles => icon::CPU,
            Self::Suggestions => icon::CODE,
            Self::AiPrompts => icon::SPARKLE,
            Self::Mcp => icon::PLUGS_CONNECTED,
            Self::Plugins => icon::PUZZLE_PIECE,
            Self::GitHub => icon::GITHUB_LOGO,
            Self::About => icon::INFO,
        }
    }

    fn colour(self) -> Color32 {
        let c = theme::c();
        match self {
            Self::Appearance => c.purple,
            Self::Editor => c.cyan,
            Self::Terminal => c.green,
            Self::Languages => c.orange,
            Self::VersionControl => c.pink,
            Self::AiProfiles => c.yellow,
            Self::Suggestions => c.cyan,
            Self::AiPrompts => c.function,
            Self::Mcp => c.green,
            Self::Plugins => c.orange,
            Self::GitHub => c.text,
            Self::About => c.text_dim,
        }
    }
}

pub struct SettingsUi {
    pub open: bool,
    /// The prompt shown on Settings › AI Prompts (#29).
    ai_selected: usize,
    /// What's typed in AI Prompts' search.
    ai_query: String,
    /// The file in front of you, for AI Prompts' "Sent for" line.
    pub ai_preview: Option<ai_prompts::Preview>,
    /// What `ai_preview` was made from, so it's made again only on a change.
    pub ai_preview_key: Option<ai_prompts::PreviewKey>,
    /// The "Sent for" line last worked out.
    ai_sent: Option<(u64, crate::ai_prompts::Prompt, String)>,
    suggest: suggestions::State,
    /// The profile shown on Settings › AI Profiles.
    profile_selected: usize,
    /// That profile's model list and "Send your code to …?".
    profile_suggest: suggestions::State,
    pub notices: super::notices::Notices,
    /// Frames drawn since opening; a new window needs a few to appear.
    frames: u8,
    pane: Pane,
    search: String,
    /// The Settings window has keyboard focus (menu commands such as Close
    /// and Paste then act on it, not on the main window).
    pub focused: bool,
    /// Edit events from the menu bar (Copy, Paste…) for its text fields.
    pub inject: Vec<egui::Event>,
    /// The new name while renaming the chosen theme.
    rename: Option<String>,
    rename_focus: bool,
    /// Why the last rename didn't happen.
    rename_error: Option<String>,
    colour_undo: Option<(String, Palette)>,
    /// What the app should do for the window (it owns the editor and the
    /// settings file).
    pub requests: Vec<Request>,
    /// The MCP server (#34): where HTTP is, or why it isn't. None when off.
    pub mcp: Option<Result<std::net::SocketAddr, String>>,
    /// The focused window's project, by name, for the URL (#28).
    pub mcp_project: Option<String>,
    /// Settings › Plugins: the Plugin Editor (#12).
    pub plugin_page: super::plugin_editor::PluginEditor,
    /// The project's plugins on that page, from the window last in front.
    pub plugin_project: Option<super::plugin_settings::ProjectPlugins>,
    show_token: bool,
    /// Settings › GitHub: whether gh is there and signed in.
    gh: github::CliCheck,
    /// The app icon, once About has been shown.
    logo: Option<egui::TextureHandle>,
    /// A row the palette sent us to (#39): scrolled into view once, then
    /// flashed.
    highlight: Option<Highlight>,
}

/// The row being shown off.
struct Highlight {
    label: &'static str,
    /// egui time of the first frame it was drawn.
    since: Option<f64>,
    scrolled: bool,
}

/// How long the flash lasts, in seconds.
const FLASH_SECS: f64 = 1.6;

impl SettingsUi {
    /// Discard transient edits when the source file has been replaced.
    pub fn theme_reloaded(&mut self) {
        self.rename = None;
        self.rename_focus = false;
        self.rename_error = None;
        self.colour_undo = None;
    }

    /// Show `pane`.
    pub fn show_pane(&mut self, pane: Pane) {
        self.pane = pane;
        self.search.clear();
    }

    /// Show `pane` and flash the row labelled `label` (from the command
    /// palette, #39).
    pub fn reveal(&mut self, pane: Pane, label: &'static str) {
        self.pane = pane;
        self.search.clear();
        self.highlight = Some(Highlight {
            label,
            since: None,
            scrolled: false,
        });
    }
}

impl SettingsUi {
    /// The page shown.
    pub fn pane(&self) -> Pane {
        self.pane
    }
}

#[cfg(test)]
impl SettingsUi {
    /// The row still flashing, if any.
    pub fn highlighted(&self) -> Option<&'static str> {
        self.highlight.as_ref().map(|h| h.label)
    }
}

/// One setting, for finding it by name (the command palette, #39).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub pane: Pane,
    pub label: &'static str,
    pub help: &'static str,
}

/// Every setting's pane, label and help, without drawing anything.
pub fn index() -> &'static [Entry] {
    static INDEX: std::sync::OnceLock<Vec<Entry>> = std::sync::OnceLock::new();
    INDEX.get_or_init(|| {
        let mut settings = Settings::default();
        let mut suggest = suggestions::State::default();
        let rows = |groups: Vec<Group>| {
            groups
                .into_iter()
                .flat_map(|g| {
                    let pane = g.pane;
                    g.rows.into_iter().map(move |r| Entry {
                        pane,
                        label: r.label,
                        help: r.help,
                    })
                })
                .collect::<Vec<_>>()
        };
        let mut entries = rows(groups(&mut settings, &mut suggest));
        // Every provider's rows, so "API key" is found whichever is chosen.
        for kind in crate::settings::ProviderKind::ALL {
            let mut s = crate::settings::Suggestions {
                provider: Some(kind),
                ..Default::default()
            };
            let mut usage = Default::default();
            let mut acceptance = Default::default();
            for e in rows(suggestions::groups(
                &mut s,
                &mut usage,
                &mut acceptance,
                &mut suggest,
            )) {
                if !entries
                    .iter()
                    .any(|x| x.pane == e.pane && x.label == e.label)
                {
                    entries.push(e);
                }
            }
        }
        entries.extend(ai_prompts::ENTRIES);
        entries
    })
}

/// Asks from the Settings window to the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Open settings.toml in an editor tab.
    EditFile,
    /// Read settings.toml again.
    Reload,
    /// Approve the project's plugin file as it is (#40).
    ApprovePlugins,
    /// Choose a file of plugins to add to yours.
    ImportPlugins,
    /// Open a web page.
    OpenUrl(&'static str),
}

impl Default for SettingsUi {
    fn default() -> Self {
        Self {
            open: false,
            suggest: suggestions::State::default(),
            profile_selected: 0,
            profile_suggest: suggestions::State::default(),
            notices: Default::default(),
            frames: 0,
            pane: Pane::Appearance,
            search: String::new(),
            focused: false,
            inject: Vec::new(),
            rename: None,
            rename_focus: false,
            rename_error: None,
            colour_undo: None,
            requests: Vec::new(),
            mcp: None,
            show_token: false,
            gh: github::CliCheck::default(),
            mcp_project: None,
            plugin_page: Default::default(),
            plugin_project: None,
            logo: None,
            highlight: None,
            ai_selected: 0,
            ai_query: String::new(),
            ai_preview: None,
            ai_preview_key: None,
            ai_sent: None,
        }
    }
}

pub fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of("settings")
}

const CLOSE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::W);

/// Show the window while `state.open`. Call every frame from the main window.
pub fn show(ctx: &egui::Context, state: &mut SettingsUi, settings: &mut Settings) {
    if !state.open {
        state.frames = 0;
        state.focused = false;
        state.inject.clear();
        state.rename = None;
        state.rename_error = None;
        return;
    }
    // Start reading the installed fonts for the font dropdowns.
    let _ = crate::fonts::monospace_families();
    // This window is drawn as part of the main window's frame, which only
    // runs on input. Keep it running until the new window has painted.
    if state.frames < 3 {
        state.frames += 1;
        ctx.request_repaint();
        // Bring it in front of the main window once it exists.
        if state.frames == 2 {
            ctx.send_viewport_cmd_to(viewport_id(), ViewportCommand::Focus);
        }
    }
    let builder = ViewportBuilder::default()
        .with_title("Settings")
        .with_inner_size([design::SETTINGS_WIDTH, design::SETTINGS_HEIGHT])
        .with_min_inner_size([design::SETTINGS_WIDTH, 420.0])
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
        .with_icon(crate::icon::window_icon());

    ctx.show_viewport_immediate(viewport_id(), builder, |ui, _class| {
        let inject = std::mem::take(&mut state.inject);
        ui.ctx().input_mut(|i| {
            state.focused = i.viewport().focused.unwrap_or(false);
            i.events.extend(inject);
        });
        // While a shortcut is being recorded, Esc and ⌘W are its keys.
        let recording = widgets::recording_shortcut(ui.ctx());
        // Esc in the Plugin Editor's pattern field drops what's typed
        // there, not Settings.
        let popup_open = egui::Popup::is_any_open(ui.ctx()) || state.plugin_page.typing_pattern();
        let editing_name = state.rename.is_some()
            && state.pane == Pane::Appearance
            && state.search.trim().is_empty();
        let closing = ui.ctx().input_mut(|i| {
            i.viewport().close_requested()
                || (!recording
                    && ((!editing_name
                        && !popup_open
                        && i.consume_key(Modifiers::NONE, Key::Escape))
                        || i.consume_shortcut(&CLOSE)))
        });
        if closing {
            state.open = false;
            state.focused = false;
            return;
        }

        egui::Panel::left("settings_sidebar")
            .exact_size(design::SETTINGS_SIDEBAR)
            .resizable(false)
            .show_separator_line(false)
            .frame(theme::chrome().inner_margin(Margin {
                left: 10,
                right: 10,
                top: 44,
                bottom: 10,
            }))
            .show(ui, |ui| sidebar(ui, state));

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::c().island_bg)
                    .inner_margin(Margin::symmetric(design::PAGE_MARGIN as i8, 10)),
            )
            .show(ui, |ui| content(ui, state, settings));
    });
}

fn sidebar(ui: &mut Ui, state: &mut SettingsUi) {
    let width = ui.available_width() - 16.0;
    widgets::search_field(ui, &mut state.search, "Search", width);
    ui.add_space(12.0);

    let searching = !state.search.trim().is_empty();
    for pane in Pane::ALL {
        let selected = !searching && state.pane == pane;
        if widgets::nav_row(ui, pane.icon(), pane.colour(), pane.title(), selected).clicked() {
            state.pane = pane;
            state.search.clear();
        }
    }
}

fn content(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings) {
    let query = state.search.trim().to_lowercase();
    let searching = !query.is_empty();

    // Header row: the pane title. Empty space here drags the window.
    let (rect, drag) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::drag());
    crate::window_drag::drag_window(ui, &drag);
    let title = if searching {
        format!("Settings › “{}”", state.search.trim())
    } else {
        format!("Settings › {}", state.pane.title())
    };
    let font = egui::TextStyle::Heading.resolve(ui.style());
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        title,
        font,
        theme::c().text,
    );
    if !searching && state.pane == Pane::AiPrompts {
        let builder = egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center));
        ui.scope_builder(builder, |ui| ai_prompts::new_prompt(ui, state, settings));
    }
    if !searching && state.pane == Pane::AiProfiles {
        let builder = egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center));
        ui.scope_builder(builder, |ui| ai_profiles::new_profile(ui, state, settings));
    }
    ui.add_space(design::TITLE_GAP - ui.spacing().item_spacing.y);

    // The Plugin Editor (#12) has its own list and scrolling: it fills
    // what's left.
    if !searching && state.pane == Pane::Plugins {
        super::plugin_settings::page(
            ui,
            &mut state.plugin_page,
            settings,
            &mut state.plugin_project,
            &mut state.requests,
        );
        return;
    }

    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            if !searching && state.pane == Pane::Appearance {
                appearance::page(ui, state, settings);
                return;
            }
            if !searching && state.pane == Pane::AiPrompts {
                ai_prompts::page(ui, state, settings);
                return;
            }
            if !searching && state.pane == Pane::AiProfiles {
                ai_profiles::page(ui, state, settings);
                return;
            }
            // Drawn to the Code Suggestions boards (#20).
            if !searching && state.pane == Pane::Suggestions {
                suggestions::page(ui, state, settings);
                return;
            }
            if !searching && state.pane == Pane::GitHub {
                github::page(ui, state, settings);
                return;
            }
            if !searching && state.pane == Pane::About {
                about_header(ui, state);
            }
            let mut shown = 0;
            let mut last_pane = None;
            for mut group in groups(settings, &mut state.suggest) {
                if searching {
                    group.rows.retain(|r| r.matches(&query));
                } else if group.pane != state.pane {
                    continue;
                }
                if group.rows.is_empty() {
                    continue;
                }
                if searching && last_pane != Some(group.pane) {
                    ui.label(widgets::dim(group.pane.title()).small());
                    ui.add_space(2.0);
                    last_pane = Some(group.pane);
                }
                shown += group.rows.len();
                draw_group(ui, group, &mut state.highlight);
            }
            if !searching && state.pane == Pane::Mcp {
                mcp_connect(ui, state, &mut settings.mcp);
            }
            if !searching && state.pane == Pane::About {
                acknowledgements(ui, &mut state.requests);
            }
            if searching && shown == 0 {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| ui.label(widgets::dim("No settings match.")));
            }
        });
    suggestions::after(ui.ctx(), &mut state.suggest, &mut settings.suggestions);
    if let Some(error) = state.suggest.models.error.take()
        && settings.suggestions.enabled
    {
        state
            .notices
            .error_as(crate::activity::Kind::Ai, "Code suggestions", error);
    }
}

/// One setting, with optional help under it.
struct Row<'a> {
    label: &'static str,
    help: &'static str,
    control: Control<'a>,
}

enum Control<'a> {
    /// A tick box, which has the label beside it.
    Check(&'a mut bool),
    /// A tick box that's greyed out unless the bool is true.
    CheckWhen(&'a mut bool, bool),
    /// Anything else, after the label.
    Other(Box<dyn FnOnce(&mut Ui) + 'a>),
    Colour(&'a mut Color32, Color32),
    /// A line across the group, without a label: where code goes.
    Banner(String),
    /// Too wide to sit beside the words: drawn across the card under them.
    Below(Box<dyn FnOnce(&mut Ui) + 'a>),
}

impl Row<'_> {
    fn matches(&self, query: &str) -> bool {
        self.label.to_lowercase().contains(query)
            || self.help.to_lowercase().contains(query)
            || (self.label == "Panel font" && "panel font size".contains(query))
    }
}

fn row<'a>(label: &'static str, help: &'static str, control: impl FnOnce(&mut Ui) + 'a) -> Row<'a> {
    Row {
        label,
        help,
        control: Control::Other(Box::new(control)),
    }
}

fn check<'a>(label: &'static str, help: &'static str, on: &'a mut bool) -> Row<'a> {
    Row {
        label,
        help,
        control: Control::Check(on),
    }
}

/// A setting whose content goes under its words, across the card.
fn row_below<'a>(
    label: &'static str,
    help: &'static str,
    content: impl FnOnce(&mut Ui) + 'a,
) -> Row<'a> {
    Row {
        label,
        help,
        control: Control::Below(Box::new(content)),
    }
}

/// A tick box under another setting, usable only while that one is on.
fn check_when<'a>(
    label: &'static str,
    help: &'static str,
    on: &'a mut bool,
    enabled: bool,
) -> Row<'a> {
    Row {
        label,
        help,
        control: Control::CheckWhen(on, enabled),
    }
}

struct Group<'a> {
    pane: Pane,
    title: Option<&'static str>,
    rows: Vec<Row<'a>>,
}

/// A group as a card, as Settings › GitHub was drawn: each row's name and
/// help on the left, its control flush right, a hairline between rows, and
/// settings that need another one on set in under it.
fn draw_group(ui: &mut Ui, group: Group, highlight: &mut Option<Highlight>) {
    use suggestions::{Rows, caption, card, flush_right, help_rich, measured, toggle};
    if group.pane == Pane::Appearance {
        appearance::search_group(ui, group, highlight);
        return;
    }
    match group.title {
        Some(title) => caption(ui, &title.to_uppercase()),
        // Space from whatever is above, unless this is the first thing.
        None if ui.min_rect().height() > 1.0 => ui.add_space(SECTION_SPACE),
        None => {}
    }
    let pane = group.pane.title();
    card(ui, false, |ui| {
        let mut rows = Rows::new(highlight);
        for row in group.rows {
            let label = row.label;
            let help = help_rich(row.help);
            rows.indent(0.0);
            match row.control {
                Control::Check(on) => {
                    rows.row(ui, label, help, TOGGLE_WIDTH, |ui| {
                        toggle(ui, on, label);
                    });
                }
                Control::CheckWhen(on, enabled) => {
                    rows.indent(github::SUB_INDENT);
                    ui.add_enabled_ui(enabled, |ui| {
                        rows.row(ui, label, help, TOGGLE_WIDTH, |ui| {
                            toggle(ui, on, label);
                        });
                    });
                }
                Control::Other(add) => {
                    let id = egui::Id::unique(("settings_control", pane, label));
                    let most = (ui.available_width() * 0.55).max(TOGGLE_WIDTH);
                    let width = measured(ui, id, 220.0).clamp(TOGGLE_WIDTH, most);
                    rows.row(ui, label, help, width, |ui| {
                        flush_right(ui, id, |ui| {
                            widgets::outlined(ui);
                            suggestions::field_style(ui);
                            add(ui);
                        });
                    });
                }
                Control::Colour(colour, default) => {
                    rows.row(ui, label, help, 120.0, |ui| {
                        ui.label(widgets::dim(appearance::hex(*colour)));
                        appearance::swatch(ui, label, colour, default);
                    });
                }
                Control::Below(add) => {
                    rows.block(ui, label, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new(label)
                                    .font(suggestions::text_font(suggestions::LABEL_SIZE))
                                    .color(theme::c().text),
                            )
                            .selectable(false),
                        );
                        suggestions::help_text(ui, help);
                        ui.add_space(6.0);
                        add(ui);
                    });
                }
                Control::Banner(text) => {
                    rows.block(ui, label, |ui| {
                        let c = theme::c();
                        Frame::new()
                            .fill(c.orange.gamma_multiply(0.12))
                            .corner_radius(6)
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(icon::CLOUD).color(c.orange));
                                    ui.label(RichText::new(text).color(c.orange));
                                });
                            });
                    });
                }
            }
        }
    });
}

/// The switch column of a card row.
const TOGGLE_WIDTH: f32 = 40.0;
/// Between cards with no caption over them.
const SECTION_SPACE: f32 = 18.0;

fn flash_row(
    ui: &mut Ui,
    label: &str,
    highlight: &mut Option<Highlight>,
    draw: impl FnOnce(&mut Ui),
) {
    let flash = highlight.as_ref().is_some_and(|h| h.label == label);
    let backdrop = flash.then(|| ui.painter().add(egui::Shape::Noop));
    let drawn = ui.vertical(draw);
    if let (Some(shape), Some(h)) = (backdrop, highlight.as_mut()) {
        let now = ui.input(|i| i.time);
        let since = *h.since.get_or_insert(now);
        if !h.scrolled {
            h.scrolled = true;
            drawn.response.scroll_to_me(Some(Align::Center));
        }
        let t = ((now - since) / FLASH_SECS).clamp(0.0, 1.0) as f32;
        let strength = (1.0 - t) * (1.0 - t);
        let c = theme::c();
        ui.painter().set(
            shape,
            egui::Shape::rect_filled(
                drawn.response.rect.expand2(vec2(6.0, 4.0)),
                4,
                c.accent.gamma_multiply(0.45 * strength),
            ),
        );
        if t >= 1.0 {
            *highlight = None;
        } else {
            ui.ctx().request_repaint();
        }
    }
}

/// Every setting, as groups of rows. Fields are split out first so each row
/// can hold its own `&mut`.
fn groups<'a>(s: &'a mut Settings, suggest: &'a mut suggestions::State) -> Vec<Group<'a>> {
    let Settings {
        appearance,
        editor,
        terminal,
        languages,
        palette: _,
        git,
        github,
        suggestions,
        ai_profiles: _,
        mcp,
        ai: _,
        suggestion_usage,
        suggestion_acceptance,
        dismissed: _,
        plugins: _,
        plugin_timeout_secs,
        approved_plugins: _,
        approved_plugin_scripts: _,
        never_send,
        themes,
        problems: _,
    } = s;
    let default = Theme::built_in_palette(&appearance.theme);
    let theme = themes.entry(appearance.theme.clone()).or_default();
    let mut groups = appearance::groups(theme, default);
    groups.extend([
        Group {
            pane: Pane::Editor,
            title: None,
            rows: vec![
                row(
                    "Line height",
                    "Scale of the font's line spacing: 1.00 is the font's own, 1.10 is 10% more",
                    scale(&mut editor.line_height, 1.0..=2.0),
                ),
                row("Tab width", "Columns per tab stop", {
                    let tab = &mut editor.tab_width;
                    move |ui: &mut Ui| {
                        egui::ComboBox::from_id_salt("tab_width")
                            .selected_text(format!("{tab} spaces"))
                            .show_ui(ui, |ui| {
                                for w in [2, 4, 8] {
                                    ui.selectable_value(tab, w, format!("{w} spaces"));
                                }
                            });
                    }
                }),
                check(
                    "Insert spaces for tabs",
                    "Off matches gofmt",
                    &mut editor.insert_spaces,
                ),
                check(
                    "Wrap long lines",
                    "Fits text to the editor width without changing the file",
                    &mut editor.wrap_lines,
                ),
                check(
                    "Show nesting guides",
                    "Vertical guides follow indentation through nested blocks",
                    &mut editor.nesting_guides,
                ),
                check(
                    "Show breadcrumbs",
                    "The open file's path under the title bar (a navigation bar); click a part to list that folder",
                    &mut editor.breadcrumbs,
                ),
                row(
                    "Open files",
                    "Tabs above the editor, or a list at the top of the Project panel with no tabs",
                    {
                        let mode = &mut editor.open_files;
                        move |ui: &mut Ui| {
                            use crate::settings::OpenFiles;
                            let name = |m: OpenFiles| match m {
                                OpenFiles::Tabs => "Tabs",
                                OpenFiles::List => "List",
                            };
                            egui::ComboBox::from_id_salt("open_files")
                                .selected_text(name(*mode))
                                .show_ui(ui, |ui| {
                                    for m in [OpenFiles::Tabs, OpenFiles::List] {
                                        ui.selectable_value(mode, m, name(m));
                                    }
                                });
                        }
                    },
                ),
                check(
                    "Show the open files list",
                    "In List mode. Off shows neither tabs nor the list: switch files with Recent Files (⌘E)",
                    &mut editor.open_files_list,
                ),
            ],
        },
        Group {
            pane: Pane::Terminal,
            title: None,
            rows: vec![
                row(
                    "Shell",
                    "Empty uses your login shell ($SHELL). New terminals use it",
                    text_field(&mut terminal.shell, "$SHELL"),
                ),
                check(
                    "Shell integration",
                    "zsh, bash and fish report their folder, so + opens a tab where you are",
                    &mut terminal.shell_integration,
                ),
                check(
                    "Notifications",
                    "Programs can notify you (OSC 9, OSC 777) while ackyDevelop is in the background",
                    &mut terminal.notifications,
                ),
            ],
        },
        Group {
            pane: Pane::Languages,
            title: Some("Go"),
            rows: vec![
                check(
                    "Use gopls",
                    "Go completions, go to definition (⌘I, ⌘-click) and Errors",
                    &mut languages.use_gopls,
                ),
                row(
                    "gopls path",
                    "Empty looks on your PATH, then in ~/go/bin",
                    text_field(&mut languages.gopls_path, "gopls"),
                ),
                row(
                    "Delve path",
                    "The Go debugger. Empty looks on your PATH, then in ~/go/bin",
                    text_field(&mut languages.dlv_path, "dlv"),
                ),
                check(
                    "Check go.mod for newer versions",
                    "A ! beside modules with a newer version. Asks your Go module proxy, as go get does",
                    &mut languages.check_module_updates,
                ),
            ],
        },
        Group {
            pane: Pane::Languages,
            title: Some("HTML & HTMX"),
            rows: vec![
                check(
                    "HTMX completions",
                    "hx-* attributes, their values, and your Go routes in hx-get and friends",
                    &mut languages.htmx_completions,
                ),
                check(
                    "Index CSS classes",
                    "Complete class=\"…\" from your CSS files and <style> blocks",
                    &mut languages.index_css_classes,
                ),
            ],
        },
        Group {
            pane: Pane::Mcp,
            title: None,
            rows: vec![
                check(
                    "Enable the MCP server",
                    "Lets clients such as Claude Code read the open project. They ask you here \
                     before they edit, save or run anything",
                    &mut mcp.enabled,
                ),
                row(
                    "HTTP port",
                    "On this computer only. Change it if another program uses it",
                    |ui| {
                        ui.add(egui::DragValue::new(&mut mcp.port).range(0..=65535));
                    },
                ),
            ],
        },
        Group {
            pane: Pane::Plugins,
            title: Some("Running"),
            rows: vec![row(
                "Plugin timeout",
                "For plugins that don't set their own Time limit: their command is ended \
                 after this long",
                |ui: &mut Ui| {
                    let mut seconds = (*plugin_timeout_secs).clamp(1, 600) as f32;
                    widgets::stepper(ui, &mut seconds, 1.0..=600.0, 5.0, |v| format!("{v:.0} s"));
                    *plugin_timeout_secs = seconds as u32;
                },
            )],
        },
        Group {
            pane: Pane::VersionControl,
            title: Some("Git"),
            rows: vec![
                check(
                    "Rebase when updating",
                    "Update Project rebases your commits onto the upstream instead of merging",
                    &mut git.rebase_on_update,
                ),
                check(
                    "Update and push again when a push is rejected",
                    "When someone else pushed first, update the project (as Update Project \
                     does) and push once more",
                    &mut git.update_on_rejected_push,
                ),
            ],
        },
        github_group(github),
        Group {
            pane: Pane::About,
            title: None,
            rows: vec![
                row(
                    "Settings file",
                    "settings.toml; safe to edit by hand",
                    |ui: &mut Ui| {
                        widgets::plain(ui);
                        if let Some(dir) = crate::settings::config_dir()
                            && ui.button("Show in Finder").clicked()
                        {
                            crate::app::reveal(&dir.join("settings.toml"));
                        }
                    },
                ),
                row(
                    "Keys and tokens",
                    "API keys and tokens are kept only here, in your own settings.toml, \
                     never in a project's .acky folder, which may be committed to git",
                    |ui: &mut Ui| {
                        ui.label(widgets::dim(format!(
                            "{} Only on this computer",
                            icon::LOCK_SIMPLE
                        )));
                    },
                ),
            ],
        },
        Group {
            pane: Pane::About,
            title: Some("Never sent to AI"),
            rows: vec![
                row_below(
                    "Always kept back",
                    "Files never given to an AI provider or an MCP client, whatever else is \
                     set: env files, keys, credentials and Terraform state. In other files, \
                     lines that look like secrets are hidden before code is sent",
                    |ui: &mut Ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(crate::suggestions::NEVER_SEND.join("  "))
                                    .monospace()
                                    .color(theme::c().text_dim),
                            )
                            .wrap(),
                        );
                    },
                ),
                row(
                    "Also never send",
                    "Your own: names or paths, * for anything, separated by commas or spaces. \
                     Kept only in your own settings.toml",
                    text_field(never_send, "*.secret, private/*"),
                ),
            ],
        },
    ]);
    let at = groups
        .iter()
        .position(|g| g.pane == Pane::Mcp)
        .unwrap_or(groups.len());
    groups.splice(
        at..at,
        suggestions::groups(
            suggestions,
            suggestion_usage,
            suggestion_acceptance,
            suggest,
        ),
    );
    groups
}

/// Settings › GitHub: the switch, then what it covers.
fn github_group(github: &mut crate::settings::GitHub) -> Group<'_> {
    let crate::settings::GitHub {
        enabled,
        welcome_badges,
        panel,
        status_bar,
        refresh_minutes,
        merge_method: _,
    } = github;
    let on = *enabled;
    Group {
        pane: Pane::GitHub,
        title: None,
        rows: vec![
            check(
                "GitHub integration",
                "Pull requests and issues from GitHub, read with the GitHub CLI (gh). Nothing \
                 is asked when this is off",
                enabled,
            ),
            check_when(
                "Badges on the Welcome screen",
                "Open pull requests and issues next to each project",
                welcome_badges,
                on,
            ),
            check_when(
                "Pull Requests panel",
                "An icon in the left strip of an open project",
                panel,
                on,
            ),
            check_when(
                "Counts in the status bar",
                "Open pull requests and issues at the bottom of an open project",
                status_bar,
                on,
            ),
            row(
                "Check for changes every",
                "The Pull Requests panel while it shows, and the status bar's counts",
                move |ui: &mut Ui| {
                    ui.add_enabled_ui(on, |ui| {
                        egui::ComboBox::from_id_salt("github_refresh")
                            .selected_text(github::every(*refresh_minutes))
                            .show_ui(ui, |ui| {
                                for m in [1, 2, 5, 15] {
                                    ui.selectable_value(refresh_minutes, m, github::every(m));
                                }
                            });
                    });
                },
            ),
        ],
    }
}

/// The logo, name and version at the top of About (#72), in a card.
fn about_header(ui: &mut Ui, state: &mut SettingsUi) {
    use suggestions::{LABEL_SIZE, card, help_rich, text_font};
    let logo = state
        .logo
        .get_or_insert_with(|| crate::icon::app_texture(ui.ctx()));
    let side = design::ABOUT_LOGO;
    card(ui, false, |ui| {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add(egui::Image::new((logo.id(), vec2(side, side))).alt_text("ackyDevelop logo"));
            ui.add_space(design::LABEL_GAP);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let text = ui.text_style_height(&egui::TextStyle::Heading)
                    + 4.0
                    + ui.text_style_height(&egui::TextStyle::Body);
                ui.add_space(((side - text) / 2.0).max(0.0));
                ui.add(
                    egui::Label::new(
                        RichText::new("ackyDevelop")
                            .font(text_font(LABEL_SIZE + 4.0))
                            .color(theme::c().text),
                    )
                    .selectable(false),
                );
                ui.add(egui::Label::new(help_rich(concat!(
                    "Version ",
                    env!("CARGO_PKG_VERSION")
                ))));
            });
        });
        ui.add_space(14.0);
    });
}

/// Every open-source project built in, with its licence (#73). A name
/// opens the project's page.
fn acknowledgements(ui: &mut Ui, requests: &mut Vec<Request>) {
    use suggestions::{caption, card, help_rich, help_text};
    static ALL: std::sync::LazyLock<Vec<crate::acknowledgements::Project>> =
        std::sync::LazyLock::new(crate::acknowledgements::all);
    caption(ui, "OPEN SOURCE");
    card(ui, false, |ui| {
        ui.add_space(12.0);
        help_text(
            ui,
            help_rich(
                "ackyDevelop is built with these projects. Thank you to everyone who works on \
                 them. Click a name to open its page.",
            ),
        );
        ui.add_space(8.0);
        let column = ui.available_width() * 0.5;
        for project in ALL.iter() {
            let size = vec2(ui.available_width(), design::CONTROL_HEIGHT);
            // Most of the list is scrolled out of view: only keep its place.
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let (left, right) = rect.split_left_right_at_x(rect.left() + column);
            let cell = |rect| {
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::left_to_right(Align::Center))
            };
            ui.scope_builder(cell(left), |ui| {
                let name = egui::Label::new(project.name)
                    .truncate()
                    .sense(Sense::click());
                let link = ui
                    .add(name)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(project.link);
                if link.hovered() {
                    let line = egui::Stroke::new(1.0, theme::c().label);
                    let r = link.rect;
                    ui.painter().hline(r.x_range(), r.bottom(), line);
                }
                link.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, project.name)
                });
                if link.clicked() {
                    requests.push(Request::OpenUrl(project.link));
                }
            });
            ui.scope_builder(cell(right), |ui| {
                ui.add(egui::Label::new(theme::help(project.licence)).truncate())
                    .on_hover_text(project.licence);
            });
        }
        ui.add_space(12.0);
    });
    ui.add_space(24.0);
}

/// How to connect a client to the MCP server (#34), under its switch: a
/// captioned card for each way in.
fn mcp_connect(ui: &mut Ui, state: &mut SettingsUi, mcp: &mut crate::settings::Mcp) {
    use suggestions::{button, caption, card, field_style, help_rich, help_text};
    let copy = |ui: &mut Ui, text: &str, what: &str| {
        let button = ui
            .button(icon::COPY)
            .on_hover_text(format!("Copy the {what}"));
        button.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Copy the {what}"))
        });
        if button.clicked() {
            ui.ctx().copy_text(text.to_owned());
        }
    };
    let line = |ui: &mut Ui, text: &str, what: &str| {
        ui.horizontal(|ui| {
            field_style(ui);
            copy(ui, text, what);
            ui.add(egui::Label::new(RichText::new(text).monospace()).wrap());
        });
    };
    let help = |ui: &mut Ui, text: &str| help_text(ui, help_rich(text));
    // The words of a card, with room above and below.
    let body = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
        card(ui, false, |ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            add(ui);
            ui.add_space(12.0);
        });
    };
    let Some(http) = state.mcp.clone() else {
        ui.add_space(12.0);
        help(ui, "Turn it on to see how to connect a client.");
        return;
    };
    let app = std::env::current_exe().unwrap_or_else(|_| "ackydevelop".into());
    let command = format!("\"{}\" --mcp", app.display());
    caption(ui, "CONNECT WITH A COMMAND");
    body(ui, &mut |ui| {
        help(
            ui,
            "For clients that start a command. This adds it to Claude Code:",
        );
        line(
            ui,
            &format!("claude mcp add ackydevelop -- {command}"),
            "Claude Code command",
        );
        help(ui, "For any other client, the command on its own:");
        line(ui, &command, "command");
    });
    caption(ui, "CONNECT WITH A URL");
    body(ui, &mut |ui| {
        match &http {
            Ok(at) => {
                help(ui, "Send the token as: Authorization: Bearer <token>");
                let project = match &state.mcp_project {
                    Some(name) => crate::mcp::server::url_name(name),
                    None => "<project name>".to_owned(),
                };
                line(ui, &format!("http://{at}/mcp?project={project}"), "URL");
                if state.mcp_project.is_none() {
                    help(ui, "Put the project's folder name after ?project=");
                }
                ui.horizontal(|ui| {
                    field_style(ui);
                    copy(ui, &mcp.token, "token");
                    let shown = if state.show_token {
                        mcp.token.clone()
                    } else {
                        "•".repeat(16)
                    };
                    ui.label(RichText::new(shown).monospace());
                    let show = if state.show_token { "Hide" } else { "Show" };
                    if button(ui, show).clicked() {
                        state.show_token = !state.show_token;
                    }
                    let new = button(ui, "New token");
                    if new
                        .on_hover_text("Clients with the old one can't connect any more")
                        .clicked()
                        && let Ok(token) = crate::mcp::server::random()
                    {
                        mcp.token = token;
                    }
                });
            }
            Err(why) => {
                ui.label(RichText::new(why.as_str()).color(theme::c().orange));
            }
        }
        help(
            ui,
            &format!(
                "{} The token is kept only in your own settings.toml, never in a project's .acky folder.",
                icon::LOCK_SIMPLE
            ),
        );
    });
    caption(ui, "WHAT A CLIENT SEES");
    body(ui, &mut |ui| {
        help(
            ui,
            "Never given to a client: .env files, private keys, credential files, and lines that \
             look like they set a secret. ackyDevelop can't recognise every secret, so treat the \
             rest of the project, and what allowed commands print, as visible to the client and \
             its model.",
        )
    });
    ui.add_space(24.0);
}

/// "12,345 tokens (12,000 in, 345 out) · 80 requests · since 2026-12-14".
fn usage_text(u: &crate::settings::SuggestionUsage) -> String {
    let total = u.prompt_tokens + u.completion_tokens;
    let mut text = format!(
        "{} tokens ({} in, {} out) · {} {}",
        thousands(total),
        thousands(u.prompt_tokens),
        thousands(u.completion_tokens),
        thousands(u.requests),
        if u.requests == 1 {
            "request"
        } else {
            "requests"
        }
    );
    if u.since > 0 {
        text.push_str(&format!(" · since {}", date(u.since)));
    }
    text
}

/// "42 of 180 accepted (23%) · 120 dismissed" (#35).
fn acceptance_text(a: &crate::settings::Acceptance) -> String {
    match a.rate() {
        None => "Nothing shown yet".to_owned(),
        Some(rate) => format!(
            "{} of {} accepted ({rate}%) · {} dismissed",
            thousands(a.accepted),
            thousands(a.shown),
            thousands(a.dismissed)
        ),
    }
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Unix seconds as a UTC date, YYYY-MM-DD (Howard Hinnant's civil_from_days).
fn date(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    #[test]
    fn usage_reads_plainly() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_797_206_400), "2026-12-14");
        let u = crate::settings::SuggestionUsage {
            prompt_tokens: 12_000,
            completion_tokens: 345,
            requests: 1,
            since: 0,
        };
        assert_eq!(
            usage_text(&u),
            "12,345 tokens (12,000 in, 345 out) · 1 request"
        );
    }
}

/// A font: a dropdown of every installed monospaced family (the bundled
/// Hack first), and its size.
fn font<'a>(
    family: &'a mut String,
    size: &'a mut f32,
    range: std::ops::RangeInclusive<f32>,
    id: &'static str,
) -> impl FnOnce(&mut Ui) + 'a {
    move |ui| {
        let bundled = format!("{BUNDLED_FONT} (built in)");
        let shown = if family.eq_ignore_ascii_case(BUNDLED_FONT) || family.trim().is_empty() {
            bundled.clone()
        } else {
            family.clone()
        };
        let width = ui.available_width();
        let family_width = (width * 0.41).clamp(175.0, 220.0);
        ui.scope(|ui| {
            ui.set_width(family_width);
            egui::ComboBox::from_id_salt(id)
                .selected_text(shown.clone())
                .width(family_width)
                .truncate()
                .height(320.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(family.eq_ignore_ascii_case(BUNDLED_FONT), bundled)
                        .clicked()
                    {
                        *family = BUNDLED_FONT.to_owned();
                    }
                    let Some(families) = crate::fonts::monospace_families() else {
                        // Keep the list's height, so it isn't stuck small
                        // when the fonts arrive while it's open.
                        ui.set_min_height(240.0);
                        ui.label(widgets::dim("Finding fonts…"));
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(100));
                        return;
                    };
                    // A font file or a font that's gone stays listed while chosen.
                    let listed = family.eq_ignore_ascii_case(BUNDLED_FONT)
                        || families.iter().any(|f| f == family);
                    if !listed {
                        let _ = ui.selectable_label(true, family.as_str());
                    }
                    ui.separator();
                    for name in families {
                        if name.eq_ignore_ascii_case(BUNDLED_FONT) {
                            continue;
                        }
                        if ui.selectable_label(family == name, name).clicked() {
                            family.clone_from(name);
                        }
                    }
                })
                .response
                .on_hover_text(shown);
        });
        ui.scope(|ui| {
            Frame::new()
                .stroke(egui::Stroke::new(1.0, theme::c().control_edge))
                .corner_radius(egui::CornerRadius::same(5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        widgets::stepper(ui, size, range, 1.0, |v| format!("{v:.0} pt"));
                    });
                });
        });
        let family = match id {
            "panel_font" => theme::panel_family(),
            "editor_font" => egui::FontFamily::Monospace,
            "terminal_font" => theme::terminal_font().family,
            _ => egui::FontFamily::Proportional,
        };
        let (divider, _) =
            ui.allocate_exact_size(vec2(1.0, design::CONTROL_HEIGHT), Sense::hover());
        ui.painter().vline(
            divider.center().x,
            divider.y_range(),
            egui::Stroke::new(1.0, theme::c().hairline),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new("Aa 0O 1lI {}").font(egui::FontId::new(*size, family)),
                )
                .wrap(),
            );
        });
    }
}

/// Two point values side by side: across, then down.
fn pair(v: &mut [f32; 2], padding: bool) -> impl FnOnce(&mut Ui) + '_ {
    move |ui| {
        for (label, value) in ["Across", "Down"].into_iter().zip(v.iter_mut()) {
            ui.horizontal(|ui| {
                ui.label(widgets::dim(label));
                widgets::stepper(ui, value, 0.0..=20.0, 1.0, |v| format!("{v:.0}"));
            });
        }
        ui.scope(|ui| {
            if padding {
                ui.spacing_mut().button_padding = vec2(v[0], v[1]);
                Frame::new()
                    .stroke(egui::Stroke::new(1.0, theme::c().accent))
                    .corner_radius(5)
                    .inner_margin(Margin::symmetric(v[0] as i8, v[1] as i8))
                    .show(ui, |ui| ui.label("Button"));
            } else {
                ui.spacing_mut().item_spacing = vec2(v[0], v[1]);
                ui.horizontal(|ui| {
                    for text in ["One", "Two"] {
                        Frame::new()
                            .fill(theme::c().control)
                            .corner_radius(5)
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| ui.label(text));
                    }
                });
            }
        });
    }
}

/// Line spacing as a scale: − 1.10 +, 0.05 per click (1.10 = 110%).
fn scale(v: &mut f32, range: std::ops::RangeInclusive<f32>) -> impl FnOnce(&mut Ui) + '_ {
    move |ui| {
        widgets::stepper(ui, v, range, 0.05, |v| format!("{v:.2}"));
    }
}

fn text_field<'a>(v: &'a mut String, hint: &'static str) -> impl FnOnce(&mut Ui) + 'a {
    move |ui| {
        ui.add(
            egui::TextEdit::singleline(v)
                .hint_text(hint)
                .desired_width(220.0),
        );
    }
}

#[derive(Default)]
struct ModelPicker {
    /// The provider and settings the list was asked of.
    asked: String,
    pending: Option<std::sync::mpsc::Receiver<Result<Vec<String>, String>>>,
    items: Vec<String>,
    error: Option<String>,
    loaded: bool,
}
impl ModelPicker {
    /// The model field: the provider's list, best first, or any ID typed.
    /// `query` holds the provider's own settings; `empty` is shown with no
    /// model chosen.
    fn show(
        &mut self,
        ui: &mut Ui,
        query: crate::settings::Suggestions,
        model: &mut String,
        empty: &str,
    ) {
        let kind = query.provider();
        let asked = format!(
            "{kind:?}|{}|{}|{}|{}|{}|{}",
            query.endpoint,
            query.api_key,
            query.fim.endpoint,
            query.fim.api_key,
            query.anthropic.api_key,
            query.google.api_key
        );
        if self.asked != asked {
            *self = Self {
                asked,
                ..Default::default()
            };
        }
        let refresh = ui
            .horizontal(|ui| {
                egui::ComboBox::from_id_salt("suggestion_models")
                    .width(220.)
                    .selected_text(if model.is_empty() {
                        empty
                    } else {
                        model.as_str()
                    })
                    .show_ui(ui, |ui| {
                        if let Some(best) = self.items.first() {
                            ui.selectable_value(
                                model,
                                best.clone(),
                                format!("Best option — {best}"),
                            );
                            ui.separator();
                        }
                        for item in self.items.iter().skip(1) {
                            ui.selectable_value(model, item.clone(), item);
                        }
                        ui.separator();
                        ui.label("Custom model ID");
                        ui.text_edit_singleline(model);
                    });
                if self.pending.is_some() {
                    ui.spinner();
                }
                widgets::plain(ui);
                ui.small_button("Refresh").clicked()
            })
            .inner;
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(items)) => {
                    self.items = items;
                    self.pending = None;
                }
                Ok(Err(error)) => {
                    self.error = Some(error);
                    self.pending = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.error = Some("Model discovery stopped".into());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if query.missing_to_list().is_none()
            && ((!self.loaded && self.pending.is_none()) || refresh)
        {
            self.loaded = true;
            self.pending = Some(crate::suggestions::models(query, ui.ctx().clone()));
        }
    }
}

#[cfg(test)]
mod index_tests {
    use super::*;

    #[test]
    fn every_setting_can_be_found_by_name() {
        let entries = index();
        assert!(entries.len() > 30, "{} rows", entries.len());
        assert!(entries.iter().all(|e| !e.label.is_empty()));
        let find = |label: &str| entries.iter().find(|e| e.label == label).copied();
        assert_eq!(find("Interface font").unwrap().pane, Pane::Appearance);
        assert_eq!(find("Wrap long lines").unwrap().pane, Pane::Editor);
        assert_eq!(find("Tokens used").unwrap().pane, Pane::Suggestions);
        // A label is unique within its pane, so reveal flashes one row.
        for (i, a) in entries.iter().enumerate() {
            assert!(
                !entries[i + 1..]
                    .iter()
                    .any(|b| b.pane == a.pane && b.label == a.label),
                "{:?} {} twice",
                a.pane,
                a.label
            );
        }
    }
}
