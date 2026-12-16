//! The Settings window, styled after macOS System Settings: a search field
//! and coloured category list on the left, grouped rounded sections of
//! "label left, control right" rows on the right. Changes apply live; the
//! app saves them (see `app.rs`).

use egui::color_picker::{Alpha, color_edit_button_srgba};
use egui::{
    Align, Color32, Frame, Key, KeyboardShortcut, Layout, Margin, Modifiers, RichText, Sense, Ui,
    ViewportBuilder, ViewportCommand, ViewportId, vec2,
};
use egui_phosphor::regular as icon;

pub use super::plugin_settings::ProjectPlugins;
use crate::design;
use crate::settings::{BUNDLED_FONT, DEFAULT_THEME, Palette, Settings};
use crate::theme;
use crate::widgets;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Appearance,
    Editor,
    Terminal,
    Languages,
    Suggestions,
    Mcp,
    Plugins,
    VersionControl,
    About,
}

impl Pane {
    pub const ALL: [Self; 9] = [
        Self::Appearance,
        Self::Editor,
        Self::Terminal,
        Self::Languages,
        Self::Suggestions,
        Self::Mcp,
        Self::Plugins,
        Self::VersionControl,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Editor => "Editor",
            Self::Terminal => "Terminal",
            Self::Languages => "Go, HTML & HTMX",
            Self::VersionControl => "Version Control",
            Self::Suggestions => "Code Suggestions",
            Self::Mcp => "MCP Server",
            Self::Plugins => "Plugins",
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
            Self::Suggestions => icon::CODE,
            Self::Mcp => icon::PLUGS_CONNECTED,
            Self::Plugins => icon::PUZZLE_PIECE,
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
            Self::Suggestions => c.cyan,
            Self::Mcp => c.green,
            Self::Plugins => c.orange,
            Self::About => c.text_dim,
        }
    }
}

pub struct SettingsUi {
    pub open: bool,
    models: ModelPicker,
    toasts: super::toasts::Toasts,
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
    /// Why the last rename didn't happen.
    rename_error: Option<String>,
    /// What the app should do for the window (it owns the editor and the
    /// settings file).
    pub requests: Vec<Request>,
    /// The MCP server (#34): where HTTP is, or why it isn't. None when off.
    pub mcp: Option<Result<std::net::SocketAddr, String>>,
    show_token: bool,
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

#[cfg(test)]
impl SettingsUi {
    pub fn pane(&self) -> Pane {
        self.pane
    }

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
        let mut models = ModelPicker::default();
        groups(&mut settings, &mut models)
            .into_iter()
            .flat_map(|g| {
                let pane = g.pane;
                g.rows.into_iter().map(move |r| Entry {
                    pane,
                    label: r.label,
                    help: r.help,
                })
            })
            .collect()
    })
}

/// Asks from the Settings window to the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Open settings.toml in an editor tab.
    EditFile,
    /// Read settings.toml again.
    Reload,
    /// Approve the open project's plugins as they are (#40).
    ApprovePlugins,
    /// Open a web page.
    OpenUrl(&'static str),
}

impl Default for SettingsUi {
    fn default() -> Self {
        Self {
            open: false,
            models: ModelPicker::default(),
            toasts: Default::default(),
            frames: 0,
            pane: Pane::Appearance,
            search: String::new(),
            focused: false,
            inject: Vec::new(),
            rename: None,
            rename_error: None,
            requests: Vec::new(),
            mcp: None,
            show_token: false,
            logo: None,
            highlight: None,
        }
    }
}

pub fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of("settings")
}

const CLOSE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::W);

