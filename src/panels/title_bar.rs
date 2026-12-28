//! The unified title bar. On macOS the system draws the traffic lights over
//! the left edge, so content starts after them. Empty space drags the window.

use egui::containers::menu::MenuButton;
use egui::{Align, Button, Layout, RichText, Sense, Ui, UiBuilder, ViewportCommand};
use egui_phosphor::regular as icon;

use crate::app::Action;
use crate::commands::{Cmd, tooltip};
use crate::panels::editor::EditorState;
use crate::projects::Project;
use crate::theme;
use crate::widgets;

/// Room left for the macOS window buttons.
const TRAFFIC_LIGHTS: f32 = if cfg!(target_os = "macos") { 78.0 } else { 8.0 };

/// The middle of the project's glow in a window whose top left is
/// `corner`: over the project name, just right of its badge.
pub fn glow_centre(corner: egui::Pos2) -> egui::Pos2 {
    corner + egui::vec2(TRAFFIC_LIGHTS + 50.0, theme::TITLE_BAR_HEIGHT / 2.0 - LIFT)
}

/// On macOS the window buttons sit above the bar's middle: raise the row
/// to line up with them.
const LIFT: f32 = if cfg!(target_os = "macos") {
    crate::design::TITLE_LIFT
} else {
    0.0
};

/// The bar's one row, centred on the window buttons.
fn row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut rect = ui.max_rect();
    rect.max.y -= 2.0 * LIFT;
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.horizontal_centered(add).inner
    })
    .inner
}

/// Background drag / double-click behaviour, added before any widgets so
/// they sit on top of it.
fn drag_area(ui: &mut Ui) {
    let rect = ui.max_rect();
    let response = ui.interact(
        rect,
        ui.scope_id().with("title_drag"),
        Sense::click_and_drag(),
    );
    crate::window_drag::drag_window(ui, &response);
    if response.double_clicked() {
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
}

fn flat(text: impl Into<RichText>) -> Button<'static> {
    Button::new(text.into()).frame_when_inactive(false)
}

/// Title bar for the welcome screen: just the window title.
pub fn show_welcome(ui: &mut Ui) {
    show_window(ui, "Welcome to ackyDevelop");
}

/// Title bar with only a title: the Welcome and Plugin Editor windows.
pub fn show_window(ui: &mut Ui, title: &str) {
    drag_area(ui);
    row(ui, |ui| {
        ui.add_space(TRAFFIC_LIGHTS);
        ui.label(crate::theme::title(title));
    });
}

/// Title bar for a floating tab's window (#57). True when Reattach is
/// clicked.
pub fn show_floating(ui: &mut Ui, title: &str) -> bool {
    drag_area(ui);
    row(ui, |ui| {
        ui.add_space(TRAFFIC_LIGHTS);
        ui.label(crate::theme::title(title));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(8.0);
            ui.button(format!("{} Reattach", icon::ARROW_LINE_DOWN))
                .on_hover_text("Put this tab back in the bottom panel (⌘W)")
                .clicked()
        })
        .inner
    })
}

/// The `make ▾` dropdown: the root Makefile's targets, read when it opens.
/// Targets marked `# ackyDevelop: param` (#56) say they wait for Enter.
/// In a Go project that can't be debugged yet it offers a target (#60).
fn make_targets(ui: &mut Ui, root: &std::path::Path, editor: &EditorState) -> Option<Action> {
    let mut picked = None;
    let button = flat(format!("make {}", icon::CARET_DOWN));
    let (response, _) = MenuButton::from_button(button).ui(ui, |ui| {
        let makefile = crate::app::makefile_text(root, editor);
        let text = makefile.as_deref().unwrap_or_default();
        let targets = crate::makefile::targets(text);
        if makefile.is_none() {
            ui.label(widgets::dim("No Makefile in the project root"));
        } else if targets.is_empty() {
            ui.label(widgets::dim("The Makefile has no targets"));
        }
        ui.set_min_width(180.0);
        for target in targets {
            let mut button = egui::Button::new(&target.name);
            if target.edit {
                let note = format!("{} Edit before running", icon::CHECK);
                button = button.right_text(widgets::dim(note));
            }
            let mut item = ui.add(button);
            if let Some(help) = &target.help {
                item = item.on_hover_text(help);
            }
            if item.clicked() {
                ui.close();
                picked = Some(Action::RunMakeTarget(target.name));
            }
        }
        if crate::makefile::debug_targets(text).is_empty() && crate::makefile::is_go(root) {
            ui.separator();
            if ui.button("Add “debug” target…").clicked() {
                ui.close();
                picked = Some(Action::OfferDebugTarget);
            }
        }
    });
    response.on_hover_text("Run a Makefile target in a new terminal tab");
    picked
}

