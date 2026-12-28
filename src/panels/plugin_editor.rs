//! The Plugin Editor (#12): your plugins and the open project's in a
//! list, the selected one beside it, its script in the code editor.
//!
//! Shown in its own editor tab (purple, so it isn't taken for a file) and
//! on the Welcome screen's Plugins page. The page edits the lists it's
//! given in place; whoever shows it saves them (settings.toml, and
//! `.acky/plugins.toml` through `Workspace::sync_project_plugins`).

use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, Sense, Ui, vec2,
};
use egui_phosphor::regular as icon;

use crate::editor::view::{self, ViewState};
use crate::editor::{Config, EditorCore};
use crate::plugins::{Mode, Plugin, interpreter};
use crate::{commands, theme, widgets};

use super::plugin_icons;

/// Width of the list of plugins.
const LIST_WIDTH: f32 = 296.0;
/// Height of a row in the list.
const ROW_HEIGHT: f32 = 44.0;

/// Which plugin: in your list or the project's, and where in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pick {
    pub project: bool,
    pub index: usize,
}

/// The open project's plugins, for the page to edit.
pub struct ProjectSide<'a> {
    pub name: &'a str,
    pub plugins: &'a mut Vec<Plugin>,
    /// You've approved the file as it is now.
    pub approved: bool,
    /// The project files the plugins run, and those changed since you
    /// approved them (#49).
    pub scripts: &'a [String],
    pub changed: &'a [String],
    /// Why `.acky/plugins.toml` couldn't be read.
    pub error: Option<&'a str>,
}

/// What the page asks of whoever shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Approve the project's plugin file as it is.
    ApproveProject,
    /// Choose a file of plugins to add to yours.
    Import,
}

/// What `$FILE` and the others hold now, for the Variables menu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vars {
    pub file: Option<std::path::PathBuf>,
    pub project: Option<std::path::PathBuf>,
    /// 1-based.
    pub line: usize,
    pub selection: String,
}

/// The script being edited.
struct Script {
    pick: Pick,
    /// The plugin's command when the core was last in step with it.
    text: String,
    core: EditorCore,
    view: ViewState,
}

/// The page's own state, kept while the tab is open.
#[derive(Default)]
pub struct PluginEditor {
    pub selected: Option<Pick>,
    pub query: String,
    /// The script fills the page.
    pub maximised: bool,
    script: Option<Script>,
    /// A new "Only for" pattern being typed.
    pattern: Option<String>,
    /// The pattern field has just opened: focus it.
    pattern_opened: bool,
    /// Settings' timeout, for plugins that don't set their own.
    default_timeout: u32,
    /// The plugin shown last frame.
    shown: Option<Pick>,
}

impl PluginEditor {
    /// A file pattern is half typed: Esc is for dropping it.
    pub fn typing_pattern(&self) -> bool {
        self.pattern.is_some()
    }
}

impl PluginEditor {
    /// The script editor's text (tests).
    #[cfg(test)]
    pub fn script_text(&self) -> Option<String> {
        self.script.as_ref().map(|s| s.core.text())
    }
}

/// The colours a plugin can have: its `colour` key, and the name shown.
const COLOURS: [(&str, &str); 6] = [
    ("green", "Green"),
    ("cyan", "Cyan"),
    ("purple", "Purple"),
    ("orange", "Orange"),
    ("red", "Red"),
    ("pink", "Pink"),
];

fn named_colour(key: &str) -> Option<Color32> {
    let c = theme::c();
    Some(match key {
        "green" => c.green,
        "cyan" => c.cyan,
        "purple" => c.purple,
        "orange" => c.orange,
        "red" => c.red,
        "pink" => c.pink,
        _ => return None,
    })
}

/// A plugin's colour: the one chosen, else one from its name, as
/// projects' badges are.
pub fn plugin_colour(p: &Plugin) -> Color32 {
    named_colour(&p.colour).unwrap_or_else(|| {
        let sum: usize = p.name.bytes().map(usize::from).sum();
        let badges = theme::c().badges();
        badges[sum % badges.len()]
    })
}

/// Which row to select after deleting row `deleted` of `len_before`.
fn after_delete(len_before: usize, deleted: usize) -> Option<usize> {
    (len_before > 1).then(|| deleted.min(len_before - 2))
}

/// The plugins whose names match `query`, yours first.
fn visible(mine: &[Plugin], project: Option<&[Plugin]>, query: &str) -> Vec<Pick> {
    let query = query.trim().to_lowercase();
    let matches = |p: &Plugin| query.is_empty() || p.name.to_lowercase().contains(&query);
    let mut picks: Vec<Pick> = mine
        .iter()
        .enumerate()
        .filter(|(_, p)| matches(p))
        .map(|(index, _)| Pick {
            project: false,
            index,
        })
        .collect();
    if let Some(list) = project {
        picks.extend(
            list.iter()
                .enumerate()
                .filter(|(_, p)| matches(p))
                .map(|(index, _)| Pick {
                    project: true,
                    index,
                }),
        );
    }
    picks
}