/// Show the window while `state.open`. Call every frame from the main window.
pub fn show(
    ctx: &egui::Context,
    state: &mut SettingsUi,
    settings: &mut Settings,
    mut project: Option<ProjectPlugins>,
) {
    if !state.open {
        state.frames = 0;
        state.focused = false;
        state.inject.clear();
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
        let closing = ui.ctx().input_mut(|i| {
            i.viewport().close_requested()
                || (!recording
                    && (i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_shortcut(&CLOSE)))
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
            .show(ui, |ui| content(ui, state, settings, project.as_mut()));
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

fn content(
    ui: &mut Ui,
    state: &mut SettingsUi,
    settings: &mut Settings,
    project: Option<&mut ProjectPlugins>,
) {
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
    ui.add_space(design::TITLE_GAP - ui.spacing().item_spacing.y);

    // Choosing and managing themes needs all of `settings`, so it sits
    // above the rows.
    if !searching && state.pane == Pane::Appearance {
        theme_bar(ui, state, settings);
        ui.add_space(10.0);
    }
    // The recommendation, always shown (Ackers, 2026-12-14).
    if !searching && state.pane == Pane::Suggestions {
        ui.label(
            "We recommend a locally hosted model, so your code never leaves your computer. \
             Any OpenAI-compatible endpoint works, local or remote.",
        );
        ui.label(widgets::dim(
            "ackyDevelop makes every effort to keep secrets from being sent to the model, \
             but it can't recognise every secret: treat whatever you open as visible to the \
             endpoint.",
        ));
        ui.add_space(10.0);
    }
    // What leaves the machine, before any switch (Ackers, 2026-12-14).
    if !searching
        && state.pane == Pane::Suggestions
        && !settings.dismissed.iter().any(|d| d == SUGGESTIONS_WARNING)
    {
        if suggestions_warning(ui) {
            settings.dismissed.push(SUGGESTIONS_WARNING.to_owned());
        }
        ui.add_space(10.0);
    }

    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            // The plugin cards (#40), above the page's rows.
            if !searching && state.pane == Pane::Plugins {
                let mut asks = Vec::new();
                super::plugin_settings::section(ui, settings, project, &mut asks);
                ui.add_space(14.0);
                for ask in asks {
                    match ask {
                        super::plugin_settings::Ask::ApproveProject => {
                            state.requests.push(Request::ApprovePlugins)
                        }
                    }
                }
            }
            if !searching && state.pane == Pane::About {
                about_header(ui, state);
            }
            let mut shown = 0;
            let mut last_pane = None;
            for mut group in groups(settings, &mut state.models) {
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
    if let Some(error) = state.models.error.take()
        && settings.suggestions.enabled
    {
        state.toasts.error("Code suggestions", error);
    }
    if !settings.suggestions.enabled {
        state.toasts.dismiss_title("Code suggestions");
    }
    state.toasts.show(ui.ctx());
}

/// Theme: [name ▾] Duplicate Rename Delete, then the file buttons and any
/// problems with the theme.
fn theme_bar(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings) {
    let is_default = settings.appearance.theme == DEFAULT_THEME;
    ui.horizontal(|ui| {
        ui.label("Theme");
        if let Some(name) = &mut state.rename {
            let r = ui.add(
                egui::TextEdit::singleline(name)
                    .id_salt("theme_rename")
                    .desired_width(180.0),
            );
            r.request_focus();
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            if ui.button("Rename").clicked() || (r.lost_focus() && enter) {
                let to = name.clone();
                match settings.rename_theme(&to) {
                    Ok(()) => {
                        state.rename = None;
                        state.rename_error = None;
                    }
                    Err(e) => state.rename_error = Some(e),
                }
            }
            if ui.button("Cancel").clicked() {
                state.rename = None;
                state.rename_error = None;
            }
            return;
        }
        let names: Vec<String> = settings.themes.keys().cloned().collect();
        egui::ComboBox::from_id_salt("theme")
            .selected_text(settings.appearance.theme.clone())
            .width(180.0)
            .show_ui(ui, |ui| {
                for name in names {
                    let label = name.clone();
                    ui.selectable_value(&mut settings.appearance.theme, name, label);
                }
            });
        if ui
            .button("Duplicate")
            .on_hover_text("Copy this theme under a new name and switch to the copy")
            .clicked()
        {
            settings.duplicate_theme();
        }
        if ui
            .add_enabled(!is_default, egui::Button::new("Rename…"))
            .on_disabled_hover_text("Duplicate the Default theme to make your own")
            .clicked()
        {
            state.rename = Some(settings.appearance.theme.clone());
        }
        if ui
            .add_enabled(!is_default, egui::Button::new("Delete"))
            .on_disabled_hover_text("The Default theme is always there")
            .on_hover_text("Delete this theme and go back to Default")
            .clicked()
        {
            settings.delete_theme();
        }
    });
    if let Some(e) = &state.rename_error {
        ui.label(RichText::new(e).color(theme::c().orange).small());
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui
            .button("Edit in settings.toml")
            .on_hover_text(
                "Each theme is a [themes.\"Name\"] section; copy one to start a new theme",
            )
            .clicked()
        {
            state.requests.push(Request::EditFile);
        }
        if ui
            .button("Reload")
            .on_hover_text("Read settings.toml again after editing it")
            .clicked()
        {
            state.requests.push(Request::Reload);
        }
        if ui.button("Reset Colours").clicked() {
            settings.theme_mut().palette = Palette::default();
        }
    });
    let problems: Vec<String> = settings
        .problems
        .iter()
        .cloned()
        .chain(theme::font_problems())
        .collect();
    for problem in problems {
        ui.label(
            RichText::new(format!("{} {problem}", icon::WARNING))
                .color(theme::c().orange)
                .small(),
        );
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
    /// Anything else, after the label.
    Other(Box<dyn FnOnce(&mut Ui) + 'a>),
}

impl Row<'_> {
    fn matches(&self, query: &str) -> bool {
        self.label.to_lowercase().contains(query) || self.help.to_lowercase().contains(query)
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

struct Group<'a> {
    pane: Pane,
    title: Option<&'static str>,
    rows: Vec<Row<'a>>,
}

/// What's under a section's name, set in from it.
fn indented<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(design::SECTION_INDENT);
        ui.vertical(|ui| {
            *ui.spacing_mut() = ui.ctx().global_style().spacing.clone();
            add(ui)
        })
        .inner
    })
    .inner
}

/// Help under a setting, wrapped to a comfortable width.
fn help(ui: &mut Ui, text: &str) {
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(design::HELP_WIDTH));
        ui.label(theme::help(text));
    });
}