/// Title bar for an open project.
/// The run controls' state (#30, #60).
pub struct RunBar {
    /// The `run` target is running; a debug session is on.
    pub running: bool,
    pub debugging: bool,
    /// The Debug tool window is showing (#24 D).
    pub debug_window: bool,
    /// The plugins in the ⋮ menu (#40), and the one running.
    pub plugins: Vec<crate::app::PluginRow>,
    pub plugin_running: Option<String>,
}

/// Back and Forward beside the branch (#75): the names of the files they
/// go to, None when there's nowhere to go.
#[derive(Default)]
pub struct History {
    pub back: Option<String>,
    pub forward: Option<String>,
}

/// ← or →: lit when it has a file to go to, which its tooltip names.
fn history_button(ui: &mut Ui, cmd: Cmd, to: Option<&str>) -> bool {
    let (glyph, word) = match cmd {
        Cmd::Back => (icon::ARROW_LEFT, "Back to"),
        _ => (icon::ARROW_RIGHT, "Forward to"),
    };
    let tip = match to {
        Some(name) => {
            let key = crate::commands::get(cmd).shortcut.unwrap_or_default();
            format!("{word} {name} ({})", crate::commands::shortcut_label(key))
        }
        None => tooltip(cmd),
    };
    ui.add_enabled_ui(to.is_some(), |ui| {
        let dim = to
            .is_none()
            .then(|| theme::c().text_dim.gamma_multiply(0.4));
        widgets::icon_button_coloured(ui, glyph, false, &tip, dim).clicked()
    })
    .inner
}

