//! Colours, fonts and spacing. See docs/2026-12-12-look-and-feel.md.
//!
//! Everything comes from the chosen theme (#11, Settings > Appearance) and
//! can change while the app runs, so widgets read colours with [`c()`]
//! each frame.

use std::sync::RwLock;

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};

use crate::design;
use crate::settings::{BUNDLED_FONT, Palette, Settings, Theme};

/// Every colour the UI uses, derived from a [`Palette`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    /// Window background, behind the islands.
    pub window_bg: Color32,
    /// Island (panel) background.
    pub island_bg: Color32,
    /// Grouped sections inside an island (settings rows).
    pub group_bg: Color32,
    pub hover_bg: Color32,
    pub pressed_bg: Color32,
    pub hairline: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    /// Ordinary labels, a step down from titles and code (#74).
    pub label: Color32,
    /// Help under a setting: darker than `text_dim`.
    pub help: Color32,
    /// Buttons and dropdowns, and under the pointer.
    pub control: Color32,
    pub control_hover: Color32,
    /// Outline of dropdowns, tick boxes and fields.
    pub control_edge: Color32,
    /// Selection and active state.
    pub accent: Color32,
    /// Tinted fill behind selected items.
    pub accent_fill: Color32,
    pub cyan: Color32,
    /// Comments in code.
    pub comment: Color32,
    /// Function and method names in code.
    pub function: Color32,
    /// Struct fields and keys, HTML attributes.
    pub attribute: Color32,
    pub green: Color32,
    pub red: Color32,
    pub orange: Color32,
    pub purple: Color32,
    /// Numbers in YAML.
    pub yellow: Color32,
    /// File and folder names in the Project panel.
    pub project_text: Color32,
    /// Strings; used by the syntax highlighter (F3) and project badges.
    pub pink: Color32,
}

/// Mix `a` towards `b` by `t` (0 = a, 1 = b), per sRGB channel.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()))
}

impl Colours {
    pub fn from_palette(p: &Palette) -> Self {
        let bg = p.background;
        Self {
            window_bg: p.window,
            island_bg: bg,
            group_bg: mix(bg, p.text, 0.04),
            hover_bg: mix(bg, p.text, 0.08),
            pressed_bg: mix(bg, p.text, 0.12),
            hairline: mix(bg, p.text, 0.10),
            text: p.text,
            text_dim: mix(p.text, bg, 0.45),
            label: mix(p.text, bg, design::LABEL_FADE),
            help: mix(p.text, bg, design::HELP_FADE),
            control: mix(p.text, bg, design::CONTROL_FILL),
            control_hover: mix(p.text, bg, design::CONTROL_HOVER),
            control_edge: mix(p.text, bg, design::CONTROL_EDGE),
            accent: p.cyan,
            accent_fill: mix(bg, p.cyan, 0.15),
            cyan: p.cyan,
            green: p.comments,
            comment: p.code_comments,
            function: p.functions,
            attribute: p.attributes,
            red: p.deleted,
            orange: p.parameters,
            purple: p.variables,
            yellow: p.numbers,
            pink: p.strings,
            project_text: p.project_text,
        }
    }

    /// Badge colours for projects, picked by path. No red: it reads as an error.
    pub fn badges(&self) -> [Color32; 5] {
        [self.green, self.cyan, self.purple, self.orange, self.pink]
    }
}

static COLOURS: RwLock<Option<Colours>> = RwLock::new(None);

/// The current colours.
pub fn c() -> Colours {
    let current = *COLOURS.read().unwrap_or_else(|e| e.into_inner());
    current.unwrap_or_else(|| Colours::from_palette(&Palette::default()))
}

pub use design::{
    BREADCRUMB_HEIGHT, ICON_SIZE, STATUS_BAR_HEIGHT, TITLE_BAR_HEIGHT, TOOL_STRIP_WIDTH,
};
pub const ISLAND_RADIUS: u8 = design::PANEL_RADIUS as u8;

/// Main content areas (Project, editor, bottom panel, welcome list): the background
/// colour, flush against their neighbours with no gap, as in Settings.
pub fn content() -> egui::Frame {
    egui::Frame::new()
        .fill(c().island_bg)
        .inner_margin(Margin::same(8))
}

/// Which corners of a panel to round (#31).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Corners {
    pub nw: bool,
    pub ne: bool,
    pub sw: bool,
    pub se: bool,
}