/// The dim line under a plugin's name: "Selection · ⌘⌥J", "File · *.go · on save".
fn summary(p: &Plugin) -> String {
    let mut parts = vec![p.mode.label().to_owned()];
    if p.mode == Mode::File {
        let mut patterns = p
            .files
            .split([',', ' ', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(first) = patterns.next() {
            let more = patterns.count();
            parts.push(if more > 0 {
                format!("{first} +{more}")
            } else {
                first.to_owned()
            });
        }
    }
    if !p.shortcut.is_empty() {
        parts.push(commands::shortcut_label(&p.shortcut));
    }
    if p.on_save && p.mode == Mode::File {
        parts.push("on save".into());
    }
    if !p.enabled {
        parts.push("off".into());
    }
    parts.join(" · ")
}

/// Who already uses `shortcut`, if anyone: a command, or another plugin.
pub(crate) fn taken(
    shortcut: &str,
    skip: (bool, usize),
    mine: &[Plugin],
    project: &[Plugin],
) -> Option<String> {
    let want = commands::egui_shortcut(shortcut)?;
    if let Some(c) = commands::COMMANDS
        .iter()
        .find(|c| c.shortcut.and_then(commands::egui_shortcut) == Some(want))
    {
        return Some(c.title.to_owned());
    }
    [(false, mine), (true, project)]
        .into_iter()
        .flat_map(|(is_project, list)| {
            list.iter()
                .enumerate()
                .map(move |(i, p)| (is_project, i, p))
        })
        .find(|(is_project, i, p)| {
            (*is_project, *i) != skip && commands::egui_shortcut(&p.shortcut) == Some(want)
        })
        .map(|(_, _, p)| format!("the plugin “{}”", p.name))
}

/// A name not used in `list`: "Tidy", else "Tidy 2", "Tidy 3"…
fn unique_name(list: &[Plugin], wanted: &str) -> String {
    if !list.iter().any(|p| p.name == wanted) {
        return wanted.to_owned();
    }
    (2..)
        .map(|n| format!("{wanted} {n}"))
        .find(|name| !list.iter().any(|p| &p.name == name))
        .unwrap_or_default()
}

/// Add plugins from a file you chose (#12): switched off, since you haven't
/// read them yet (the file may come from anyone's repository), and renamed
/// where a name is taken, as plugins are run by name. Returns how many.
pub fn add_imported(mine: &mut Vec<Plugin>, imported: Vec<Plugin>) -> usize {
    let n = imported.len();
    for p in imported {
        let name = unique_name(mine, &p.name);
        mine.push(Plugin {
            name,
            enabled: false,
            ..p
        });
    }
    n
}

/// The whole page. Edits `mine` and the project's list in place.
pub fn show(
    ui: &mut Ui,
    state: &mut PluginEditor,
    mine: &mut Vec<Plugin>,
    mut project: Option<ProjectSide>,
    vars: &Vars,
    default_timeout: u32,
) -> Vec<Ask> {
    state.default_timeout = default_timeout;
    let mut asks = Vec::new();
    // Keep the selection on a plugin that's there.
    let len = |pick: Pick, project: &Option<ProjectSide>| {
        if pick.project {
            project.as_ref().map_or(0, |p| p.plugins.len())
        } else {
            mine.len()
        }
    };
    if state.selected.is_some_and(|s| s.index >= len(s, &project)) {
        state.selected = None;
    }
    // Only what the list shows can be selected: a search that hides the
    // selected plugin moves to the first it shows, or none (so Delete can't
    // remove a plugin you can't see).
    let shown = visible(
        mine,
        project.as_ref().map(|p| p.plugins.as_slice()),
        &state.query,
    );
    if state.selected.is_none_or(|s| !shown.contains(&s)) {
        state.selected = shown.first().copied();
    }
    // A pattern half typed belongs to the plugin it was typed for.
    if state.selected != state.shown {
        state.pattern = None;
        state.shown = state.selected;
    }
    let searching = !state.query.trim().is_empty();
    let c = theme::c();
    egui::Panel::left("plugin_editor_list")
        .exact_size(LIST_WIDTH)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(c.island_bg.lerp_to_gamma(c.window_bg, 0.3)))
        .show(ui, |ui| list(ui, state, mine, project.as_mut(), &mut asks));
    egui::CentralPanel::default()
        .frame(Frame::new().inner_margin(Margin {
            left: 30,
            right: 30,
            top: 24,
            bottom: 18,
        }))
        .show(ui, |ui| {
            // The hairline between list and page.
            let edge = ui.max_rect().left() - 30.0;
            ui.painter().vline(
                edge,
                ui.max_rect().y_range().expand(40.0),
                egui::Stroke::new(1.0, c.hairline),
            );
            match state.selected {
                Some(pick) => detail(ui, state, pick, mine, project.as_mut(), vars, &mut asks),
                None if searching => {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() / 3.0);
                        ui.label(widgets::dim("No plugins match your search"));
                    });
                }
                None => empty(ui, mine, state),
            }
        });
    asks
}

// ---- the list ---------------------------------------------------------------

fn list(
    ui: &mut Ui,
    state: &mut PluginEditor,
    mine: &mut Vec<Plugin>,
    mut project: Option<&mut ProjectSide>,
    asks: &mut Vec<Ask>,
) {
    let c = theme::c();
    egui::Panel::bottom("plugin_editor_tools")
        .exact_size(40.0)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin::symmetric(8, 6)))
        .show(ui, |ui| {
            let top = ui.max_rect().top() - 6.0;
            ui.painter().hline(
                ui.max_rect().x_range().expand(8.0),
                top,
                egui::Stroke::new(1.0, c.hairline),
            );
            toolbar(ui, state, mine, project.as_deref_mut(), asks);
        });
    egui::CentralPanel::default()
        .frame(Frame::new().inner_margin(Margin {
            left: 12,
            right: 12,
            top: 14,
            bottom: 4,
        }))
        .show(ui, |ui| {
            widgets::search_field(
                ui,
                &mut state.query,
                "Search plugins",
                ui.available_width() - 16.0,
            );
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    group_header(ui, "Yours", "settings.toml", mine.len(), false);
                    let picks = visible(mine, None, &state.query);
                    for pick in picks {
                        row(ui, state, pick, &mine[pick.index], true);
                    }
                    if let Some(p) = project.as_deref() {
                        ui.add_space(12.0);
                        let review = !p.approved && !p.plugins.is_empty();
                        group_header(ui, p.name, ".acky/plugins.toml", p.plugins.len(), review);
                        let picks = visible(&[], Some(p.plugins), &state.query);
                        for pick in picks {
                            row(ui, state, pick, &p.plugins[pick.index], p.approved);
                        }
                    }
                });
        });
}

pub(crate) fn group_header(ui: &mut Ui, name: &str, file: &str, count: usize, review: bool) {
    let c = theme::c();
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new(name).strong().color(c.label));
        ui.label(widgets::dim(file).small());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            ui.label(widgets::dim(count.to_string()).small());
            if review {
                ui.label(
                    RichText::new(format!("{} Review", icon::SHIELD_WARNING))
                        .small()
                        .color(c.orange),
                )
                .on_hover_text("These plugins stay off until you approve them");
            }
        });
    });
    ui.add_space(4.0);
}

/// An icon button's name for screen readers (and tests).
pub(crate) trait Labelled {
    fn labelled(self, label: &str) -> Self;
}