fn draw_group(ui: &mut Ui, group: Group, highlight: &mut Option<Highlight>) {
    if let Some(title) = group.title {
        widgets::section(ui, title);
        ui.add_space(design::ROW_GAP - 4.0);
    }
    // Controls line up after the longest label.
    let font = egui::TextStyle::Body.resolve(ui.style());
    let width = |ui: &Ui, label: &str| {
        let text = format!("{label}:");
        let colour = theme::c().label;
        let galley = ui.painter().layout_no_wrap(text, font.clone(), colour);
        galley.size().x
    };
    let others = group
        .rows
        .iter()
        .filter(|r| !matches!(r.control, Control::Check(_)));
    let labels = others.map(|r| width(ui, r.label)).fold(0.0, f32::max);
    indented(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, row) in group.rows.into_iter().enumerate() {
            if i > 0 {
                ui.add_space(design::ROW_GAP);
            }
            // The row the palette sent us to: a fill drawn behind it.
            let flash = highlight.as_ref().is_some_and(|h| h.label == row.label);
            let backdrop = flash.then(|| ui.painter().add(egui::Shape::Noop));
            let drawn_row = ui.vertical(|ui| {
                match row.control {
                    Control::Check(on) => {
                        widgets::check(ui, on, row.label);
                    }
                    Control::Other(add) => {
                        ui.horizontal(|ui| {
                            ui.set_min_height(design::CONTROL_HEIGHT);
                            let left = ui.cursor().left();
                            ui.label(format!("{}:", row.label));
                            let used = ui.cursor().left() - left - ui.spacing().item_spacing.x;
                            ui.add_space(
                                labels - used + design::LABEL_GAP - ui.spacing().item_spacing.x,
                            );
                            widgets::outlined(ui);
                            add(ui);
                        });
                    }
                }
                if !row.help.is_empty() {
                    ui.add_space(design::HELP_GAP);
                    help(ui, row.help);
                }
            });
            if let (Some(shape), Some(h)) = (backdrop, highlight.as_mut()) {
                let now = ui.input(|i| i.time);
                let since = *h.since.get_or_insert(now);
                if !h.scrolled {
                    h.scrolled = true;
                    drawn_row.response.scroll_to_me(Some(Align::Center));
                }
                let t = ((now - since) / FLASH_SECS).clamp(0.0, 1.0) as f32;
                let strength = (1.0 - t) * (1.0 - t);
                let c = theme::c();
                ui.painter().set(
                    shape,
                    egui::Shape::rect_filled(
                        drawn_row.response.rect.expand2(vec2(6.0, 4.0)),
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
    });
    ui.add_space(design::SECTION_GAP);
}

/// Every setting, as groups of rows. Fields are split out first so each row
/// can hold its own `&mut`.
fn groups<'a>(s: &'a mut Settings, models: &'a mut ModelPicker) -> Vec<Group<'a>> {
    let Settings {
        appearance,
        editor,
        terminal,
        languages,
        palette: _,
        git,
        suggestions,
        mcp,
        suggestion_usage,
        dismissed: _,
        plugins: _,
        plugin_timeout_secs,
        approved_plugins: _,
        themes,
        problems: _,
    } = s;
    let suggestion_model = &mut suggestions.model;
    let model_endpoint = suggestions.endpoint.clone();
    let model_key = suggestions.api_key.clone();
    let theme = themes.entry(appearance.theme.clone()).or_default();
    let crate::settings::Theme {
        ui_font,
        ui_font_size,
        editor_font,
        editor_font_size,
        terminal_font,
        terminal_font_size,
        item_spacing,
        button_padding,
        palette,
    } = theme;
    let Palette {
        text,
        background,
        deleted,
        comments,
        variables,
        strings,
        parameters,
        cyan,
        project_text,
    } = palette;

    vec![
        Group {
            pane: Pane::Appearance,
            title: Some("Colours"),
            rows: vec![
                row("Text", "Default text and icons", colour(text)),
                row(
                    "Background",
                    "Panels; the window edge is a darker shade",
                    colour(background),
                ),
                row("Cyan", "Accent: selection and active items", colour(cyan)),
                row("Comments", "Also Run and success", colour(comments)),
                row("Strings", "", colour(strings)),
                row("Variables", "Also the project badge", colour(variables)),
                row("Parameters", "Also warnings", colour(parameters)),
                row("Deleted", "Also errors", colour(deleted)),
                row(
                    "Project text",
                    "File and folder names in the Project panel",
                    colour(project_text),
                ),
            ],
        },
        Group {
            pane: Pane::Appearance,
            title: Some("Fonts"),
            rows: vec![
                row(
                    "Interface font",
                    "Labels, tabs and buttons",
                    font(ui_font, ui_font_size, 10.0..=20.0, "ui_font"),
                ),
                row(
                    "Editor font",
                    "Code in the editor, diffs and consoles. ⌘+ and ⌘− change the size",
                    font(editor_font, editor_font_size, 9.0..=28.0, "editor_font"),
                ),
                row(
                    "Terminal font",
                    "A monospaced font keeps columns lined up",
                    font(
                        terminal_font,
                        terminal_font_size,
                        9.0..=28.0,
                        "terminal_font",
                    ),
                ),
            ],
        },
        Group {
            pane: Pane::Appearance,
            title: Some("Spacing"),
            rows: vec![
                row(
                    "Item spacing",
                    "Gap between controls: across, then down",
                    pair(item_spacing, 0.0..=20.0),
                ),
                row(
                    "Button padding",
                    "Space inside buttons: across, then down",
                    pair(button_padding, 0.0..=20.0),
                ),
            ],
        },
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
                    "Go completions, go to definition (F12, ⌘-click) and Errors",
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
            pane: Pane::Suggestions,
            title: Some("Inline code suggestions"),
            rows: vec![
                check(
                    "Enable suggestions",
                    "Sends nearby code to your configured endpoint. Tab accepts; Esc dismisses. \
                     Never sent: .env files, keys, credentials, or code that sets a secret",
                    &mut suggestions.enabled,
                ),
                check(
                    "Automatic suggestions",
                    "Ask after a pause in typing. Off: only the trigger shortcut asks",
                    &mut suggestions.automatic,
                ),
                row(
                    "Endpoint",
                    "API base URL including /v1, or the full /chat/completions URL",
                    text_field(&mut suggestions.endpoint, "https://api.x.ai/v1"),
                ),
                row(
                    "API key",
                    "Kept only in your own settings.toml, never in the project",
                    |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut suggestions.api_key)
                                .password(true)
                                .desired_width(220.),
                        );
                    },
                ),
                row(
                    "Suggestion delay",
                    "Pause after typing before asking, when automatic (0–10000 ms)",
                    |ui| {
                        let mut delay = suggestions.delay_ms.min(10_000) as f32;
                        widgets::stepper(ui, &mut delay, 0.0..=10_000.0, 50.0, |value| {
                            format!("{value:.0} ms")
                        });
                        suggestions.delay_ms = delay as u32;
                    },
                ),
                row(
                    "Trigger shortcut",
                    "Asks for a suggestion straight away. Click, then press the keys (with Cmd, Ctrl or Alt); \
                     Delete clears. With automatic suggestions off, this is the only way to ask",
                    {
                        let shortcut = &mut suggestions.trigger_shortcut;
                        move |ui: &mut Ui| {
                            widgets::shortcut_recorder(ui, shortcut, "suggestion_trigger");
                        }
                    },
                ),
                row(
                    "Lines before the caret",
                    "Code sent from above the caret. The file's package and imports are always sent too",
                    {
                        let lines = &mut suggestions.lines_before;
                        move |ui: &mut Ui| {
                            let mut v = (*lines).min(1_000) as f32;
                            widgets::stepper(ui, &mut v, 0.0..=1_000.0, 10.0, |v| {
                                format!("{v:.0} lines")
                            });
                            *lines = v as u32;
                        }
                    },
                ),
                row(
                    "Lines after the caret",
                    "Code sent from below the caret; mostly helps close brackets",
                    {
                        let lines = &mut suggestions.lines_after;
                        move |ui: &mut Ui| {
                            let mut v = (*lines).min(1_000) as f32;
                            widgets::stepper(ui, &mut v, 0.0..=1_000.0, 10.0, |v| {
                                format!("{v:.0} lines")
                            });
                            *lines = v as u32;
                        }
                    },
                ),
                row(
                    "Tokens used",
                    "As your endpoint reported them, including answers that came too late to show",
                    move |ui: &mut Ui| {
                        ui.label(widgets::dim(usage_text(suggestion_usage)));
                        widgets::plain(ui);
                        if ui
                            .small_button("Reset")
                            .on_hover_text("Start counting again from zero")
                            .clicked()
                        {
                            suggestion_usage.reset();
                        }
                    },
                ),
                row(
                    "Model",
                    "Best option favours code and fast text models",
                    move |ui| models.show(ui, &model_endpoint, &model_key, suggestion_model),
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
                "A plugin's command is ended after this long, so a stuck one can't hang",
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
            rows: vec![check(
                "Rebase when updating",
                "Update Project rebases your commits onto the upstream instead of merging",
                &mut git.rebase_on_update,
            )],
        },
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
    ]
}