impl Corners {
    /// `frame` with these corners rounded by [`ISLAND_RADIUS`].
    pub fn apply(self, frame: egui::Frame) -> egui::Frame {
        let r = |on: bool| if on { ISLAND_RADIUS } else { 0 };
        frame.corner_radius(CornerRadius {
            nw: r(self.nw),
            ne: r(self.ne),
            sw: r(self.sw),
            se: r(self.se),
        })
    }
}

/// The workspace's panes (side panel, editor, bottom panel) form one block
/// inside the darker chrome. Round only the block's outer corners, where a
/// pane meets the chrome; edges shared between panes stay square.
/// Returns the corners for (side panel, editor, bottom panel).
pub fn workspace_corners(side: bool, bottom: bool) -> (Corners, Corners, Corners) {
    let side_panel = Corners {
        nw: true,
        sw: !bottom,
        ..Corners::default()
    };
    let editor = Corners {
        nw: !side,
        ne: true,
        sw: !side && !bottom,
        se: !bottom,
    };
    let bottom_panel = Corners {
        sw: true,
        se: true,
        ..Corners::default()
    };
    (side_panel, editor, bottom_panel)
}

/// Plain frame in the window background colour (title bar, strips, status bar).
pub fn chrome() -> egui::Frame {
    egui::Frame::new().fill(c().window_bg)
}

/// The window edge with nothing painted: the colour (and the project's
/// glow) underneath shows through.
pub fn bare_chrome() -> egui::Frame {
    egui::Frame::new()
}

/// How much of the glow's colour is mixed in at `offset` from its middle:
/// [`design::GLOW_STRENGTH`] there, easing out to nothing at the ellipse
/// [`design::GLOW_WIDTH`] across and [`design::GLOW_HEIGHT`] down.
pub fn glow_amount(offset: egui::Vec2) -> f32 {
    let d =
        ((offset.x / design::GLOW_WIDTH).powi(2) + (offset.y / design::GLOW_HEIGHT).powi(2)).sqrt();
    let f = (1.0 - d).max(0.0);
    design::GLOW_STRENGTH * f * f * (3.0 - 2.0 * f)
}