impl Labelled for egui::Response {
    fn labelled(self, label: &str) -> Self {
        let enabled = self.enabled();
        self.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
        self
    }
}

/// A plugin's coloured tile with its icon. Dashed and empty until approved;
/// faded when switched off.
fn tile(painter: &egui::Painter, rect: egui::Rect, p: &Plugin, approved: bool) {
    let c = theme::c();
    let colour = plugin_colour(p);
    let fade = if p.enabled { 1.0 } else { 0.45 };
    let glyph = plugin_icons::glyph(&p.icon);
    let font = FontId::proportional(rect.width() * 0.55);
    if approved {
        filled_tile(painter, rect, colour.gamma_multiply(fade), glyph);
    } else {
        let r = rect.shrink(0.5);
        let corners = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        painter.extend(egui::Shape::dashed_line(
            &corners,
            egui::Stroke::new(1.0, c.text_dim),
            3.0,
            2.5,
        ));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            glyph,
            font,
            c.text_dim,
        );
    }
}

/// A coloured tile with a dark glyph on it, as a list row's icon.
pub(crate) fn filled_tile(painter: &egui::Painter, rect: egui::Rect, colour: Color32, glyph: &str) {
    let radius = (rect.width() / 4.0) as u8;
    painter.rect_filled(rect, CornerRadius::same(radius), colour);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(rect.width() * 0.55),
        theme::c().window_bg,
    );
}

/// A row of a Plugins-style list: a tile, the name, and a grey line under
/// it, highlighted when `selected`. Read out as `name`. `sense` is click,
/// or click and drag for a list you can reorder.
pub(crate) fn list_row(
    ui: &mut Ui,
    sense: Sense,
    selected: bool,
    name: &str,
    meta: &str,
    ink: Color32,
    tile: impl FnOnce(&egui::Painter, egui::Rect),
) -> egui::Response {
    let c = theme::c();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), sense);
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, CornerRadius::same(8), c.accent_fill);
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(8), c.hover_bg);
    }
    let tile_rect =
        egui::Rect::from_min_size(rect.left_center() + vec2(8.0, -13.0), vec2(26.0, 26.0));
    tile(painter, tile_rect);
    let x = tile_rect.right() + 11.0;
    let width = rect.right() - x - 8.0;
    let name_galley = one_line(painter, name, 13.0, ink, width);
    let meta_galley = one_line(painter, meta, 11.0, c.text_dim, width);
    let top = rect.center().y - (name_galley.size().y + meta_galley.size().y + 2.0) / 2.0;
    let name_height = name_galley.size().y;
    painter.galley(egui::pos2(x, top), name_galley, ink);
    painter.galley(
        egui::pos2(x, top + name_height + 2.0),
        meta_galley,
        c.text_dim,
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
    response
}