fn colour(c: &mut Color32) -> impl FnOnce(&mut Ui) + '_ {
    move |ui| {
        color_edit_button_srgba(ui, c, Alpha::Opaque);
        let hex = format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
        ui.label(widgets::dim(hex).small());
    }
}

const SUGGESTIONS_WARNING: &str = "suggestions-warning";

/// The logo, name and version at the top of About (#72).
fn about_header(ui: &mut Ui, state: &mut SettingsUi) {
    let logo = state
        .logo
        .get_or_insert_with(|| crate::icon::app_texture(ui.ctx()));
    let side = design::ABOUT_LOGO;
    ui.horizontal(|ui| {
        ui.add(egui::Image::new((logo.id(), vec2(side, side))).alt_text("ackyDevelop logo"));
        ui.add_space(design::LABEL_GAP);
        ui.vertical(|ui| {
            let text = ui.text_style_height(&egui::TextStyle::Heading)
                + ui.spacing().item_spacing.y
                + ui.text_style_height(&egui::TextStyle::Body);
            ui.add_space((side - text) / 2.0);
            ui.label(theme::title("ackyDevelop"));
            ui.label(widgets::dim(concat!("Version ", env!("CARGO_PKG_VERSION"))));
        });
    });
    ui.add_space(design::SECTION_GAP);
}

