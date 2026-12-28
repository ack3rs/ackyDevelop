//! Building, running and debugging Makefile targets (#24, #30, #60), and
//! the breakpoints that go with them.
//!
//! A child module of `app`, so it works on the workspace's private state.

use super::*;

impl Workspace {
    /// ⌘B: the Makefile's `build` target, else the whole module.
    pub(super) fn build(&mut self, ctx: &egui::Context, settings: &Settings) {
        if self.has_target("build") {
            self.run_target(ctx, "build", settings);
            return;
        }
        let command = Some("go build ./...");
        self.terminal
            .open_session(ctx, "Build", None, command, &settings.terminal);
        self.layout.show_bottom(BottomTool::Terminal);
    }

    pub(super) fn has_target(&self, name: &str) -> bool {
        self.makefile().is_some_and(|m| {
            let targets = crate::makefile::targets(&m);
            targets.iter().any(|t| t.name == name)
        })
    }

    /// The open files as they are on disk, which is what gets built.
    pub(super) fn sources_on_disk(&self) -> std::collections::HashMap<PathBuf, String> {
        let docs = self.editor.docs.iter();
        docs.filter_map(|d| Some((d.path.clone()?, d.saved_text().to_owned())))
            .collect()
    }

    /// The Makefile's text, if there is one: as it is in its tab, if open.
    pub(super) fn makefile(&self) -> Option<String> {
        makefile_text(&self.project.path, &self.editor)
    }

    /// 🐞: run the Makefile's debug target, or offer to add one (#60).
    pub(super) fn start_debugging(&mut self, ctx: &egui::Context, settings: &Settings) {
        let makefile = self.makefile();
        match makefile.as_deref().and_then(crate::makefile::debug_target) {
            Some(target) => self.run_target(ctx, &target, settings),
            None if crate::makefile::is_go(&self.project.path) => {
                self.offer_target(Wanted::Debug, true);
            }
            None => self.notices.error(
                "No debug target",
                "Add a target to the Makefile that runs `dlv` with `--headless`.",
            ),
        }
    }

    /// ▶: run the Makefile's `run` target, or offer to add one (#60).
    pub(super) fn start_running(&mut self, ctx: &egui::Context, settings: &Settings) {
        if self.has_target("run") {
            self.run_target(ctx, "run", settings);
        } else if crate::makefile::is_go(&self.project.path) {
            self.offer_target(Wanted::Run, true);
        } else {
            self.notices.error(
                "No run target",
                "Add a target called `run` to the Makefile.",
            );
        }
    }

    /// Offer to add a target to the Makefile, and to `start` it.
    pub(super) fn offer_target(&mut self, wanted: Wanted, start: bool) {
        let makefile = self.makefile();
        self.offer = Some(Offer::new(wanted, &self.project.path, makefile, start));
    }

    /// Add what was offered to the Makefile, creating it if need be.
    pub(super) fn add_target(&mut self, offer: &Offer) {
        let root = self.project.path.clone();
        let added = match crate::makefile::find(&root) {
            Some(path) => {
                // As it is now: it may have changed while it asked.
                let addition = offer.addition(&root, &self.makefile().unwrap_or_default());
                self.editor
                    .append(&path, &addition.text)
                    .map(|()| addition.name)
            }
            None => {
                let path = root.join("Makefile");
                let made = std::fs::write(&path, offer.whole(&root));
                self.editor.open(&path);
                self.file_tree.refresh();
                made.map(|()| offer.wanted.name().to_owned())
                    .map_err(|e| e.to_string())
            }
        };
        match added {
            // Once the offer has gone, so the terminal can take focus.
            Ok(target) if offer.start => self.start_next = Some(target),
            Ok(_) => self.editor.focus_active(),
            Err(e) => self.notices.error("Couldn't change the Makefile", e),
        }
    }

