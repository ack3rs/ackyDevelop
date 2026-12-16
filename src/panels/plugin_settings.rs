//! Settings › Plugins (#40): your plugins (kept in settings.toml) and the
//! open project's (kept in `.acky/plugins.toml`, which the project's
//! people share), each as an editable card.

use egui::{ComboBox, RichText, TextEdit, Ui};
use egui_phosphor::regular as icon;

use crate::plugins::{Mode, Plugin};
use crate::settings::Settings;
use crate::{commands, theme, widgets};

/// The open project's plugins, as the Settings window edits them.
pub struct ProjectPlugins<'a> {
    pub name: &'a str,
    pub plugins: &'a mut Vec<Plugin>,
    /// You've approved the file as it is now.
    pub approved: bool,
    /// Why `.acky/plugins.toml` couldn't be read.
    pub error: Option<&'a str>,
}

/// What the page asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Approve the project's plugin file as it is.
    ApproveProject,
}

/// Who already uses `shortcut`, if anyone: a command, or another plugin.
fn taken(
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

/// One plugin. True when its Delete was clicked.
fn card(ui: &mut Ui, p: &mut Plugin, salt: &str, clash: Option<String>, duplicate: bool) -> bool {
    let c = theme::c();
    let mut delete = false;
    theme::group().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            super::plugin_icons::picker(ui, &mut p.icon);
            ui.add(
                TextEdit::singleline(&mut p.name)
                    .id_salt((salt, "name"))
                    .hint_text("Name")
                    .desired_width(190.0),
            );
            ComboBox::from_id_salt((salt, "mode"))
                .selected_text(p.mode.label())
                .width(100.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut p.mode, Mode::File, "File")
                        .on_hover_text("Works on the file: $FILE, saved first, reloaded after");
                    ui.selectable_value(&mut p.mode, Mode::Selection, "Selection")
                        .on_hover_text("Works on the selected text: stdin and $SELECTION in, output replaces it");
                });
            widgets::shortcut_recorder(ui, &mut p.shortcut, &format!("{salt}-shortcut"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(icon::TRASH).frame_when_inactive(false))
                    .on_hover_text("Delete this plugin")
                    .clicked()
                {
                    delete = true;
                }
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(widgets::dim("Only for"));
            ui.add(
                TextEdit::singleline(&mut p.files)
                    .id_salt((salt, "files"))
                    .hint_text("*.go, *.html (empty: any file)")
                    .desired_width(230.0),
            );
            ui.add_enabled_ui(p.mode == Mode::File, |ui| widgets::checkbox(ui, egui::Checkbox::new(&mut p.on_save, "Run on save")))
            .inner
            .on_hover_text("Run after every save of a matching file")
            .on_disabled_hover_text("Only file plugins run on save");
        });
        ui.add_space(4.0);
        widgets::checkbox(ui, egui::Checkbox::new(&mut p.pinned, "Show in right tool strip"))
            .on_hover_text("A button for it below Notifications, at the right of the window");
        if let Some(who) = clash {
            ui.label(
                RichText::new(format!("{} {who} already uses this shortcut", icon::WARNING))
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
        ui.add_space(4.0);
        ui.add(
            TextEdit::multiline(&mut p.command)
                .id_salt((salt, "command"))
                .font(egui::TextStyle::Monospace)
                .hint_text(match p.mode {
                    Mode::File => "gofmt -w \"$FILE\"",
                    Mode::Selection => "tr a-z A-Z",
                })
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        ui.label(
            widgets::dim(match p.mode {
                Mode::File => "Runs in the project folder. $FILE is this file; edit it in place.",
                Mode::Selection => {
                    "Runs in the project folder. The selection is on stdin (and in $SELECTION); \
                     what the command prints replaces it."
                }
            })
            .small(),
        );
        ui.add_space(8.0);
    });
    ui.add_space(8.0);
    delete
}