/// Every open-source project built in, with its licence (#73). A name
/// opens the project's page.
fn acknowledgements(ui: &mut Ui, requests: &mut Vec<Request>) {
    static ALL: std::sync::LazyLock<Vec<crate::acknowledgements::Project>> =
        std::sync::LazyLock::new(crate::acknowledgements::all);
    widgets::section(ui, "Open source");
    ui.add_space(design::HELP_GAP);
    indented(ui, |ui| {
        help(
            ui,
            "ackyDevelop is built with these projects. Thank you to everyone who works on them. \
             Click a name to open its page.",
        );
        ui.add_space(design::HELP_GAP);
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
    });
}

/// How to connect a client to the MCP server (#34), under its switch.
fn mcp_connect(ui: &mut Ui, state: &mut SettingsUi, mcp: &mut crate::settings::Mcp) {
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
            copy(ui, text, what);
            ui.add(egui::Label::new(RichText::new(text).monospace()).wrap());
        });
    };
    let Some(http) = state.mcp.clone() else {
        indented(ui, |ui| {
            help(ui, "Turn it on to see how to connect a client.")
        });
        return;
    };
    let app = std::env::current_exe().unwrap_or_else(|_| "ackydevelop".into());
    let command = format!("\"{}\" --mcp", app.display());
    widgets::section(ui, "Connect with a command");
    ui.add_space(design::HELP_GAP);
    indented(ui, |ui| {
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
    ui.add_space(design::SECTION_GAP);
    widgets::section(ui, "Connect with a URL");
    ui.add_space(design::HELP_GAP);
    indented(ui, |ui| {
        match http {
            Ok(at) => {
                help(ui, "Send the token as: Authorization: Bearer <token>");
                line(ui, &format!("http://{at}/mcp"), "URL");
                ui.horizontal(|ui| {
                    copy(ui, &mcp.token, "token");
                    let shown = if state.show_token {
                        mcp.token.clone()
                    } else {
                        "•".repeat(16)
                    };
                    ui.label(RichText::new(shown).monospace());
                    let show = if state.show_token { "Hide" } else { "Show" };
                    if ui.button(show).clicked() {
                        state.show_token = !state.show_token;
                    }
                    let new = ui.button("New token");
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
                ui.label(RichText::new(why).color(theme::c().orange));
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
    ui.add_space(design::SECTION_GAP);
    widgets::section(ui, "What a client sees");
    ui.add_space(design::HELP_GAP);
    indented(ui, |ui| {
        help(
            ui,
            "Never given to a client: .env files, private keys, credential files, and lines that look \
         like they set a secret. ackyDevelop can't recognise every secret, so treat the rest of \
         the project, and what allowed commands print, as visible to the client and its model.",
        )
    });
}

/// The warning at the top of Code Suggestions: what's never sent, and
/// that everything else can be. True when its × was clicked.
fn suggestions_warning(ui: &mut Ui) -> bool {
    let c = theme::c();
    let mut dismissed = false;
    Frame::new()
        .fill(c.orange.gamma_multiply(0.12))
        .stroke(egui::Stroke::new(1.0, c.orange.gamma_multiply(0.6)))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} Code is sent to your endpoint", icon::WARNING))
                        .color(c.orange)
                        .strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close = ui
                        .add(
                            egui::Button::new(icon::X)
                                .frame_when_inactive(false)
                                .small(),
                        )
                        .on_hover_text("Dismiss");
                    close.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "Dismiss warning")
                    });
                    dismissed = close.clicked();
                });
            });
            ui.label(
                "Never sent: .env files, private keys and credential files (such as .pem, \
                 .key, id_rsa, .netrc), and ackyDevelop's own settings. Every other file \
                 you edit can be sent, so keep secrets out of code while suggestions are on.",
            );
        });
    dismissed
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
        egui::ComboBox::from_id_salt(id)
            .selected_text(shown)
            .width(200.0)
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
            });
        widgets::stepper(ui, size, range, 1.0, |v| format!("{v:.0} pt"));
    }
}