/// The project badge's colour bleeding softly into the window edge around
/// `centre`. Paint it on the backdrop, under [`bare_chrome`] panels.
pub fn paint_glow(painter: &egui::Painter, centre: egui::Pos2, colour: Color32) {
    if design::GLOW_STRENGTH <= 0.0 {
        return;
    }
    let base = c().window_bg;
    let size = egui::vec2(design::GLOW_WIDTH, design::GLOW_HEIGHT) * 2.0;
    let rect = egui::Rect::from_center_size(centre, size);
    // Fine enough that the colour steps between vertices can't be seen.
    let (across, down) = (48u32, 16u32);
    let mut mesh = egui::Mesh::default();
    for j in 0..=down {
        for i in 0..=across {
            let at = rect.min
                + egui::vec2(
                    rect.width() * i as f32 / across as f32,
                    rect.height() * j as f32 / down as f32,
                );
            mesh.colored_vertex(at, mix(base, colour, glow_amount(at - centre)));
        }
    }
    let row = across + 1;
    for j in 0..down {
        for i in 0..across {
            let a = j * row + i;
            mesh.add_triangle(a, a + 1, a + row + 1);
            mesh.add_triangle(a, a + row + 1, a + row);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Set up the window once at start-up. Fonts come with [`apply`].
pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    // The framework has its own Cmd+/- handler which scales the entire
    // window. Leave editor magnification to our command registry.
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
}

static FONT_PROBLEMS: RwLock<Vec<String>> = RwLock::new(Vec::new());
static TERMINAL_SIZE: RwLock<f32> = RwLock::new(13.0);
/// The theme's interface, panel and editor font sizes, for the helpers
/// below.
static SIZES: RwLock<[f32; 3]> = RwLock::new([13.0; 3]);

fn sizes() -> [f32; 3] {
    *SIZES.read().unwrap_or_else(|e| e.into_inner())
}

/// No helper goes smaller than this, however small the setting.
const SMALLEST: f32 = 6.0;

/// Interface text, `delta` points from the theme's interface font size
/// (+1 for a title, -1 for help, -2 small). Every size outside the theme
/// comes from one of these helpers, so all of it follows Settings ›
/// Appearance (a test checks).
pub fn interface_font(delta: f32) -> FontId {
    FontId::new((sizes()[0] + delta).max(SMALLEST), FontFamily::Proportional)
}

/// An icon beside interface text, `delta` points from its size.
pub fn interface_icons(delta: f32) -> FontId {
    FontId::new((sizes()[0] + delta).max(SMALLEST), icons())
}

/// An icon in a tool panel, `delta` points from the panel font size.
pub fn panel_icons(delta: f32) -> FontId {
    FontId::new((sizes()[1] + delta).max(SMALLEST), icons())
}

/// Code outside the editor (previews, commands), `delta` points from the
/// editor font size, in the editor font.
pub fn code_font(delta: f32) -> FontId {
    FontId::new((sizes()[2] + delta).max(SMALLEST), FontFamily::Monospace)
}

/// Fonts the theme names that couldn't be loaded (the bundled font is
/// used instead).
pub fn font_problems() -> Vec<String> {
    FONT_PROBLEMS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// The terminal's font, from the theme.
pub fn terminal_font() -> FontId {
    let size = *TERMINAL_SIZE.read().unwrap_or_else(|e| e.into_inner());
    FontId::new(size, terminal_family())
}

pub fn panel_family() -> FontFamily {
    FontFamily::Name("panel".into())
}

fn panel_bold() -> FontFamily {
    FontFamily::Name("panel-bold".into())
}

fn terminal_family() -> FontFamily {
    FontFamily::Name("terminal".into())
}

/// The bundled monospace font, whatever the theme says: for marks that
/// must look the same everywhere (file icon letters).
pub fn bundled_mono() -> FontFamily {
    FontFamily::Name("bundled-mono".into())
}

/// Inter, bundled: names and headings on the Welcome screen, where a
/// proportional face beside the monospaced paths and branches gives the
/// page some contrast, whatever the interface font is.
pub fn display() -> FontFamily {
    FontFamily::Name("display".into())
}

/// Phosphor's icons alone (egui_phosphor registers the family).
pub fn icons() -> FontFamily {
    FontFamily::Name("phosphor".into())
}

/// Inter SemiBold, for [`display`]'s names and titles.
pub fn display_semibold() -> FontFamily {
    FontFamily::Name("display-semibold".into())
}

/// The interface font's bold, for titles.
pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// The title of a page, panel, dialog or card.
pub fn title(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text)
        .text_style(TextStyle::Heading)
        .color(c().text)
}

/// The heading of a side panel (Open Files, Project…): the same font,
/// size, weight and colour as the project name in the title bar.
pub fn panel_title(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text)
        .font(interface_font(0.0))
        .color(c().label)
}

/// Help under a setting.
pub fn help(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text)
        .text_style(help_style())
        .color(c().help)
}

pub fn help_style() -> TextStyle {
    TextStyle::Name("help".into())
}

/// Apply colours, fonts and spacing from the chosen theme. Cheap unless
/// the font families change; call whenever settings change.
pub fn apply(ctx: &egui::Context, settings: &Settings) {
    let theme = settings.theme();
    let colours = Colours::from_palette(&theme.palette);
    *COLOURS.write().unwrap_or_else(|e| e.into_inner()) = Some(colours);
    *TERMINAL_SIZE.write().unwrap_or_else(|e| e.into_inner()) = theme.terminal_font_size;
    *SIZES.write().unwrap_or_else(|e| e.into_inner()) = [
        theme.ui_font_size,
        theme.panel_font_size,
        theme.editor_font_size,
    ];

    // Fonts only reload when the families change (per context: tests make
    // several).
    let families = [
        theme.ui_font.clone(),
        theme.panel_font.clone(),
        theme.editor_font.clone(),
        theme.terminal_font.clone(),
    ];
    let id = egui::Id::unique("theme_font_families");
    if ctx.data(|d| d.get_temp::<[String; 4]>(id)) != Some(families.clone()) {
        let (definitions, problems) = fonts(theme);
        ctx.set_fonts(definitions);
        *FONT_PROBLEMS.write().unwrap_or_else(|e| e.into_inner()) = problems;
        ctx.data_mut(|d| d.insert_temp(id, families));
    }

    let ui_size = theme.ui_font_size;
    let code_size = theme.editor_font_size;
    let [ix, iy] = theme.item_spacing;
    let [bx, by] = theme.button_padding;
    ctx.all_styles_mut(|style| {
        style.text_styles = text_styles(
            ui_size,
            code_size,
            FontFamily::Proportional,
            FontFamily::Monospace,
            bold(),
        );
        style.spacing.item_spacing = egui::vec2(ix, iy);
        style.spacing.button_padding = egui::vec2(bx, by);
        style.spacing.interact_size.y = design::CONTROL_HEIGHT;
        style.visuals = visuals(&colours);
    });
}