    /// The offers to add a target and to install Delve (#60).
    pub(super) fn debug_offers(&mut self, ctx: &egui::Context, settings: &Settings) {
        if let Some(offer) = &mut self.offer {
            match target_offer::show(ctx, offer, &self.project.path) {
                Some(true) => {
                    let offer = self.offer.take().expect("just shown");
                    self.add_target(&offer);
                    ctx.request_repaint();
                }
                Some(false) => self.offer = None,
                None => {}
            }
        }
        if self.ask_install_delve
            && let Some(install) = target_offer::show_delve(ctx)
        {
            self.ask_install_delve = false;
            if install {
                self.layout.show_bottom(BottomTool::Terminal);
                self.terminal.run_typed(
                    ctx,
                    "Install Delve",
                    crate::dap::INSTALL,
                    &settings.terminal,
                );
            }
        }
    }

    /// Run a Makefile target in a new terminal tab. One marked
    /// `# ackyDevelop: param` (#56) waits at the prompt for its arguments.
    /// One that starts the debugger (#60) saves edited files first. It and
    /// the `run` target wait for the one before to end.
    pub(super) fn run_target(&mut self, ctx: &egui::Context, target: &str, settings: &Settings) {
        let makefile = self.makefile().unwrap_or_default();
        let debugs = crate::makefile::debug_targets(&makefile).contains(&target);
        if debugs {
            if crate::makefile::needs_delve(&makefile, target)
                && crate::dap::find_dlv(&settings.languages.dlv_path).is_none()
            {
                self.ask_install_delve = true;
                return;
            }
            if let Err(e) = self.editor.save_files() {
                self.notices
                    .error("Couldn't save files before debugging", e);
                return;
            }
        }
        let before = match target {
            _ if debugs => self.debugging().then_some(self.debug_tab).flatten(),
            "run" => self.run_tab.filter(|id| self.terminal.is_busy(*id)),
            _ => None,
        };
        if let Some(tab) = before {
            match &self.debug {
                Some(s) if debugs && s.debugger.live() => s.debugger.stop(),
                _ => self.terminal.stop(tab),
            }
            self.start_next = Some(target.to_owned());
            return;
        }
        self.layout.show_bottom(BottomTool::Terminal);
        let command = crate::makefile::command(target);
        let edit = crate::makefile::targets(&makefile)
            .iter()
            .any(|t| t.edit && t.name == target);
        if edit {
            // A space, ready for the first argument.
            self.terminal
                .type_command(ctx, target, &format!("{command} "), &settings.terminal);
            return;
        }
        let id = self
            .terminal
            .run_typed(ctx, target, &command, &settings.terminal);
        if debugs {
            self.debug_tab = Some(id);
            self.debug_built = Some(self.sources_on_disk());
        } else if target == "run" {
            self.run_tab = Some(id);
        }
    }