pub fn show_workspace(
    ui: &mut Ui,
    project: &Project,
    editor: &EditorState,
    branch: Option<&str>,
    history: &History,
    problems: Option<(usize, usize)>,
    run: &RunBar,
) -> Option<Action> {
    drag_area(ui);
    let mut action = None;
    row(ui, |ui| {
        ui.add_space(TRAFFIC_LIGHTS);

        widgets::badge(ui, &project.initials(), project.badge_colour(), 20.0);
        MenuButton::from_button(flat(format!("{} {}", project.name, icon::CARET_DOWN))).ui(
            ui,
            |ui| {
                if ui.button(format!("{}  Open…", icon::FOLDER_OPEN)).clicked() {
                    action = Some(Action::OpenFolder);
                }
                if ui.button(format!("{}  Close Project", icon::X)).clicked() {
                    action = Some(Action::CloseProject);
                }
            },
        );

        if let Some(branch) = branch {
            let button = ui
                .add(flat(format!(
                    "{} {branch} {}",
                    icon::GIT_BRANCH,
                    icon::CARET_DOWN
                )))
                .on_hover_text(tooltip(Cmd::Branches));
            if button.clicked() {
                action = Some(Action::Branches(Some((button.rect.left_bottom(), false))));
            }
        }

        // Back and forward through the files you've had showing (#75).
        ui.add_space(2.0);
        for (cmd, to) in [(Cmd::Back, &history.back), (Cmd::Forward, &history.forward)] {
            if history_button(ui, cmd, to.as_deref()) {
                action = Some(Action::Command(cmd));
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            // G: Settings.
            if widgets::icon_button(ui, icon::GEAR, false, &tooltip(Cmd::Settings)).clicked() {
                action = Some(Action::Settings);
            }
            // F: find and replace in the file or the project.
            let find = Button::new(icon::MAGNIFYING_GLASS).frame_when_inactive(false);
            let (response, _) = MenuButton::from_button(find).ui(ui, |ui| {
                for cmd in [Cmd::Find, Cmd::Replace, Cmd::FindInFiles] {
                    let c = crate::commands::get(cmd);
                    let key = c
                        .shortcut
                        .map(crate::commands::shortcut_label)
                        .unwrap_or_default();
                    if ui.add(Button::new(c.title).shortcut_text(key)).clicked() {
                        action = Some(Action::Command(cmd));
                    }
                }
            });
            response.on_hover_text("Find and replace");
            // H: errors gopls found in the project (#13); opens Problems.
            if let Some((errors, warnings)) = problems {
                let c = theme::c();
                let (text, colour) = if errors > 0 {
                    (format!("{} {errors}", icon::X_CIRCLE), c.red)
                } else if warnings > 0 {
                    (format!("{} {warnings}", icon::WARNING), c.orange)
                } else {
                    (icon::CHECK_CIRCLE.to_owned(), c.green)
                };
                let tip = format!(
                    "{errors} error{}, {warnings} warning{} (gopls, YAML). Click for Errors.",
                    if errors == 1 { "" } else { "s" },
                    if warnings == 1 { "" } else { "s" }
                );
                if ui
                    .add(flat(RichText::new(text).color(colour)))
                    .on_hover_text(tip)
                    .clicked()
                {
                    action = Some(Action::ShowProblems);
                }
            }
            ui.add_space(8.0);
            // E: the Plugin Runner (#40).
            let dots = Button::new(icon::DOTS_THREE_VERTICAL).frame_when_inactive(false);
            let (response, _) = MenuButton::from_button(dots).ui(ui, |ui| {
                ui.set_min_width(240.0);
                if run.plugins.is_empty() {
                    ui.label(widgets::dim("No plugins yet"));
                }
                for row in &run.plugins {
                    let shortcut = if row.shortcut.is_empty() {
                        String::new()
                    } else {
                        crate::commands::shortcut_label(&row.shortcut)
                    };
                    let title = if row.project {
                        format!("{}   ·  project", row.label)
                    } else {
                        row.label.clone()
                    };
                    let item = ui.add_enabled(
                        row.reason.is_none(),
                        Button::new(title).shortcut_text(shortcut),
                    );
                    let item = match &row.reason {
                        Some(why) => item.on_disabled_hover_text(why),
                        None => item,
                    };
                    if item.clicked() {
                        action = Some(Action::RunPlugin(row.id.clone()));
                    }
                }
                ui.separator();
                if let Some(name) = &run.plugin_running
                    && ui.button(format!("{}  Stop {name}", icon::STOP)).clicked()
                {
                    action = Some(Action::StopPlugin);
                }
                if ui
                    .button(format!("{}  Plugin Editor…", icon::PUZZLE_PIECE))
                    .clicked()
                {
                    action = Some(Action::PluginEditor);
                }
            });
            response.on_hover_text("Plugins: shell commands on the file or the selection");
            // D: show or hide the Debug tool window (#24).
            if widgets::icon_button(
                ui,
                icon::BUG_BEETLE,
                run.debug_window,
                &format!(
                    "Debug window ({})",
                    crate::commands::shortcut_label("Cmd+5")
                ),
            )
            .clicked()
            {
                action = Some(Action::Command(Cmd::ToggleDebug));
            }
            // Stop, while something runs.
            let c = theme::c();
            if (run.running || run.debugging)
                && widgets::icon_button_coloured(
                    ui,
                    icon::STOP,
                    false,
                    &tooltip(Cmd::Stop),
                    Some(c.red),
                )
                .clicked()
            {
                action = Some(Action::Command(Cmd::Stop));
            }
            // C: run the Makefile's debug target (#24, #60).
            if widgets::icon_button_coloured(
                ui,
                icon::BUG,
                run.debugging,
                &tooltip(Cmd::Debug),
                Some(c.green),
            )
            .clicked()
            {
                action = Some(Action::Command(Cmd::Debug));
            }
            // Run the Makefile's `run` target.
            if widgets::icon_button_coloured(
                ui,
                icon::PLAY,
                run.running,
                &tooltip(Cmd::Run),
                Some(c.green),
            )
            .clicked()
            {
                action = Some(Action::Command(Cmd::Run));
            }
            // B: Makefile targets, each run in a new terminal tab.
            if let Some(pick) = make_targets(ui, &project.path, editor) {
                action = Some(pick);
            }
            // A: open (or create) the root Makefile.
            if widgets::icon_button(ui, icon::HAMMER, false, &tooltip(Cmd::OpenMakefile)).clicked()
            {
                action = Some(Action::OpenMakefile);
            }
        });
    });
    action
}