/// `text` on one line, cut with "…" to fit `width`.
fn one_line(
    painter: &egui::Painter,
    text: &str,
    size: f32,
    colour: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(size),
        colour,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

fn row(ui: &mut Ui, state: &mut PluginEditor, pick: Pick, p: &Plugin, approved: bool) {
    let c = theme::c();
    let selected = state.selected == Some(pick);
    let name = if p.name.trim().is_empty() {
        "Untitled"
    } else {
        &p.name
    };
    let ink = match (p.enabled && approved, selected) {
        (false, _) => c.text_dim,
        (true, true) => c.text,
        (true, false) => c.label,
    };
    let response = list_row(
        ui,
        Sense::click(),
        selected,
        name,
        &summary(p),
        ink,
        |painter, rect| {
            tile(painter, rect, p, approved);
        },
    );
    if response.clicked() {
        state.selected = Some(pick);
    }
}

fn toolbar(
    ui: &mut Ui,
    state: &mut PluginEditor,
    mine: &mut Vec<Plugin>,
    mut project: Option<&mut ProjectSide>,
    asks: &mut Vec<Ask>,
) {
    ui.horizontal_centered(|ui| {
        let mut added: Option<Pick> = None;
        ui.menu_button(icon::PLUS, |ui| {
            if ui.button("New plugin in Yours").clicked() {
                mine.push(Plugin {
                    name: unique_name(mine, "New plugin"),
                    ..Plugin::default()
                });
                added = Some(Pick {
                    project: false,
                    index: mine.len() - 1,
                });
                ui.close();
            }
            if let Some(p) = project.as_deref_mut()
                && ui.button(format!("New plugin in {}", p.name)).clicked()
            {
                p.plugins.push(Plugin {
                    name: unique_name(p.plugins, "New plugin"),
                    ..Plugin::default()
                });
                added = Some(Pick {
                    project: true,
                    index: p.plugins.len() - 1,
                });
                ui.close();
            }
            ui.separator();
            ui.label(widgets::dim("Examples").small());
            for example in crate::plugins::examples() {
                if ui.button(&example.name).clicked() {
                    mine.push(Plugin {
                        name: unique_name(mine, &example.name),
                        ..example
                    });
                    added = Some(Pick {
                        project: false,
                        index: mine.len() - 1,
                    });
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("New plugin");
        let selected = state.selected;
        let have = selected.is_some();
        if ui
            .add_enabled(
                have,
                egui::Button::new(icon::COPY).frame_when_inactive(false),
            )
            .labelled("Duplicate")
            .on_hover_text("Duplicate")
            .clicked()
            && let Some(pick) = selected
        {
            let list: &mut Vec<Plugin> = if pick.project {
                match project.as_deref_mut() {
                    Some(p) => p.plugins,
                    None => return,
                }
            } else {
                mine
            };
            if let Some(original) = list.get(pick.index).cloned() {
                let name = unique_name(list, &format!("{} copy", original.name));
                list.push(Plugin { name, ..original });
                added = Some(Pick {
                    project: pick.project,
                    index: list.len() - 1,
                });
            }
        }
        if ui
            .add_enabled(
                have,
                egui::Button::new(icon::TRASH).frame_when_inactive(false),
            )
            .labelled("Delete")
            .on_hover_text("Delete")
            .clicked()
            && let Some(pick) = selected
        {
            let list: &mut Vec<Plugin> = if pick.project {
                match project.as_deref_mut() {
                    Some(p) => p.plugins,
                    None => return,
                }
            } else {
                mine
            };
            if pick.index < list.len() {
                let before = list.len();
                list.remove(pick.index);
                state.selected =
                    after_delete(before, pick.index).map(|index| Pick { index, ..pick });
                state.script = None;
            }
        }
        ui.menu_button(icon::DOTS_THREE, |ui| {
            if ui.button("Import from a file…").clicked() {
                asks.push(Ask::Import);
                ui.close();
            }
            if let (Some(pick), Some(p)) = (selected, project.as_deref_mut()) {
                let label = if pick.project {
                    "Move to Yours".to_owned()
                } else {
                    format!("Move to {}", p.name)
                };
                let plugin = if pick.project {
                    p.plugins.get(pick.index)
                } else {
                    mine.get(pick.index)
                };
                // Keys never go in .acky/; and a project's plugin you
                // haven't approved doesn't become one of yours, unread.
                let secret = !pick.project
                    && plugin
                        .is_some_and(|q| q.command.lines().any(crate::project_dir::sets_a_secret));
                let why = if secret {
                    Some(
                        "Its script sets a key or password, and .acky/ may be committed. Read \
                         secrets from the environment instead.",
                    )
                } else if pick.project && !p.approved {
                    Some("Approve the project's plugins first")
                } else {
                    None
                };
                if ui
                    .add_enabled(why.is_none(), egui::Button::new(label))
                    .on_disabled_hover_text(why.unwrap_or_default())
                    .clicked()
                {
                    let (from, to): (&mut Vec<Plugin>, &mut Vec<Plugin>) = if pick.project {
                        (p.plugins, mine)
                    } else {
                        (mine, p.plugins)
                    };
                    if pick.index < from.len() {
                        let moved = from.remove(pick.index);
                        to.push(moved);
                        added = Some(Pick {
                            project: !pick.project,
                            index: to.len() - 1,
                        });
                    }
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("More");
        if let Some(pick) = added {
            state.selected = Some(pick);
            state.script = None;
            state.query.clear();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let count = mine.len() + project.as_deref().map_or(0, |p| p.plugins.len());
            let noun = if count == 1 { "plugin" } else { "plugins" };
            ui.label(widgets::dim(format!("{count} {noun}")).small());
        });
    });
}

// ---- the selected plugin -----------------------------------------------------

fn empty(ui: &mut Ui, mine: &mut Vec<Plugin>, state: &mut PluginEditor) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() / 3.0);
        ui.label(
            RichText::new(icon::PUZZLE_PIECE)
                .font(theme::interface_icons(23.0))
                .color(theme::c().purple),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("No plugins yet")
                .font(theme::interface_font(5.0))
                .strong(),
        );
        ui.label(widgets::dim(
            "A plugin runs a script on the file or the selected text.",
        ));
        ui.add_space(12.0);
        if ui.button(format!("{} New plugin", icon::PLUS)).clicked() {
            mine.push(Plugin {
                name: "New plugin".into(),
                ..Plugin::default()
            });
            state.selected = Some(Pick {
                project: false,
                index: mine.len() - 1,
            });
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn detail(
    ui: &mut Ui,
    state: &mut PluginEditor,
    pick: Pick,
    mine: &mut [Plugin],
    project: Option<&mut ProjectSide>,
    vars: &Vars,
    asks: &mut Vec<Ask>,
) {
    let c = theme::c();
    // Shortcut clashes and duplicate names need both lists as they are.
    let mine_now = mine.to_vec();
    let project_now: Vec<Plugin> = project
        .as_deref()
        .map(|p| p.plugins.clone())
        .unwrap_or_default();
    let mut scripts: (Vec<String>, Vec<String>) = Default::default();
    let (plugin, approved, project_name, error) = if pick.project {
        let Some(p) = project else {
            return;
        };
        let approved = p.approved;
        let name = p.name.to_owned();
        let error = p.error.map(str::to_owned);
        scripts = (p.scripts.to_vec(), p.changed.to_vec());
        (&mut p.plugins[pick.index], approved, Some(name), error)
    } else {
        (&mut mine[pick.index], true, None, None)
    };
    let salt = format!("plugin-editor-{}-{}", pick.project, pick.index);

    if !state.maximised {
        header(ui, plugin, project_name.as_deref(), approved);
        if let Some(error) = error {
            ui.add_space(10.0);
            ui.label(RichText::new(format!("{} {error}", icon::WARNING)).color(c.orange));
        }
        if !approved {
            ui.add_space(14.0);
            if approval(ui, &scripts.0, &scripts.1) {
                asks.push(Ask::ApproveProject);
            }
        }
        ui.add_space(18.0);
        let clash = taken(
            &plugin.shortcut,
            (pick.project, pick.index),
            &mine_now,
            &project_now,
        );
        let list = if pick.project {
            &project_now
        } else {
            &mine_now
        };
        let duplicate = list
            .iter()
            .enumerate()
            .any(|(j, q)| j != pick.index && q.name == plugin.name);
        properties(ui, state, plugin, &salt, clash, duplicate);
        ui.add_space(18.0);
    }
    script(ui, state, pick, plugin, vars);
}

fn header(ui: &mut Ui, plugin: &mut Plugin, project: Option<&str>, approved: bool) {
    let c = theme::c();
    ui.horizontal(|ui| {
        let (rect, response) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::click());
        tile(ui.painter(), rect, plugin, approved);
        // A pencil badge says the tile can be changed.
        if response.hovered() {
            let badge = egui::Rect::from_center_size(
                rect.right_bottom() - vec2(4.0, 4.0),
                vec2(20.0, 20.0),
            );
            ui.painter()
                .circle_filled(badge.center(), 10.0, c.window_bg);
            ui.painter().text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                icon::PENCIL_SIMPLE,
                theme::interface_icons(-1.0),
                c.text,
            );
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let label = "Change the icon and colour";
        let response = response.on_hover_text(label);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        egui::Popup::menu(&response).show(|ui| {
            ui.label(widgets::dim("Colour").small());
            colour_swatches(ui, plugin);
            ui.add_space(6.0);
            ui.label(widgets::dim("Icon").small());
            plugin_icons::grid(ui, &mut plugin.icon);
        });
        ui.add_space(10.0);
        ui.vertical(|ui| {
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut plugin.name)
                    .id_salt("plugin-editor-name")
                    .font(theme::interface_font(9.0))
                    .hint_text("Name")
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .desired_width(ui.available_width() - 150.0),
            );
            let place = match project {
                Some(name) => format!("{name} · in .acky/plugins.toml, shared with the project"),
                None => "Yours · in settings.toml, for every project".to_owned(),
            };
            ui.label(widgets::dim(place).small());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                widgets::switch(ui, &mut plugin.enabled, "Enabled", c.green).on_hover_text(
                    if plugin.enabled {
                        "On: click to switch it off"
                    } else {
                        "Off: it doesn't run, on save or otherwise"
                    },
                );
            });
        });
    });
}

/// A row of colours, the plugin's own ringed; "Automatic" picks one from
/// the name.
fn colour_swatches(ui: &mut Ui, plugin: &mut Plugin) {
    let c = theme::c();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let auto = plugin_colour(&Plugin {
            colour: String::new(),
            ..plugin.clone()
        });
        let choices = std::iter::once(("", "Automatic", auto)).chain(
            COLOURS
                .iter()
                .filter_map(|(k, n)| Some((*k, *n, named_colour(k)?))),
        );
        for (key, name, colour) in choices {
            let chosen = plugin.colour == key;
            let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
            let painter = ui.painter();
            if chosen || response.hovered() {
                painter.circle_stroke(rect.center(), 11.5, egui::Stroke::new(2.0, c.text));
            }
            painter.circle_filled(rect.center(), 8.5, colour);
            if key.is_empty() {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "A",
                    theme::interface_font(-3.0),
                    c.window_bg,
                );
            }
            let label = format!("Colour: {name}");
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &label)
            });
            if response.on_hover_text(name).clicked() {
                plugin.colour = key.to_owned();
            }
        }
    });
}