/// The cards of one list, with + and examples. Returns nothing; edits are
/// in place.
fn list(ui: &mut Ui, plugins: &mut Vec<Plugin>, is_project: bool, other: &[Plugin], salt: &str) {
    let mut delete = None;
    for i in 0..plugins.len() {
        let (mine, project) = if is_project {
            (other, plugins.as_slice())
        } else {
            (plugins.as_slice(), other)
        };
        let clash = taken(&plugins[i].shortcut, (is_project, i), mine, project);
        let duplicate = plugins
            .iter()
            .enumerate()
            .any(|(j, q)| j != i && q.name == plugins[i].name);
        if card(
            ui,
            &mut plugins[i],
            &format!("{salt}-{i}"),
            clash,
            duplicate,
        ) {
            delete = Some(i);
        }
    }
    if let Some(i) = delete {
        plugins.remove(i);
    }
    ui.horizontal(|ui| {
        if ui.button(format!("{} New plugin", icon::PLUS)).clicked() {
            plugins.push(Plugin {
                name: "New plugin".into(),
                ..Plugin::default()
            });
        }
        ui.menu_button("Add an example", |ui| {
            for example in crate::plugins::examples() {
                if ui.button(&example.name).clicked() {
                    plugins.push(example);
                    ui.close();
                }
            }
        });
    });
}

/// The whole page.
pub fn section(
    ui: &mut Ui,
    settings: &mut Settings,
    mut project: Option<&mut ProjectPlugins>,
    asks: &mut Vec<Ask>,
) {
    ui.label(
        "Plugins run a shell command on the current file or the selected text. Run one from \
         the ⋮ menu in the title bar, the command palette, its shortcut, or a button in the \
         right tool strip.",
    );
    ui.label(widgets::dim(
        "A command runs in the project folder with $FILE, $PROJECT, $LINE and $SELECTION. \
         If it fails, you see why and nothing changes. The result is one undo step.",
    ));
    ui.add_space(12.0);

    widgets::section(ui, "Your plugins");
    ui.label(widgets::dim("Kept in your settings.toml, for every project.").small());
    ui.add_space(4.0);
    let project_list: Vec<Plugin> = project
        .as_ref()
        .map(|p| p.plugins.clone())
        .unwrap_or_default();
    list(ui, &mut settings.plugins, false, &project_list, "mine");

    if let Some(p) = project.as_mut() {
        ui.add_space(16.0);
        widgets::section(ui, &format!("{}'s plugins", p.name));
        ui.label(
            widgets::dim(
                "Kept in .acky/plugins.toml, which the project's people share. Never put keys \
                 or passwords here.",
            )
            .small(),
        );
        if let Some(error) = p.error {
            ui.label(RichText::new(format!("{} {error}", icon::WARNING)).color(theme::c().orange));
        }
        if !p.plugins.is_empty() && !p.approved {
            let c = theme::c();
            egui::Frame::new()
                .fill(c.orange.gamma_multiply(0.12))
                .stroke(egui::Stroke::new(1.0, c.orange.gamma_multiply(0.6)))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!(
                            "{} These plugins haven't been approved",
                            icon::WARNING
                        ))
                        .color(c.orange)
                        .strong(),
                    );
                    ui.label(
                        "They run shell commands, some when you save, and this file can come \
                         from someone else's repository. Read the commands below, then approve \
                         them. They stay off until you do, and again if the file changes.",
                    );
                    if ui.button("Approve these plugins").clicked() {
                        asks.push(Ask::ApproveProject);
                    }
                });
        }
        ui.add_space(4.0);
        let mine = settings.plugins.clone();
        list(ui, p.plugins, true, &mine, "project");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_already_in_use_names_its_owner() {
        let plugin = |name: &str, shortcut: &str| Plugin {
            name: name.into(),
            shortcut: shortcut.into(),
            ..Plugin::default()
        };
        let mine = vec![plugin("gofmt", "Ctrl+Alt+F"), plugin("other", "Ctrl+Alt+G")];
        let project = vec![plugin("tidy", "Ctrl+Alt+T")];
        // A command's shortcut.
        assert_eq!(
            taken("Cmd+S", (false, 0), &mine, &project).as_deref(),
            Some("Save")
        );
        // Another plugin's, from either list; not its own.
        assert_eq!(
            taken("Ctrl+Alt+T", (false, 0), &mine, &project).as_deref(),
            Some("the plugin “tidy”")
        );
        assert_eq!(
            taken("Ctrl+Alt+G", (false, 0), &mine, &project).as_deref(),
            Some("the plugin “other”")
        );
        assert_eq!(taken("Ctrl+Alt+F", (false, 0), &mine, &project), None);
        // Free, empty and unreadable ones are fine.
        assert_eq!(taken("Ctrl+Alt+J", (false, 0), &mine, &project), None);
        assert_eq!(taken("", (false, 0), &mine, &project), None);
    }
}
