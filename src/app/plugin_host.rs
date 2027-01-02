//! The workspace side of the Plugin Runner (#40): which plugins there are,
//! whether each can run now, starting one, and applying its result. The
//! commands themselves, and how they run, are in `plugins.rs`.
//!
//! A child module of `app`, so it works on the workspace's private state.

use std::collections::VecDeque;
use std::ops::Range;
use std::path::Path;

use super::*;
use crate::plugins::{self, Id, Mode, Plugin};

/// One plugin as the menu, the palette and the shortcuts see it.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginRow {
    pub id: Id,
    /// The name shown ("tidy", or "tidy (my-project)" when a personal
    /// plugin has the same name).
    pub label: String,
    pub project: bool,
    pub mode: Mode,
    /// Recorded shortcut text, empty for none.
    pub shortcut: String,
    /// Why it can't run now; None when it can.
    pub reason: Option<String>,
    /// The icon's name, and whether it's in the right strip (#59).
    pub icon: String,
    pub pinned: bool,
    /// Its colour in the strip (#12).
    pub colour: egui::Color32,
}

/// A plugin that's running.
pub struct PluginRun {
    name: String,
    running: plugins::Running,
    apply: Apply,
}

enum Apply {
    /// Replace `range` of tab `doc` with the output, if the text is still
    /// `original`.
    Selection {
        doc: u64,
        range: Range<usize>,
        original: String,
        /// Its output is new text: the caret goes after it.
        insert: bool,
    },
    /// Take the changed file into tab `doc`.
    File { doc: u64 },
}

/// What a workspace keeps for plugins.
#[derive(Default)]
pub struct PluginState {
    /// The project's plugins (`.acky/plugins.toml`), as last read or saved
    /// from Settings, and the file's text then.
    pub project: Vec<Plugin>,
    pub text: String,
    pub error: Option<String>,
    /// What the file holds now: a difference with `project` is an edit
    /// made in Settings, to write out.
    saved: Vec<Plugin>,
    /// When the file was last looked at (egui time).
    checked: f64,
    pub run: Option<PluginRun>,
    /// Runs waiting their turn (after saves): plugin, tab.
    queue: VecDeque<(Id, u64)>,
    /// The "needs approving" notice has been shown for this text.
    notified: bool,
    /// The project files the plugins run, and what each holds now (#49).
    pub scripts: std::collections::BTreeMap<String, String>,
}

impl PluginState {
    pub fn load(root: &Path) -> Self {
        let (project, text, error) = plugins::load_project(root);
        Self {
            scripts: plugins::script_hashes(root, &project),
            saved: project.clone(),
            project,
            text,
            error,
            ..Self::default()
        }
    }

    /// Something is running.
    /// The tab a file plugin is changing on disk, while it runs. Its
    /// result is taken in as one undo step, so nothing else may reload it.
    pub fn changing(&self) -> Option<u64> {
        match self.run.as_ref()?.apply {
            Apply::File { doc } => Some(doc),
            Apply::Selection { .. } => None,
        }
    }

    pub fn running(&self) -> Option<&str> {
        self.run.as_ref().map(|r| r.name.as_str())
    }

    pub fn stop(&self) {
        if let Some(run) = &self.run {
            run.running.stop();
        }
    }
}

/// How often the project's plugin file is looked at, in seconds.
const PLUGIN_FILE_CHECK_SECS: f64 = 2.0;

impl Workspace {
    fn key(&self) -> String {
        self.project.path.display().to_string()
    }

    /// You've approved the project's plugin file as it is now, and the
    /// project files its plugins run (#49).
    pub fn plugins_approved(&self, settings: &Settings) -> bool {
        self.plugins.text.is_empty()
            || (settings.approved_plugins.get(&self.key()) == Some(&self.plugins.text)
                && self.approved_scripts(settings) == self.plugins.scripts)
    }

    /// The scripts as they were approved. An approval from before #49
    /// recorded none.
    fn approved_scripts(&self, settings: &Settings) -> std::collections::BTreeMap<String, String> {
        settings
            .approved_plugin_scripts
            .get(&self.key())
            .cloned()
            .unwrap_or_default()
    }