/// The banner over a project's plugin you haven't approved, naming the
/// project scripts they run (#49). True when Approve was pressed.
fn approval(ui: &mut Ui, scripts: &[String], changed: &[String]) -> bool {
    let c = theme::c();
    let mut approve = false;
    Frame::new()
        .fill(c.orange.gamma_multiply(0.12))
        .stroke(egui::Stroke::new(1.0, c.orange.gamma_multiply(0.5)))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(icon::SHIELD_WARNING)
                        .font(theme::interface_icons(9.0))
                        .color(c.orange),
                );
                ui.add_space(6.0);
                let button = 190.0;
                let text = (ui.available_width() - button - 16.0).max(120.0);
                ui.allocate_ui_with_layout(vec2(text, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_max_width(text);
                    ui.label(
                        RichText::new("Review before you run")
                            .strong()
                            .color(c.orange),
                    );
                    ui.add(
                        egui::Label::new(widgets::dim(
                            "These plugins came with the project and run shell commands, some \
                             when you save. They stay off until you've read them, and again if \
                             the file changes.",
                        ))
                        .wrap(),
                    );
                    if !changed.is_empty() {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "Changed since you approved them: {}",
                                    changed.join(", ")
                                ))
                                .color(c.orange),
                            )
                            .wrap(),
                        );
                    }
                    if !scripts.is_empty() {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(widgets::dim(format!(
                                "They run scripts from the project: {}. Read those too: a \
                                 change to them asks again.",
                                scripts.join(", ")
                            )))
                            .wrap(),
                        );
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    approve = ui
                        .add(
                            egui::Button::new(
                                RichText::new("Approve these plugins")
                                    .color(c.window_bg)
                                    .strong(),
                            )
                            .fill(c.orange)
                            .corner_radius(6),
                        )
                        .clicked();
                });
            });
        });
    approve
}

/// A property's row: its name in a fixed column, then the control.
fn field<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        ui.set_min_height(28.0);
        let (rect, _) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::hover());
        ui.painter().text(
            rect.left_center(),
            egui::Align2::LEFT_CENTER,
            name,
            theme::interface_font(0.0),
            theme::c().text_dim,
        );
        add(ui)
    })
    .inner
}

fn runs_on(ui: &mut Ui, plugin: &mut Plugin) {
    field(ui, "Runs on", |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for mode in [Mode::File, Mode::Selection] {
            let glyph = match mode {
                Mode::File => icon::FILE,
                Mode::Selection => icon::TEXT_AA,
            };
            let tip = match mode {
                Mode::File => "Works on the file: $FILE, saved first, reloaded after",
                Mode::Selection => {
                    "Works on the selected text: stdin and $SELECTION in, its output replaces it"
                }
            };
            let label = format!("{glyph} {}", mode.label());
            if widgets::pill(ui, &label, plugin.mode == mode)
                .on_hover_text(tip)
                .clicked()
            {
                plugin.mode = mode;
            }
        }
    });
}

fn switches(ui: &mut Ui, plugin: &mut Plugin, default_timeout: u32) {
    let c = theme::c();
    field(ui, "Options", |ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        ui.add_enabled_ui(plugin.mode == Mode::File, |ui| {
            widgets::switch(ui, &mut plugin.on_save, "Run on save", c.cyan)
        })
        .inner
        .on_hover_text("Run after every save of a matching file")
        .on_disabled_hover_text("Only plugins that work on the file run on save");
        if plugin.mode != Mode::Selection {
            plugin.insert = false;
        }
        ui.add_enabled_ui(plugin.mode == Mode::Selection, |ui| {
            widgets::switch(ui, &mut plugin.insert, "Insert output", c.cyan)
        })
        .inner
        .on_hover_text(
            "Runs without a selection and gives the command no text: its output goes in at \
             the caret (or replaces what's selected)",
        )
        .on_disabled_hover_text("Only plugins that work on the selection insert");
    });
    field(ui, "", |ui| {
        widgets::switch(ui, &mut plugin.pinned, "Tool strip button", c.cyan)
            .on_hover_text("A button for it at the right of the window");
    });
    field(ui, "Time limit", |ui| {
        let before = plugin.timeout_secs(default_timeout);
        let mut seconds = before as f32;
        let max = crate::plugins::MAX_TIMEOUT as f32;
        widgets::stepper(ui, &mut seconds, 1.0..=max, 5.0, |v| format!("{v:.0} s"));
        let after = seconds.round() as u32;
        if after != before {
            plugin.timeout = Some(after);
        }
        // Centred on the stepper, not on the row's top.
        let note = vec2(ui.available_width(), 28.0);
        ui.allocate_ui_with_layout(note, Layout::left_to_right(Align::Center), |ui| {
            ui.label(widgets::dim("then it's stopped, so a stuck one can't hang").small());
        });
    });
    field(ui, "", |ui| {
        ui.label(
            widgets::dim(format!(
                "{} Click the tile to change its icon and colour",
                icon::ARROW_BEND_LEFT_UP
            ))
            .small(),
        );
    });
}

