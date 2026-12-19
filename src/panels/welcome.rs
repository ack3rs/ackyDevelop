//! The welcome screen shown at start-up: recent projects grouped by the
//! folder that contains them, a search box, and Open.

use egui::containers::menu::MenuButton;
use egui::{Align, CornerRadius, Layout, RichText, Sense, Ui, UiBuilder, vec2};
use egui_phosphor::regular as icon;

use super::new_project::{self, Answer, Kind};
use crate::app::Action;
use crate::design;
use crate::project_stats::{ProjectStats, Tone};
use crate::projects::{RecentProjects, tilde};
use crate::theme;
use crate::widgets;

#[derive(Default)]
pub struct WelcomeState {
    pub query: String,
    /// Clone Repository or New Project, when open.
    pub dialog: Option<new_project::Dialog>,
    /// The Plugins page, when it's showing instead of the projects (#12).
    pub plugins: Option<Box<super::plugin_editor::PluginEditor>>,
}

/// Left column: app name, version and navigation.
pub fn show_sidebar(ui: &mut Ui, icon: &egui::TextureHandle, plugins: bool) -> Option<Action> {
    let mut action = None;
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        app_icon(ui, icon, 44.0);
        ui.vertical(|ui| {
            ui.add_space(4.0);
            ui.label(theme::title("ackyDevelop"));
            ui.label(widgets::dim(env!("CARGO_PKG_VERSION")));
        });
    });
    ui.add_space(16.0);

    let c = theme::c();
    if widgets::nav_row(ui, icon::FOLDERS, c.cyan, "Projects", !plugins).clicked() {
        action = Some(Action::WelcomeProjects);
    }
    if widgets::nav_row(ui, icon::PALETTE, c.purple, "Customize", false)
        .on_hover_text("Open Settings (⌘,)")
        .clicked()
    {
        action = Some(Action::Settings);
    }
    if widgets::nav_row(ui, icon::PUZZLE_PIECE, c.orange, "Plugins", plugins)
        .on_hover_text("Your plugins, in the Plugin Editor")
        .clicked()
    {
        action = Some(Action::PluginEditor);
    }

    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.add_space(4.0);
        if widgets::icon_button(ui, icon::GEAR, false, "Settings").clicked() {
            action = Some(Action::Settings);
        }
    });
    action
}

/// The app icon at `size` points square.
fn app_icon(ui: &mut Ui, icon: &egui::TextureHandle, size: f32) {
    ui.add(egui::Image::new((icon.id(), vec2(size, size))));
}

/// Main area: search, actions and the grouped project list.
pub fn show_main(
    ui: &mut Ui,
    state: &mut WelcomeState,
    recent: &RecentProjects,
    stats: &ProjectStats,
    icon: &egui::TextureHandle,
) -> Option<Action> {
    let mut action = None;

    // Header: title on the left, actions on the right, as in Settings.
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        ui.label(theme::title("Projects"));

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let clone = ui.button(format!("{} Clone Repository", icon::GIT_BRANCH));
            if clone.clicked() {
                state.dialog = Some(new_project::Dialog::new(Kind::Clone, recent.folder()));
            }
            if ui
                .button(format!("{} Open", icon::FOLDER_OPEN))
                .on_hover_text("Open a folder (⌘O)")
                .clicked()
            {
                action = Some(Action::OpenFolder);
            }
            let new = ui.button(format!("{} New Project", icon::PLUS));
            if new.clicked() {
                state.dialog = Some(new_project::Dialog::new(Kind::New, recent.folder()));
            }
        });
    });
    if let Some(dialog) = &mut state.dialog {
        match new_project::show(ui.ctx(), dialog) {
            Some(Answer::Browse) => action = Some(Action::ChooseProjectFolder),
            Some(Answer::Open(path)) => {
                state.dialog = None;
                action = Some(Action::OpenProject(path));
            }
            Some(Answer::Close) => state.dialog = None,
            None => {}
        }
    }
    // Why there are no pull request or issue badges, when it's fixable (#5).
    if let Some(hint) = stats.gh_hint() {
        ui.add_space(4.0);
        ui.label(widgets::dim(hint.text()).small());
    }
    ui.add_space(10.0);
    widgets::search_field(
        ui,
        &mut state.query,
        "Search projects",
        ui.available_width() - 16.0,
    );
    ui.add_space(14.0);

    if recent.projects.is_empty() {
        ui.add_space(ui.available_height() / 4.0);
        ui.vertical_centered(|ui| {
            app_icon(ui, icon, 128.0);
            ui.add_space(12.0);
            ui.label(theme::title("Welcome to ackyDevelop"));
            ui.add_space(8.0);
            ui.label(widgets::dim("No recent projects."));
            ui.label(widgets::dim("Open a folder, or drop one on this window."));
            ui.add_space(8.0);
            if ui.button(format!("{} Open…", icon::FOLDER_OPEN)).clicked() {
                action = Some(Action::OpenFolder);
            }
        });
        return action;
    }

    let groups = recent.grouped(&state.query);
    if groups.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.label(widgets::dim("No projects match.")));
        return action;
    }

    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            // A section per folder, as in Settings.
            for (folder, projects) in groups {
                ui.horizontal(|ui| {
                    let name = folder
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "/".to_owned());
                    widgets::section(ui, &format!("{name}  {}", tilde(&folder)));
                });
                ui.add_space(4.0);
                for project in projects {
                    if let Some(a) = project_row(ui, project, stats) {
                        action = Some(a);
                    }
                }
                ui.add_space(design::SECTION_GAP);
            }
        });
    action
}