/// Keep typography's relative sizes in one place. A tool panel borrows
/// these styles with its own size, so zooming the editor can't enlarge Git.
fn text_styles(
    ui_size: f32,
    code_size: f32,
    regular: FontFamily,
    code: FontFamily,
    heading: FontFamily,
) -> std::collections::BTreeMap<TextStyle, FontId> {
    [
        (
            TextStyle::Heading,
            FontId::new(ui_size + design::TITLE_SIZE, heading),
        ),
        (
            help_style(),
            FontId::new(ui_size + design::HELP_SIZE, regular.clone()),
        ),
        (TextStyle::Body, FontId::new(ui_size, regular.clone())),
        (TextStyle::Button, FontId::new(ui_size, regular.clone())),
        (TextStyle::Small, FontId::new(ui_size - 2.0, regular)),
        (TextStyle::Monospace, FontId::new(code_size, code)),
    ]
    .into()
}

/// Apply the tool panel size only to its contents. Editor tabs, terminal
/// buffers and Settings keep their own typography.
pub fn panel_fonts(ui: &mut egui::Ui, size: f32) {
    ui.style_mut().text_styles =
        text_styles(size, size, panel_family(), panel_family(), panel_bold());
}

/// At the default size the tree and Git graph keep their familiar 22pt rows.
/// Grow for larger text; a giant font in a tiny row makes a lovely ransom note.
pub fn panel_row_height(ui: &egui::Ui) -> f32 {
    (ui.text_style_height(&TextStyle::Body) + 6.0).max(22.0)
}

/// The theme's fonts: interface (proportional), editor (monospace) and
/// terminal. Each falls back to the bundled monospace font, then Phosphor
/// icons and emoji. The default theme uses the bundled font everywhere.
/// Also returns the fonts that couldn't be loaded.
fn fonts(theme: &Theme) -> (egui::FontDefinitions, Vec<String>) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    let mono_list = fonts.families[&FontFamily::Monospace].clone();
    let bundled = mono_list[0].clone();
    let mut problems = Vec::new();
    let mut font = |family: &str| -> String {
        let family = family.trim();
        if family.is_empty() || family.eq_ignore_ascii_case(BUNDLED_FONT) {
            return bundled.clone();
        }
        let name = format!("theme:{family}");
        if fonts.font_data.contains_key(&name) {
            return name;
        }
        match crate::fonts::load(family) {
            Ok(data) => {
                fonts.font_data.insert(name.clone(), data.into());
                name
            }
            Err(e) => {
                problems.push(format!("{e}; using {BUNDLED_FONT}"));
                bundled.clone()
            }
        }
    };
    let ui = font(&theme.ui_font);
    let panel = font(&theme.panel_font);
    let editor = font(&theme.editor_font);
    let terminal = font(&theme.terminal_font);
    // `first`, then the bundled font (unless that's `first`), then `rest`.
    let family = |first: &str, rest: &[String]| -> Vec<String> {
        let mut list = vec![first.to_owned()];
        if first != bundled {
            list.push(bundled.clone());
        }
        list.extend(rest.iter().filter(|n| **n != bundled).cloned());
        list
    };
    if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
        prop.retain(|name| name != "Ubuntu-Light");
        let rest = prop.clone();
        *prop = family(&ui, &rest);
    }
    fonts
        .families
        .insert(FontFamily::Monospace, family(&editor, &mono_list));
    fonts
        .families
        .insert(terminal_family(), family(&terminal, &mono_list));
    fonts
        .families
        .insert(panel_family(), family(&panel, &mono_list));
    // Titles use the matching bold face, or the bundled Hack Bold when
    // a family does not supply one. Panel titles follow the panel font too.
    for (setting, loaded, regular, heading, bold_name) in [
        (
            &theme.ui_font,
            &ui,
            FontFamily::Proportional,
            bold(),
            "theme:bold",
        ),
        (
            &theme.panel_font,
            &panel,
            panel_family(),
            panel_bold(),
            "theme:panel-bold",
        ),
    ] {
        let own = if *loaded == bundled {
            None
        } else {
            crate::fonts::load_bold(setting.trim())
        };
        let data = own.unwrap_or_else(|| {
            egui::FontData::from_static(include_bytes!("../assets/fonts/Hack-Bold.ttf"))
        });
        fonts.font_data.insert(bold_name.to_owned(), data.into());
        let mut list = vec![bold_name.to_owned()];
        list.extend(fonts.families[&regular].iter().cloned());
        fonts.families.insert(heading, list);
    }
    // Inter for the Welcome screen, falling back as the interface font does.
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (name, data, family) in [
        (
            "inter",
            &include_bytes!("../assets/fonts/Inter-Regular.ttf")[..],
            display(),
        ),
        (
            "inter-semibold",
            &include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..],
            display_semibold(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.to_owned(), egui::FontData::from_static(data).into());
        // Inter has glyphs of its own where Phosphor's icons are, so draw
        // icons beside it with `icons()`, not in this family.
        let mut list = vec![name.to_owned()];
        list.extend(fallback.iter().cloned());
        fonts.families.insert(family, list);
    }
    fonts.families.insert(bundled_mono(), mono_list);
    // Last, for the keys Hack doesn't have: ⌘ ⇧ ⌥ ⋮.
    #[cfg(target_os = "macos")]
    if let Ok(data) = crate::fonts::load("/System/Library/Fonts/Apple Symbols.ttf") {
        fonts.font_data.insert("symbols".into(), data.into());
        for list in fonts.families.values_mut() {
            list.push("symbols".into());
        }
    }
    (fonts, problems)
}