/// Two point values side by side: across, then down.
fn pair(v: &mut [f32; 2], range: std::ops::RangeInclusive<f32>) -> impl FnOnce(&mut Ui) + '_ {
    move |ui| {
        let [x, y] = v;
        widgets::stepper(ui, x, range.clone(), 1.0, |v| format!("{v:.0}"));
        ui.add_space(8.0);
        widgets::stepper(ui, y, range, 1.0, |v| format!("{v:.0}"));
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
    endpoint: String,
    key: String,
    pending: Option<std::sync::mpsc::Receiver<Result<Vec<String>, String>>>,
    items: Vec<String>,
    error: Option<String>,
    loaded: bool,
}
impl ModelPicker {
    fn show(&mut self, ui: &mut Ui, endpoint: &str, key: &str, model: &mut String) {
        if self.endpoint != endpoint || self.key != key {
            *self = Self {
                endpoint: endpoint.into(),
                key: key.into(),
                ..Default::default()
            };
        }
        let refresh = ui
            .horizontal(|ui| {
                egui::ComboBox::from_id_salt("suggestion_models")
                    .width(220.)
                    .selected_text(if model.is_empty() {
                        "Choose a model"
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
        if !endpoint.trim().is_empty() && ((!self.loaded && self.pending.is_none()) || refresh) {
            self.loaded = true;
            self.pending = Some(crate::suggestions::models(
                crate::settings::Suggestions {
                    endpoint: endpoint.into(),
                    api_key: key.into(),
                    ..Default::default()
                },
                ui.ctx().clone(),
            ));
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
