//! Settings › Plugins (#40, #12): the Plugin Editor, with your plugins and
//! those of the project window last in front. Each plugin has its own time
//! limit; Settings' `plugin_timeout_secs` is the one a plugin starts with.

use egui::Ui;

use super::plugin_editor::{self, Ask, PluginEditor, ProjectSide, Vars};
use super::settings_window::Request;
use crate::plugins::Plugin;
use crate::settings::Settings;

/// The project's side, copied from its window each frame Settings shows
/// the page, and copied back when it changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectPlugins {
    pub name: String,
    pub plugins: Vec<Plugin>,
    pub approved: bool,
    /// The project files the plugins run (#49), and those changed since
    /// you approved them.
    pub scripts: Vec<String>,
    pub changed: Vec<String>,
    pub error: Option<String>,
    /// What `$FILE` and the others hold in that window.
    pub vars: Vars,
}

/// The page, filling what's left of the window.
pub fn page(
    ui: &mut Ui,
    state: &mut PluginEditor,
    settings: &mut Settings,
    project: &mut Option<ProjectPlugins>,
    requests: &mut Vec<Request>,
) {
    let no_vars = Vars::default();
    let (side, vars) = match project {
        Some(p) => (
            Some(ProjectSide {
                name: &p.name,
                plugins: &mut p.plugins,
                approved: p.approved,
                scripts: &p.scripts,
                changed: &p.changed,
                error: p.error.as_deref(),
            }),
            &p.vars,
        ),
        None => (None, &no_vars),
    };
    let asks = plugin_editor::show(
        ui,
        state,
        &mut settings.plugins,
        side,
        vars,
        settings.plugin_timeout_secs,
    );
    for ask in asks {
        requests.push(match ask {
            Ask::ApproveProject => Request::ApprovePlugins,
            Ask::Import => Request::ImportPlugins,
        });
    }
}