fn properties(
    ui: &mut Ui,
    state: &mut PluginEditor,
    plugin: &mut Plugin,
    salt: &str,
    clash: Option<String>,
    duplicate: bool,
) {
    let c = theme::c();
    Frame::new()
        .fill(c.group_bg)
        .stroke(egui::Stroke::new(1.0, c.hairline))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(18, 12))
        .show(ui, |ui| {
            let width = ui.available_width();
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 8.0;
            let shortcut_salt = format!("{salt}-shortcut");
            let shortcut = |ui: &mut Ui, plugin: &mut Plugin| {
                field(ui, "Shortcut", |ui| {
                    widgets::shortcut_recorder(ui, &mut plugin.shortcut, &shortcut_salt)
                });
            };
            // Two columns when there's room, else one.
            if width >= 760.0 {
                let gap = 28.0;
                let half = (width - gap) / 2.0;
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(half, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(half);
                            runs_on(ui, plugin);
                            field(ui, "Only for", |ui| {
                                ui.horizontal_wrapped(|ui| patterns(ui, state, plugin))
                            });
                        },
                    );
                    ui.add_space(gap - ui.spacing().item_spacing.x);
                    ui.allocate_ui_with_layout(
                        vec2(half, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(half);
                            shortcut(ui, plugin);
                            switches(ui, plugin, state.default_timeout);
                        },
                    );
                });
            } else {
                runs_on(ui, plugin);
                shortcut(ui, plugin);
                field(ui, "Only for", |ui| {
                    ui.horizontal_wrapped(|ui| patterns(ui, state, plugin))
                });
                switches(ui, plugin, state.default_timeout);
            }
            if let Some(who) = clash {
                ui.label(
                    RichText::new(format!(
                        "{} {who} already uses this shortcut",
                        icon::WARNING
                    ))
                    .color(c.orange)
                    .small(),
                );
            }
            if duplicate {
                ui.label(
                    RichText::new(format!("{} Another plugin has this name", icon::WARNING))
                        .color(c.orange)
                        .small(),
                );
            }
        });
}

/// One pattern as a chip with a × to remove it, sized as a whole so a
/// wrapping row moves it to the next line rather than breaking its text.
/// True when × was clicked.
fn chip(ui: &mut Ui, pattern: &str) -> bool {
    let c = theme::c();
    let font = theme::interface_font(0.0);
    let galley = ui
        .painter()
        .layout_no_wrap(pattern.to_owned(), font, c.text);
    let size = vec2(9.0 + galley.size().x + 4.0 + 18.0 + 2.0, 24.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let x = egui::Rect::from_center_size(rect.right_center() - vec2(11.0, 0.0), vec2(18.0, 18.0));
    let remove = ui.interact(x, ui.scope_id().with(("remove", pattern)), Sense::click());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(12), c.hover_bg);
    painter.galley(
        egui::pos2(rect.left() + 9.0, rect.center().y - galley.size().y / 2.0),
        galley,
        c.text,
    );
    if remove.hovered() {
        painter.circle_filled(x.center(), 8.0, c.pressed_bg);
    }
    painter.text(
        x.center(),
        egui::Align2::CENTER_CENTER,
        icon::X,
        theme::interface_icons(-2.0),
        if remove.hovered() { c.text } else { c.text_dim },
    );
    let label = format!("Remove {pattern}");
    remove.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    remove.on_hover_text(label).clicked()
}

/// "Only for" as removable chips, and + to add one.
fn patterns(ui: &mut Ui, state: &mut PluginEditor, plugin: &mut Plugin) {
    let list: Vec<String> = plugin
        .files
        .split([',', ' ', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    let mut remove = None;
    for (i, pattern) in list.iter().enumerate() {
        if chip(ui, pattern) {
            remove = Some(i);
        }
    }
    if let Some(i) = remove {
        let kept: Vec<&str> = list
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, p)| p.as_str())
            .collect();
        plugin.files = kept.join(", ");
    }
    match &mut state.pattern {
        Some(text) => {
            let edit = ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text("*.go")
                    .desired_width(80.0),
            );
            // Focus it once, when it opens: every frame would keep the
            // rest of the page from getting a click or a key.
            if std::mem::take(&mut state.pattern_opened) {
                edit.request_focus();
            }
            if edit.lost_focus() {
                // Enter or a click elsewhere adds it; Escape doesn't.
                let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
                let new = text.trim().to_owned();
                if !new.is_empty() && !cancelled {
                    let mut all = list.clone();
                    for part in new
                        .split([',', ' '])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        if !all.iter().any(|p| p == part) {
                            all.push(part.to_owned());
                        }
                    }
                    plugin.files = all.join(", ");
                }
                state.pattern = None;
            }
        }
        None => {
            let add = ui
                .add(egui::Button::new(RichText::new(icon::PLUS).small()).corner_radius(12))
                .on_hover_text(if list.is_empty() {
                    "Any file. Add a pattern to limit it (*.go)"
                } else {
                    "Add a pattern"
                });
            if add.labelled("Add a pattern").clicked() {
                state.pattern = Some(String::new());
                state.pattern_opened = true;
            }
            if list.is_empty() {
                ui.label(widgets::dim("any file").small());
            }
        }
    }
}

// ---- the script -------------------------------------------------------------

/// The code editor's id for a plugin: well away from the tabs' ids.
fn editor_id(pick: Pick) -> u64 {
    u64::MAX - (pick.project as u64) * (1 << 32) - pick.index as u64
}