    /// The scripts that changed since an approval of the file as it is:
    /// why it needs approving again. Empty when the file itself changed.
    pub fn changed_scripts(&self, settings: &Settings) -> Vec<String> {
        if settings.approved_plugins.get(&self.key()) != Some(&self.plugins.text) {
            return Vec::new();
        }
        let approved = self.approved_scripts(settings);
        let now = &self.plugins.scripts;
        let mut changed: Vec<String> = now
            .iter()
            .filter(|(name, hash)| approved.get(*name) != Some(*hash))
            .map(|(name, _)| name.clone())
            .chain(approved.keys().filter(|n| !now.contains_key(*n)).cloned())
            .collect();
        changed.sort();
        changed.dedup();
        changed
    }

    /// Approve the project's plugins as they are, with the scripts they run.
    pub fn approve_plugins(&self, settings: &mut Settings) {
        settings
            .approved_plugins
            .insert(self.key(), self.plugins.text.clone());
        settings
            .approved_plugin_scripts
            .insert(self.key(), self.plugins.scripts.clone());
    }

    fn find_plugin(&self, settings: &Settings, id: &Id) -> Option<Plugin> {
        let list = if id.project {
            &self.plugins.project
        } else {
            &settings.plugins
        };
        list.iter().find(|p| p.name == id.name).cloned()
    }

    /// Why `plugin` can't run on the current tab; Ok when it can.
    fn availability(
        &self,
        plugin: &Plugin,
        project: bool,
        settings: &Settings,
    ) -> Result<(), String> {
        if !plugin.enabled {
            return Err("Switched off in the Plugin Editor".into());
        }
        if project && !self.plugins_approved(settings) {
            return Err("Not approved yet: review it in the Plugin Editor".into());
        }
        if plugin.command.trim().is_empty() {
            return Err("It has no command yet".into());
        }
        if plugin.command.starts_with("#!") {
            let found = crate::plugins::interpreter(&plugin.command);
            if found.path.is_none() {
                return Err(format!(
                    "{} isn't installed (not on your PATH)",
                    found.program
                ));
            }
        }
        if self.plugins.run.is_some() {
            return Err("Another plugin is running".into());
        }
        let Some(doc) = self.editor.active_doc() else {
            return Err("Open a file first".into());
        };
        match plugin.mode {
            Mode::File => {
                let Some(path) = &doc.path else {
                    return Err("Save the file first (it has no name yet)".into());
                };
                if !plugin.applies_to(path) {
                    return Err(format!("Only for {}", plugin.files.trim()));
                }
            }
            Mode::Selection => {
                if !plugin.insert && doc.selection().is_empty() {
                    return Err("Select some text first".into());
                }
            }
        }
        Ok(())
    }

    /// Every plugin, personal ones then the project's.
    pub fn plugin_rows(&self, settings: &Settings) -> Vec<PluginRow> {
        let mut rows = Vec::new();
        for (project, list) in [(false, &settings.plugins), (true, &self.plugins.project)] {
            for p in list {
                let clash = project && settings.plugins.iter().any(|q| q.name == p.name);
                rows.push(PluginRow {
                    id: Id {
                        project,
                        name: p.name.clone(),
                    },
                    label: if clash {
                        format!("{} ({})", p.name, self.project.name)
                    } else {
                        p.name.clone()
                    },
                    project,
                    mode: p.mode,
                    shortcut: p.shortcut.clone(),
                    reason: self.availability(p, project, settings).err(),
                    icon: p.icon.clone(),
                    pinned: p.pinned && p.enabled,
                    colour: crate::panels::plugin_editor::plugin_colour(p),
                });
            }
        }
        rows
    }