fn visuals(c: &Colours) -> egui::Visuals {
    // egui's own light or dark base for what isn't set below (shadows,
    // the text cursor, scroll bars).
    let light = Palette {
        background: c.island_bg,
        ..Palette::default()
    }
    .is_light();
    let mut v = if light {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    let radius = CornerRadius::same(design::CONTROL_RADIUS as u8);

    v.override_text_color = Some(c.label);
    v.weak_text_color = Some(c.text_dim);
    v.panel_fill = c.window_bg;
    v.window_fill = c.island_bg;
    v.window_stroke = Stroke::new(1.0, c.hairline);
    v.window_corner_radius = CornerRadius::same(ISLAND_RADIUS);
    v.menu_corner_radius = CornerRadius::same(6);
    v.extreme_bg_color = c.window_bg;
    v.faint_bg_color = c.hover_bg;
    v.text_edit_bg_color = Some(c.window_bg);
    v.hyperlink_color = c.cyan;
    v.warn_fg_color = c.orange;
    v.error_fg_color = c.red;
    v.selection.bg_fill = c.accent_fill;
    v.selection.stroke = Stroke::new(1.0, c.accent);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = c.island_bg;
    w.noninteractive.weak_bg_fill = c.island_bg;
    w.noninteractive.bg_stroke = Stroke::new(1.0, c.hairline);
    w.noninteractive.fg_stroke = Stroke::new(1.0, c.text);
    w.noninteractive.corner_radius = radius;

    // Buttons are filled and rounded, with a faint outline a shade lighter
    // than their fill (the Projects page design); fields have a dark fill.
    let edge = mix(c.control, c.control_edge, 0.35);
    w.inactive.bg_fill = c.control;
    w.inactive.weak_bg_fill = c.control;
    w.inactive.bg_stroke = Stroke::new(1.0, edge);
    w.inactive.fg_stroke = Stroke::new(1.0, c.label);
    w.inactive.corner_radius = radius;

    w.hovered.bg_fill = c.control_hover;
    w.hovered.weak_bg_fill = c.control_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, mix(c.control_hover, c.control_edge, 0.35));
    w.hovered.fg_stroke = Stroke::new(1.0, c.text);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = c.pressed_bg;
    w.active.weak_bg_fill = c.pressed_bg;
    w.active.bg_stroke = Stroke::new(1.0, c.accent);
    w.active.fg_stroke = Stroke::new(1.0, c.text);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;

    w.open = w.hovered;
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_outer_corners_of_the_pane_block_are_rounded() {
        let c = |nw, ne, sw, se| Corners { nw, ne, sw, se };
        // Everything open: side top-left, editor top-right, bottom's two.
        assert_eq!(
            workspace_corners(true, true),
            (
                c(true, false, false, false),
                c(false, true, false, false),
                c(false, false, true, true)
            )
        );
        // No bottom panel: the side panel and editor reach the bottom.
        let (side, editor, _) = workspace_corners(true, false);
        assert_eq!(side, c(true, false, true, false));
        assert_eq!(editor, c(false, true, false, true));
        // No side panel: the editor takes the left corners too.
        let (_, editor, _) = workspace_corners(false, true);
        assert_eq!(editor, c(true, true, false, false));
        assert_eq!(workspace_corners(false, false).1, c(true, true, true, true));
    }

    #[test]
    fn the_glow_is_strongest_in_the_middle_and_fades_to_nothing() {
        let at = |x: f32, y: f32| glow_amount(egui::vec2(x, y));
        assert_eq!(at(0.0, 0.0), design::GLOW_STRENGTH);
        assert!(at(100.0, 0.0) < at(0.0, 0.0));
        assert!(at(300.0, 0.0) < at(100.0, 0.0));
        assert_eq!(at(design::GLOW_WIDTH, 0.0), 0.0);
        assert_eq!(at(0.0, design::GLOW_HEIGHT), 0.0);
        assert_eq!(at(design::GLOW_WIDTH, design::GLOW_HEIGHT), 0.0);
    }

    #[test]
    fn panel_titles_look_like_the_title_bar_project_name() {
        // The project name is a flat button: the Button text style (the
        // interface font, regular), coloured by the inactive widget stroke.
        let ctx = egui::Context::default();
        apply(&ctx, &Settings::default());
        let style = ctx.style_of(egui::Theme::Dark);
        assert_eq!(interface_font(0.0), style.text_styles[&TextStyle::Button]);
        assert_eq!(style.visuals.widgets.inactive.fg_stroke.color, c().label);
    }

    #[test]
    fn text_gets_darker_from_title_to_label_to_help() {
        let c = Colours::from_palette(&Palette::default());
        let light = |c: Color32| c.g();
        assert!(light(c.text) > light(c.label) + 20);
        assert!(light(c.label) > light(c.help) + 40);
        // Still readable: 4 to 1 or better.
        let linear = |v: u8| ((f32::from(v) / 255.0 + 0.055) / 1.055).powf(2.4);
        let shine =
            |c: Color32| 0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b());
        assert!((shine(c.help) + 0.05) / (shine(c.island_bg) + 0.05) >= 4.0);
    }

    /// Hack has no ⌘ or ⋮, so they were empty boxes.
    #[cfg(target_os = "macos")]
    #[test]
    fn every_font_can_draw_the_shortcut_keys() {
        let (fonts, _) = fonts(&Theme::default());
        for (family, list) in &fonts.families {
            for key in "⌘⇧⌥⌃⋮⏎⌫".chars() {
                let drawn = list.iter().any(|name| {
                    let data: &[u8] = fonts.font_data[name].font.as_ref().as_ref();
                    let face = ttf_parser::Face::parse(data, 0).unwrap();
                    face.glyph_index(key).is_some()
                });
                assert!(drawn, "{key} in {family:?}");
            }
        }
    }

    #[test]
    fn titles_are_bold() {
        let (fonts, _) = fonts(&Theme::default());
        let first = &fonts.families[&bold()][0];
        let face =
            ttf_parser::Face::parse(fonts.font_data[first].font.as_ref().as_ref(), 0).unwrap();
        assert!(face.is_bold());
        assert!(
            fonts.families[&bold()]
                .iter()
                .any(|f| f.contains("phosphor"))
        );
    }

    #[test]
    fn the_default_theme_uses_the_bundled_font_everywhere() {
        let (fonts, problems) = fonts(&Theme::default());
        assert!(problems.is_empty());
        let first = |f: FontFamily| fonts.families[&f][0].clone();
        assert_eq!(first(FontFamily::Proportional), "Hack");
        assert_eq!(first(FontFamily::Monospace), "Hack");
        assert_eq!(first(terminal_family()), "Hack");
        assert_eq!(first(panel_family()), "Hack");
        // Phosphor icons come straight after the text font.
        assert!(fonts.families[&FontFamily::Proportional][1].contains("phosphor"));
    }

    #[test]
    fn panel_font_family_is_independent_of_the_interface_and_editor() {
        let theme = Theme {
            panel_font: concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Hack-Bold.ttf").into(),
            ..Theme::default()
        };
        let (fonts, problems) = fonts(&theme);
        assert!(problems.is_empty());
        assert!(fonts.families[&panel_family()][0].starts_with("theme:"));
        assert_eq!(fonts.families[&FontFamily::Proportional][0], "Hack");
        assert_eq!(fonts.families[&FontFamily::Monospace][0], "Hack");
    }

    #[test]
    fn a_missing_font_falls_back_to_the_bundled_one() {
        let theme = Theme {
            editor_font: "No Such Font Anywhere".into(),
            ..Theme::default()
        };
        let (fonts, problems) = fonts(&theme);
        assert_eq!(fonts.families[&FontFamily::Monospace][0], "Hack");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("No Such Font Anywhere"));
    }

    #[test]
    fn default_palette_gives_expected_shades() {
        let c = Colours::from_palette(&Palette::default());
        assert_eq!(c.island_bg, Color32::from_rgb(0x2D, 0x2A, 0x2E));
        // The window edge is the panels' colour.
        assert_eq!(c.window_bg, c.island_bg);
        assert_eq!(c.accent, Color32::from_rgb(0x78, 0xDC, 0xE8));
        // The Project panel's names match the start-up hints' dim text.
        assert_eq!(c.project_text, c.text_dim);
    }

    /// Code outside the tests, without its test modules: the lines after a
    /// `#[cfg(test)]` up to the end of the item it marks.
    fn shipped_lines(text: &str) -> Vec<(usize, &str)> {
        let mut out = Vec::new();
        let mut skip_depth: Option<i32> = None;
        let mut depth = 0i32;
        let mut marked = false;
        for (n, line) in text.lines().enumerate() {
            let opens = line.matches('{').count() as i32;
            let closes = line.matches('}').count() as i32;
            if line.trim_start().starts_with("#[cfg(test)]") {
                marked = true;
            } else if marked && skip_depth.is_none() && !line.trim_start().starts_with("#[") {
                marked = false;
                skip_depth = Some(depth);
            }
            if skip_depth.is_none() {
                out.push((n + 1, line));
            }
            depth += opens - closes;
            if let Some(d) = skip_depth
                && depth <= d
                && (opens > 0 || closes > 0 || line.trim_end().ends_with(';'))
            {
                skip_depth = None;
            }
        }
        out
    }

    #[test]
    fn every_font_size_follows_the_settings() {
        // A number as a font's size: it would ignore Settings › Appearance.
        // Use interface_font, interface_icons, panel_icons, code_font, or
        // a size from the Ui's text styles. Spinners are icons, not text.
        let fixed = regex::Regex::new(
            // An offset of 10 or more is a point size by mistake, also in a
            // ("text", size, colour) part of a line.
            r#"FontId::(new|proportional|monospace)\(\s*[0-9]|\.size\(\s*[0-9]|(text_font|interface_font|code_font)\(\s*[1-9][0-9]|\("[^"]*",\s*[1-9][0-9](\.[0-9]+)?\s*,"#,
        )
        .unwrap();
        let mut found = Vec::new();
        let mut folders = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if path.is_dir() {
                    if name != "bench" {
                        folders.push(path);
                    }
                    continue;
                }
                if !name.ends_with(".rs") || name.ends_with("tests.rs") || name == "theme.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for (n, line) in shipped_lines(&text) {
                    if fixed.is_match(line) && !line.contains("Spinner") {
                        found.push(format!("{}:{n}: {}", path.display(), line.trim()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "fixed font sizes:\n{}", found.join("\n"));
    }

    #[test]
    fn test_modules_are_left_out_of_the_check() {
        let text = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn b() {\n    }\n}\nfn c() {}\n";
        let kept: Vec<usize> = shipped_lines(text).into_iter().map(|(n, _)| n).collect();
        assert_eq!(kept, [1, 2, 7]);
    }

    #[test]
    fn helpers_follow_the_theme_sizes() {
        let mut settings = Settings::default();
        settings.theme_mut().ui_font_size = 16.0;
        settings.theme_mut().panel_font_size = 11.0;
        settings.theme_mut().editor_font_size = 18.0;
        let ctx = egui::Context::default();
        apply(&ctx, &settings);
        // Other tests apply their own themes at the same time: check the
        // sizes against each other, not alone.
        let [ui, panel, editor] = sizes();
        assert_eq!(interface_font(1.0).size, (ui + 1.0).max(SMALLEST));
        assert_eq!(panel_icons(-2.0).size, (panel - 2.0).max(SMALLEST));
        assert_eq!(code_font(0.0).size, editor);
        assert_eq!(interface_font(-100.0).size, SMALLEST);
    }
}