    /// Connect to Delve when it says it's ready in any terminal (#60), and
    /// start a target that waited for the session before it.
    pub(super) fn watch_for_delve(&mut self, ctx: &egui::Context, settings: &Settings) {
        let dlv = &settings.languages.dlv_path;
        if self.terminal.dlv_path != *dlv {
            self.terminal.dlv_path.clone_from(dlv);
        }
        for (tab, addr) in std::mem::take(&mut self.terminal.delve) {
            self.follow_breakpoints();
            // Started by hand: built from what's on disk now.
            let built = self
                .debug_built
                .take()
                .filter(|_| self.debug_tab == Some(tab));
            self.debug_sources = built.unwrap_or_else(|| self.sources_on_disk());
            let breakpoints = self
                .breakpoints
                .keys()
                .map(|p| (p.clone(), self.program_breakpoints(p)))
                .collect();
            let wake = {
                let ctx = ctx.clone();
                move || ctx.request_repaint()
            };
            // Nothing there: the line was old output, or Delve has gone.
            let Ok(debugger) = crate::dap::Debugger::attach(addr, breakpoints, wake) else {
                continue;
            };
            // One session at a time.
            if let Some(old) = self.debug.take() {
                old.debugger.stop();
            }
            let name = self.terminal.tabs.iter().find(|t| t.id == tab);
            self.debug = Some(DebugSession {
                name: name.map(|t| t.spec.name.clone()).unwrap_or_default(),
                debugger,
                tab,
            });
            self.debug_tab = Some(tab);
            self.debug_line = (None, None);
            self.debug_seen = (0, None);
            // A floating one is already on screen; the keyboard stays with
            // the program.
            if !self.layout.is_floating(Tab::Tool(BottomTool::Debug)) {
                self.layout.show_bottom(BottomTool::Debug);
            }
        }
        // Its tab was closed.
        if let Some(s) = &self.debug
            && s.debugger.live()
            && !self.terminal.tabs.iter().any(|t| t.id == s.tab)
        {
            s.debugger.stop();
        }
        // Once they've ended, what else is done in their tabs isn't ours.
        if !self.debugging() {
            self.debug_tab = None;
        }
        if !self.running() {
            self.run_tab = None;
        }
        if self.debug_tab.is_some() || self.run_tab.is_some() {
            // A program ending under a shell announces nothing.
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if let Some(target) = self.start_next.take() {
            let waiting = if target == "run" {
                self.run_tab.is_some()
            } else {
                self.debug_tab.is_some()
            };
            if waiting || ctx.memory(|m| m.top_modal_layer().is_some()) {
                self.start_next = Some(target);
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            } else {
                self.run_target(ctx, &target, settings);
            }
        }
    }

    /// Stop the debug session, else what ▶ started.
    pub(super) fn stop(&mut self) {
        self.start_next = None;
        if let Some(s) = &self.debug
            && s.debugger.live()
        {
            s.debugger.stop();
            return;
        }
        // Still building, or Delve isn't answering; else the `run` target.
        let busy = |id: &u64| self.terminal.is_busy(*id);
        if let Some(id) = self.debug_tab.filter(busy).or(self.run_tab.filter(busy)) {
            self.terminal.stop(id);
        }
    }

    /// The `run` target ▶ started is still going.
    pub(super) fn running(&self) -> bool {
        self.run_tab.is_some_and(|id| self.terminal.is_busy(id))
    }

    pub(super) fn debugging(&self) -> bool {
        self.debug.as_ref().is_some_and(|s| s.debugger.live())
            || self.debug_tab.is_some_and(|id| self.terminal.is_busy(id))
    }

    /// Take in breakpoints that moved with their text (#43). Returns the
    /// files they're in.
    pub(super) fn follow_breakpoints(&mut self) -> Vec<PathBuf> {
        let moved = self.editor.take_moved_breakpoints();
        moved
            .into_iter()
            .map(|(path, lines)| {
                self.breakpoints.insert(path.clone(), lines);
                path
            })
            .collect()
    }

    /// Save the breakpoints as lines of the files on disk, so edits that
    /// are never saved don't leave them in the wrong place.
    pub(super) fn save_breakpoints(&self) {
        let mut saved = self.breakpoints.clone();
        for doc in self.editor.docs.iter().filter(|d| d.is_dirty()) {
            if let Some(lines) = doc.path.as_ref().and_then(|p| saved.get_mut(p)) {
                *lines = doc.saved_breakpoints();
            }
        }
        crate::dap::save_breakpoints(&self.project.path, &saved);
    }

    /// The changes from the text the running program was built from to
    /// what's in the editor, or None when there are none.
    pub(super) fn changes_since_build(
        &self,
        path: &Path,
        reverse: bool,
    ) -> Option<Vec<changes::Hunk>> {
        let built = self.debug_sources.get(path)?;
        let now = &self.editor.doc_at(path)?.text;
        (built != now).then(|| {
            if reverse {
                changes::hunks(now, built)
            } else {
                changes::hunks(built, now)
            }
        })
    }

    /// Where a line of the running program is in the editor now; None if
    /// it has been deleted.
    pub(super) fn editor_line(&self, path: &Path, line: usize) -> Option<usize> {
        match self.changes_since_build(path, false) {
            Some(hunks) => changes::follow(&hunks, line),
            None => Some(line),
        }
    }

    /// Tell a live session about a file's breakpoints.
    pub(super) fn send_breakpoints(&self, path: &Path) {
        if let Some(s) = &self.debug {
            s.debugger
                .set_breakpoints(path, &self.program_breakpoints(path));
        }
    }

    /// A file's breakpoints as lines of the program being debugged: edits
    /// since it was built aren't in it.
    pub(super) fn program_breakpoints(&self, path: &Path) -> std::collections::BTreeSet<usize> {
        let mut lines = self.breakpoints.get(path).cloned().unwrap_or_default();
        if let Some(hunks) = self.changes_since_build(path, true) {
            lines = lines
                .iter()
                .filter_map(|l| changes::follow(&hunks, *l))
                .collect();
        }
        lines
    }

    /// Open a file where the debugger says it is.
    pub(super) fn open_debug_position(&mut self, path: &Path, line: usize) {
        let line = self.editor_line(path, line).unwrap_or(line);
        self.editor.open_at(path, Some(line));
    }

    /// Breakpoints toggled in the gutter or moved by edits, the paused
    /// line, and following the debugger to where it stopped (#30). Call
    /// before drawing.
    pub(super) fn sync_debug(&mut self) {
        // Files opened since the program was built, as they were then.
        if self.debug.is_some() {
            for doc in &self.editor.docs {
                if let Some(path) = &doc.path
                    && !self.debug_sources.contains_key(path)
                {
                    self.debug_sources
                        .insert(path.clone(), doc.saved_text().to_owned());
                }
            }
        }
        let mut changed = self.follow_breakpoints();
        if let Some((path, line)) = self.editor.breakpoint_toggle.take() {
            let lines = self.breakpoints.entry(path.clone()).or_default();
            if !lines.remove(&line) {
                lines.insert(line);
            }
            changed.push(path);
        }
        if !changed.is_empty() {
            for path in &changed {
                self.send_breakpoints(path);
            }
            // Before saving: it reads the lines from the tabs.
            self.mark_breakpoints();
            self.save_breakpoints();
        }
        self.editor.debugging = self.debug.as_ref().is_some_and(|s| s.debugger.live());
        if let Some(expr) = self.editor.watch.take() {
            self.watches.add(&expr);
            self.save_watches();
            self.layout.show_bottom(BottomTool::Debug);
        }
        let position = self.debug.as_ref().and_then(|s| s.debugger.position());
        if let Some(s) = &self.debug {
            s.debugger.set_watches(&self.watches.list);
            let version = s.debugger.version();
            if version != self.debug_seen.0 {
                self.debug_seen.0 = version;
                if position.is_some() && position != self.debug_seen.1 {
                    let (path, line) = position.clone().unwrap();
                    self.open_debug_position(&path, line);
                }
                self.debug_seen.1.clone_from(&position);
            }
        }
        self.mark_breakpoints();
        // The paused line, looked up again only when it or the text changes.
        let key = position.map(|(path, line)| {
            let version = self.editor.doc_at(&path).map_or(0, |d| d.version());
            (path, line, version)
        });
        if key != self.debug_line.0 {
            let line = key.as_ref().and_then(|(p, l, _)| self.editor_line(p, *l));
            self.debug_line = (key, line);
        }
        let (key, line) = &self.debug_line;
        for doc in &mut self.editor.docs {
            let here = key.as_ref().map(|(p, ..)| p) == doc.path.as_ref() && key.is_some();
            doc.set_paused_line(line.filter(|_| here));
        }
    }

    /// Keep the watches for next time; whether they'd changed.
    pub(super) fn save_watches(&mut self) -> bool {
        let changed = self.watches.list != self.watches_saved;
        if changed {
            crate::dap::save_watches(&self.project.path, &self.watches.list);
            self.watches_saved.clone_from(&self.watches.list);
        }
        changed
    }

    /// Give every tab its breakpoints.
    pub(super) fn mark_breakpoints(&mut self) {
        for doc in &mut self.editor.docs {
            let lines = doc.path.as_ref().and_then(|p| self.breakpoints.get(p));
            doc.set_breakpoints(lines.cloned().unwrap_or_default());
        }
    }
}