    /// Start `id` on the active tab (a menu pick, the palette, a shortcut).
    pub fn run_plugin(
        &mut self,
        ctx: &egui::Context,
        settings: &Settings,
        id: &Id,
    ) -> Result<(), String> {
        let doc = self
            .editor
            .active_doc()
            .map(|d| d.id)
            .ok_or("Open a file first")?;
        let plugin = self
            .find_plugin(settings, id)
            .ok_or("That plugin no longer exists")?;
        self.availability(&plugin, id.project, settings)?;
        self.start(ctx, settings, &plugin, id.project, doc)
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        settings: &Settings,
        plugin: &Plugin,
        project: bool,
        doc_id: u64,
    ) -> Result<(), String> {
        if self.plugins.run.is_some() {
            return Err("Another plugin is running".into());
        }
        let root = self.project.path.clone();
        // The file and its scripts are looked at every 2 s: a pull in
        // between could change a script since. Read them once more (#102).
        if project {
            let (list, text, error) = plugins::load_project(&root);
            let scripts = plugins::script_hashes(&root, &list);
            if text != self.plugins.text || scripts != self.plugins.scripts {
                self.plugins.project = list.clone();
                self.plugins.saved = list;
                self.plugins.text = text;
                self.plugins.error = error;
                self.plugins.scripts = scripts;
                self.plugins.notified = false;
            }
            if !self.plugins_approved(settings) {
                return Err("Not approved yet: review it in the Plugin Editor".into());
            }
        }
        let doc = self.editor.doc_mut(doc_id).ok_or("That file isn't open")?;
        let line = doc.cursor.0;
        let (apply, env, stdin) = match plugin.mode {
            Mode::File => {
                // Save first (Ackers' decision), so the command sees what's
                // on screen.
                if doc.is_dirty() {
                    match doc.save() {
                        Ok(()) => {
                            // This save is the plugin's own: not one that
                            // triggers plugins on save.
                            doc.take_just_saved();
                        }
                        Err(editor::SaveError::NoPath) => {
                            return Err("Save the file first (it has no name yet)".into());
                        }
                        Err(editor::SaveError::ChangedOnDisk) => {
                            return Err("The file changed on disk. Save it (⌘S) and choose \
                                        Overwrite or Reload first."
                                .into());
                        }
                        Err(editor::SaveError::Io(e)) => return Err(e),
                    }
                }
                let file = doc
                    .path
                    .clone()
                    .ok_or("Save the file first (it has no name yet)")?;
                (
                    Apply::File { doc: doc_id },
                    plugins::environment(Some(&file), &root, line, None),
                    None,
                )
            }
            Mode::Selection => {
                let range = doc.selection();
                if range.is_empty() && !plugin.insert {
                    return Err("Select some text first".into());
                }
                let original: String = doc
                    .text
                    .chars()
                    .skip(range.start)
                    .take(range.len())
                    .collect();
                let file = doc.path.clone();
                // Inserting, the command is given none of the text.
                let given = (!plugin.insert).then_some(original.clone());
                (
                    Apply::Selection {
                        doc: doc_id,
                        range,
                        original,
                        insert: plugin.insert,
                    },
                    plugins::environment(file.as_deref(), &root, line, given.as_deref()),
                    given,
                )
            }
        };
        let wake = ctx.clone();
        let running = plugins::run(
            plugins::Spec {
                command: plugin.command.clone(),
                cwd: root,
                env,
                stdin,
                timeout: std::time::Duration::from_secs(u64::from(
                    plugin.timeout_secs(settings.plugin_timeout_secs),
                )),
            },
            move || wake.request_repaint(),
        );
        self.plugins.run = Some(PluginRun {
            name: plugin.name.clone(),
            running,
            apply,
        });
        Ok(())
    }

    /// Once a frame: pick up a finished plugin, start the next one waiting
    /// after a save, reread the project's file, and write out edits made
    /// in Settings.
    pub fn plugin_tick(&mut self, ctx: &egui::Context, settings: &mut Settings) {
        self.finish_plugin(ctx);
        self.queue_plugins_after_saves(settings);
        if self.plugins.run.is_none()
            && let Some((id, doc)) = self.plugins.queue.pop_front()
            && let Some(plugin) = self.find_plugin(settings, &id)
            && let Err(e) = self.start(ctx, settings, &plugin, id.project, doc)
        {
            self.notices
                .error_as(Kind::Plugin, format!("{} didn't run", id.name), e);
        }
        self.sync_project_plugins(ctx, settings);
    }

    /// Files saved this frame: queue the plugins set to run on save.
    fn queue_plugins_after_saves(&mut self, settings: &Settings) {
        let approved = self.plugins_approved(settings);
        let mut wanted = Vec::new();
        for doc in &mut self.editor.docs {
            if !doc.take_just_saved() {
                continue;
            }
            let Some(path) = doc.path.clone() else {
                continue;
            };
            for (project, list) in [(false, &settings.plugins), (true, &self.plugins.project)] {
                if project && !approved {
                    continue;
                }
                for p in list {
                    if p.enabled && p.on_save && p.mode == Mode::File && p.applies_to(&path) {
                        wanted.push((
                            Id {
                                project,
                                name: p.name.clone(),
                            },
                            doc.id,
                        ));
                    }
                }
            }
        }
        self.plugins.queue.extend(wanted);
    }