fn script(ui: &mut Ui, state: &mut PluginEditor, pick: Pick, plugin: &mut Plugin, vars: &Vars) {
    let c = theme::c();
    // In step with the plugin: a new pick, or the command changed under
    // us (the project's file was rewritten), starts the editor afresh.
    let fresh = match &state.script {
        Some(s) => s.pick != pick || s.text != plugin.command,
        None => true,
    };
    if fresh {
        state.script = Some(Script {
            pick,
            text: plugin.command.clone(),
            core: EditorCore::new(&plugin.command, Config::default()),
            view: ViewState::default(),
        });
    }
    let Some(script) = state.script.as_mut() else {
        return;
    };
    let found = interpreter(&plugin.command);
    let mut insert: Option<&'static str> = None;
    let mut maximise = false;
    Frame::new()
        .fill(c.island_bg.lerp_to_gamma(c.window_bg, 0.15))
        .stroke(egui::Stroke::new(1.0, c.hairline))
        .corner_radius(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(ui.available_height());
            // Header.
            Frame::new()
                .fill(c.group_bg)
                .corner_radius(CornerRadius {
                    nw: 12,
                    ne: 12,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(Margin {
                    left: 16,
                    right: 8,
                    top: 7,
                    bottom: 7,
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Script").strong());
                        ui.add_space(6.0);
                        interpreter_badge(ui, &found, plugin.command.starts_with("#!"));
                        let note = match plugin.command.lines().next() {
                            Some(line) if line.starts_with("#!") => format!("from {}", line.trim()),
                            _ => "no #! line: runs with sh -c".to_owned(),
                        };
                        ui.label(widgets::dim(note).small());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let glyph = if state.maximised {
                                icon::CORNERS_IN
                            } else {
                                icon::CORNERS_OUT
                            };
                            let tip = if state.maximised {
                                "Show the settings again"
                            } else {
                                "Make the script fill the page"
                            };
                            if widgets::icon_button(ui, glyph, state.maximised, tip).clicked() {
                                maximise = true;
                            }
                            let button = ui.add(
                                egui::Button::new({
                                    // A purple $, as variables are in scripts.
                                    let mut job = egui::text::LayoutJob::default();
                                    let style = |colour| egui::TextFormat {
                                        font_id: theme::interface_font(0.0),
                                        color: colour,
                                        ..Default::default()
                                    };
                                    job.append("$", 0.0, style(c.purple));
                                    job.append("  Variables", 0.0, style(c.label));
                                    job
                                })
                                .frame_when_inactive(false),
                            );
                            let button =
                                button.on_hover_text("What a script gets, and their values now");
                            egui::Popup::menu(&button).show(|ui| {
                                ui.set_min_width(380.0);
                                if let Some(name) = variables(ui, vars) {
                                    insert = Some(name);
                                    ui.close();
                                }
                            });
                        });
                    });
                });
            // The script.
            let footer = 30.0;
            let height = (ui.available_height() - footer).max(60.0);
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let output = ui
                .allocate_ui(vec2(ui.available_width(), height), |ui| {
                    ui.add_space(8.0);
                    view::show(
                        ui,
                        editor_id(pick),
                        &mut script.core,
                        &mut script.view,
                        found.lang,
                        font,
                        false,
                    )
                })
                .inner;
            if let Some(name) = insert {
                script.core.insert(name);
            }
            if output.changed || insert.is_some() {
                plugin.command = script.core.text();
                script.text = plugin.command.clone();
            }
            // Footer.
            let (line, col) = script.core.cursor_line_col();
            ui.painter().hline(
                ui.max_rect().x_range(),
                ui.cursor().top(),
                egui::Stroke::new(1.0, c.hairline),
            );
            ui.horizontal_centered(|ui| {
                ui.add_space(16.0);
                ui.spacing_mut().item_spacing.x = 18.0;
                for part in [
                    format!("Ln {}, Col {}", line + 1, col + 1),
                    found.lang.name().to_owned(),
                ] {
                    ui.label(widgets::dim(part).small());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(16.0);
                    let note = match plugin.mode {
                        Mode::Selection if plugin.insert => {
                            "Output goes in at the caret · one undo step"
                        }
                        Mode::Selection => {
                            "Selection on stdin · output replaces it · one undo step"
                        }
                        Mode::File => "Edits $FILE · one undo step",
                    };
                    // The note only when it fits beside the rest.
                    let room = ui.available_width() - 90.0;
                    let width = ui
                        .painter()
                        .layout_no_wrap(note.to_owned(), theme::interface_font(-2.0), c.text_dim)
                        .size()
                        .x;
                    if width < room {
                        ui.label(widgets::dim(note).small());
                    }
                    ui.label(
                        RichText::new(format!("{} Saved", icon::CHECK))
                            .small()
                            .color(c.green),
                    )
                    .on_hover_text("Changes are saved as you type");
                });
            });
        });
    if maximise {
        state.maximised = !state.maximised;
    }
}

fn interpreter_badge(ui: &mut Ui, found: &crate::plugins::Interpreter, hash_bang: bool) {
    let c = theme::c();
    let (colour, text) = match (&found.path, hash_bang) {
        (_, false) => (c.text_dim, "sh".to_owned()),
        (Some(_), true) => (c.green, found.label.clone()),
        (None, true) => (c.red, format!("{} not found", found.program)),
    };
    Frame::new()
        .fill(colour.gamma_multiply(0.16))
        .corner_radius(11)
        .inner_margin(Margin {
            left: 8,
            right: 9,
            top: 2,
            bottom: 2,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (rect, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 3.5, colour);
            ui.label(
                RichText::new(text)
                    .small()
                    .color(colour.lerp_to_gamma(c.text, 0.35)),
            );
        })
        .response
        .on_hover_text(match (&found.path, hash_bang) {
            (_, false) => {
                "Runs with sh -c. Start the script with #! to choose another interpreter".to_owned()
            }
            (Some(path), true) => format!("Runs with {}", path.display()),
            (None, true) => format!("{} isn't installed (not on your PATH)", found.program),
        });
}

