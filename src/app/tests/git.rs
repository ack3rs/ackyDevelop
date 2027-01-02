//! Git: change markers, branches, commit and push, stashes, the log,
//! conflicts, the Project menu's Git items, the diff tab and pull requests.

use super::*;

// ---- Git change markers (#16, #25) ------------------------------------------

pub(super) const COMMITTED: &str = "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println(\"one\")\n\tfmt.Println(\"two\")\n\tfmt.Println(\"three\")\n}\n";

pub(super) fn repo_project(name: &str) -> Harness {
    let mut h = Harness::with_files(name, &[("main.go", COMMITTED)]);
    let dir = h.dir.clone();
    crate::git::tests::git_isolated(&dir, &["init", "-q", "-b", "main"]);
    crate::git::tests::git_isolated(&dir, &["add", "."]);
    crate::git::tests::git_isolated(&dir, &["commit", "-q", "-m", "first"]);
    // Reopen so the repository is found.
    h.app.reopen(&h.ctx.clone(), dir.clone());
    h.ws().editor.open(&dir.join("main.go"));
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h
}

impl Harness {
    pub(super) fn change_marks(
        &mut self,
    ) -> Vec<(crate::editor::changes::Kind, std::ops::Range<usize>)> {
        self.ws().editor.active_doc().unwrap().change_marks()
    }

    pub(super) fn wait_for_marks(&mut self, n: usize) {
        let start = std::time::Instant::now();
        while self.change_marks().len() != n {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "markers: {:?}",
                self.change_marks()
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.frame(vec![]);
        }
    }

    /// Replace the first `from` in the active tab with `to`, as an edit.
    pub(super) fn edit(&mut self, from: &str, to: &str) {
        let text = self.doc_text();
        let byte = text.find(from).unwrap();
        let start = text[..byte].chars().count();
        let end = start + from.chars().count();
        let id = self.ws().editor.active_doc().unwrap().id;
        self.ws()
            .editor
            .doc_mut(id)
            .unwrap()
            .replace_ranges(&[(start..end, to.to_owned())], None);
        self.frame(vec![]);
    }
}

#[test]
fn edited_lines_get_change_markers_against_head() {
    use crate::editor::changes::Kind;
    let mut h = repo_project("git-marks");
    h.wait_for_marks(0);
    assert_eq!(h.ws().project.branch.as_deref(), Some("main"));
    h.edit("\"one\"", "\"ONE\""); // line 5 modified
    h.edit("\tfmt.Println(\"three\")\n", ""); // line 7 deleted
    h.edit("import \"fmt\"\n", "import \"fmt\"\nimport \"os\"\n"); // added after line 2
    h.wait_for_marks(3);
    assert_eq!(
        h.change_marks(),
        [
            (Kind::Added, 3..4),
            (Kind::Modified, 6..7),
            (Kind::Deleted, 8..8),
        ]
    );
    // Undo everything: no markers.
    for _ in 0..3 {
        h.shortcut(Key::Z);
    }
    h.wait_for_marks(0);
}