    fn finish_plugin(&mut self, ctx: &egui::Context) {
        let Some(run) = &self.plugins.run else { return };
        let result = match run.running.result.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("The plugin stopped unexpectedly".to_owned())
            }
        };
        let Some(run) = self.plugins.run.take() else {
            return;
        };
        let title = |what: &str| format!("{} {what}", run.name);
        let output = match result {
            Ok(output) => output,
            Err(why) => {
                self.notices.error_as(Kind::Plugin, title("failed"), why);
                return;
            }
        };
        // On save, say which file: several may be saved at once.
        let on = match &run.apply {
            Apply::File { doc } | Apply::Selection { doc, .. } => self
                .editor
                .docs
                .iter()
                .find(|d| d.id == *doc)
                .map(|d| d.title())
                .unwrap_or_default(),
        };
        match run.apply {
            Apply::Selection {
                doc,
                range,
                original,
                insert,
            } => {
                let Some(doc) = self.editor.doc_mut(doc) else {
                    return;
                };
                let current: String = doc
                    .text
                    .chars()
                    .skip(range.start)
                    .take(range.len())
                    .collect();
                if current != original {
                    self.notices.error_as(
                        Kind::Plugin,
                        title("didn't change anything"),
                        "The text changed while the plugin ran, so its result wasn't applied.",
                    );
                    return;
                }
                // Inserted text never ends in the command's last newline.
                let new =
                    plugins::selection_result(if insert { "" } else { &original }, &output.stdout);
                if new == original || insert && new.is_empty() {
                    activity::note(
                        Kind::Plugin,
                        format!("Plugin {} ran on {on}: no change", run.name),
                    );
                    return;
                }
                let end = range.start + new.chars().count();
                doc.replace_ranges(&[(range.clone(), new)], None);
                // Successes are only in Activity: the change shows itself.
                if insert {
                    doc.select_and_show(end..end);
                    activity::note(
                        Kind::Plugin,
                        format!("Plugin {} inserted its output in {on}", run.name),
                    );
                } else {
                    doc.select_and_show(range.start..end);
                    activity::note(
                        Kind::Plugin,
                        format!("Plugin {} changed the selection in {on}", run.name),
                    );
                }
            }
            Apply::File { doc } => {
                let Some(doc) = self.editor.doc_mut(doc) else {
                    return;
                };
                if doc.is_dirty() {
                    self.notices.error_as(
                        Kind::Plugin,
                        title("changed the file"),
                        "You edited the file while it ran, so it wasn't reloaded. Use the \
                         bar above the editor to reload or keep yours.",
                    );
                    return;
                }
                let before = doc.text.clone();
                match doc.adopt_disk_edit() {
                    Ok(changed) => {
                        let what = rewrite_summary(&before, &doc.text);
                        let line = format!("Plugin {} {what} {on}", run.name);
                        // Successes are only in Activity; a rewrite of
                        // most of the file is a warning there.
                        if changed {
                            activity::warn(Kind::Plugin, line);
                        } else {
                            activity::note(Kind::Plugin, line);
                        }
                    }
                    Err(e) => self
                        .notices
                        .error_as(Kind::Plugin, title("changed the file"), e),
                }
            }
        }
    }

    /// Reread `.acky/plugins.toml` when it changes (an edit in a tab, a
    /// pull), and write out the project plugins edited in Settings.
    fn sync_project_plugins(&mut self, ctx: &egui::Context, settings: &mut Settings) {
        let now = ctx.input(|i| i.time);
        // Edited in Settings: write the file. It stays approved if it was
        // (you wrote the change); a file that wasn't approved isn't made
        // so by editing one plugin in it, since the others may not have
        // been read.
        if self.plugins.project != self.plugins.saved {
            // Changed on disk since it was read (a pull, an edit in a tab):
            // take that, rather than write this older list over it.
            let (on_disk, text, error) = plugins::load_project(&self.project.path);
            if text != self.plugins.text {
                self.plugins.scripts = plugins::script_hashes(&self.project.path, &on_disk);
                self.plugins.project = on_disk.clone();
                self.plugins.saved = on_disk;
                self.plugins.text = text;
                self.plugins.error = error;
                self.plugins.checked = now;
                self.notices.error(
                    "Project plugins changed on disk",
                    ".acky/plugins.toml was changed elsewhere, so your last edit to it wasn't \
                     saved. It shows the new file now.",
                );
                return;
            }
            let was_approved = self.plugins_approved(settings);
            match plugins::save_project(&self.project.path, &self.plugins.project) {
                Ok(text) => {
                    self.plugins.text = text;
                    self.plugins.scripts =
                        plugins::script_hashes(&self.project.path, &self.plugins.project);
                    if was_approved {
                        self.approve_plugins(settings);
                    }
                    self.plugins.error = None;
                }
                Err(e) => self.notices.error("Project plugins not saved", e),
            }
            self.plugins.saved = self.plugins.project.clone();
            self.plugins.checked = now;
            return;
        }
        if now - self.plugins.checked < PLUGIN_FILE_CHECK_SECS {
            return;
        }
        self.plugins.checked = now;
        let (project, text, error) = plugins::load_project(&self.project.path);
        // The scripts too (#49): a pull can change one and not the file.
        let scripts = plugins::script_hashes(&self.project.path, &project);
        if text != self.plugins.text || scripts != self.plugins.scripts {
            self.plugins.project = project.clone();
            self.plugins.saved = project;
            self.plugins.text = text;
            self.plugins.error = error;
            self.plugins.scripts = scripts;
            self.plugins.notified = false;
        }
        if !self.plugins.notified
            && !self.plugins.project.is_empty()
            && !self.plugins_approved(settings)
        {
            self.plugins.notified = true;
            let changed = self.changed_scripts(settings);
            if changed.is_empty() {
                self.notices.success(
                    "This project has plugins",
                    "They're in .acky/plugins.toml and stay off until you approve them in the Plugin Editor (Run › Plugin Editor…).",
                );
            } else {
                self.notices.error(
                    "A script the project's plugins run has changed",
                    format!(
                        "{} changed since you approved the plugins, so they're off until you \
                         approve them again in the Plugin Editor (Run › Plugin Editor…).",
                        changed.join(", ")
                    ),
                );
            }
        }
    }
}

