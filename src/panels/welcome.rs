//! The welcome screen shown at start-up: recent projects grouped by the
//! folder that contains them, a search box, and Open.

use egui::containers::menu::MenuButton;
use std::path::Path;

use egui::{
    Align, Color32, CornerRadius, FontFamily, FontId, Layout, RichText, Sense, Stroke, TextStyle,
    Ui, UiBuilder, vec2,
};
use egui_phosphor::regular as icon;

use super::new_project::{self, Answer, Kind};
use crate::app::Action;
use crate::design;
use crate::project_stats::{ProjectStats, Tone};
use crate::projects::{RecentProjects, ago, now, tilde};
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
            ui.label(
                RichText::new("ackyDevelop")
                    .font(FontId::new(base(ui) + 1.0, theme::display()))
                    .color(theme::c().text),
            );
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
        ui.set_min_height(30.0);
        ui.label(
            RichText::new("Projects")
                .font(FontId::new(base(ui) + 4.0, theme::display()))
                .color(theme::c().text),
        );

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
            // The main action: quiet, with its + in the accent colour.
            let c = theme::c();
            let mut job = egui::text::LayoutJob::default();
            let font = TextStyle::Button.resolve(ui.style());
            job.append(
                icon::PLUS,
                0.0,
                egui::TextFormat::simple(font.clone(), c.accent),
            );
            job.append(" New Project", 0.0, egui::TextFormat::simple(font, c.text));
            let new = ui.add(egui::Button::new(job));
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
            ui.label(
                RichText::new("Welcome to ackyDevelop")
                    .font(FontId::new(base(ui) + 4.0, theme::display()))
                    .color(theme::c().text),
            );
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
                group_heading(ui, &folder, projects.len());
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

/// The interface's body size: everything here is sized from it.
fn base(ui: &Ui) -> f32 {
    TextStyle::Body.resolve(ui.style()).size
}

/// A folder's heading: its name in letter-spaced capitals, how many
/// projects it holds, then its path, and a rule to the edge.
fn group_heading(ui: &mut Ui, folder: &Path, count: usize) {
    let c = theme::c();
    let size = base(ui);
    let right = ui.max_rect().right();
    let name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".to_owned());
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            RichText::new(name.to_uppercase())
                .font(FontId::new(size - 2.0, theme::display()))
                .extra_letter_spacing(1.2)
                .color(c.text_dim),
        );
        ui.label(
            RichText::new(count.to_string())
                .font(FontId::new(size - 2.0, theme::display()))
                .color(c.text_dim),
        );
        let drawn = ui
            .label(
                RichText::new(tilde(folder))
                    .font(FontId::new(size - 2.0, FontFamily::Monospace))
                    .color(c.text_dim),
            )
            .rect;
        if right > drawn.right() + 10.0 {
            ui.painter().hline(
                drawn.right() + 10.0..=right,
                drawn.center().y,
                Stroke::new(1.0, c.hairline),
            );
        }
    });
}