fn project_row(
    ui: &mut Ui,
    project: &crate::projects::Project,
    stats: &ProjectStats,
) -> Option<Action> {
    let mut action = None;
    let missing = !project.path.is_dir();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());

    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), theme::c().hover_bg);
    }

    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(8.0, 4.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let colour = if missing {
        theme::c().text_dim
    } else {
        project.badge_colour()
    };
    widgets::badge(&mut row, &project.initials(), colour, 32.0);
    row.add_space(4.0);
    // Centred on the badge, whether or not there's a branch.
    let small = row.text_style_height(&egui::TextStyle::Small) + 1.0;
    let lines = if project.branch.is_some() { 2.0 } else { 1.0 };
    let height = row.text_style_height(&egui::TextStyle::Body) + small * lines;
    let top = (row.max_rect().height() - height).max(0.0) / 2.0;
    row.vertical(|ui| {
        ui.add_space(top);
        ui.spacing_mut().item_spacing.y = 1.0;
        let name = RichText::new(&project.name);
        ui.label(if missing {
            name.color(theme::c().text_dim).strikethrough()
        } else {
            name
        });
        ui.label(widgets::dim(tilde(&project.path)).small());
        if let Some(branch) = &project.branch {
            ui.label(widgets::dim(format!("{} {branch}", icon::GIT_BRANCH)).small());
        }
    });
    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let dots = egui::Button::new(icon::DOTS_THREE_VERTICAL).frame_when_inactive(false);
        MenuButton::from_button(dots).ui(ui, |ui| {
            if ui.button("Remove from Recent").clicked() {
                action = Some(Action::ForgetProject(project.path.clone()));
            }
            if ui
                .add_enabled(!missing, egui::Button::new("Show in Finder"))
                .clicked()
            {
                action = Some(Action::Reveal(project.path.clone()));
            }
        });
        // Badges (#5), right to left so they read left to right.
        if !missing {
            let c = theme::c();
            ui.add_space(8.0);
            for badge in stats.badges(&project.path).iter().rev() {
                let colour = match badge.tone {
                    Tone::Error => c.red,
                    Tone::Warning => c.orange,
                    Tone::Plain => c.text_dim,
                };
                let text = format!("{} {}", badge.icon, badge.text);
                ui.label(RichText::new(text.trim()).small().color(colour))
                    .on_hover_text(&badge.tip);
                ui.add_space(6.0);
            }
        }
    });

    let response = if missing {
        response.on_hover_text("Folder not found")
    } else {
        response
    };
    if response.clicked() && !missing && action.is_none() {
        action = Some(Action::OpenProject(project.path.clone()));
    }
    action
}