/// What a plugin did to a file, for the Activity log: "rewrote 48 lines
/// (indentation only) in" or "ran on, no change to". Read with the file's
/// name after it.
fn rewrite_summary(before: &str, after: &str) -> String {
    if before == after {
        return "ran, no change to".to_owned();
    }
    let old: Vec<&str> = before.lines().collect();
    let new: Vec<&str> = after.lines().collect();
    let ops = similar::capture_diff_slices(similar::Algorithm::Myers, &old, &new);
    let lines: usize = ops
        .iter()
        .map(|op| match *op {
            similar::DiffOp::Equal { .. } => 0,
            similar::DiffOp::Delete { old_len, .. } => old_len,
            similar::DiffOp::Insert { new_len, .. } => new_len,
            similar::DiffOp::Replace {
                old_len, new_len, ..
            } => old_len.max(new_len),
        })
        .sum::<usize>()
        .max(1);
    let squeeze = |s: &str| s.split_whitespace().collect::<String>();
    let spacing = if squeeze(before) == squeeze(after) {
        " (spacing only)"
    } else {
        ""
    };
    let plural = if lines == 1 { "" } else { "s" };
    format!("rewrote {lines} line{plural}{spacing} in")
}

#[cfg(test)]
mod rewrite_tests {
    use super::rewrite_summary;

    #[test]
    fn says_how_much_a_plugin_changed() {
        assert_eq!(rewrite_summary("a\n", "a\n"), "ran, no change to");
        let yaml = "on:\n  push:\n    tags:\n      - 'v*'\n";
        let flat = "on:\npush:\ntags:\n- 'v*'\n";
        assert_eq!(
            rewrite_summary(yaml, flat),
            "rewrote 3 lines (spacing only) in"
        );
        assert_eq!(rewrite_summary("a\nb\n", "a\nc\n"), "rewrote 1 line in");
    }
}