/// "Opened 2 hours ago · Go": whichever of the two is known.
fn subtitle(project: &crate::projects::Project, stats: &ProjectStats) -> Option<String> {
    let parts: Vec<String> = [
        project.opened.map(|t| format!("Opened {}", ago(t, now()))),
        stats.language(&project.path).map(str::to_owned),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// A small rounded label: the branch beside a name, or a badge's count.
/// Drawn to fit its text, whatever the row's height.
fn pill(ui: &mut Ui, parts: &[(&str, FontId)], colour: Color32, fill: Color32) -> egui::Response {
    let mut job = egui::text::LayoutJob::default();
    for (text, font) in parts {
        job.append(text, 0.0, egui::TextFormat::simple(font.clone(), colour));
    }
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let said = galley.text().to_owned();
    let pad = vec2(7.0, 2.0);
    let (rect, response) = ui.allocate_exact_size(galley.size() + pad * 2.0, Sense::hover());
    let round = (rect.height() / 2.0).min(255.0) as u8;
    ui.painter()
        .rect_filled(rect, CornerRadius::same(round), fill);
    ui.painter().galley(rect.min + pad, galley, colour);
    // Read out as the label it looks like.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
    response
}

fn project_row(
    ui: &mut Ui,
    project: &crate::projects::Project,
    stats: &ProjectStats,
) -> Option<Action> {
    let mut action = None;
    let c = theme::c();
    let size = base(ui);
    let missing = !project.path.is_dir();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());

    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), c.hover_bg);
    }

    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(10.0, 4.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let colour = if missing {
        c.text_dim
    } else {
        project.badge_colour()
    };
    widgets::badge(&mut row, &project.initials(), colour, 30.0);
    row.add_space(10.0);

    let name_font = FontId::new(size + 1.0, theme::display());
    let sub_font = FontId::new(size - 1.0, theme::display());
    let mono = FontId::new(size - 2.0, FontFamily::Monospace);
    let subtitle = if missing {
        Some("Folder not found".to_owned())
    } else {
        subtitle(project, stats)
    };
    // Centred on the badge, with or without the second line. The name's
    // line is as tall as the branch pill when there is one.
    let name_height = row.fonts_mut(|f| f.row_height(&name_font)) + 4.0;
    let sub_height = row.fonts_mut(|f| f.row_height(&sub_font));
    let height = name_height + subtitle.as_ref().map_or(0.0, |_| sub_height + 2.0);
    let top = (row.max_rect().height() - height).max(0.0) / 2.0;
    row.vertical(|ui| {
        ui.add_space(top);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.set_min_height(name_height);
            ui.spacing_mut().item_spacing.x = 9.0;
            let name = RichText::new(&project.name).font(name_font);
            ui.label(if missing {
                name.color(c.text_dim).strikethrough()
            } else {
                name.color(c.text)
            });
            if let Some(branch) = &project.branch {
                // Anything but the usual branch stands out.
                let usual = matches!(branch.as_str(), "main" | "master");
                let (text, fill) = if usual {
                    (c.text_dim, c.pressed_bg)
                } else {
                    (c.accent, theme::mix(c.island_bg, c.accent, 0.18))
                };
                let icon_font = FontId::new(mono.size, theme::icons());
                pill(
                    ui,
                    &[
                        (icon::GIT_BRANCH, icon_font),
                        (" ", mono.clone()),
                        (branch, mono.clone()),
                    ],
                    text,
                    fill,
                );
            }
        });
        if let Some(subtitle) = subtitle {
            ui.label(RichText::new(subtitle).font(sub_font).color(c.text_dim));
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
        // Badges (#5) as tinted chips, right to left so they read left to right.
        if !missing {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            for badge in stats.badges(&project.path).iter().rev() {
                let colour = match badge.tone {
                    Tone::Error => c.red,
                    Tone::Warning => c.orange,
                    Tone::Changed => c.cyan,
                    Tone::Review => c.green,
                    Tone::Plain => c.text_dim,
                };
                let fill = match badge.tone {
                    Tone::Plain => c.pressed_bg,
                    _ => theme::mix(c.island_bg, colour, 0.16),
                };
                let font = FontId::new(size - 1.0, theme::display());
                let icon_font = FontId::new(size - 1.0, theme::icons());
                let parts: Vec<(&str, FontId)> = if badge.icon.is_empty() {
                    vec![(&badge.text, font)]
                } else {
                    vec![
                        (badge.icon, icon_font),
                        (" ", font.clone()),
                        (&badge.text, font),
                    ]
                };
                pill(ui, &parts, colour, fill).on_hover_text(&badge.tip);
            }
        }
    });

    let response = if missing {
        response.on_hover_text(format!("Folder not found: {}", tilde(&project.path)))
    } else {
        response.on_hover_text(tilde(&project.path))
    };
    if response.clicked() && !missing && action.is_none() {
        action = Some(Action::OpenProject(project.path.clone()));
    }
    action
}