/// The Variables menu. Returns the one clicked.
fn variables(ui: &mut Ui, vars: &Vars) -> Option<&'static str> {
    let c = theme::c();
    let file = vars
        .file
        .as_deref()
        .map_or_else(|| "(no file open)".to_owned(), crate::projects::tilde);
    let project = vars
        .project
        .as_deref()
        .map_or_else(|| "(no project open)".to_owned(), crate::projects::tilde);
    let selection = match vars.selection.lines().next() {
        None => "(nothing selected)".to_owned(),
        Some(first) if first.chars().count() > 48 || vars.selection.lines().nth(1).is_some() => {
            format!("{}…", first.chars().take(48).collect::<String>())
        }
        Some(first) => first.to_owned(),
    };
    let rows: [(&'static str, &str, String); 4] = [
        ("$FILE", "The file's path", file),
        ("$PROJECT", "The project folder", project),
        ("$LINE", "The caret's line", vars.line.to_string()),
        ("$SELECTION", "The selected text, up to 64 KB", selection),
    ];
    let mut chosen = None;
    for (name, what, now) in rows {
        let response = ui.add(
            egui::Button::new(egui::text::LayoutJob::default())
                .min_size(vec2(ui.available_width(), 40.0))
                .frame_when_inactive(false),
        );
        let rect = response.rect;
        let painter = ui.painter();
        painter.text(
            rect.left_top() + vec2(10.0, 7.0),
            egui::Align2::LEFT_TOP,
            name,
            theme::code_font(0.0),
            c.purple,
        );
        painter.text(
            rect.left_top() + vec2(120.0, 7.0),
            egui::Align2::LEFT_TOP,
            what,
            theme::interface_font(-1.0),
            c.label,
        );
        painter.text(
            rect.left_top() + vec2(120.0, 23.0),
            egui::Align2::LEFT_TOP,
            now,
            theme::interface_font(-2.0),
            c.text_dim,
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        if response.on_hover_text("Insert it at the caret").clicked() {
            chosen = Some(name);
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Plugin {
        Plugin {
            name: name.into(),
            ..Plugin::default()
        }
    }

    #[test]
    fn deleting_the_selected_plugin_selects_its_neighbour() {
        assert_eq!(after_delete(3, 2), Some(1));
        assert_eq!(after_delete(3, 0), Some(0));
        assert_eq!(after_delete(3, 1), Some(1));
        assert_eq!(after_delete(1, 0), None);
    }

    #[test]
    fn tiles_are_coloured_by_name() {
        let auto = Plugin {
            name: "gofmt".into(),
            ..Plugin::default()
        };
        assert_eq!(plugin_colour(&auto), plugin_colour(&auto.clone()));
        assert!(theme::c().badges().contains(&plugin_colour(&auto)));
    }

    #[test]
    fn a_chosen_colour_wins_over_the_name() {
        let pink = Plugin {
            name: "gofmt".into(),
            colour: "pink".into(),
            ..Plugin::default()
        };
        assert_eq!(plugin_colour(&pink), theme::c().pink);
        let unknown = Plugin {
            colour: "tartan".into(),
            ..pink.clone()
        };
        let auto = Plugin {
            colour: String::new(),
            ..pink
        };
        assert_eq!(plugin_colour(&unknown), plugin_colour(&auto), "falls back");
    }

    #[test]
    fn plugins_with_the_same_name_are_both_editable() {
        let mine = vec![named("Tidy"), named("Tidy")];
        let project = vec![named("Tidy")];
        let picks = visible(&mine, Some(&project), "");
        assert_eq!(picks.len(), 3);
        assert_eq!(
            picks[1],
            Pick {
                project: false,
                index: 1
            }
        );
        assert_eq!(
            picks[2],
            Pick {
                project: true,
                index: 0
            }
        );
        assert_eq!(visible(&mine, Some(&project), "zzz"), vec![]);
        assert_eq!(visible(&mine, None, "TID").len(), 2);
    }

    #[test]
    fn imported_plugins_arrive_switched_off_with_names_of_their_own() {
        let mut mine = vec![named("Tidy")];
        let theirs = vec![
            Plugin {
                on_save: true,
                ..named("Tidy")
            },
            named("Shout"),
        ];
        assert_eq!(add_imported(&mut mine, theirs), 2);
        let names: Vec<&str> = mine.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Tidy", "Tidy 2", "Shout"]);
        assert!(mine[0].enabled, "yours as they were");
        assert!(
            !mine[1].enabled && !mine[2].enabled,
            "off until you've read them"
        );
    }

    #[test]
    fn new_names_are_unique() {
        let list = vec![named("New plugin"), named("New plugin 2")];
        assert_eq!(unique_name(&list, "New plugin"), "New plugin 3");
        assert_eq!(unique_name(&list, "Tidy"), "Tidy");
    }

    #[test]
    fn a_plugins_line_in_the_list_says_what_it_does() {
        let p = Plugin {
            mode: Mode::File,
            files: "*.go".into(),
            on_save: true,
            ..named("gofmt")
        };
        assert_eq!(summary(&p), "File · *.go · on save");
        let many = Plugin {
            files: "*.html, *.css, *.js, *.json".into(),
            ..p.clone()
        };
        assert_eq!(summary(&many), "File · *.html +3 · on save");
        let off = Plugin {
            mode: Mode::Selection,
            enabled: false,
            ..named("x")
        };
        assert_eq!(summary(&off), "Selection · off");
    }

    #[test]
    fn a_shortcut_already_in_use_names_its_owner() {
        let plugin = |name: &str, shortcut: &str| Plugin {
            name: name.into(),
            shortcut: shortcut.into(),
            ..Plugin::default()
        };
        let mine = vec![plugin("gofmt", "Ctrl+Alt+F"), plugin("other", "Ctrl+Alt+G")];
        let project = vec![plugin("tidy", "Ctrl+Alt+T")];
        assert_eq!(
            taken("Cmd+S", (false, 0), &mine, &project).as_deref(),
            Some("Save")
        );
        assert_eq!(
            taken("Ctrl+Alt+T", (false, 0), &mine, &project).as_deref(),
            Some("the plugin “tidy”")
        );
        assert_eq!(taken("Ctrl+Alt+F", (false, 0), &mine, &project), None);
        assert_eq!(taken("", (false, 0), &mine, &project), None);
    }
}