#[test]
fn clicking_a_marker_shows_the_old_text_and_rolls_it_back() {
    let mut h = repo_project("git-rollback");
    h.edit("\"one\"", "\"ONE\"");
    h.edit("\"three\"", "\"THREE\"");
    h.wait_for_marks(2);
    // Click the marker beside the first changed line.
    let (run, cw) = h.text_run("\tfmt.Println(\"ONE\")").expect("row");
    let pos = egui::pos2((run.x0 - 0.8 * cw) as f32, ((run.y0 + run.y1) / 2.0) as f32);
    for pressed in [true, false] {
        h.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    h.settle();
    h.click_containing("Rollback");
    h.frame(vec![]);
    let text = h.doc_text();
    assert!(text.contains("\"one\""), "first change rolled back");
    assert!(text.contains("\"THREE\""), "the other change stays");
    h.wait_for_marks(1);
    // One ⌘Z brings the change back.
    h.shortcut(Key::Z);
    assert!(h.doc_text().contains("\"ONE\""));
    h.wait_for_marks(2);
}

// ---- branches and the status bar (#14) ---------------------------------------

/// A repository with `a.go` and `b.go` on main, and a `feat/x` branch that
/// changes both.
pub(super) fn branch_project(name: &str) -> Harness {
    let g = |dir: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(dir, args);
    let mut h = Harness::with_files(
        name,
        &[
            ("a.go", "package a // main\n"),
            ("b.go", "package b // main\n"),
        ],
    );
    let dir = h.dir.clone();
    g(&dir, &["init", "-q", "-b", "main"]);
    g(&dir, &["add", "."]);
    g(&dir, &["commit", "-q", "-m", "first"]);
    g(&dir, &["switch", "-q", "-c", "feat/x"]);
    fs::write(dir.join("a.go"), "package a // feat\n").unwrap();
    fs::write(dir.join("b.go"), "package b // feat\n").unwrap();
    g(&dir, &["commit", "-qam", "feat"]);
    g(&dir, &["switch", "-q", "main"]);
    h.app.reopen(&h.ctx.clone(), dir.clone());
    h.ws().editor.open(&dir.join("a.go"));
    h.ws().editor.open(&dir.join("b.go"));
    h.frame(vec![]);
    h.until("the repository", |h| h.ws().git.branch().is_some());
    h
}

impl Harness {
    pub(super) fn until(&mut self, what: &str, done: impl Fn(&mut Harness) -> bool) {
        let start = std::time::Instant::now();
        while !done(self) {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(30),
                "timed out waiting for {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.frame(vec![]);
        }
    }

    pub(super) fn status_texts(&mut self) -> Vec<String> {
        let settings = self.app.settings.clone();
        let ws = self.ws();
        let branch = ws.git.branch();
        crate::panels::status_bar::items(&ws.editor, &settings, branch.as_deref(), &[])
            .into_iter()
            .map(|i| i.text)
            .collect()
    }

    pub(super) fn doc_named(&mut self, name: &str) -> &mut crate::panels::editor::Doc {
        let dir = self.dir.clone();
        self.ws()
            .editor
            .docs
            .iter_mut()
            .find(|d| d.path.as_deref() == Some(dir.join(name).as_path()))
            .unwrap()
    }
}

#[test]
fn the_lock_in_the_status_bar_toggles_read_only() {
    let mut h = Harness::new("read-only-lock");
    let file = h.dir.join("main.go");
    h.frame(vec![]);
    h.click("Make file read-only");
    h.frame(vec![]);
    assert!(h.ws().editor.active_doc().unwrap().read_only);
    assert!(fs::metadata(&file).unwrap().permissions().readonly());
    h.click("Make file writable");
    h.frame(vec![]);
    assert!(!h.ws().editor.active_doc().unwrap().read_only);
    assert!(!fs::metadata(&file).unwrap().permissions().readonly());
}

#[test]
fn toggle_read_only_is_a_command() {
    let mut h = Harness::new("read-only-command");
    assert_eq!(
        crate::commands::get(Cmd::ToggleReadOnly).title,
        "Toggle Read-Only"
    );
    h.menu(Cmd::ToggleReadOnly);
    assert!(h.ws().editor.active_doc().unwrap().read_only);
    h.menu(Cmd::ToggleReadOnly);
    assert!(!h.ws().editor.active_doc().unwrap().read_only);
}

#[test]
fn the_status_bar_lines_up_with_the_editors_edges() {
    let mut h = branch_project("status-align");
    h.until("the bookmark scan", |h| h.ws().bookmarks.index.ready);
    h.frame(vec![]);
    let bounds = |h: &Harness, f: &dyn Fn(&str) -> bool| {
        h.nodes
            .iter()
            .find(|(_, n)| n.label().is_some_and(f))
            .and_then(|(_, n)| n.bounds())
    };
    let strip = f64::from(crate::theme::TOOL_STRIP_WIDTH);
    // The Activity icon, last, ends at the right edge: the window is 1200
    // wide and the right-hand icons take the strip's width. The lock is
    // before it, and the branch before that. (Its name says whether
    // anything is unread, and the log is shared by tests running at once.)
    let activity = bounds(&h, &|l| l.starts_with("Activity") || l == "Hide Activity")
        .expect("the Activity icon in the status bar");
    assert!(
        (activity.x1 - (1200.0 - strip)).abs() < 1.0,
        "ends at {}",
        activity.x1
    );
    let lock = bounds(&h, &|l| l == "Make file read-only").expect("the lock in the status bar");
    assert!(lock.x1 < activity.x0);
    let branch = bounds(&h, &|l| l.ends_with(" main")).expect("the branch in the status bar");
    assert!(branch.x1 < lock.x0);
    // The counts start at the left edge, bookmarks first.
    let marks = bounds(&h, &|l| l.starts_with("Bookmarks: ")).expect("the bookmarks count");
    let links = bounds(&h, &|l| l.starts_with("Links: ")).expect("the links count");
    assert!((marks.x0 - strip).abs() < 4.0, "starts at {}", marks.x0);
    assert!(marks.x1 < links.x0);
    assert!(links.x1 < 600.0, "on the left");
}

#[test]
fn the_branch_follows_checkouts_made_outside() {
    let mut h = branch_project("br-outside");
    assert_eq!(h.ws().git.branch().as_deref(), Some("main"));
    assert!(h.status_texts().iter().any(|t| t.ends_with(" main")));
    crate::git::tests::git_isolated(&h.dir.clone(), &["switch", "-q", "feat/x"]);
    h.wait(2.5); // the disk check
    h.until("the new branch", |h| {
        h.ws().git.branch().as_deref() == Some("feat/x")
    });
    assert!(h.status_texts().iter().any(|t| t.ends_with(" feat/x")));
    // The clean tabs picked up the branch's files.
    h.until("reloads", |h| h.doc_named("a.go").text.contains("feat"));
}

#[test]
fn checking_out_from_the_popup_reloads_clean_tabs_and_guards_edited_ones() {
    let mut h = branch_project("br-popup");
    // Edit b.go in the editor (not saved).
    let doc = h.doc_named("b.go");
    let end = doc.text.chars().count();
    doc.replace_ranges(&[(end..end, "// mine\n".into())], None);
    h.app.handle(&h.ctx.clone(), Action::Branches(None));
    h.until("the branch list", |h| h.ws().git.branches().is_some());
    h.settle();
    assert!(h.has_button("feat/x"), "the branch is listed");
    h.type_text("feat");
    h.key_with(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    // Enter opens the branch's options; it doesn't check out yet (#6).
    assert!(h.ws().branch_popup.open);
    assert_eq!(h.ws().branch_popup.submenu_for_test(), Some("feat/x"));
    assert_eq!(h.ws().git.branch().as_deref(), Some("main"));
    // Enter again runs the first option, Checkout.
    h.key_with(Key::Enter, Modifiers::NONE);
    h.until("the checkout", |h| {
        h.ws().git.branch().as_deref() == Some("feat/x")
    });
    h.frame(vec![]);
    assert!(!h.ws().branch_popup.open, "the popup closes");
    assert!(
        h.doc_named("a.go").text.contains("feat"),
        "clean tab reloaded"
    );
    let b = h.doc_named("b.go");
    assert!(b.text.contains("// mine"), "edits kept");
    assert_eq!(b.external, Some(crate::panels::editor::External::Changed));
}

/// The branch popup, open on `branch_project`'s branches.
pub(super) fn open_branch_popup(h: &mut Harness) {
    h.app.handle(&h.ctx.clone(), Action::Branches(None));
    wait_for_branch_rows(h);
}

/// Until the opened branch popup shows its branches: drawn, not only
/// listed. A new popup is measured, unseen, for a frame, so how many frames
/// that takes depends on when the list came in (#47).
pub(super) fn wait_for_branch_rows(h: &mut Harness) {
    h.until("the branches on screen", |h| h.button("main").is_some());
}

/// #47: when git lists the branches before the popup's first frame, the
/// rows are drawn a frame later than when the list comes in after it, so
/// a fixed number of frames was sometimes one short ("no feat/x").
#[test]
fn the_branch_rows_are_on_screen_however_quickly_git_answers() {
    let mut h = branch_project("br-quick-git");
    h.app.handle(&h.ctx.clone(), Action::Branches(None));
    let start = std::time::Instant::now();
    while h.ws().git.branches().is_none() {
        assert!(start.elapsed() < std::time::Duration::from_secs(30));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    wait_for_branch_rows(&mut h);
    assert!(h.button("feat/x").is_some(), "feat/x is drawn");
}

#[test]
fn clicking_a_branch_opens_its_options_without_checking_out() {
    let mut h = branch_project("br-click");
    open_branch_popup(&mut h);
    h.click("feat/x");
    assert!(h.ws().branch_popup.open, "the popup stays open");
    assert_eq!(h.ws().branch_popup.submenu_for_test(), Some("feat/x"));
    assert_eq!(h.ws().git.branch().as_deref(), Some("main"), "no checkout");
    h.settle(); // a new popup is measured, unseen, for a frame
    assert!(h.has_button("Checkout"), "its options are shown");
    // Esc closes the options first, then the popup.
    h.key_with(Key::Escape, Modifiers::NONE);
    assert!(h.ws().branch_popup.open);
    assert_eq!(h.ws().branch_popup.submenu_for_test(), None);
    h.key_with(Key::Escape, Modifiers::NONE);
    assert!(!h.ws().branch_popup.open);
}

/// Where egui takes the pointer for the button labelled `label`: its rect
/// as far as it shows. A row half scrolled out of a list answers only in the
/// part that shows; one scrolled away entirely, nowhere.
pub(super) fn visible_rect(h: &Harness, label: &str) -> Option<egui::Rect> {
    let node = h.button(label).unwrap_or_else(|| panic!("no {label}"));
    let b = h.nodes.iter().find(|(id, _)| *id == node)?.1.bounds()?;
    h.ctx.viewport(|vp| {
        let widgets = &vp.prev_pass.widgets;
        widgets
            .layer_ids()
            .flat_map(|layer| widgets.get_layer(layer))
            .filter(|w| w.sense.senses_click())
            .find(|w| {
                (f64::from(w.rect.min.x) - b.x0).abs() < 0.5
                    && (f64::from(w.rect.min.y) - b.y0).abs() < 0.5
                    && (f64::from(w.rect.max.y) - b.y1).abs() < 0.5
            })
            .map(|w| w.interact_rect)
            .filter(|r| r.is_positive())
    })
}

/// The v1.0.3 release build: a branch row cut off by the bottom of the
/// list was hovered in its middle, outside the part that shows, so its
/// options never opened. Whether a row was cut, and by how much, came from
/// the popup's size, which varied with the machine and the project's path.
#[test]
fn hovering_a_row_cut_off_by_the_list_edge_opens_its_options() {
    let mut h = branch_project("br-cut");
    let dir = h.dir.clone();
    for i in 0..30 {
        crate::git::tests::git_isolated(&dir, &["branch", &format!("topic/t{i:02}")]);
    }
    open_branch_popup(&mut h);
    let rows: Vec<String> = (0..30).map(|i| format!("topic/t{i:02}")).collect();
    let bounds = |h: &Harness, label: &str| {
        let node = h.button(label).unwrap();
        h.nodes
            .iter()
            .find(|(id, _)| *id == node)
            .unwrap()
            .1
            .bounds()
            .unwrap()
    };
    // The first row wholly below the list's bottom edge, and that edge:
    // where the rows beside it (same left edge) stop showing.
    let target = rows
        .iter()
        .find(|r| visible_rect(&h, r).is_none())
        .expect("the list scrolls")
        .clone();
    let left = bounds(&h, &target).x0;
    let edge = h
        .nodes
        .iter()
        .filter(|(_, n)| n.bounds().is_some_and(|b| b.x0 == left))
        .filter_map(|(_, n)| visible_rect(&h, n.label()?))
        .map(|v| f64::from(v.max.y))
        .fold(0.0, f64::max);
    // Scroll it up until a sliver shows: the pointer rests on an action,
    // which a hover doesn't open.
    let by = (bounds(&h, &target).y0 - edge + 6.0) as f32;
    h.frame(vec![
        Event::PointerMoved(button_centre(&h, "Update Project…")),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -by),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Trackpad,
        },
    ]);
    let mut last = None;
    while last != Some(bounds(&h, &target).y0) {
        last = Some(bounds(&h, &target).y0);
        h.settle();
    }
    let b = bounds(&h, &target);
    let shown = visible_rect(&h, &target).expect("a sliver shows");
    assert!(
        f64::from(shown.height()) < (b.y1 - b.y0) / 2.0,
        "less than half of {target} shows: {shown:?} of {b:?}"
    );
    assert_eq!(h.ws().branch_popup.submenu_for_test(), None);

    h.frame(vec![Event::PointerMoved(button_centre(&h, &target))]);
    h.wait(0.4);
    assert_eq!(
        h.ws().branch_popup.submenu_for_test(),
        Some(target.as_str())
    );
}

#[test]
fn hovering_a_branch_opens_its_options() {
    let mut h = branch_project("br-hover");
    open_branch_popup(&mut h);
    let at = button_centre(&h, "feat/x");
    h.frame(vec![Event::PointerMoved(at)]);
    h.frame(vec![]);
    assert_eq!(h.ws().branch_popup.submenu_for_test(), None, "not at once");
    h.wait(0.4);
    assert_eq!(h.ws().branch_popup.submenu_for_test(), Some("feat/x"));
    assert_eq!(h.ws().git.branch().as_deref(), Some("main"), "no checkout");
}

/// Where to put the pointer to hover the button labelled `label`: the
/// middle of the part that shows. A row half scrolled out of a list answers
/// only there, so its own middle can miss it (the v1.0.3 release build).
pub(super) fn button_centre(h: &Harness, label: &str) -> egui::Pos2 {
    visible_rect(h, label)
        .unwrap_or_else(|| panic!("{label} is scrolled out of sight"))
        .center()
}

#[test]
fn esc_closes_options_opened_by_a_resting_pointer() {
    let mut h = branch_project("br-rest-esc");
    open_branch_popup(&mut h);
    let at = button_centre(&h, "feat/x");
    h.frame(vec![Event::PointerMoved(at)]);
    h.wait(0.5);
    assert_eq!(h.ws().branch_popup.submenu_for_test(), Some("feat/x"));
    // The pointer stays put: Esc still closes the options, then the popup.
    h.key_with(Key::Escape, Modifiers::NONE);
    h.wait(0.5);
    assert_eq!(h.ws().branch_popup.submenu_for_test(), None, "stays closed");
    h.key_with(Key::Escape, Modifiers::NONE);
    assert!(!h.ws().branch_popup.open);
}

#[test]
fn typing_under_a_resting_pointer_opens_no_options() {
    let mut h = branch_project("br-rest-type");
    open_branch_popup(&mut h);
    // The first row: after the search, feat/x is drawn there.
    let at = button_centre(&h, "Update Project…");
    h.frame(vec![Event::PointerMoved(at)]);
    // Typing moves the rows under the pointer; that isn't a hover.
    h.type_text("feat");
    h.settle(); // the new rows are drawn under the pointer
    h.wait(0.5);
    assert_eq!(h.ws().branch_popup.submenu_for_test(), None);
}

#[test]
fn open_options_follow_their_branch_when_the_list_changes() {
    let mut h = branch_project("br-follow");
    open_branch_popup(&mut h);
    h.type_text("feat/x");
    h.key_with(Key::Enter, Modifiers::NONE);
    h.settle();
    h.settle(); // a new popup is measured, unseen, for a frame
    assert!(h.has_button("Checkout"));
    // Clear the search: the list grows, and feat/x moves down.
    h.ws().branch_popup.query.clear();
    h.settle();
    h.settle();
    assert_eq!(h.ws().branch_popup.submenu_for_test(), Some("feat/x"));
    assert!(h.has_button("Checkout"), "the options are still shown");
}

#[test]
fn the_options_menu_is_driven_by_the_keyboard() {
    let mut h = branch_project("br-keys");
    open_branch_popup(&mut h);
    h.type_text("feat");
    h.key_with(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    assert_eq!(h.ws().branch_popup.submenu_for_test(), Some("feat/x"));
    // The second option: New Branch from 'feat/x'…
    h.key_with(Key::ArrowDown, Modifiers::NONE);
    h.key_with(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    assert!(
        matches!(
            &h.ws().branch_popup.prompt,
            Some(crate::panels::branches::Prompt::NewBranch { from: Some(f), .. }) if f == "feat/x"
        ),
        "{:?}",
        h.ws().branch_popup.prompt
    );
}

#[test]
fn the_tree_colours_files_by_git_status_without_the_commit_panel() {
    use crate::git::work::Status;
    use crate::panels::file_tree::tints::Tint;
    let mut h = branch_project("tree-tints");
    h.ws().layout.side = Some(SideTool::Project);
    let dir = h.dir.clone();
    fs::write(dir.join(".gitignore"), "build/\n").unwrap();
    fs::create_dir(dir.join("build")).unwrap();
    fs::write(dir.join("build/out.bin"), "x").unwrap();
    fs::write(dir.join("b.go"), "package b // changed\n").unwrap();
    fs::write(dir.join("new.go"), "package n\n").unwrap();
    h.wait(2.5); // the disk check
    let tint =
        |h: &mut Harness, name: &str, is_dir: bool| h.ws().file_tree.tint(&dir.join(name), is_dir);
    h.until("the colours", |h| {
        tint(h, "b.go", false) == Some(Tint::Status(Status::Modified))
    });
    assert_eq!(
        tint(&mut h, "new.go", false),
        Some(Tint::Status(Status::Untracked))
    );
    assert_eq!(tint(&mut h, "build", true), Some(Tint::Ignored));
    assert_eq!(tint(&mut h, "a.go", false), None);
    // An edit not yet saved shows at once, as in the Commit panel.
    let doc = h.doc_named("a.go");
    doc.replace_ranges(&[(0..0, "// mine\n".into())], None);
    h.settle();
    assert_eq!(
        tint(&mut h, "a.go", false),
        Some(Tint::Status(Status::Modified))
    );
}

#[test]
fn the_status_bar_counts_changed_files_and_lines_with_the_side_panel_hidden() {
    let mut h = branch_project("status-changes");
    h.ws().layout.side = None;
    h.wait(2.5);
    // Items are named by their tips.
    h.until("a clean count", |h| {
        h.has_text("No changes since the last commit")
    });
    // One line changed in b.go, a new two-line file, and a binary one.
    fs::write(h.dir.join("b.go"), "package b // changed\n").unwrap();
    fs::write(h.dir.join("new.go"), "package n\n\nvar x = 1").unwrap();
    fs::write(h.dir.join("logo.png"), [0u8, 159, 146, 150]).unwrap();
    h.wait(2.5);
    let tip = "2 files changed since the last commit\n4 lines added, 1 removed\n\
               Binary files aren’t counted\nClick for the Commit tool";
    h.until("the count", |h| h.has_text(tip));
    h.click(tip);
    h.settle();
    assert_eq!(h.ws().layout.side, Some(SideTool::Commit));
}

#[test]
fn the_welcome_screen_shows_the_problems_a_project_was_closed_with() {
    let mut h = Harness::with_files("welcome-badges", &[("bad.yaml", "a: b: c\n")]);
    let dir = h.dir.clone();
    h.ws().editor.open(&dir.join("bad.yaml"));
    h.until("the YAML check", |h| {
        h.ws().problem_counts() == Some((1, 0))
    });
    h.settle();
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    h.settle();
    h.settle();
    let badge = format!("{} 1", egui_phosphor::regular::WARNING_CIRCLE);
    assert!(
        h.has_label_text(&badge),
        "the error badge on the Welcome screen"
    );
}

#[test]
fn leaving_before_the_checks_report_keeps_the_last_problem_count() {
    let mut h = Harness::with_files("welcome-keep", &[("ok.yaml", "a: b\n")]);
    let dir = h.dir.clone();
    h.app.project_stats.record_problems(&dir, (3, 0));
    h.settle();
    h.settle();
    // Nothing has reported (no gopls here, the YAML is clean): the last
    // known count stands.
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    h.settle();
    let saved = h.app.project_stats.saved(&dir).and_then(|s| s.problems);
    assert_eq!(saved, Some((3, 0)));
}

#[test]
fn the_welcome_screen_says_when_gh_needs_signing_in() {
    use crate::project_stats::{GhHint, Saved};
    let mut h = Harness::new("welcome-gh-hint");
    let dir = h.dir.clone();
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    h.settle();
    assert!(
        !h.has_label_text(GhHint::SignIn.text()),
        "no hint by default"
    );
    h.app.project_stats.set_for_test(
        &dir,
        Saved {
            gh_failed: Some(GhHint::SignIn),
            ..Saved::default()
        },
    );
    h.settle();
    assert!(h.has_label_text(GhHint::SignIn.text()));
}

#[test]
fn a_refused_checkout_keeps_the_branch_and_says_why() {
    let mut h = branch_project("br-refused");
    fs::write(h.dir.join("a.go"), "package a // uncommitted\n").unwrap();
    h.ws()
        .git
        .run(crate::git::Action::Checkout("feat/x".into()))
        .unwrap();
    h.until("git's answer", |h| !h.ws().notices.said.is_empty());
    let toast = h.ws().notices.said[0].clone();
    assert!(toast.error);
    assert_eq!(toast.title, "Checking out feat/x failed");
    assert!(
        toast.body.contains("would be overwritten"),
        "{}",
        toast.body
    );
    assert_eq!(h.ws().git.branch().as_deref(), Some("main"));
}

#[test]
fn folders_outside_git_show_no_branch() {
    let mut h = Harness::new("br-none");
    h.until("the lookup", |h| h.ws().git.is_repo().is_some());
    assert!(
        !h.status_texts()
            .iter()
            .any(|t| t.contains('\u{E278}') || t.contains("main"))
    );
    let ctx = h.ctx.clone();
    let state = h.app.command_state(&ctx);
    assert_eq!(
        crate::commands::available(Cmd::Branches, &state),
        Err("Not a Git repository")
    );
}

#[test]
fn new_branch_from_the_menu_and_favourites_persist() {
    let mut h = branch_project("br-new");
    h.menu(Cmd::NewBranch);
    h.settle();
    h.type_text("fix/typo");
    h.click("Create");
    h.until("the new branch", |h| {
        h.ws().git.branch().as_deref() == Some("fix/typo")
    });
    // Star feat/x: it's saved for the project.
    h.app.handle(&h.ctx.clone(), Action::Branches(None));
    h.until("the list", |h| {
        h.ws()
            .git
            .branches()
            .is_some_and(|b| b.iter().any(|b| b.name == "fix/typo"))
    });
    h.settle();
    let root = h.dir.clone();
    // Toggle through the popup's own method (the star is a small target).
    h.ws()
        .branch_popup
        .open(&root, egui::pos2(10.0, 10.0), false);
    let saved = |h: &Harness| {
        fs::read_to_string(h.dir.join(".acky/cache/branches.toml")).unwrap_or_default()
    };
    assert!(!saved(&h).contains("feat/x"));
    h.ws().branch_popup.toggle_favourite_for_test("feat/x");
    assert!(saved(&h).contains("feat/x"));
}

#[test]
fn the_new_terminal_plus_lines_up_with_the_tabs() {
    // #10: the + sat lower than the tabs beside it.
    let mut h = Harness::new("tab-plus");
    h.menu(Cmd::FindInFiles);
    h.settle();
    let tab = button_centre(&h, "Find in Files");
    let plus = button_centre(&h, &crate::commands::tooltip(Cmd::NewTerminal));
    assert!(
        (tab.y - plus.y).abs() < 0.5,
        "tab at {}, + at {}",
        tab.y,
        plus.y
    );
}

#[test]
fn the_status_bar_indent_is_per_file() {
    let mut h = Harness::new("status-indent");
    assert!(h.status_texts().contains(&"Tab".to_owned()));
    let active = h.ws().editor.active;
    h.ws().editor.docs[active].indent = Some((true, 2));
    assert!(h.status_texts().contains(&"2 spaces".to_owned()));
    assert!(h.status_texts().contains(&"LF".to_owned()));
}

// ---- commit, push and update (#15) --------------------------------------------

/// A repository with a.txt and b.txt committed and pushed to a bare
/// remote, plus a second clone of that remote (to push "someone else's"
/// commits). The temp folders live as long as the returned guards.
pub(super) fn commit_project(
    name: &str,
) -> (
    Harness,
    tempfile::TempDir,
    std::path::PathBuf,
    tempfile::TempDir,
) {
    let g = |dir: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(dir, args);
    let mut h = Harness::with_files(name, &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let dir = h.dir.clone();
    let remote = tempfile::tempdir().unwrap();
    g(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
    g(&dir, &["init", "-q", "-b", "main"]);
    g(&dir, &["add", "."]);
    g(&dir, &["commit", "-q", "-m", "first"]);
    g(
        &dir,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    g(&dir, &["push", "-q", "-u", "origin", "main"]);
    let other = tempfile::tempdir().unwrap();
    g(
        other.path(),
        &["clone", "-q", remote.path().to_str().unwrap(), "clone"],
    );
    let clone = other.path().join("clone");
    h.app.reopen(&h.ctx.clone(), dir.clone());
    h.frame(vec![]);
    h.until("the repository", |h| h.ws().git.branch().is_some());
    (h, remote, clone, other)
}

impl Harness {
    pub(super) fn git_out(&self, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    pub(super) fn last_notice(&mut self) -> Option<crate::panels::notices::Notice> {
        self.ws().notices.said.last().cloned()
    }

    pub(super) fn wait_notice(&mut self) -> crate::panels::notices::Notice {
        self.until("a notification", |h| {
            h.ws().git.busy().is_none() && !h.ws().notices.said.is_empty()
        });
        self.last_notice().unwrap()
    }

    pub(super) fn commit_tool(&mut self) {
        self.menu(Cmd::Commit);
        self.until("the changes", |h| {
            h.ws().git.changes().is_some_and(|c| !c.is_empty())
        });
        self.settle();
    }
}

#[test]
fn committing_takes_only_the_ticked_file_as_on_screen() {
    let (mut h, _remote, _clone, _other) = commit_project("commit-select");
    let dir = h.dir.clone();
    // A staged outside the app; B edited in the editor (not saved);
    // C new and untracked.
    fs::write(dir.join("a.txt"), "a staged\n").unwrap();
    crate::git::tests::git_isolated(&dir, &["add", "a.txt"]);
    fs::write(dir.join("c.txt"), "c\n").unwrap();
    h.ws().editor.open(&dir.join("b.txt"));
    h.frame(vec![]);
    let doc = h.doc_named("b.txt");
    doc.replace_ranges(&[(0..1, "B (unsaved)".into())], None);
    // The unsaved edit isn't on disk yet, so git doesn't list B: the
    // commit saves first. Tick B, untick A.
    h.commit_tool();
    h.ws().commit.ticked.clear();
    h.ws().commit.ticked.insert(dir.join("b.txt"));
    h.type_text("Change B");
    assert_eq!(
        h.ws().commit.message,
        "Change B",
        "⌘K put the cursor in the message"
    );
    h.click("Commit");
    let toast = h.wait_notice();
    assert!(!toast.error, "{toast:?}");
    assert_eq!(
        h.git_out(&["show", "--name-only", "--format=", "HEAD"]),
        "b.txt"
    );
    assert_eq!(h.git_out(&["show", "HEAD:b.txt"]), "B (unsaved)");
    assert_eq!(
        h.git_out(&["diff", "--cached", "--name-only"]),
        "a.txt",
        "A still staged"
    );
    assert_eq!(
        h.git_out(&["ls-files", "--others", "--exclude-standard"]),
        "c.txt",
        "C still untracked"
    );
    assert!(
        h.ws().commit.message.is_empty(),
        "message cleared after committing"
    );
}

#[test]
fn a_failed_commit_keeps_the_message_and_doesnt_push() {
    let (mut h, remote, _clone, _other) = commit_project("commit-hook");
    let dir = h.dir.clone();
    let hook = dir.join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\necho 'no commits today' >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(dir.join("b.txt"), "b changed\n").unwrap();
    h.commit_tool();
    h.type_text("Try");
    let remote_head = |r: &std::path::Path| {
        let out = std::process::Command::new("git")
            .args(["--git-dir", r.to_str().unwrap(), "rev-parse", "main"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let before = remote_head(remote.path());
    h.click("Commit and Push");
    let toast = h.wait_notice();
    assert!(toast.error);
    assert!(toast.body.contains("no commits today"), "{}", toast.body);
    assert_eq!(h.ws().commit.message, "Try", "kept for another go");
    assert!(
        h.ws().commit.ticked.contains(&dir.join("b.txt")),
        "ticks kept"
    );
    assert_eq!(remote_head(remote.path()), before, "nothing pushed");
}

#[test]
fn push_offers_an_upstream_and_never_forces_a_rejected_push() {
    let (mut h, _remote, clone, _other) = commit_project("push-dialog");
    let dir = h.dir.clone();
    let g = |d: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(d, args);
    // A new branch with one commit: the dialog offers to set its upstream.
    g(&dir, &["switch", "-q", "-c", "feat"]);
    fs::write(dir.join("b.txt"), "feature\n").unwrap();
    g(&dir, &["commit", "-qam", "Feature"]);
    h.menu(Cmd::Push);
    h.until("outgoing commits", |h| {
        h.ws()
            .commit
            .push
            .as_ref()
            .is_some_and(|d| matches!(d.outgoing, crate::panels::diff::Load::Ready(_)))
    });
    h.settle();
    assert_eq!(
        h.ws().commit.push.as_ref().unwrap().set_upstream,
        Some(true)
    );
    h.click("Push");
    let toast = h.wait_notice();
    assert_eq!(toast.title, "Pushed feat", "{toast:?}");
    assert!(
        h.git_out(&["rev-parse", "--abbrev-ref", "feat@{upstream}"])
            .ends_with("origin/feat")
    );
    // Someone else pushes to main first: with syncing turned off, our push
    // is rejected and shown.
    h.app.settings.git.update_on_rejected_push = false;
    h.frame(vec![]);
    g(&dir, &["switch", "-q", "main"]);
    fs::write(clone.join("theirs.txt"), "t\n").unwrap();
    g(&clone, &["add", "."]);
    g(&clone, &["commit", "-qm", "Theirs"]);
    g(&clone, &["push", "-q"]);
    fs::write(dir.join("a.txt"), "mine\n").unwrap();
    g(&dir, &["commit", "-qam", "Mine"]);
    h.ws().notices.said.clear();
    h.ws()
        .git
        .run(crate::git::Action::PushWith {
            branch: "main".into(),
            force_with_lease: false,
            set_upstream: false,
        })
        .unwrap();
    let toast = h.wait_notice();
    assert!(toast.error);
    assert!(toast.body.contains("rejected"), "{}", toast.body);
    assert_eq!(
        h.git_out(&["log", "-1", "--format=%s", "origin/main"]),
        "first",
        "not forced"
    );
}

#[test]
fn a_push_behind_the_remote_updates_and_pushes_again() {
    let (mut h, _remote, clone, _other) = commit_project("push-sync");
    let dir = h.dir.clone();
    let g = |d: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(d, args);
    let theirs = |name: &str| {
        g(&clone, &["pull", "-q"]);
        fs::write(clone.join(name), "t\n").unwrap();
        g(&clone, &["add", "."]);
        g(&clone, &["commit", "-qm", name]);
        g(&clone, &["push", "-q"]);
    };
    assert!(h.app.settings.git.update_on_rejected_push, "on by default");
    h.frame(vec![]);
    // A plain push.
    theirs("one.txt");
    fs::write(dir.join("a.txt"), "mine\n").unwrap();
    g(&dir, &["commit", "-qam", "Mine"]);
    h.ws()
        .git
        .run(crate::git::Action::PushWith {
            branch: "main".into(),
            force_with_lease: false,
            set_upstream: false,
        })
        .unwrap();
    let toast = h.wait_notice();
    assert_eq!(toast.title, "Updated and pushed main", "{toast:?}");
    // Commit and Push.
    theirs("two.txt");
    fs::write(dir.join("a.txt"), "mine again\n").unwrap();
    h.ws().notices.said.clear();
    h.ws()
        .git
        .run(crate::git::Action::Commit {
            message: "Mine again".into(),
            paths: vec![dir.join("a.txt")],
            amend: false,
            push: true,
        })
        .unwrap();
    let toast = h.wait_notice();
    assert_eq!(toast.title, "Committed, updated and pushed", "{toast:?}");
    // Merged (the default), so the merge commit is on top.
    assert!(
        h.git_out(&["log", "--format=%s", "origin/main"])
            .contains("Mine again")
    );
}

#[test]
fn update_project_pulls_and_keeps_local_edits() {
    let (mut h, _remote, clone, _other) = commit_project("update-project");
    let dir = h.dir.clone();
    let g = |d: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(d, args);
    fs::write(clone.join("theirs.txt"), "t\n").unwrap();
    g(&clone, &["add", "."]);
    g(&clone, &["commit", "-qm", "Theirs"]);
    g(&clone, &["push", "-q"]);
    // An edit in the editor (unsaved: Update saves it first).
    h.ws().editor.open(&dir.join("a.txt"));
    h.frame(vec![]);
    h.doc_named("a.txt")
        .replace_ranges(&[(0..1, "A local".into())], None);
    h.app.settings.git.rebase_on_update = true;
    h.menu(Cmd::UpdateProject);
    let toast = h.wait_notice();
    assert!(!toast.error, "{toast:?}");
    assert!(dir.join("theirs.txt").exists());
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "A local\n");
    assert_eq!(h.git_out(&["stash", "list"]), "", "stash popped");
}

// ---- Sync (#144) -----------------------------------------------------------------

/// The round trip `make commit` breaks on: the branches have diverged and
/// there's an unsaved edit. One Sync commits it, brings in their commit
/// and pushes, leaving the file that wasn't ticked alone.
#[test]
fn sync_commits_updates_and_pushes_a_diverged_branch() {
    let (mut h, remote, clone, _other) = commit_project("sync-144");
    let dir = h.dir.clone();
    let g = |d: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(d, args);
    fs::write(clone.join("theirs.txt"), "t\n").unwrap();
    g(&clone, &["add", "."]);
    g(&clone, &["commit", "-qm", "Theirs"]);
    g(&clone, &["push", "-q"]);
    fs::write(dir.join("b.txt"), "b not ticked\n").unwrap();
    h.ws().editor.open(&dir.join("a.txt"));
    h.frame(vec![]);
    h.doc_named("a.txt")
        .replace_ranges(&[(0..1, "A mine".into())], None);
    h.commit_tool();
    h.ws().commit.ticked.remove(&dir.join("b.txt"));
    h.ws().commit.message = "Mine".into();
    h.click("Sync (⌥⌘K): commit what's ticked, update and push");
    let toast = h.wait_notice();
    assert!(!toast.error, "{toast:?}");
    assert_eq!(toast.title, "Synced: committed, updated and pushed");
    let pushed = h.git_out(&[
        "--git-dir",
        remote.path().to_str().unwrap(),
        "log",
        "--format=%s",
        "main",
    ]);
    assert!(
        pushed.contains("Mine") && pushed.contains("Theirs"),
        "{pushed}"
    );
    assert!(dir.join("theirs.txt").exists());
    assert_eq!(
        h.git_out(&["show", "HEAD:a.txt"]).lines().next(),
        Some("A mine")
    );
    assert_eq!(
        fs::read_to_string(dir.join("b.txt")).unwrap(),
        "b not ticked\n"
    );
    assert!(h.ws().commit.message.is_empty(), "message used");
}

/// With nothing ticked, Sync only updates and pushes; ticked changes with
/// no message ask for one, and nothing runs.
#[test]
fn sync_asks_for_a_message_only_when_something_is_ticked() {
    let (mut h, remote, _clone, _other) = commit_project("sync-144-message");
    let dir = h.dir.clone();
    fs::write(dir.join("a.txt"), "a changed\n").unwrap();
    h.commit_tool();
    h.menu(Cmd::Sync);
    let toast = h.last_notice().unwrap();
    assert!(toast.error && toast.title == "Can't sync yet", "{toast:?}");
    assert!(h.ws().git.busy().is_none(), "nothing ran");
    // A commit made elsewhere, with nothing ticked: just pushed.
    crate::git::tests::git_isolated(&dir, &["commit", "-qam", "Outside"]);
    h.ws().git.load_status();
    h.until("no changes", |h| {
        h.ws().git.changes().is_some_and(|c| c.is_empty())
    });
    h.ws().notices.said.clear();
    h.menu(Cmd::Sync);
    let toast = h.wait_notice();
    assert_eq!(toast.title, "Synced: updated and pushed", "{toast:?}");
    let pushed = h.git_out(&[
        "--git-dir",
        remote.path().to_str().unwrap(),
        "log",
        "--format=%s",
        "main",
    ]);
    assert!(pushed.contains("Outside"), "{pushed}");
}

// ---- stashes (#65) --------------------------------------------------------------

impl Harness {
    pub(super) fn stash_tab(&mut self) {
        self.menu(Cmd::ToggleCommit);
        self.settle();
        self.click("Stash");
        self.settle();
    }

    /// Type into the message and tick nothing else, then Stash Changes.
    pub(super) fn stash(&mut self, message: &str) {
        self.until("something to stash", |h| {
            h.enabled("Stash Changes") == Some(true)
        });
        self.ws().commit.stash.message = message.into();
        self.settle();
        self.click("Stash Changes");
        // Reads no longer wait behind the action (#160): the list can show
        // it before the outcome is handled.
        self.until("the stash", |h| {
            h.has_button(message) && h.ws().git.busy().is_none()
        });
        self.settle();
    }
}

#[test]
fn stashing_saves_first_lists_it_and_brings_it_back() {
    let (mut h, _remote, _clone, _other) = commit_project("stash");
    let dir = h.dir.clone();
    fs::write(dir.join("new.txt"), "new\n").unwrap();
    h.ws().editor.open(&dir.join("a.txt"));
    h.settle();
    let i = h.ws().editor.active;
    h.ws().editor.docs[i].replace_ranges(&[(0..1, "unsaved".to_owned())], None);
    h.stash_tab();
    h.until("the list", |h| h.has_text("Nothing stashed"));
    h.until("the unsaved file", |h| h.has_text("Saved first: a.txt"));
    h.ws().commit.stash.untracked = true;
    h.stash("half done");
    let read = |f: &str| fs::read_to_string(dir.join(f)).unwrap();
    assert_eq!(read("a.txt"), "a\n");
    assert_eq!(h.doc_text(), "a\n", "and in its tab");
    assert!(!dir.join("new.txt").exists());
    assert_eq!(h.ws().commit.stash.message, "", "ready for the next");
    // Its files, and a file's diff.
    h.click("half done");
    h.until("its files", |h| {
        h.has_button("M  a.txt") && h.has_button("?  new.txt")
    });
    for (file, label) in [("a.txt", "M  a.txt"), ("new.txt", "?  new.txt")] {
        h.click(label);
        h.until("the diff", |h| {
            let i = h.ws().editor.active;
            let doc = &h.ws().editor.docs[i];
            doc.title().contains(file) && doc.diff().is_some_and(|d| d.change_count() == 1)
        });
    }
    h.click("Pop");
    h.until("it's back", |h| h.has_text("Nothing stashed"));
    assert_eq!(
        (read("a.txt"), read("new.txt")),
        ("unsaved\n".into(), "new\n".into())
    );
    assert_eq!(h.git_out(&["stash", "list"]), "");
}

#[test]
fn dropping_a_stash_asks_first() {
    let (mut h, _remote, _clone, _other) = commit_project("stash-drop");
    fs::write(h.dir.join("a.txt"), "edited\n").unwrap();
    h.stash_tab();
    h.stash("mine");
    h.click("mine");
    h.settle();
    h.click("Drop…");
    h.settle();
    h.settle();
    h.click("Cancel");
    h.settle();
    assert_ne!(h.git_out(&["stash", "list"]), "");
    h.click("Drop…");
    h.settle();
    h.settle();
    h.click("Drop Stash");
    h.until("it's gone", |h| h.has_text("Nothing stashed"));
    assert_eq!(h.git_out(&["stash", "list"]), "");
}

#[test]
fn a_stash_that_conflicts_goes_to_the_resolver_and_is_kept() {
    let (mut h, _remote, _clone, _other) = commit_project("stash-conflict");
    let dir = h.dir.clone();
    fs::write(dir.join("a.txt"), "stashed\n").unwrap();
    h.stash_tab();
    h.stash("clash");
    fs::write(dir.join("a.txt"), "committed\n").unwrap();
    crate::git::tests::git_isolated(&dir, &["commit", "-qam", "second"]);
    h.click("clash");
    h.settle();
    h.ws().notices.said.clear();
    h.click("Apply");
    let toast = h.wait_notice();
    assert!(toast.error && toast.body.contains("a.txt"), "{toast:?}");
    h.until("the conflicts", |h| h.has_button("Resolve…"));
    h.click("Resolve…");
    h.settle();
    assert_eq!(
        h.ws().merge.as_ref().unwrap().sides.theirs,
        "Stashed changes"
    );
    assert!(h.git_out(&["stash", "list"]).contains("clash"));
}

#[test]
fn applying_never_overwrites_an_edited_tab() {
    let (mut h, _remote, _clone, _other) = commit_project("stash-edited");
    let a = h.dir.join("a.txt");
    fs::write(&a, "stashed\n").unwrap();
    h.stash_tab();
    h.stash("older");
    h.ws().editor.open(&a);
    h.settle();
    let i = h.ws().editor.active;
    h.ws().editor.docs[i].replace_ranges(&[(0..1, "typed".to_owned())], None);
    // This line moves the list down.
    h.until("the edited file", |h| h.has_text("Saved first: a.txt"));
    h.settle();
    h.click("older");
    h.settle();
    h.ws().notices.said.clear();
    h.click("Pop");
    let toast = h.wait_notice();
    assert!(toast.error && toast.body.contains("a.txt"), "{toast:?}");
    assert_eq!(h.doc_text(), "typed\n");
    assert!(h.git_out(&["stash", "list"]).contains("older"));
}

// ---- log, conflicts and worktrees (#17) ----------------------------------------

/// A repository where main and feat both change the same two lines (far
/// enough apart to be two hunks).
pub(super) fn conflict_project(name: &str) -> Harness {
    let g = |dir: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(dir, args);
    let body = |tag: &str| {
        format!(
            "package main\n\n// {tag}\n\nfunc main() {{}}\n\n// a\n// b\n// c\n// d\n\n// end {tag}\n"
        )
    };
    let mut h = Harness::with_files(name, &[("main.go", &body("base"))]);
    let dir = h.dir.clone();
    g(&dir, &["init", "-q", "-b", "main"]);
    g(&dir, &["add", "."]);
    g(&dir, &["commit", "-qm", "base"]);
    g(&dir, &["switch", "-q", "-c", "feat"]);
    fs::write(dir.join("main.go"), body("feat")).unwrap();
    g(&dir, &["commit", "-qam", "Feature edit"]);
    g(&dir, &["switch", "-q", "main"]);
    fs::write(dir.join("main.go"), body("main")).unwrap();
    g(&dir, &["commit", "-qam", "Main edit"]);
    h.app.reopen(&h.ctx.clone(), dir.clone());
    h.frame(vec![]);
    h.until("the repository", |h| h.ws().git.branch().is_some());
    h
}

#[test]
fn the_log_shows_merges_filters_details_and_diffs() {
    let mut h = conflict_project("log-tool");
    let dir = h.dir.clone();
    // Resolve the conflict outside to get a merge commit in the history.
    let _ = std::process::Command::new("git")
        .args(["-C", dir.to_str().unwrap()])
        // Without a name and email (CI has none), git won't start a merge.
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["merge", "-q", "feat"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output();
    fs::write(dir.join("main.go"), "package main\n").unwrap();
    crate::git::tests::git_isolated(&dir, &["commit", "-qam", "Merge feat"]);
    h.menu(Cmd::ToggleGit);
    h.until("the log", |h| {
        h.ws().git_tool.commits().is_some_and(|c| c.len() == 4)
    });
    let commits = h.ws().git_tool.commits().unwrap();
    assert_eq!(commits[0].subject, "Merge feat");
    assert_eq!(commits[0].parents.len(), 2, "both parents");
    // Filters combine, then clear.
    h.ws().git_tool.filter.branch = Some("feat".into());
    h.ws().git_tool.filter.text = "feature".into();
    h.frame(vec![]);
    h.until("the filtered log", |h| {
        h.ws()
            .git_tool
            .commits()
            .is_some_and(|c| c.len() == 1 && c[0].subject == "Feature edit")
    });
    h.settle();
    h.click("Clear");
    h.until("everything again", |h| {
        h.ws().git_tool.commits().is_some_and(|c| c.len() == 4)
    });
    // Select a commit: its details and files; a file opens the diff.
    h.settle();
    h.click("Main edit");
    h.until("details", |h| h.has_label_text("M  main.go"));
    h.click("M  main.go");
    // The diff loads from git in the background (#46: asserting at once
    // failed under load).
    h.until("the diff viewer", |h| {
        h.ws().editor.docs.iter().any(|d| d.is_diff())
    });
}

#[test]
fn editor_zoom_shortcuts_only_change_editor_size() {
    let mut h = Harness::new("editor-zoom");
    let theme = h.app.settings.theme_mut();
    theme.ui_font_size = 16.0;
    theme.panel_font_size = 12.0;
    theme.editor_font_size = 16.0;
    theme.terminal_font_size = 18.0;
    h.frame(vec![]);
    for (key, expected) in [(Key::Plus, 17.0), (Key::Equals, 18.0), (Key::Minus, 17.0)] {
        h.shortcut(key);
        h.frame(vec![]);
        let theme = h.app.settings.theme();
        assert_eq!(theme.editor_font_size, expected);
        assert_eq!(theme.ui_font_size, 16.0);
        assert_eq!(theme.panel_font_size, 12.0);
        assert_eq!(theme.terminal_font_size, 18.0);
        assert_eq!(h.ctx.zoom_factor(), 1.0);
    }
    h.menu(Cmd::ActualSize);
    assert_eq!(
        h.app.settings.theme().editor_font_size,
        crate::settings::Theme::default().editor_font_size
    );
}

#[test]
fn panel_font_size_is_shared_by_project_structure_and_git() {
    let mut h = conflict_project("panel-font-size");
    fs::write(h.dir.join("panel-size-only.txt"), "").unwrap();
    h.ws().file_tree.refresh();
    h.ws().layout.side = Some(SideTool::Project);
    h.app.settings.theme_mut().ui_font_size = 18.0;
    h.app.settings.theme_mut().editor_font_size = 22.0;
    h.menu(Cmd::ToggleGit);
    h.until("the Git log", |h| h.has_button("Main edit"));

    // Inspect the real painted text, not just the settings model. A row
    // can easily ignore its shiny new setting by using a hard-coded font.
    let painted_size = |h: &mut Harness, text: &str| {
        h.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1200., 800.))),
            time: Some(h.time),
            ..Default::default()
        };
        let out = h.ctx.run_ui(input, |ui| h.app.frame(ui));
        let size = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.job.text == text => {
                Some(t.galley.job.sections[0].format.font_id.size)
            }
            _ => None,
        });
        out.drop_without_applying_deltas();
        size.unwrap_or_else(|| panic!("No painted text named {text}"))
    };

    for size in [13.0, 17.0] {
        h.app.settings.theme_mut().panel_font_size = size;
        h.frame(vec![]);
        h.ws().layout.side = Some(SideTool::Project);
        assert_eq!(painted_size(&mut h, "panel-size-only.txt"), size);
        assert_eq!(painted_size(&mut h, "Main edit"), size);
        h.ws().layout.side = Some(SideTool::Structure);
        let entry = crate::outline::outline(crate::highlight::Lang::Go, &h.doc_text())
            .into_iter()
            .find(|entry| entry.what == "function")
            .unwrap();
        assert_eq!(painted_size(&mut h, &entry.name), size);
        let style = h.ctx.global_style();
        assert_eq!(egui::TextStyle::Body.resolve(&style).size, 18.0);
        assert_eq!(egui::TextStyle::Monospace.resolve(&style).size, 22.0);
    }
}

#[test]
fn the_log_stays_on_screen_while_it_reloads() {
    let mut h = conflict_project("log-reload");
    h.menu(Cmd::ToggleGit);
    h.until("the log", |h| {
        h.has_button("Main edit") && h.ws().git_tool.commits().is_some()
    });
    h.click("Main edit");
    h.until("details", |h| h.has_label_text("M  main.go"));
    // Any reason to load again: a filter, or HEAD moving (#46).
    h.ws().git_tool.filter.text = "edit".into();
    let start = std::time::Instant::now();
    loop {
        h.frame(vec![]);
        assert!(h.has_button("Main edit"), "the rows stay");
        assert!(h.has_label_text("M  main.go"), "the details stay");
        if h.ws().git_tool.commits().is_some_and(|c| c.len() == 2) {
            break;
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
    }
}

#[test]
fn a_merge_conflict_is_resolved_in_the_three_pane_tool_and_continued() {
    let mut h = conflict_project("merge-tool");
    let dir = h.dir.clone();
    let file = dir.join("main.go");
    h.ws()
        .git
        .run(crate::git::Action::Merge("feat".into()))
        .unwrap();
    let toast = h.wait_notice();
    assert!(toast.error, "the merge stopped with conflicts: {toast:?}");
    h.frame(vec![]);
    assert_eq!(
        h.ws().layout.side,
        Some(SideTool::Commit),
        "conflicts shown"
    );
    assert_eq!(
        h.ws().git.operation(),
        Some(crate::git::conflict::Operation::Merge)
    );
    // Closing the resolver changes nothing.
    h.ws().open_merge(&file);
    let m = h.ws().merge.as_ref().unwrap();
    assert_eq!(m.sides.ours, "Yours (main)");
    assert_eq!(m.sides.theirs, "Theirs (feat)");
    assert_eq!(m.results.len(), 2);
    h.settle();
    h.settle();
    h.click("Cancel");
    assert!(h.ws().merge.is_none());
    assert!(
        fs::read_to_string(&file).unwrap().contains("<<<<<<<"),
        "still in conflict"
    );
    let ctx = h.ctx.clone();
    let _ = ctx;
    // Take theirs for one hunk and yours for the other, edit, apply.
    h.ws().open_merge(&file);
    let m = h.ws().merge.as_mut().unwrap();
    m.take(0, true, false);
    m.take(1, false, true);
    m.results[1] = Some("// end main, edited by hand\n".into());
    h.settle();
    h.settle();
    // Cleared first: on a fast machine git is done within the click.
    h.ws().notices.said.clear();
    h.click("Apply");
    let toast = h.wait_notice();
    assert_eq!(toast.title, "Marked as resolved", "{toast:?}");
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("// feat\n") && text.contains("edited by hand") && !text.contains("<<<<"),
        "{text}"
    );
    assert!(
        h.git_out(&["diff", "--name-only", "--diff-filter=U"])
            .is_empty(),
        "git agrees"
    );
    // Nothing in conflict: Continue makes the merge commit.
    h.ws().notices.said.clear();
    h.ws().git.run(crate::git::Action::Continue).unwrap();
    let toast = h.wait_notice();
    assert!(!toast.error, "{toast:?}");
    assert_eq!(h.ws().git.operation(), None);
    assert_eq!(
        h.git_out(&["log", "-1", "--format=%P"])
            .split_whitespace()
            .count(),
        2
    );
}

#[test]
fn the_branch_popups_git_actions_do_what_the_git_menu_does() {
    let mut h = branch_project("br-actions");
    h.until("the branch", |h| h.ws().git.branch().is_some());
    for keyboard in [false, true] {
        let pick = |h: &mut Harness, label: &str| {
            h.ws().notices.said.clear();
            h.ws().layout.side = None;
            h.ws().layout.bottom = None;
            h.app.handle(&h.ctx.clone(), Action::Branches(None));
            h.until("the branch list", |h| h.ws().git.branches().is_some());
            h.settle();
            if keyboard {
                h.type_text(label.trim_end_matches('…'));
                h.key_with(Key::Enter, Modifiers::NONE);
            } else {
                h.click(label);
            }
            h.frame(vec![]);
            assert_eq!(h.ws().editor.error.take(), None, "{label}");
            assert!(!h.ws().branch_popup.open, "{label} closes the popup");
        };
        pick(&mut h, "Commit…");
        assert_eq!(h.ws().layout.side, Some(SideTool::Commit));
        pick(&mut h, "Push…");
        assert!(h.ws().commit.push.take().is_some(), "the Push dialog");
        pick(&mut h, "New Worktree…");
        assert_eq!(h.ws().layout.bottom, Some(BottomTool::Git));
        assert!(h.ws().git_tool.add.take().is_some(), "asks for a name");
        pick(&mut h, "Update Project…");
        // There's nowhere to update from here; that it tried is enough.
        let toast = h.wait_notice();
        assert!(toast.title.starts_with("Updating the project"), "{toast:?}");
    }
}

#[test]
fn the_index_item_counts_without_saying_when_it_scanned() {
    let mut h = Harness::new("index-item");
    h.until("the index", |h| h.ws().index.shared.read().unwrap().ready);
    let tip = crate::panels::status_bar::index_item(&h.ws().index).tip;
    assert!(tip.ends_with("Templates: 0"), "{tip}");
}

// ---- Git in the Project menu (#66) ---------------------------------------

impl Harness {
    /// Project › `name` › Git › `item`.
    pub(super) fn tree_git(&mut self, name: &str, item: &str) {
        self.tree_menu(name);
        self.git_submenu();
        self.settle();
        self.until("the menu to know", |h| h.enabled(item).is_some());
        self.click(item);
        self.settle();
    }

    /// Open the Project menu's Git submenu (the Git tool's tab has the same
    /// name, so find the one under Delete Permanently…).
    pub(super) fn git_submenu(&mut self) {
        let above = self.button("Delete Permanently…").expect("the menu");
        let bounds = |n: &accesskit::Node| n.bounds().unwrap();
        let find = |id| &self.nodes.iter().find(|(n, _)| *n == id).unwrap().1;
        let above = bounds(find(above));
        let pos = self
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == accesskit::Role::Button)
            .filter(|(_, n)| {
                n.label()
                    .or(n.value())
                    .is_some_and(|l| l.starts_with("Git"))
            })
            .map(|(_, n)| bounds(n))
            .find(|b| (b.x0 - above.x0).abs() < 2.0 && (b.y0 - above.y1).abs() < 30.0)
            .map(|b| pos2(b.x0 as f32 + 20.0, ((b.y0 + b.y1) / 2.0) as f32))
            .expect("Git in the menu");
        self.mouse(pos, egui::PointerButton::Primary, 1);
        self.settle();
    }

    pub(super) fn enabled(&self, label: &str) -> Option<bool> {
        let id = self.button(label)?;
        let (_, node) = self.nodes.iter().find(|(n, _)| *n == id)?;
        Some(!node.is_disabled())
    }
}

#[test]
fn rolling_back_a_file_asks_then_can_be_undone_in_its_tab() {
    let mut h = repo_project("tree-rollback");
    let main = h.dir.join("main.go");
    h.edit("\"one\"", "\"ONE\"");
    h.ws().editor.save_active();
    h.edit("\"three\"", "\"THREE\"");
    let unsaved = h.doc_text();
    let on_disk = h.file();
    h.tree_menu("main.go");
    h.git_submenu();
    h.until("Rollback to be offered", |h| {
        h.enabled("Rollback Changes…") == Some(true)
    });
    h.click("Rollback Changes…");
    h.until("the question", |h| h.has_button("Rollback"));
    assert!(
        h.ws()
            .rollback
            .as_ref()
            .unwrap()
            .names()
            .contains(&"main.go".to_owned())
    );
    // Cancel changes nothing.
    h.click("Cancel");
    assert!(h.ws().rollback.is_none());
    assert_eq!((h.file(), h.doc_text()), (on_disk, unsaved.clone()));
    h.tree_git("main.go", "Rollback Changes…");
    h.until("the question", |h| h.has_button("Rollback"));
    h.click("Rollback");
    // git restore removes the file and writes it again: missing for a
    // moment is "not yet", not a failure (#84).
    h.until("the rollback", |h| {
        fs::read_to_string(h.dir.join("main.go")).is_ok_and(|t| t == COMMITTED)
            && h.doc_text() == COMMITTED
    });
    h.until("a toast", |h| !h.ws().notices.said.is_empty());
    assert_eq!(h.ws().notices.said[0].title, "Rolled back main.go");
    assert!(!h.ws().editor.doc_at(&main).unwrap().is_dirty());
    // One undo brings everything back, unsaved edits too.
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.shortcut(Key::Z);
    assert_eq!(h.doc_text(), unsaved);
}

#[test]
fn a_clean_tab_can_undo_a_rollback_even_if_the_disk_is_checked_first() {
    let mut h = repo_project("tree-rollback-clean");
    h.edit("\"one\"", "\"ONE\"");
    h.ws().editor.save_active();
    let saved = h.doc_text();
    h.tree_menu("main.go");
    h.git_submenu();
    h.until("Rollback to be offered", |h| {
        h.enabled("Rollback Changes…") == Some(true)
    });
    h.click("Rollback Changes…");
    h.until("the question", |h| h.has_button("Rollback"));
    h.click("Rollback");
    // Git finishes between two frames, and the next one checks the disk.
    let start = std::time::Instant::now();
    while h.ws().git.busy().is_some() {
        assert!(start.elapsed().as_secs() < 30);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.ws().last_disk_check = -100.0;
    h.settle();
    h.until("the rollback", |h| h.doc_text() == COMMITTED);
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.shortcut(Key::Z);
    assert_eq!(h.doc_text(), saved);
}

#[test]
fn rollback_is_greyed_out_where_there_is_nothing_to_roll_back() {
    let mut h = repo_project("tree-rollback-none");
    let dir = h.dir.clone();
    fs::write(dir.join(".gitignore"), "ignored.txt\n").unwrap();
    fs::write(dir.join("ignored.txt"), "x\n").unwrap();
    fs::write(dir.join("new.go"), "package main\n").unwrap();
    h.ws().file_tree.refresh();
    let why = |h: &mut Harness, name: &str| {
        h.tree_menu(name);
        h.git_submenu();
        let path = dir.join(name);
        let blocked = |h: &mut Harness| h.ws().file_tree.rollback_blocked(&path, false);
        h.until("an answer", |h| blocked(h) != Some(file_tree::CHECKING));
        h.settle();
        assert_eq!(h.enabled("Rollback Changes…"), Some(false), "{name}");
        let why = blocked(h).unwrap();
        h.key(Key::Escape);
        h.key(Key::Escape);
        h.settle();
        why
    };
    assert!(why(&mut h, "new.go").contains("isn’t in Git"));
    assert!(why(&mut h, "ignored.txt").contains("isn’t in Git"));
    assert!(why(&mut h, "main.go").contains("No changes"));
}

#[test]
fn show_history_filters_the_log_to_the_file() {
    let mut h = repo_project("tree-history");
    let dir = h.dir.clone();
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/b.go"), "package sub\n").unwrap();
    crate::git::tests::git_isolated(&dir, &["add", "."]);
    crate::git::tests::git_isolated(&dir, &["commit", "-qm", "second"]);
    h.ws().file_tree.refresh();
    h.ws().git_tool.filter.author = "Someone".into();
    let subjects = |h: &mut Harness| -> Vec<String> {
        h.until("the log", |h| h.ws().git_tool.commits().is_some());
        let commits = h.ws().git_tool.commits().unwrap();
        commits.into_iter().map(|c| c.subject).collect()
    };
    h.tree_git("sub", "Show History");
    assert!(h.ws().layout.shows(BottomTool::Git));
    assert_eq!(h.ws().git_tool.filter.path, "sub");
    assert_eq!(subjects(&mut h), ["second"]);
    h.tree_git("main.go", "Show History");
    assert_eq!(h.ws().git_tool.filter.path, "main.go");
    assert_eq!(subjects(&mut h), ["first"]);
}

#[test]
fn recent_files_go_back_to_the_previous_one() {
    let files = [("a.go", "package a\n"), ("sub/b.go", "package b\n")];
    let mut h = Harness::with_files("recent-files", &files);
    let show = |h: &mut Harness, name: &str| {
        let path = h.dir.join(name);
        h.ws().editor.open(&path);
        h.settle();
    };
    show(&mut h, "a.go");
    show(&mut h, "sub/b.go");
    // ⌘E, Enter: there and back.
    for want in ["a.go", "b.go", "a.go"] {
        h.shortcut(Key::E);
        h.settle();
        assert!(h.app.win.palette.open);
        h.key_with(Key::Enter, Modifiers::NONE);
        h.settle();
        assert_eq!(h.shown_file(), want);
        assert!(!h.app.win.palette.open);
    }
    // The editor has the keyboard again.
    h.type_text("x");
    assert!(h.doc_text().contains('x'));
    // Not the one showing; typing filters.
    h.shortcut(Key::E);
    h.settle();
    assert!(h.has_button("sub/b.go") && h.has_button("main.go"));
    let rows = h.app.win.palette.selected;
    assert_eq!(rows, 0);
    h.type_text("main");
    h.settle();
    assert!(!h.has_button("sub/b.go"));
    h.key_with(Key::Enter, Modifiers::NONE);
    h.settle();
    assert_eq!(h.shown_file(), "main.go");
    // A closed file can be opened again, and it's all there next time.
    h.ws().editor.docs.clear();
    h.settle();
    let dir = h.dir.clone();
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    h.frame(vec![]);
    h.app.reopen(&h.ctx.clone(), dir);
    h.settle();
    h.menu(Cmd::RecentFiles);
    h.settle();
    h.key_with(Key::Enter, Modifiers::NONE);
    h.settle();
    assert_eq!(h.shown_file(), "main.go");
}

#[test]
fn recent_files_start_with_the_tabs_a_project_had() {
    let mut h = Harness::with_files("recent-first", &[("a.go", "package a\n")]);
    let dir = h.dir.clone();
    h.ws().editor.open(&dir.join("a.go"));
    h.wait(2.0);
    fs::remove_file(dir.join(".acky/cache/recent.toml")).unwrap();
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    h.frame(vec![]);
    h.app.reopen(&h.ctx.clone(), dir);
    h.settle();
    assert_eq!(h.shown_file(), "a.go");
    h.menu(Cmd::RecentFiles);
    h.settle();
    h.key_with(Key::Enter, Modifiers::NONE);
    h.settle();
    assert_eq!(h.shown_file(), "main.go");
}

#[test]
fn recent_files_says_when_there_are_none() {
    let mut h = Harness::new("recent-none");
    h.settle();
    h.menu(Cmd::RecentFiles);
    h.settle();
    assert!(h.has_button("No other files opened in this project yet"));
    h.key_with(Key::Enter, Modifiers::NONE);
    assert!(h.app.win.palette.open, "nothing to pick");
}

#[test]
fn the_edit_menus_line_commands_change_the_file() {
    let mut h = go_project("line-commands");
    h.doc_named("main.go").go_to_line(7);
    let before = h.doc_text();
    let line = |h: &mut Harness| h.doc_text().lines().nth(7).unwrap().to_owned();
    assert_eq!(line(&mut h), "\t\ttotal += i");
    h.press(Key::Slash, Modifiers::COMMAND);
    assert_eq!(line(&mut h), "\t\t// total += i");
    h.press(Key::Slash, Modifiers::COMMAND);
    assert_eq!(h.doc_text(), before);
    h.menu(Cmd::Indent);
    assert_eq!(line(&mut h), "\t\t\ttotal += i");
    h.menu(Cmd::Outdent);
    assert_eq!(h.doc_text(), before);
    h.menu(Cmd::DuplicateLine);
    let copied = before.replace("\t\ttotal += i\n", "\t\ttotal += i\n\t\ttotal += i\n");
    assert_eq!(h.doc_text(), copied);
    assert!(h.ws().editor.any_dirty());
    // The editor has the keyboard, and one undo takes the copy away.
    h.shortcut(Key::Z);
    assert_eq!(h.doc_text(), before);
    // Files that can't be written are left alone.
    let path = h.dir.join("main.go");
    let mut locked = fs::metadata(&path).unwrap().permissions();
    locked.set_readonly(true);
    fs::set_permissions(&path, locked).unwrap();
    h.wait(3.0);
    h.press(Key::D, Modifiers::COMMAND);
    assert_eq!(h.doc_text(), before);
}

#[test]
fn plugins_on_the_welcome_screen_opens_the_plugin_editor() {
    let mut h = Harness::new("welcome-plugins");
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    h.frame(vec![]);
    h.click("Plugins");
    h.settle();
    assert!(h.app.settings_ui.open);
    assert!(h.has_label_text("Yours"), "in Settings");
    assert!(
        h.has_button("\u{e278} Clone Repository"),
        "the projects page stays"
    );
}

/// Text in the app that promised something "with #17" outlived #17.
#[test]
fn nothing_in_the_app_says_what_a_ticket_will_bring() {
    fn check(dir: &std::path::Path, found: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                check(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with(file!()) {
                let text = fs::read_to_string(&path).unwrap().to_lowercase();
                for (i, line) in text.lines().enumerate() {
                    if line.contains("arrives with") || line.contains("arrive with") {
                        found.push(format!("{}:{}: {}", path.display(), i + 1, line.trim()));
                    }
                }
            }
        }
    }
    let mut found = Vec::new();
    check(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn worktrees_are_added_from_the_branch_popup_and_removed_safely() {
    let mut h = conflict_project("worktrees");
    let dir = h.dir.clone();
    // The branch popup's New Worktree… opens the prompt in the Git tool.
    h.menu(Cmd::NewWorktree);
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Git));
    h.settle();
    h.settle();
    h.type_text("wt-branch");
    h.frame(vec![]);
    let expected = crate::git::worktree::default_path(&dir, "wt-branch");
    assert_eq!(
        h.ws().git_tool.add.as_ref().unwrap().path,
        expected.display().to_string(),
        "a folder beside the project by default"
    );
    h.click("Create");
    let toast = h.wait_notice();
    assert!(!toast.error, "{toast:?}");
    h.until("the list", |h| {
        h.ws()
            .git_tool
            .worktree_list()
            .is_some_and(|l| l.len() == 2)
    });
    let list = h.ws().git_tool.worktree_list().unwrap();
    assert!(list[0].main);
    assert_eq!(list[1].branch.as_deref(), Some("wt-branch"));
    // Uncommitted work: removing asks first, and says so.
    fs::write(expected.join("wip.txt"), "w\n").unwrap();
    h.settle();
    h.click_enabled("Remove…");
    assert!(h.has_button("Remove Anyway"));
    h.click("Cancel");
    assert!(
        expected.join("wip.txt").exists(),
        "cancelling keeps everything"
    );
    h.click_enabled("Remove…");
    h.ws().notices.said.clear();
    h.click("Remove Anyway");
    let toast = h.wait_notice();
    assert_eq!(toast.title, "Worktree removed", "{toast:?}");
    h.until("the shorter list", |h| {
        h.ws()
            .git_tool
            .worktree_list()
            .is_some_and(|l| l.len() == 1)
    });
    assert!(!expected.exists());
}

impl Harness {
    /// Any node (label, button…) whose text is `text`.
    pub(super) fn node_with_text(&self, text: &str) -> Option<accesskit::NodeId> {
        self.nodes
            .iter()
            .find(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
            .map(|(id, _)| *id)
    }

    pub(super) fn has_label_text(&self, text: &str) -> bool {
        self.node_with_text(text).is_some()
    }

    pub(super) fn press_node(&mut self, node: accesskit::NodeId) {
        self.frame(vec![Event::AccessKitActionRequest(
            accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target_tree: accesskit::TreeId::ROOT,
                target_node: node,
                data: None,
            },
        )]);
        self.frame(vec![]);
    }

    /// Click the one button called `label` that isn't greyed out.
    pub(super) fn click_enabled(&mut self, label: &str) {
        let mut found = self.nodes.iter().filter(|(_, x)| {
            x.role() == accesskit::Role::Button && x.label() == Some(label) && !x.is_disabled()
        });
        let node = found.next().map(|(id, _)| *id).expect(label);
        assert!(found.next().is_none(), "more than one “{label}”");
        self.press_node(node);
    }
}

#[test]
fn suggestion_configuration_errors_go_to_activity_once_only_when_enabled() {
    let mut h = Harness::new("suggestion-toast");
    let said = |h: &mut Harness| {
        let n = h.ws().notices.said.iter();
        n.filter(|t| t.title == "Code suggestions").count()
    };
    assert_eq!(said(&mut h), 0);
    h.app.settings.suggestions.enabled = true;
    // Chat with no endpoint: something to configure.
    h.app.settings.suggestions.provider = Some(crate::settings::ProviderKind::Chat);
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(said(&mut h), 1);
    assert!(h.has_button("Hide Activity"), "Activity opens to show it");
    assert!(!h.has_text("Configure an endpoint"), "no corner pop-up");
    for _ in 0..3 {
        h.type_text(" ");
        h.frame(vec![]);
    }
    assert_eq!(said(&mut h), 1, "not again on every keystroke");
    // Switched off and on: said again.
    h.app.settings.suggestions.enabled = false;
    h.frame(vec![]);
    h.app.settings.suggestions.enabled = true;
    h.type_text(" ");
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(said(&mut h), 2);
}

// ---- the Git diff as a tab (#45, #42) --------------------------------------

/// `main.go` with 200 lines of its own, committed; then changed on disk at
/// two places far apart, one with a very long line.
pub(super) fn diff_project(name: &str) -> Harness {
    let committed: String = (1..=200).map(|i| format!("// line {i}\n")).collect();
    let mut h = Harness::with_files(name, &[("main.go", &committed)]);
    let dir = h.dir.clone();
    crate::git::tests::git_isolated(&dir, &["init", "-q", "-b", "main"]);
    crate::git::tests::git_isolated(&dir, &["add", "."]);
    crate::git::tests::git_isolated(&dir, &["commit", "-q", "-m", "first"]);
    let changed = committed
        .replace(
            "// line 20\n",
            &format!("// line 20 changed {}\n", "wide ".repeat(80)),
        )
        .replace("// line 150\n", "// line 150 changed\n");
    std::fs::write(dir.join("main.go"), changed).unwrap();
    h.app.reopen(&h.ctx.clone(), dir.clone());
    h.ws().editor.open(&dir.join("main.go"));
    h.frame(vec![]);
    h
}

impl Harness {
    pub(super) fn diff_tab(&mut self) -> Option<&crate::panels::editor::Doc> {
        self.ws().editor.docs.iter().find(|d| d.is_diff())
    }

    pub(super) fn open_diff_tab(&mut self) {
        self.app.queue(Cmd::ShowDiff);
        self.frame(vec![]);
        self.until("the diff to load", |h| {
            h.diff_tab()
                .and_then(|d| d.diff())
                .is_some_and(|v| v.change_count() > 0)
        });
    }

    /// Press F7 `times` times, so that change is on screen.
    pub(super) fn next_change(&mut self, times: usize) {
        for _ in 0..times {
            self.key_with(Key::F7, Modifiers::NONE);
            self.frame(vec![]);
        }
        self.frame(vec![]);
    }

    pub(super) fn diff_scroll(&mut self) -> (f32, f32) {
        self.diff_tab().unwrap().diff().unwrap().scrolled()
    }
}

#[test]
fn the_git_diff_opens_as_a_tab_and_closes_like_one() {
    let mut h = diff_project("diff-tab");
    h.open_diff_tab();
    // A tab beside main.go, titled with the file, and it's showing.
    assert_eq!(h.ws().editor.docs.len(), 2);
    assert_eq!(h.diff_tab().unwrap().title(), "Diff: main.go");
    {
        let ws = h.ws();
        assert!(ws.editor.docs[ws.editor.active].is_diff());
    }
    assert_eq!(h.diff_tab().unwrap().diff().unwrap().change_count(), 2);
    // It isn't a text file: no active document, so Save and friends are off.
    assert!(h.ws().editor.active_doc().is_none());
    let state = h.app.command_state(&h.ctx.clone());
    assert!(crate::commands::available(Cmd::Save, &state).is_err());
    assert!(crate::commands::available(Cmd::Find, &state).is_err());

    // Asking again for the same comparison reuses the tab.
    h.ws().editor.active = 0;
    h.app.queue(Cmd::ShowDiff);
    h.frame(vec![]);
    assert_eq!(h.ws().editor.docs.len(), 2, "no second diff tab");
    {
        let ws = h.ws();
        assert!(ws.editor.docs[ws.editor.active].is_diff());
    }

    // ⌘W closes it, leaving the file.
    h.app.queue(Cmd::CloseTab);
    h.frame(vec![]);
    assert_eq!(h.ws().editor.docs.len(), 1);
    assert!(h.ws().editor.active_doc().is_some());
}

#[test]
fn f7_and_shift_f7_step_through_the_changes() {
    let mut h = diff_project("diff-f7");
    h.open_diff_tab();
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(h.diff_scroll().1, 0.0, "starts at the top");
    h.key_with(Key::F7, Modifiers::NONE);
    h.frame(vec![]);
    let first = h.diff_scroll().1;
    assert!(first > 0.0, "F7 goes to the first change: {first}");
    h.key_with(Key::F7, Modifiers::NONE);
    h.frame(vec![]);
    let second = h.diff_scroll().1;
    assert!(
        second > first + 500.0,
        "then the second: {second} vs {first}"
    );
    assert!(h.has_button("Rollback line 150"), "and it's on screen");
    h.key_with(Key::F7, Modifiers::NONE);
    h.frame(vec![]);
    assert_eq!(h.diff_scroll().1, second, "the last change stays put");
    h.key_with(Key::F7, Modifiers::SHIFT);
    h.frame(vec![]);
    assert_eq!(h.diff_scroll().1, first, "⇧F7 goes back");
}

#[test]
fn both_sides_scroll_across_together() {
    let mut h = diff_project("diff-across");
    h.open_diff_tab();
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(h.diff_scroll().0, 0.0);
    // A sideways swipe over the diff moves the shared offset (the 400-char
    // line is wider than either side).
    h.frame(vec![Event::PointerMoved(egui::pos2(700.0, 300.0))]);
    for _ in 0..4 {
        h.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(-120.0, 0.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        }]);
    }
    let across = h.diff_scroll().0;
    assert!(across > 100.0, "scrolled across: {across}");
}

#[test]
fn rolling_back_a_change_from_the_diff_is_one_undoable_edit() {
    let mut h = diff_project("diff-rollback");
    let before = h.doc_text();
    h.open_diff_tab();
    h.frame(vec![]);
    h.next_change(1);
    h.click("Rollback line 20");
    h.until("the diff to reload", |h| {
        h.diff_tab().unwrap().diff().unwrap().change_count() == 1
    });
    // Still on the diff; the edit is in main.go's tab, not yet saved.
    {
        let ws = h.ws();
        assert!(ws.editor.docs[ws.editor.active].is_diff());
        assert_eq!(ws.editor.docs.len(), 2);
    }
    assert_eq!(h.file(), before, "nothing written until it's saved");
    h.ws().editor.active = 0;
    h.frame(vec![]);
    let text = h.doc_text();
    assert!(text.contains("// line 20\n"), "put back as it was at HEAD");
    assert!(text.contains("// line 150 changed\n"), "the other stays");
    // One undo brings the change back.
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.shortcut(Key::Z);
    assert_eq!(h.doc_text(), before);
}

#[test]
fn hovering_rollback_says_what_it_will_do() {
    let mut h = diff_project("diff-rollback-hover");
    h.open_diff_tab();
    h.next_change(1);
    let id = h.button("Rollback line 20").expect("the button");
    let (_, node) = h.nodes.iter().find(|(n, _)| *n == id).unwrap();
    let b = node.bounds().unwrap();
    let pos = pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    h.frame(vec![Event::PointerMoved(pos)]);
    for _ in 0..10 {
        h.frame(vec![]);
    }
    assert!(h.nodes.iter().any(|(_, n)| {
        n.label()
            .or(n.value())
            .is_some_and(|l| l.contains("Replaces the line on the right with the line on the left"))
    }));
}

#[test]
fn rolling_back_in_a_file_with_no_tab_opens_one() {
    let mut h = diff_project("diff-rollback-closed");
    let path = h.dir.join("main.go");
    h.open_diff_tab();
    let id = h.ws().editor.doc_at(&path).unwrap().id;
    h.ws().editor.close(id);
    h.frame(vec![]);
    h.frame(vec![]);
    h.next_change(2);
    h.click("Rollback line 150");
    h.until("the diff to reload", |h| {
        h.diff_tab().unwrap().diff().unwrap().change_count() == 1
    });
    let ws = h.ws();
    assert!(ws.editor.docs[ws.editor.active].is_diff(), "diff stays up");
    let doc = ws.editor.doc_at(&path).expect("a tab to undo in");
    assert!(doc.text.contains("// line 150\n"));
    assert!(doc.is_dirty() && doc.can_undo());
}

#[test]
fn a_rollback_from_an_outdated_diff_changes_nothing_and_reloads_it() {
    let mut h = diff_project("diff-rollback-stale");
    let path = h.dir.join("main.go");
    h.open_diff_tab();
    h.frame(vec![]);
    // The file gains a line at the top after the diff was made.
    let i = h
        .ws()
        .editor
        .docs
        .iter()
        .position(|d| d.path.as_ref() == Some(&path))
        .unwrap();
    h.ws().editor.docs[i].replace_ranges(&[(0..0, "// new\n".to_owned())], None);
    let edited = h.ws().editor.docs[i].text.clone();
    h.next_change(1);
    h.click("Rollback line 20");
    assert_eq!(h.ws().editor.docs[i].text, edited, "nothing rolled back");
    let error = h.ws().editor.error.clone().unwrap_or_default();
    assert!(error.contains("changed since"), "says why: {error:?}");
    h.until("the diff to reload", |h| {
        h.diff_tab().unwrap().diff().unwrap().change_count() == 3
    });
}

#[test]
fn only_changes_to_a_committed_file_since_head_can_be_rolled_back() {
    let rollback = |h: &Harness| {
        h.nodes
            .iter()
            .any(|(_, n)| n.label().is_some_and(|l| l.starts_with("Rollback line")))
    };
    let mut h = diff_project("diff-rollback-none");
    let dir = h.dir.clone();
    h.open_diff_tab();
    h.next_change(1);
    assert!(rollback(&h), "HEAD against the working tree");

    // Another revision: its text isn't the last commit's.
    crate::git::tests::git_isolated(&dir, &["branch", "other"]);
    let against = |h: &mut Harness, left: &str, file: &str| {
        let ws = h.ws();
        let path = Some(dir.join(file));
        let viewer = crate::panels::diff::Viewer::open(&ws.git, left.into(), None, path);
        let id = ws.editor.docs.iter().find(|d| d.is_diff()).unwrap().id;
        ws.editor.close(id);
        ws.editor.open_diff(viewer);
        h.until("the diff", |h| {
            h.diff_tab().unwrap().diff().unwrap().change_count() > 0
        });
        h.next_change(1);
    };
    against(&mut h, "other", "main.go");
    assert!(!rollback(&h));

    // A new file has nothing to go back to.
    fs::write(dir.join("new.go"), "package main\n").unwrap();
    against(&mut h, "HEAD", "new.go");
    assert!(!rollback(&h));
}

#[test]
fn blame_toggles_from_the_menu() {
    let mut h = repo_project("blame-toggle");
    assert!(h.ws().editor.active_doc().unwrap().attribution().is_empty());
    h.app.queue(Cmd::Annotate);
    h.frame(vec![]);
    h.until("blame to load", |h| {
        h.ws()
            .editor
            .active_doc()
            .unwrap()
            .attribution()
            .iter()
            .any(|a| !a.is_empty())
    });
    h.app.queue(Cmd::Annotate);
    h.frame(vec![]);
    assert!(
        h.ws().editor.active_doc().unwrap().attribution().is_empty(),
        "off again"
    );
}

// ---- The Pull Requests panel ----------------------------------------------

#[test]
fn pull_requests_tool_follows_the_switch() {
    let on = crate::settings::GitHub::default();
    let off = crate::settings::GitHub {
        enabled: false,
        ..on.clone()
    };
    let no_panel = crate::settings::GitHub {
        panel: false,
        ..on.clone()
    };
    assert!(SideTool::PullRequests.shown(&on));
    assert!(!SideTool::PullRequests.shown(&off));
    assert!(!SideTool::PullRequests.shown(&no_panel));
    for tool in SideTool::ALL {
        if tool != SideTool::PullRequests {
            assert!(tool.shown(&off), "{tool:?}");
        }
    }
    let mut h = Harness::new("pr-switch");
    h.ws().layout.side = Some(SideTool::PullRequests);
    h.frame(vec![]);
    assert_eq!(h.ws().layout.side, Some(SideTool::PullRequests));
    h.app.settings.github.enabled = false;
    h.frame(vec![]);
    assert_eq!(h.ws().layout.side, None, "closed when switched off");
}

#[test]
fn pull_requests_panel_says_when_not_on_github() {
    let mut h = Harness::new("pr-not-github");
    h.ws().layout.side = Some(SideTool::PullRequests);
    let start = std::time::Instant::now();
    while !h.has_text("This project isn't on GitHub") {
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        h.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(h.has_text("Pull Requests"));
}

/// #162: `git init` in a folder already open is noticed, and so is `.git`
/// going away.
#[test]
fn a_repository_made_or_removed_after_opening_is_noticed() {
    let mut h = Harness::with_files("init-later", &[("a.go", "package a\n")]);
    h.until("looked", |h| h.ws().git.is_repo() == Some(false));
    let dir = h.dir.clone();
    let g = |args: &[&str]| crate::git::tests::git_isolated(&dir, args);
    g(&["init", "-q", "-b", "main"]);
    g(&["add", "."]);
    g(&["commit", "-q", "-m", "first"]);
    // The next disk check (on focus, or two seconds on).
    h.ws().last_disk_check = f64::NEG_INFINITY;
    let in_bar = format!("{} main", egui_phosphor::regular::GIT_BRANCH);
    h.until("the branch in the status bar", |h| h.has_button(&in_bar));
    h.until("the changes", |h| h.ws().git.changes().is_some());
    fs::remove_dir_all(dir.join(".git")).unwrap();
    h.ws().last_disk_check = f64::NEG_INFINITY;
    h.until("no repository", |h| {
        h.ws().git.is_repo() == Some(false) && !h.has_button(&in_bar)
    });
}

/// #161: a damaged index shows git's message in the Commit tool and a red
/// item in the status bar, never an endless spinner.
#[test]
fn a_damaged_repository_says_so_instead_of_spinning() {
    let mut h = branch_project("damaged");
    fs::write(h.dir.join(".git/index"), "DIRC").unwrap();
    h.ws().git.load_status();
    h.menu(Cmd::ToggleCommit);
    h.until("git's message", |h| {
        h.has_text("Git can't read this repository")
    });
    // Read out by its tip: git's message.
    h.until("the status bar item", |h| {
        h.nodes.iter().any(|(_, n)| {
            n.role() == accesskit::Role::Button
                && n.label().is_some_and(|l| {
                    l.contains("index file smaller") && l.ends_with("Click for the Commit tool")
                })
        })
    });
    // Sync says why instead of "in a moment".
    h.ws().notices.said.clear();
    h.ws().start_sync(false);
    let said = h.wait_notice();
    assert!(said.body.contains("index file smaller"), "{said:?}");
}

/// #169: an action asked for while another runs says why it didn't start,
/// and Stop in the status bar ends the one running (#160).
#[test]
fn a_second_action_says_git_is_busy() {
    let mut h = branch_project("busy");
    let dir = h.dir.clone();
    let g = |args: &[&str]| crate::git::tests::git_isolated(&dir, args);
    g(&["remote", "add", "origin", "ssh://git@example.invalid/x.git"]);
    g(&["config", "core.sshCommand", "sleep 60 #"]);
    h.menu(Cmd::Fetch);
    h.until("fetching", |h| h.ws().git.busy().is_some());
    h.ws().notices.said.clear();
    h.menu(Cmd::Fetch);
    h.until("the notice", |h| !h.ws().notices.said.is_empty());
    let said = h.last_notice().unwrap();
    assert_eq!(said.title, "Git is busy");
    assert!(said.body.contains("(Fetching…"), "{said:?}");
    // The status bar's item is a button: clicking it stops the fetch.
    h.click("Fetching…");
    h.until("stopped", |h| h.ws().git.busy().is_none());
    h.settle();
    assert_eq!(h.last_notice().unwrap().body, "Stopped");
}

/// #167: on a detached HEAD the Commit tool says commits aren't kept, and
/// checking out asks before leaving them behind, offering a branch.
#[test]
fn a_detached_heads_commits_are_not_left_silently() {
    let mut h = branch_project("detached");
    let dir = h.dir.clone();
    let g = |args: &[&str]| crate::git::tests::git_isolated(&dir, args);
    g(&["switch", "-q", "--detach"]);
    fs::write(dir.join("a.go"), "package a // detached\n").unwrap();
    g(&["commit", "-qam", "lost?"]);
    h.ws().last_disk_check = f64::NEG_INFINITY;
    h.until("detached", |h| h.ws().git.detached());
    h.menu(Cmd::ToggleCommit);
    h.until("the warning", |h| {
        h.has_text("Not on a branch: commits here aren't kept by any branch.")
    });
    h.ws()
        .git
        .run(crate::git::Action::Checkout("main".into()))
        .unwrap();
    h.until("the question", |h| h.has_button("Leave Them"));
    assert!(
        h.nodes
            .iter()
            .any(|(_, n)| n.label().or(n.value()).is_some_and(|l| l.contains("lost?"))),
        "names the commit"
    );
    h.click("Create Branch…");
    h.settle();
    assert!(matches!(
        h.ws().branch_popup.prompt,
        Some(crate::panels::branches::Prompt::NewBranch { .. })
    ));
}

/// #163: when an update can't put the uncommitted changes back cleanly,
/// the Commit tool shows the conflict, and once it's resolved offers to
/// drop the copy left in the stash.
#[test]
fn an_update_clash_offers_to_drop_the_saved_copy() {
    let (mut h, _remote, clone, _other) = commit_project("clash");
    let g = |dir: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(dir, args);
    fs::write(clone.join("a.txt"), "theirs\n").unwrap();
    g(&clone, &["commit", "-qam", "Theirs"]);
    g(&clone, &["push", "-q"]);
    let dir = h.dir.clone();
    fs::write(dir.join("a.txt"), "mine\n").unwrap();
    h.menu(Cmd::UpdateProject);
    let said = h.wait_notice();
    assert!(said.body.contains("clashed"), "{said:?}");
    h.settle();
    assert_eq!(h.ws().layout.side, Some(SideTool::Commit));
    assert!(h.ws().commit.saved_copy.is_some());
    // Resolved as the resolver does: written and added.
    fs::write(dir.join("a.txt"), "both\n").unwrap();
    g(&dir, &["add", "a.txt"]);
    h.ws().git.load_status();
    h.until("the offer", |h| h.has_button("Drop the Copy"));
    h.click("Drop the Copy");
    h.until("dropped", |h| {
        h.ws().git.busy().is_none() && h.git_out(&["stash", "list"]).is_empty()
    });
}

/// #164: Sync after someone force-pushed a commit out asks, and Rebase
/// Mine onto Theirs pushes without bringing it back.
#[test]
fn sync_asks_when_the_remote_was_rewritten() {
    let (mut h, remote, clone, _other) = commit_project("rewritten");
    let g = |dir: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(dir, args);
    let dir = h.dir.clone();
    fs::write(clone.join("secret.txt"), "x\n").unwrap();
    g(&clone, &["add", "."]);
    g(&clone, &["commit", "-qm", "oops"]);
    g(&clone, &["push", "-q"]);
    g(&dir, &["pull", "-q", "--no-rebase"]);
    g(&clone, &["reset", "-q", "--hard", "HEAD~1"]);
    g(&clone, &["commit", "-q", "--allow-empty", "-m", "fixed"]);
    g(&clone, &["push", "-q", "--force"]);
    g(&dir, &["commit", "-q", "--allow-empty", "-m", "mine"]);
    h.ws().git.load_status();
    h.until("the changes", |h| h.ws().git.changes().is_some());
    h.menu(Cmd::Sync);
    h.until("the question", |h| h.has_button("Rebase Mine onto Theirs"));
    h.click("Rebase Mine onto Theirs");
    h.until("synced", |h| {
        h.ws().git.busy().is_none() && h.ws().branch_popup.prompt.is_none()
    });
    h.settle();
    let log = |h: &mut Harness| {
        h.git_out(&[
            "--git-dir",
            remote.path().to_str().unwrap(),
            "log",
            "--format=%s",
            "main",
        ])
    };
    h.until("pushed", |h| log(h).contains("mine"));
    assert!(!log(&mut h).contains("oops"));
}

/// #173: Sync on a branch merged and deleted on the remote offers Delete
/// This Branch, which leaves you on main with the branch gone.
#[test]
fn sync_offers_to_delete_a_merged_branch_deleted_on_the_remote() {
    let (mut h, _remote, clone, _other) = commit_project("merged-gone");
    let g = |dir: &std::path::Path, args: &[&str]| crate::git::tests::git_isolated(dir, args);
    let dir = h.dir.clone();
    g(&dir, &["switch", "-q", "-c", "feature"]);
    fs::write(dir.join("f.txt"), "f\n").unwrap();
    g(&dir, &["add", "."]);
    g(&dir, &["commit", "-qm", "feature"]);
    g(&dir, &["push", "-q", "-u", "origin", "feature"]);
    g(&clone, &["fetch", "-q"]);
    g(&clone, &["merge", "-q", "--no-edit", "origin/feature"]);
    g(&clone, &["push", "-q", "origin", "main", ":feature"]);
    h.ws().last_disk_check = f64::NEG_INFINITY;
    h.until("on feature", |h| {
        h.ws().git.branch().as_deref() == Some("feature")
    });
    h.ws().git.load_status();
    h.until("the changes", |h| h.ws().git.changes().is_some());
    h.menu(Cmd::Sync);
    h.until("the question", |h| h.has_button("Delete This Branch"));
    h.click("Delete This Branch");
    h.until("deleted", |h| {
        h.ws().git.busy().is_none() && h.ws().git.branch().as_deref() == Some("main")
    });
    assert!(!h.git_out(&["branch"]).contains("feature"));
}
