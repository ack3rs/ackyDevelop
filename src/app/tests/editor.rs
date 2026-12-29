//! Editing: typing and saving, tabs, files changed on disk, find and replace,
//! folding, bookmarks, Go and HTML help, YAML errors and Structure.

use super::*;

// ---- typing and saving -------------------------------------------------

#[test]
fn typing_and_saving() {
    let mut h = Harness::new("type-save");
    h.type_text("// hi");
    assert!(h.doc_text().starts_with("// hi"));
    assert!(h.ws().editor.any_dirty());
    assert_eq!(h.ws().editor.active_doc().unwrap().cursor, (1, 6));
    h.shortcut(Key::S);
    assert_eq!(h.file(), "// hipackage main\n");
    assert!(!h.ws().editor.any_dirty());
}

// ---- closing a tab -----------------------------------------------------

#[test]
fn closing_an_edited_tab_asks_and_cancel_keeps_it() {
    let mut h = Harness::new("close-cancel");
    h.type_text("x");
    h.shortcut(Key::W);
    h.settle();
    assert!(h.has_button("Don’t Save"));
    h.click("Cancel");
    assert_eq!(h.ws().editor.docs.len(), 1);
    assert!(h.doc_text().starts_with('x'));
}

#[test]
fn closing_without_saving_leaves_the_file_alone() {
    let mut h = Harness::new("close-discard");
    h.type_text("x");
    h.shortcut(Key::W);
    h.settle();
    h.click("Don’t Save");
    assert!(h.ws().editor.docs.is_empty());
    assert_eq!(h.file(), "package main\n");
}

#[test]
fn closing_with_save_writes_then_closes() {
    let mut h = Harness::new("close-save");
    h.type_text("x");
    h.shortcut(Key::W);
    h.settle();
    h.click("Save");
    assert!(h.ws().editor.docs.is_empty());
    assert_eq!(h.file(), "xpackage main\n");
}

// ---- files changed on disk (#1) in both editors -------------------------

#[test]
fn outside_change_reloads_clean_tab() {
    let mut h = Harness::new("reload");
    fs::write(h.dir.join("main.go"), "package main // from git\n").unwrap();
    h.wait(3.0);
    assert_eq!(h.doc_text(), "package main // from git\n");
    assert!(!h.ws().editor.any_dirty());
    // The editor itself shows the new text, so typing continues from it.
    h.type_text("Z");
    assert!(h.doc_text().contains("// from git"));
}

#[test]
fn outside_change_with_edits_shows_bar_and_keep_mine_saves() {
    let mut h = Harness::new("keep-mine");
    h.type_text("mine ");
    fs::write(h.dir.join("main.go"), "package main // gofmt\n").unwrap();
    h.wait(3.0);
    assert_eq!(
        h.ws().editor.active_doc().unwrap().external,
        Some(External::Changed)
    );
    h.click("Keep Mine");
    h.shortcut(Key::S);
    assert_eq!(h.file(), "mine package main\n");
}

#[test]
fn saving_over_an_outside_change_asks_and_overwrite_writes() {
    let mut h = Harness::new("overwrite");
    h.type_text("mine ");
    fs::write(h.dir.join("main.go"), "package main // newer, longer\n").unwrap();
    h.shortcut(Key::S); // before the periodic check notices
    assert_eq!(
        h.file(),
        "package main // newer, longer\n",
        "not overwritten"
    );
    h.frame(vec![]);
    h.click("Overwrite");
    assert_eq!(h.file(), "mine package main\n");
}

// ---- bookmarks, TODOs and links (#21) -----------------------------------

pub(super) const HANDLER: &str = "package orders\n\n\
// BOOKMARK: Order submission\n\
func Submit() {\n\
\t// TODO: Validate totals, Check tax, discounts and rounding\n\
}\n\
// LINK: templates/orders.gohtml\n\
// LINK: missing/nowhere.html\n";

pub(super) fn bookmarks_project(name: &str) -> Harness {
    let mut h = Harness::with_files(
        name,
        &[
            ("internal/orders/handler.go", HANDLER),
            ("templates/orders.gohtml", "<div>orders</div>\n"),
        ],
    );
    h.shortcut(Key::Num2);
    assert_eq!(h.ws().layout.side, Some(SideTool::Bookmarks));
    h.wait_for_scan(4);
    h
}

#[test]
fn bookmarks_pane_lists_markers_from_closed_files() {
    let mut h = bookmarks_project("bm-list");
    let ws = h.ws();
    let marks = ws.bookmarks.index.entries(Kind::Bookmark);
    assert_eq!(marks[0].name, "Order submission");
    assert_eq!(marks[0].line, 2);
    let todos = ws.bookmarks.index.entries(Kind::Todo);
    assert_eq!(
        todos[0].description.as_deref(),
        Some("Check tax, discounts and rounding")
    );
    assert_eq!(ws.bookmarks.index.entries(Kind::Link).len(), 2);
    // Rows are on screen and reachable by screen readers.
    assert!(h.has_button("Bookmark Order submission, internal/orders/handler.go:3"));
    assert!(h.has_button("TODO Validate totals, internal/orders/handler.go:5"));
    // .acky was created with its index.
    assert!(h.dir.join(".acky/cache/bookmarks.toml").is_file());
}

#[test]
fn clicking_a_bookmark_opens_the_file_at_its_line() {
    let mut h = bookmarks_project("bm-click");
    h.click("TODO Validate totals, internal/orders/handler.go:5");
    let doc = h.ws().editor.active_doc().unwrap();
    assert!(
        doc.path
            .as_ref()
            .unwrap()
            .ends_with("internal/orders/handler.go")
    );
    assert_eq!(doc.cursor, (5, 1));
}

#[test]
fn clicking_reuses_the_tab_and_keeps_unsaved_edits() {
    let mut h = bookmarks_project("bm-reuse");
    h.click("Bookmark Order submission, internal/orders/handler.go:3");
    h.type_line("// edited");
    h.frame(vec![]); // the pane reflects edits from the previous frame
    let tabs = h.ws().editor.docs.len();
    h.click("Bookmark Order submission, internal/orders/handler.go:4");
    assert_eq!(h.ws().editor.docs.len(), tabs, "same tab");
    assert!(h.doc_text().contains("// edited"), "unsaved edit kept");
    assert_eq!(h.ws().editor.active_doc().unwrap().cursor.0, 4);
}

#[test]
fn unsaved_edits_update_the_pane_straight_away() {
    let mut h = bookmarks_project("bm-live");
    h.ws().editor.docs.clear();
    h.click("Bookmark Order submission, internal/orders/handler.go:3");
    h.type_line("// BOOKMARK: Brand new");
    h.frame(vec![]);
    let names: Vec<String> = h
        .ws()
        .bookmarks
        .index
        .entries(Kind::Bookmark)
        .iter()
        .map(|m| m.name.clone())
        .collect();
    assert!(names.contains(&"Brand new".to_owned()), "{names:?}");
    assert_eq!(names.len(), 2, "no duplicates");
}

#[test]
fn links_open_their_target_or_explain_why_not() {
    let mut h = bookmarks_project("bm-links");
    h.click("Link templates/orders.gohtml, internal/orders/handler.go:7");
    assert!(
        h.ws()
            .editor
            .active_path()
            .unwrap()
            .ends_with("templates/orders.gohtml")
    );
    let before = h.ws().editor.docs.len();
    h.click("Link missing/nowhere.html, internal/orders/handler.go:8");
    assert_eq!(h.ws().editor.docs.len(), before, "editor untouched");
    assert!(
        h.ws()
            .editor
            .error
            .as_deref()
            .unwrap()
            .contains("missing/nowhere.html")
    );
}

impl Harness {
    /// The middle of character `column` of the row of code starting `row`.
    pub(super) fn in_code(&self, row: &str, column: f64) -> egui::Pos2 {
        let (b, cw) = self.text_run(row).unwrap_or_else(|| panic!("no {row}"));
        egui::pos2(
            (b.x0 + (column + 0.5) * cw) as f32,
            ((b.y0 + b.y1) / 2.0) as f32,
        )
    }

    pub(super) fn shown_file(&mut self) -> String {
        let path = self.ws().editor.active_path().expect("a file").to_owned();
        path.file_name().unwrap().to_string_lossy().into_owned()
    }

    /// Open the handler the link tests use, with the pane closed.
    pub(super) fn open_handler(&mut self) {
        let path = self.dir.join("internal/orders/handler.go");
        self.ws().editor.open(&path);
        self.settle();
    }
}

pub(super) const LEFT: egui::PointerButton = egui::PointerButton::Primary;

#[test]
fn a_link_in_a_comment_opens_like_its_row_in_the_pane() {
    let mut h = bookmarks_project("link-click");
    // Opened already, and edited.
    let orders = h.dir.join("templates/orders.gohtml");
    h.ws().editor.open(&orders);
    h.settle();
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.type_line("<!-- mine -->");
    h.open_handler();
    let tabs = h.ws().editor.docs.len();
    // `LINK:` itself is ordinary text; so is the space after the line.
    for column in [4.0, 40.0] {
        let pos = h.in_code("// LINK: templates", column);
        h.mouse(pos, LEFT, 1);
        assert_eq!(h.shown_file(), "handler.go", "{column}");
    }
    let link = h.in_code("// LINK: templates", 12.0);
    // A drag across it selects.
    h.frame(vec![Event::PointerMoved(link)]);
    let end = link + egui::vec2(60.0, 0.0);
    for (pos, pressed) in [(link, true), (end, false)] {
        h.frame(vec![Event::PointerMoved(pos)]);
        h.frame(vec![Event::PointerButton {
            pos,
            button: LEFT,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    h.frame(vec![]);
    assert_eq!(h.shown_file(), "handler.go");
    assert!(
        !h.doc_named("internal/orders/handler.go")
            .selection()
            .is_empty()
    );
    h.wait(1.0); // not a double click
    h.mouse(link, LEFT, 1);
    assert_eq!(h.shown_file(), "orders.gohtml");
    assert_eq!(h.ws().editor.docs.len(), tabs, "the same tab");
    assert!(h.doc_text().contains("<!-- mine -->"), "edits kept");

    // One that leads nowhere says what the pane says.
    h.open_handler();
    h.click("Link missing/nowhere.html, internal/orders/handler.go:8");
    let said = h.ws().editor.error.take().expect("an error");
    h.wait(1.0);
    let missing = h.in_code("// LINK: missing", 12.0);
    h.mouse(missing, LEFT, 1);
    assert_eq!(h.ws().editor.error.take(), Some(said));
    assert_eq!(h.shown_file(), "handler.go");
}

#[test]
fn links_follow_unsaved_edits_and_leave_strings_alone() {
    let mut h = bookmarks_project("link-edits");
    h.open_handler();
    h.doc_named("internal/orders/handler.go").go_to_line(1);
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.type_line("/* LINK: ../../templates/orders.gohtml */");
    h.type_line("var s = `");
    h.type_line("// LINK: templates/orders.gohtml");
    h.type_line("`");
    h.settle();
    let string = h.in_code("// LINK: templates/orders.gohtml", 12.0);
    h.mouse(string, LEFT, 1);
    assert_eq!(h.shown_file(), "handler.go", "an example in a string");
    h.wait(1.0);
    let edited = h.in_code("/* LINK: ../../", 14.0);
    h.mouse(edited, LEFT, 1);
    assert_eq!(h.shown_file(), "orders.gohtml");
}

#[test]
fn every_row_of_a_wrapped_link_opens_it() {
    let long = format!("{}/end.txt", ["a-long-folder-name"; 12].join("/"));
    let mut h = Harness::with_files(
        "link-wrapped",
        &[(&long, "here\n"), ("a.yaml", &format!("# LINK: {long}\n"))],
    );
    h.app.settings.editor.wrap_lines = true;
    for at_end in [false, true] {
        let path = h.dir.join("a.yaml");
        h.ws().editor.open(&path);
        h.settle();
        h.wait(1.0);
        let rows: Vec<String> = h
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == accesskit::Role::TextRun)
            .filter_map(|(_, n)| n.value().map(str::to_owned))
            .filter(|v| v.contains("folder"))
            .collect();
        assert!(rows.len() > 1, "wrapped: {rows:?}");
        let row = if at_end { rows.last() } else { rows.first() }.unwrap();
        let pos = h.in_code(row, 10.0);
        h.mouse(pos, LEFT, 1);
        assert_eq!(h.shown_file(), "end.txt", "{row}");
    }
}

#[test]
fn removed_markers_disappear_after_a_rescan() {
    let mut h = bookmarks_project("bm-remove");
    h.ws().editor.docs.clear();
    fs::write(h.dir.join("internal/orders/handler.go"), "package orders\n").unwrap();
    // The rescan is on another thread: wait for it, not a frame count (#85).
    let start = std::time::Instant::now();
    while !h.ws().bookmarks.index.entries(Kind::Bookmark).is_empty() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "bookmark still listed"
        );
        h.wait(3.0);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn switching_projects_starts_with_fresh_entries() {
    let mut h = bookmarks_project("bm-switch");
    let other = std::env::temp_dir().join(format!("acky-app-{}-bm-other", std::process::id()));
    let _ = fs::remove_dir_all(&other);
    fs::create_dir_all(&other).unwrap();
    h.ws().editor.docs.clear();
    h.app.reopen(&h.ctx.clone(), other.clone());
    h.frame(vec![]);
    assert!(h.ws().bookmarks.index.entries(Kind::Bookmark).is_empty());
    let _ = fs::remove_dir_all(&other);
}

// ---- find and replace in a file (#29) ----------------------------------

impl Harness {
    pub(super) fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    pub(super) fn selected(&mut self) -> String {
        let doc = self.ws().editor.active_doc().unwrap();
        let sel = doc.selection();
        doc.text.chars().skip(sel.start).take(sel.len()).collect()
    }

    pub(super) fn selection(&mut self) -> std::ops::Range<usize> {
        self.ws().editor.active_doc().unwrap().selection()
    }
}

pub(super) fn find_project(name: &str) -> Harness {
    let mut h = Harness::with_files(
        name,
        &[(
            "words.txt",
            "alpha beta\nAlpha gamma\nalphabet\nbeta alpha\n",
        )],
    );
    let path = h.dir.join("words.txt");
    h.ws().editor.open(&path);
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.frame(vec![]);
    h
}

#[test]
fn find_selects_matches_as_you_type_and_enter_moves_on() {
    let mut h = find_project("find-type");
    h.menu(Cmd::Find);
    h.frame(vec![]);
    assert!(h.ws().editor.find.open);
    h.type_text("alpha");
    assert_eq!(h.selection(), 0..5, "first match selected while typing");
    let marks = h.ws().editor.active_doc().unwrap().view_find_marks();
    assert_eq!(
        marks.len(),
        4,
        "case-insensitive: alpha, Alpha, alpha(bet), alpha"
    );
    h.key_with(Key::Enter, Modifiers::NONE);
    assert_eq!(h.selection(), 11..16);
    h.key_with(Key::Enter, Modifiers::SHIFT);
    assert_eq!(h.selection(), 0..5, "⇧Enter goes back");
    h.key_with(Key::Enter, Modifiers::SHIFT);
    assert_eq!(h.selection(), 37..42, "and wraps to the last");
    // ⌘G works from the menu too.
    h.menu(Cmd::FindNext);
    assert_eq!(h.selection(), 0..5);
    // Esc closes the bar, keeping the match selected.
    h.key_with(Key::Escape, Modifiers::NONE);
    assert!(!h.ws().editor.find.open);
    assert_eq!(h.selection(), 0..5);
}

#[test]
fn find_options_and_regex_errors() {
    let mut h = find_project("find-options");
    h.menu(Cmd::Find);
    h.frame(vec![]);
    h.ws().editor.find.query.match_case = true;
    h.ws().editor.find.query.whole_word = true;
    h.type_text("alpha");
    let n = h.ws().editor.active_doc().unwrap().view_find_marks().len();
    assert_eq!(n, 2, "exact case, whole words only");
    h.ws().editor.find.query.regex = true;
    h.ws().editor.find.query.text = "(alpha".into();
    h.frame(vec![]);
    let ed = &mut h.ws().editor;
    let docref = &ed.docs[ed.active];
    let err = ed.find.matches(docref).unwrap_err();
    assert!(err.starts_with("Invalid regex"), "{err}");
}

#[test]
fn opening_find_with_a_selection_searches_for_it() {
    let mut h = find_project("find-seed");
    h.ws()
        .editor
        .docs
        .last_mut()
        .unwrap()
        .select_and_show(6..10); // "beta"
    h.menu(Cmd::Find);
    assert_eq!(h.ws().editor.find.query.text, "beta");
}

#[test]
fn replace_one_then_all_and_one_undo_reverts_all() {
    let mut h = find_project("find-replace");
    h.menu(Cmd::Replace);
    h.frame(vec![]);
    assert!(h.ws().editor.find.replace);
    h.type_text("beta");
    assert_eq!(h.selected(), "beta");
    h.ws().editor.find.replacement = "BETA".into();
    let ed = &mut h.ws().editor;
    let doc = &mut ed.docs[ed.active];
    ed.find.replace_one(doc);
    assert_eq!(doc.text, "alpha BETA\nAlpha gamma\nalphabet\nbeta alpha\n");
    assert_eq!(doc.selection(), 32..36, "moved on to the next match");
    // Replace All with regex groups.
    ed.find.query = crate::find::Query {
        text: r"(\w+)a\b".into(),
        regex: true,
        match_case: true,
        ..Default::default()
    };
    ed.find.replacement = "<$1>".into();
    let n = ed.find.replace_all(doc);
    assert_eq!(n, 5);
    assert_eq!(
        doc.text,
        "<alph> BETA\n<Alph> <gamm>\nalphabet\n<bet> <alph>\n"
    );
    // Back in the text (Esc), one ⌘Z undoes the whole Replace All.
    h.frame(vec![]);
    h.key_with(Key::Escape, Modifiers::NONE);
    h.frame(vec![]);
    h.menu(Cmd::Undo);
    assert_eq!(
        h.doc_text(),
        "alpha BETA\nAlpha gamma\nalphabet\nbeta alpha\n",
        "one undo reverts Replace All"
    );
}

#[test]
fn go_to_line_moves_the_caret() {
    let mut h = find_project("goto");
    h.menu(Cmd::GoToLine);
    h.frame(vec![]);
    h.type_text("3");
    assert_eq!(h.ws().editor.go_to_line.as_deref(), Some("3"));
    h.key_with(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    assert!(h.ws().editor.go_to_line.is_none());
    assert_eq!(h.selection(), 23..23, "start of line 3");
}

// ---- find and replace in files (#29) ------------------------------------

impl Harness {
    /// Run frames until the project search has finished.
    pub(super) fn wait_for_search(&mut self) {
        // The search runs on another thread: wait for it, not a frame
        // count (#85). A frame first: a search asked for starts in one.
        self.frame(vec![]);
        self.until("the search to finish", |h| {
            !h.ws().search.is_running() && !h.ws().search.rerun
        });
        self.frame(vec![]);
    }

    /// Press the first button whose label contains `text`.
    pub(super) fn click_containing(&mut self, text: &str) {
        let node = self
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == accesskit::Role::Button
                    && n.label().or(n.value()).is_some_and(|l| l.contains(text))
            })
            .map(|(id, _)| *id)
            .unwrap_or_else(|| panic!("no button containing “{text}”"));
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
}

pub(super) fn files_project(name: &str) -> Harness {
    Harness::with_files(
        name,
        &[
            ("a/one.go", "package a\n\nvar needle = 1\n"),
            ("b/two.go", "package b // needle\n"),
            ("c/three.go", "package c // needle\n"),
            ("node_modules/x/i.js", "needle\n"),
        ],
    )
}

#[test]
fn find_in_files_searches_unsaved_buffers_and_closed_files() {
    let mut h = files_project("fif-search");
    // An unsaved edit in main.go adds a match that isn't on disk.
    h.type_text("// needle ");
    h.menu(Cmd::FindInFiles);
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Find));
    h.frame(vec![]);
    h.type_text("needle");
    h.wait_for_search();
    let found: Vec<String> = h
        .ws()
        .search
        .results
        .iter()
        .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let mut sorted = found.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        ["main.go", "one.go", "three.go", "two.go"],
        "node_modules skipped"
    );
    let main = h
        .ws()
        .search
        .results
        .iter()
        .find(|f| f.path.ends_with("main.go"))
        .unwrap();
    assert!(
        main.stamp.is_none(),
        "main.go was searched from the unsaved buffer"
    );
}

#[test]
fn clicking_a_result_opens_the_file_with_the_match_selected() {
    let mut h = files_project("fif-open");
    h.menu(Cmd::FindInFiles);
    h.frame(vec![]);
    h.type_text("needle");
    h.wait_for_search();
    h.click_containing("var needle = 1");
    let path = h.dir.join("a/one.go");
    let active = h.ws().editor.active_path().map(Path::to_path_buf);
    assert_eq!(active, Some(path));
    assert_eq!(h.selected(), "needle");
}

#[test]
fn replace_in_files_edits_open_files_writes_closed_ones_and_skips_outside_changes() {
    let mut h = files_project("fif-replace");
    let one = h.dir.join("a/one.go");
    h.ws().editor.open(&one);
    h.frame(vec![]);
    h.menu(Cmd::FindInFiles);
    h.frame(vec![]);
    h.type_text("needle");
    h.wait_for_search();
    // Leave c/three.go out; change b/two.go behind the editor's back.
    let three = h.dir.join("c/three.go");
    h.ws().search.excluded.insert(three.clone());
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(
        h.dir.join("b/two.go"),
        "package b // needle, edited elsewhere\n",
    )
    .unwrap();
    h.ws().search.replace = true;
    h.ws().search.replacement = "pin".into();
    h.frame(vec![]);
    h.click_containing("Replace in 2 files");
    h.settle();
    h.click("Replace");
    // The open file changed in the editor, unsaved and undoable.
    let doc = h
        .ws()
        .editor
        .docs
        .iter()
        .find(|d| d.path.as_deref() == Some(one.as_path()))
        .unwrap();
    assert_eq!(doc.text, "package a\n\nvar pin = 1\n");
    assert!(doc.is_dirty());
    assert_eq!(
        fs::read_to_string(&one).unwrap(),
        "package a\n\nvar needle = 1\n"
    );
    // The outside change survived; the unticked file too.
    assert!(
        fs::read_to_string(h.dir.join("b/two.go"))
            .unwrap()
            .contains("edited elsewhere")
    );
    assert_eq!(fs::read_to_string(&three).unwrap(), "package c // needle\n");
    let report = h.ws().search.report.clone().unwrap();
    assert!(report.contains("Replaced 1 in 1 files"), "{report}");
    assert!(report.contains("b/two.go (changed on disk)"), "{report}");
}

#[test]
fn replace_in_files_writes_unchanged_closed_files() {
    let mut h = files_project("fif-write");
    h.menu(Cmd::FindInFiles);
    h.frame(vec![]);
    h.type_text("needle");
    h.wait_for_search();
    h.ws().search.replace = true;
    h.ws().search.replacement = "pin".into();
    let (_, matches) = h.ws().search.included();
    assert_eq!(matches, 3);
    h.ws().replace_in_files();
    assert_eq!(
        fs::read_to_string(h.dir.join("b/two.go")).unwrap(),
        "package b // pin\n"
    );
    assert_eq!(
        fs::read_to_string(h.dir.join("node_modules/x/i.js")).unwrap(),
        "needle\n"
    );
}

#[test]
fn the_title_bar_find_menu_opens_find_in_files() {
    let mut h = Harness::new("find-button");
    h.click(egui_phosphor::regular::MAGNIFYING_GLASS);
    h.settle();
    h.click_containing("Find in Files");
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Find));
}

// ---- code folding (#28) ---------------------------------------------------

pub(super) const FOLD_GO: &str =
    "package main\n\nfunc main() {\n\ta := 1\n\tb := 2\n}\n\nfunc other() {\n\tneedle()\n}\n";

pub(super) fn fold_project(name: &str) -> Harness {
    let mut h = Harness::with_files(name, &[("fold.go", FOLD_GO)]);
    let path = h.dir.join("fold.go");
    h.ws().editor.open(&path);
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.frame(vec![]);
    h
}

impl Harness {
    /// The screen-reader text run that starts with `prefix`: its bounds
    /// and the width of one cell.
    pub(super) fn text_run(&self, prefix: &str) -> Option<(accesskit::Rect, f64)> {
        self.nodes.iter().find_map(|(_, n)| {
            (n.role() == accesskit::Role::TextRun
                && n.value().is_some_and(|v| v.starts_with(prefix)))
            .then(|| {
                // One cell: the smallest step between characters (a tab
                // spans several).
                let p = n.character_positions().unwrap_or(&[0.0, 8.0]);
                let cell = p
                    .windows(2)
                    .map(|w| w[1] - w[0])
                    .filter(|d| *d > 0.0)
                    .fold(f32::MAX, f32::min);
                (n.bounds().unwrap(), f64::from(cell))
            })
        })
    }

    pub(super) fn folded(&mut self) -> Vec<usize> {
        self.ws().editor.active_doc().unwrap().folded_lines()
    }
}

#[test]
fn fold_commands_hide_bodies_and_save_the_state() {
    let mut h = fold_project("fold-cmds");
    let doc = h.ws().editor.active;
    h.ws().editor.docs[doc].go_to_line(3);
    h.frame(vec![]);
    h.menu(Cmd::Fold);
    h.frame(vec![]);
    assert_eq!(h.folded(), [2]);
    assert!(h.text_run("\ta := 1").is_none(), "body hidden");
    assert!(h.text_run("func other").is_some());
    // Saved for next time.
    let saved = fs::read_to_string(h.dir.join(".acky/cache/folds.toml")).unwrap();
    assert!(saved.contains("\"fold.go\" = [2]"), "{saved}");
    // Close and reopen: still folded.
    let id = h.ws().editor.active_doc().unwrap().id;
    h.ws().editor.close(id);
    h.frame(vec![]);
    let path = h.dir.join("fold.go");
    h.ws().editor.open(&path);
    h.frame(vec![]);
    assert_eq!(h.folded(), [2], "restored");
    h.menu(Cmd::FoldAll);
    assert_eq!(h.folded(), [2, 7]);
    h.menu(Cmd::UnfoldAll);
    assert!(h.folded().is_empty());
    h.frame(vec![]);
    let saved = fs::read_to_string(h.dir.join(".acky/cache/folds.toml")).unwrap();
    assert!(
        !saved.contains("fold.go"),
        "nothing folded, nothing kept: {saved}"
    );
}

#[test]
fn clicking_the_chevron_or_placeholder_toggles_a_fold() {
    let mut h = fold_project("fold-click");
    let (run, cw) = h.text_run("func main").expect("header row");
    // The fold lane is just left of the text (see editor::view::Gutter).
    let lane = egui::pos2(
        (run.x0 - 1.85 * cw) as f32,
        ((run.y0 + run.y1) / 2.0) as f32,
    );
    let click = |h: &mut Harness, pos| {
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
        h.frame(vec![]);
    };
    click(&mut h, lane);
    assert_eq!(h.folded(), [2], "chevron folds");
    // The `…` placeholder sits half a cell after the header's text.
    let (run, cw) = h.text_run("func main").unwrap();
    let pill = egui::pos2((run.x1 + 2.0 * cw) as f32, ((run.y0 + run.y1) / 2.0) as f32);
    click(&mut h, pill);
    assert!(h.folded().is_empty(), "placeholder unfolds");
}

#[test]
fn find_unfolds_a_fold_hiding_its_match() {
    let mut h = fold_project("fold-find");
    h.menu(Cmd::FoldAll);
    assert_eq!(h.folded(), [2, 7]);
    h.menu(Cmd::Find);
    h.frame(vec![]);
    h.type_text("needle");
    h.frame(vec![]);
    assert_eq!(h.folded(), [2], "the fold around the match opened");
    assert!(h.text_run("\tneedle()").is_some());
}

// ---- Go, HTML and HTMX (#13) ------------------------------------------------

pub(super) const SITE_CSS: &str = ".btn {}\n.btn-primary {}\n";
pub(super) const MAIN_GO: &str = "package main\n\nimport \"net/http\"\n\nfunc main() {\n\thttp.HandleFunc(\"/orders\", orders)\n}\n\nfunc orders(w http.ResponseWriter, r *http.Request) {}\n";
pub(super) const CARD: &str = "{{define \"card\"}}<div class=\"card\"></div>{{end}}\n";
pub(super) const INDEX: &str =
    "<button class=\"wide bt\" hx-get=\"/\">Orders</button>\n{{template \"ca\" .}}\n";

pub(super) fn site(name: &str) -> Harness {
    let mut h = Harness::with_files(
        name,
        &[
            ("site.css", SITE_CSS),
            ("main.go", MAIN_GO),
            ("card.gohtml", CARD),
            ("index.gohtml", INDEX),
        ],
    );
    h.wait_for_index(|i| {
        i.find(crate::index::Kind::Route, "/orders").is_some()
            && i.find(crate::index::Kind::Template, "card").is_some()
    });
    let path = h.dir.join("index.gohtml");
    h.ws().editor.open(&path);
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.frame(vec![]);
    h
}

impl Harness {
    pub(super) fn wait_for_index(&mut self, ready: impl Fn(&crate::index::Index) -> bool) {
        let start = std::time::Instant::now();
        loop {
            self.frame(vec![]);
            if self.ws().index.shared.read().is_ok_and(|i| ready(&i)) {
                return;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(5),
                "index didn't get there"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Put the caret right after the first `needle` in the active tab.
    pub(super) fn caret_after(&mut self, needle: &str) {
        let text = self.doc_text();
        let byte = text.find(needle).unwrap() + needle.len();
        let at = text[..byte].chars().count();
        let id = self.ws().editor.active_doc().unwrap().id;
        self.ws()
            .editor
            .doc_mut(id)
            .unwrap()
            .select_and_show(at..at);
        self.frame(vec![]);
    }

    pub(super) fn popup_items(&mut self) -> Vec<String> {
        self.ws().editor.active_doc().unwrap().completion_items()
    }

    /// ⌘-click the character `col` chars into the text run starting with
    /// `prefix`.
    pub(super) fn command_click(&mut self, prefix: &str, col: usize) {
        let (run, cw) = self.text_run(prefix).expect("row on screen");
        let pos = egui::pos2(
            (run.x0 + (col as f64 + 0.3) * cw) as f32,
            ((run.y0 + run.y1) / 2.0) as f32,
        );
        // egui reads held modifiers from ModifiersChanged, like the OS sends.
        self.frame(vec![Event::ModifiersChanged(Modifiers::COMMAND)]);
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::COMMAND,
                },
            ]);
        }
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        self.frame(vec![]);
    }

    /// Right-click the character `col` chars into the text run starting
    /// with `prefix`.
    pub(super) fn right_click(&mut self, prefix: &str, col: usize) {
        let (run, cw) = self.text_run(prefix).expect("row on screen");
        let pos = egui::pos2(
            (run.x0 + (col as f64 + 0.3) * cw) as f32,
            ((run.y0 + run.y1) / 2.0) as f32,
        );
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        self.frame(vec![]);
    }

    pub(super) fn active_file(&mut self) -> (String, usize) {
        let dir = self.dir.clone();
        let doc = self.ws().editor.active_doc().unwrap();
        let name = doc
            .path
            .as_ref()
            .unwrap()
            .strip_prefix(&dir)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        (name, doc.cursor.0)
    }
}

#[test]
fn html_completions_come_from_css_routes_and_templates() {
    let mut h = site("idx-complete");
    // class="wide bt|"
    h.caret_after("wide bt");
    h.key_with(Key::Space, Modifiers::CTRL);
    assert_eq!(h.popup_items(), ["btn", "btn-primary"]);
    h.key_with(Key::ArrowDown, Modifiers::NONE);
    h.key_with(Key::Enter, Modifiers::NONE);
    assert!(
        h.doc_text()
            .starts_with("<button class=\"wide btn-primary\" hx-get=\"/\">"),
        "{}",
        h.doc_text()
    );
    // hx-get="/|"
    h.caret_after("hx-get=\"/");
    h.key_with(Key::Space, Modifiers::CTRL);
    assert_eq!(h.popup_items(), ["/orders"]);
    h.key_with(Key::Enter, Modifiers::NONE);
    assert!(h.doc_text().contains("hx-get=\"/orders\">Orders"));
    // {{template "ca|" .}}
    h.caret_after("{{template \"ca");
    h.key_with(Key::Space, Modifiers::CTRL);
    assert_eq!(h.popup_items(), ["card", "card.gohtml"]);
    h.key_with(Key::Enter, Modifiers::NONE);
    assert!(h.doc_text().contains("{{template \"card\" .}}"));
    // Typing opens the list by itself.
    h.caret_after("class=\"");
    h.type_text("b");
    assert_eq!(h.popup_items(), ["btn", "btn-primary"]);
    h.key_with(Key::Escape, Modifiers::NONE);

    // The opening quote is enough (#44): every class, straight away.
    h.caret_after("Orders</button>");
    h.type_text(" <i class=");
    assert!(h.popup_items().is_empty());
    h.type_text("\"");
    assert_eq!(h.popup_items(), ["btn", "btn-primary"]);
    // A closing quote, or a quote in plain text, opens nothing.
    h.type_text("btn\"");
    assert!(h.popup_items().is_empty(), "{:?}", h.popup_items());
    h.type_text("> it's");
    assert!(h.popup_items().is_empty(), "{:?}", h.popup_items());
}

#[test]
fn command_click_jumps_to_classes_routes_and_templates() {
    let mut h = Harness::with_files(
        "idx-define",
        &[
            ("site.css", SITE_CSS),
            ("main.go", MAIN_GO),
            ("card.gohtml", CARD),
            (
                "index.gohtml",
                "<b class=\"btn-primary\" hx-get=\"/orders\">x</b>\n{{template \"card\" .}}\n",
            ),
        ],
    );
    h.wait_for_index(|i| i.find(crate::index::Kind::Template, "card").is_some());
    let index = h.dir.join("index.gohtml");
    for (col, want) in [(12, ("site.css", 2)), (32, ("main.go", 6))] {
        h.ws().editor.open(&index);
        h.frame(vec![]);
        h.command_click("<b class", col);
        assert_eq!(h.active_file(), (want.0.to_owned(), want.1));
    }
    h.ws().editor.open(&index);
    h.frame(vec![]);
    h.command_click("{{template", 12);
    assert_eq!(h.active_file(), ("card.gohtml".to_owned(), 1));
}

#[test]
fn command_i_goes_to_the_definition() {
    let mut h = Harness::with_files(
        "idx-cmd-i",
        &[
            ("site.css", SITE_CSS),
            ("index.gohtml", "<b class=\"btn-primary\">x</b>\n"),
        ],
    );
    h.wait_for_index(|i| {
        i.find(crate::index::Kind::CssClass, "btn-primary")
            .is_some()
    });
    let file = h.dir.join("index.gohtml");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.caret_after("btn-pri");
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.press(Key::I, Modifiers::COMMAND);
    h.frame(vec![]);
    assert_eq!(h.active_file(), ("site.css".to_owned(), 2));
}

#[test]
fn right_click_definition_jumps_like_command_click() {
    let mut h = Harness::with_files(
        "idx-menu-define",
        &[
            ("site.css", SITE_CSS),
            ("index.gohtml", "<b class=\"btn-primary\">x</b>\n"),
        ],
    );
    h.wait_for_index(|i| {
        i.find(crate::index::Kind::CssClass, "btn-primary")
            .is_some()
    });
    let file = h.dir.join("index.gohtml");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("<b class", 12);
    h.click("Go To");
    h.click("Definition");
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.active_file(), ("site.css".to_owned(), 2));
}

pub(super) const COMMENT_ME: &str = "package main\n\nfunc Add(a, b int) int {\n\treturn a + b\n}\n";

/// One OpenAI-compatible profile, "Fixture", at `endpoint`, used by
/// suggestions (on, asked only by the shortcut) and AI Prompts.
pub(super) fn ai_settings(h: &mut Harness, endpoint: &str) {
    let s = &mut h.app.settings;
    s.suggestions.enabled = true;
    s.suggestions.automatic = false;
    s.ai_profiles = vec![crate::ai_profiles::Profile {
        id: "fixture".into(),
        name: "Fixture".into(),
        kind: crate::settings::ProviderKind::Chat,
        endpoint: endpoint.to_owned(),
        api_key: "fixture-key".into(),
        model: "fixture-model".into(),
        ..Default::default()
    }];
    s.suggestions.profile = "fixture".into();
    s.ai.profile = "fixture".into();
}

/// The AI menu's item for `title`, after a right-click in add.go.
fn ai_item(h: &mut Harness, title: &str) -> accesskit::NodeId {
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("AI");
    h.button(title)
        .unwrap_or_else(|| panic!("{title} in the menu"))
}

#[test]
fn prompts_work_with_suggestions_off() {
    let mut h = Harness::with_files("menu-ai-off", &[("add.go", COMMENT_ME)]);
    ai_settings(&mut h, "http://127.0.0.1:9/v1");
    h.app.settings.suggestions.enabled = false;
    let id = ai_item(&mut h, "AI Comments");
    assert!(!h.is_disabled(id));
}

#[test]
fn a_greyed_prompt_says_why() {
    let mut h = Harness::with_files("menu-ai-why", &[("add.go", COMMENT_ME)]);
    h.app.settings.ai_profiles = vec![crate::ai_profiles::Profile {
        id: "fast".into(),
        name: "Qwen Fast".into(),
        kind: crate::settings::ProviderKind::Local,
        local: crate::settings::Local {
            model: "qwen2.5-coder-0.5b".into(),
            custom_path: String::new(),
        },
        ..Default::default()
    }];
    h.app.settings.ai.profile = "fast".into();
    let id = ai_item(&mut h, "AI Comments");
    assert!(h.is_disabled(id));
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
            .is_some_and(|l| l.contains("Qwen Fast only completes code"))
    }));
}

#[test]
fn the_menu_shows_each_prompts_profile() {
    let mut h = Harness::with_files("menu-ai-profile", &[("add.go", COMMENT_ME)]);
    ai_settings(&mut h, "http://127.0.0.1:9/v1");
    let mut grok = h.app.settings.ai_profiles[0].clone();
    grok.id = "grok".into();
    grok.name = "Grok".into();
    h.app.settings.ai_profiles.push(grok);
    h.app.settings.ai.prompts = vec![
        crate::ai_prompts::ai_comments(),
        crate::ai_prompts::Prompt {
            profile: "grok".into(),
            ..explain(crate::ai_prompts::WorksOn::Function)
        },
    ];
    let id = ai_item(&mut h, "Explain");
    let value = |h: &Harness, id| {
        h.nodes
            .iter()
            .find(|(n, _)| *n == id)
            .and_then(|(_, n)| n.value().map(str::to_owned))
    };
    assert_eq!(value(&h, id).as_deref(), Some("profile: Grok"));
    let id = h.button("AI Comments").unwrap();
    assert_eq!(value(&h, id).as_deref(), Some("profile: Fixture"));
}

#[test]
fn select_function_selects_and_copies_the_function() {
    let mut h = Harness::with_files("menu-select-func", &[("add.go", COMMENT_ME)]);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("Select Function");
    h.frame(vec![]);
    let func = "func Add(a, b int) int {\n\treturn a + b\n}";
    assert_eq!(h.ws().editor.active_doc().unwrap().selected_text(), func);
    assert_eq!(h.copied.last().map(String::as_str), Some(func));
    // Outside a function it's greyed out.
    h.press(Key::Escape, Modifiers::NONE);
    h.right_click("package", 3);
    let id = h.button("Select Function").expect("in the menu");
    assert!(h.nodes.iter().any(|(i, n)| *i == id && n.is_disabled()));
}

#[test]
fn ai_comments_is_greyed_out_without_code_suggestions() {
    let mut h = Harness::with_files("menu-ai-off", &[("add.go", COMMENT_ME)]);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("AI");
    let id = h.button("AI Comments").expect("in the menu");
    assert!(h.nodes.iter().any(|(i, n)| *i == id && n.is_disabled()));
}

#[test]
fn ai_comments_adds_comments_to_the_function_as_one_undo_step() {
    let answer = "// Add returns the sum of a and b.\nfunc Add(a, b int) int {\n\t// Plain addition.\n\treturn a + b\n}";
    let (endpoint, wire, server) = crate::suggestions::tests::mock_reply(answer);
    let mut h = Harness::with_files("menu-ai-on", &[("add.go", COMMENT_ME)]);
    ai_settings(&mut h, &endpoint);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("AI");
    h.click("AI Comments");
    h.until("the comments", |h| {
        h.doc_text().contains("// Plain addition.")
    });
    assert_eq!(h.doc_text(), format!("package main\n\n{answer}\n"));
    let sent = wire.recv().unwrap();
    let user = sent["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("func Add(a, b int) int"), "{user}");
    assert!(!user.contains("package main"), "only the function: {user}");
    server.join().unwrap();
    h.frame(vec![]);
    let said = h.ws().notices.said.last().cloned().unwrap();
    assert_eq!(
        (said.title.as_str(), said.body.as_str()),
        ("AI Comments", "+2 lines"),
        "Activity says what changed"
    );
    h.menu(Cmd::Undo);
    assert_eq!(h.doc_text(), COMMENT_ME);
}

#[test]
fn a_green_spinner_shows_while_ai_comments_are_written() {
    let answer = "// Add adds.\nfunc Add(a, b int) int {\n\treturn a + b\n}";
    let (endpoint, _wire, server) =
        crate::suggestions::tests::mock_reply_after(std::time::Duration::from_millis(600), answer);
    let mut h = Harness::with_files("menu-ai-spinner", &[("add.go", COMMENT_ME)]);
    ai_settings(&mut h, &endpoint);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    assert!(!h.has_label_text("AI Comments: writing…"));
    h.right_click("\treturn", 3);
    h.click("AI");
    h.click("AI Comments");
    h.frame(vec![]);
    assert!(
        h.has_label_text("AI Comments: writing…"),
        "the spinner while it works"
    );
    h.until("the comments", |h| h.doc_text().contains("// Add adds."));
    h.frame(vec![]);
    assert!(!h.has_label_text("AI Comments: writing…"), "gone when done");
    server.join().unwrap();
}

#[test]
fn ai_comments_that_change_the_code_are_refused() {
    let answer = "// Add adds.\nfunc Add(a, b int) int {\n\treturn b + a\n}";
    let (endpoint, _wire, server) = crate::suggestions::tests::mock_reply(answer);
    let mut h = Harness::with_files("menu-ai-bad", &[("add.go", COMMENT_ME)]);
    ai_settings(&mut h, &endpoint);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("AI");
    h.click("AI Comments");
    h.until("the refusal", |h| {
        h.ws()
            .notices
            .said
            .iter()
            .any(|t| t.title == "AI Comments" && t.error)
    });
    server.join().unwrap();
    assert_eq!(h.doc_text(), COMMENT_ME);
    let said = h.ws().notices.said.last().cloned().unwrap();
    assert_eq!(
        said.body,
        "Not applied: the model rewrote a line of code (return b + a) instead of only adding comments. Your code is as it was"
    );
}

/// A prompt that works on `works_on` and shows its answer in the panel.
pub(super) fn explain(works_on: crate::ai_prompts::WorksOn) -> crate::ai_prompts::Prompt {
    crate::ai_prompts::Prompt {
        title: "Explain".into(),
        description: "Says what it does".into(),
        prompt: "Explain this.".into(),
        works_on,
        ..Default::default()
    }
}

#[test]
fn the_ai_menu_lists_prompts_in_order() {
    let mut h = Harness::with_files("menu-ai-list", &[("add.go", COMMENT_ME)]);
    ai_settings(&mut h, "http://127.0.0.1:9/v1");
    h.app.settings.ai.prompts = vec![
        crate::ai_prompts::ai_comments(),
        explain(crate::ai_prompts::WorksOn::Selection),
    ];
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("AI");
    let y = |h: &Harness, label: &str| {
        let id = h
            .button(label)
            .unwrap_or_else(|| panic!("{label} in the menu"));
        h.nodes
            .iter()
            .find(|(i, _)| *i == id)
            .unwrap()
            .1
            .bounds()
            .unwrap()
            .y0
    };
    let (a, b, c) = (
        y(&h, "AI Comments"),
        y(&h, "Explain"),
        y(&h, "Edit AI Prompts…"),
    );
    assert!(a < b && b < c, "{a} {b} {c}");
}

#[test]
fn a_selection_prompt_is_greyed_without_a_selection() {
    let mut h = Harness::with_files("menu-ai-sel", &[("add.go", COMMENT_ME)]);
    ai_settings(&mut h, "http://127.0.0.1:9/v1");
    h.app.settings.ai.prompts = vec![explain(crate::ai_prompts::WorksOn::Selection)];
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("AI");
    let id = h.button("Explain").expect("in the menu");
    assert!(h.nodes.iter().any(|(i, n)| *i == id && n.is_disabled()));
    h.key(Key::Escape);
    h.menu(Cmd::SelectAll);
    h.right_click("\treturn", 3);
    h.click("AI");
    let id = h.button("Explain").expect("in the menu");
    assert!(h.nodes.iter().any(|(i, n)| *i == id && !n.is_disabled()));
}

#[test]
fn with_no_prompts_the_ai_menu_still_offers_edit() {
    let mut h = Harness::with_files("menu-ai-none", &[("add.go", COMMENT_ME)]);
    h.app.settings.ai.prompts.clear();
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("AI");
    h.click("Edit AI Prompts…");
    h.frame(vec![]);
    assert!(h.app.settings_ui.open);
    assert_eq!(h.app.settings_ui.pane(), settings_window::Pane::AiPrompts);
}

#[test]
fn the_spinner_names_the_running_prompt() {
    let (endpoint, _wire, server) = crate::suggestions::tests::mock_reply_after(
        std::time::Duration::from_millis(600),
        "It adds.",
    );
    let mut h = Harness::with_files("menu-ai-name", &[("add.go", COMMENT_ME)]);
    ai_settings(&mut h, &endpoint);
    h.app.settings.ai.prompts = vec![explain(crate::ai_prompts::WorksOn::Function)];
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("AI");
    h.click("Explain");
    h.frame(vec![]);
    assert!(h.has_label_text("Explain: writing…"));
    h.until("done", |h| !h.has_label_text("Explain: writing…"));
    server.join().unwrap();
}

#[test]
fn right_click_anywhere_opens_the_menu() {
    let mut h = Harness::with_files(
        "menu-blank",
        &[("notes.go", "package main\n\n\nfunc a() {}\n")],
    );
    let file = h.dir.join("notes.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("func a", 5);
    h.click("Go To");
    let id = h.button("Definition").expect("on a word");
    assert!(!h.is_disabled(id));
    h.press(Key::Escape, Modifiers::NONE);
    h.press(Key::Escape, Modifiers::NONE);
    // Past the end of a line: the menu still opens, Definition greyed.
    h.right_click("package", 20);
    assert!(
        h.has_button("Paste"),
        "the menu opens past the end of a line"
    );
    h.click("Go To");
    let id = h.button("Definition").expect("in Go To");
    assert!(h.is_disabled(id));
}

#[test]
fn the_menu_reads_bookmark_todo_cut_copy_paste_go_to_ai() {
    let mut h = Harness::with_files("menu-order", &[("add.go", COMMENT_ME)]);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    let order = [
        "Add Bookmark",
        "Add TODO",
        "Cut",
        "Copy",
        "Paste",
        "Go To",
        "AI",
        "Select Function",
    ];
    let ys: Vec<f64> = order.iter().map(|l| h.button_y(l)).collect();
    assert!(ys.windows(2).all(|w| w[0] < w[1]), "{order:?} {ys:?}");
}

#[test]
fn cut_and_copy_are_greyed_with_nothing_selected() {
    let mut h = Harness::with_files("menu-copy", &[("add.go", COMMENT_ME)]);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    for label in ["Cut", "Copy"] {
        let id = h.button(label).unwrap();
        assert!(h.is_disabled(id), "{label} with nothing selected");
    }
    let id = h.button("Paste").unwrap();
    assert!(!h.is_disabled(id));
}

#[test]
fn copy_and_cut_from_the_menu_use_the_selection() {
    let mut h = Harness::with_files("menu-cut", &[("add.go", COMMENT_ME)]);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.caret_after("\treturn ");
    h.key_with(Key::End, Modifiers::SHIFT);
    // Right-clicking inside the selection keeps it (a tab is 4 columns).
    h.right_click("\treturn", 13);
    h.click("Copy");
    assert_eq!(h.copied.last().map(String::as_str), Some("a + b"));
    h.right_click("\treturn", 13);
    h.click("Cut");
    assert_eq!(h.doc_text(), COMMENT_ME.replace("return a + b", "return "));
}

#[test]
fn paste_from_the_menu_puts_the_clipboard_at_the_click() {
    let mut h = Harness::with_files("menu-paste", &[("add.go", COMMENT_ME)]);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    crate::app::set_test_clipboard("b * ");
    // Before the last b (a tab is 4 columns).
    h.right_click("\treturn", 15);
    h.click("Paste");
    assert_eq!(h.doc_text(), COMMENT_ME.replace("a + b", "a + b * b"));
}

#[test]
fn add_bookmark_writes_a_comment_above_the_line() {
    let mut h = Harness::with_files("menu-bookmark", &[("add.go", COMMENT_ME)]);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("Add Bookmark");
    h.type_text("the sum");
    assert_eq!(
        h.doc_text(),
        COMMENT_ME.replace("\treturn", "\t// BOOKMARK: the sum\n\treturn")
    );
}

#[test]
fn add_todo_in_a_template_uses_its_comments() {
    let mut h = Harness::with_files(
        "menu-todo",
        &[("card.gohtml", "<div>\n  {{.Name}}\n</div>\n")],
    );
    let file = h.dir.join("card.gohtml");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("  {{.Name", 4);
    h.click("Add TODO");
    h.type_text("escape it");
    let text = h.doc_text();
    assert_eq!(
        text,
        "<div>\n  {{/* TODO: escape it */}}\n  {{.Name}}\n</div>\n"
    );
    let found = crate::bookmarks::scan_text(&file, &text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "escape it");
}

#[test]
fn go_to_lists_the_structure_and_jumps_there() {
    let text = "package main\n\nfunc Add(a, b int) int {\n\treturn a + b\n}\n\nfunc Sub(a, b int) int {\n\treturn a - b\n}\n";
    let mut h = Harness::with_files("menu-goto", &[("calc.go", text)]);
    let file = h.dir.join("calc.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("package", 3);
    h.click("Go To");
    assert!(h.has_button("Add"));
    h.click("Sub");
    h.frame(vec![]);
    let doc = h.ws().editor.active_doc().unwrap();
    assert_eq!(doc.cursor.0, 7, "on func Sub's line");
}
#[test]
fn the_index_drops_stale_results_and_settings_switch_sources_off() {
    let mut h = site("idx-stale");
    // Rename the class, change the route, delete the template file.
    fs::write(h.dir.join("site.css"), ".pill {}\n").unwrap();
    fs::write(
        h.dir.join("main.go"),
        MAIN_GO.replace("/orders", "/invoices"),
    )
    .unwrap();
    fs::remove_file(h.dir.join("card.gohtml")).unwrap();
    h.wait(2.5);
    h.wait_for_index(|i| {
        use crate::index::Kind;
        i.find(Kind::CssClass, "btn").is_none()
            && i.find(Kind::CssClass, "pill").is_some()
            && i.find(Kind::Route, "/orders").is_none()
            && i.find(Kind::Template, "card").is_none()
    });
    h.caret_after("wide bt");
    h.key_with(Key::Space, Modifiers::CTRL);
    assert!(h.popup_items().is_empty(), "no btn any more");
    // Classes off (the editor's plain word list may still answer): HTMX
    // still works.
    h.app.settings.languages.index_css_classes = false;
    h.caret_after("class=\"wide ");
    h.type_text("p");
    h.key_with(Key::Space, Modifiers::CTRL);
    assert!(!h.popup_items().contains(&"pill".to_owned()));
    h.caret_after("hx-get=\"/");
    h.key_with(Key::Space, Modifiers::CTRL);
    assert_eq!(h.popup_items(), ["/invoices"]);
    // HTMX off: classes still work.
    h.app.settings.languages.index_css_classes = true;
    h.app.settings.languages.htmx_completions = false;
    h.caret_after("hx-get=\"/");
    h.key_with(Key::Space, Modifiers::CTRL);
    assert!(!h.popup_items().contains(&"/invoices".to_owned()));
    h.caret_after("class=\"wide p");
    h.key_with(Key::Space, Modifiers::CTRL);
    assert_eq!(h.popup_items(), ["pill"]);
}

#[test]
fn gopls_completes_jumps_and_reports_problems_in_the_app() {
    if crate::lsp::find_gopls("").is_none() {
        return;
    }
    let mut h = Harness::with_files(
        "gopls-app",
        &[
            ("go.mod", "module example.com/t\n\ngo 1.21\n"),
            ("main.go", MAIN_GO),
        ],
    );
    // HTML still works with gopls off (the harness default) …
    assert!(h.ws().gopls.is_none());
    // … and turning it on starts it for the open Go file.
    h.app.settings.languages.use_gopls = true;
    let path = h.dir.join("main.go");
    h.ws().editor.open(&path);
    let wait = |h: &mut Harness, what: &str, f: &dyn Fn(&mut Harness) -> bool| {
        let start = std::time::Instant::now();
        while !f(h) {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(30),
                "gopls: no {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
            h.frame(vec![]);
        }
    };
    wait(&mut h, "start", &|h| {
        h.ws()
            .gopls
            .as_ref()
            .is_some_and(|g| g.status() == Ok(true))
    });
    // ⌘I on `orders` in HandleFunc goes to its func.
    h.caret_after("\"/orders\", ord");
    h.menu(Cmd::GoToDefinition);
    wait(&mut h, "definition", &|h| h.active_file().1 == 9);
    // Completion after `http.`.
    h.caret_after("func main() {\n");
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.type_text("http.Stat");
    wait(&mut h, "completions", &|h| {
        h.popup_items().iter().any(|i| i == "StatusOK")
    });
    // The half-typed line doesn't compile: Problems and the title bar say so.
    wait(&mut h, "diagnostics", &|h| {
        h.ws()
            .problem_counts()
            .is_some_and(|(errors, _)| errors > 0)
    });
    h.app.handle(&h.ctx.clone(), Action::ShowProblems);
    h.frame(vec![]);
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Problems));
    // Off again: gopls stops.
    h.app.settings.languages.use_gopls = false;
    h.frame(vec![]);
    assert!(h.ws().gopls.is_none());
}

#[test]
fn right_click_on_a_func_greys_definition_and_lists_its_usages() {
    if crate::lsp::find_gopls("").is_none() {
        return;
    }
    let mut h = Harness::with_files(
        "gopls-usages",
        &[
            ("go.mod", "module example.com/t\n\ngo 1.21\n"),
            ("main.go", MAIN_GO),
            (
                "other.go",
                "package main\n\nfunc other() {\n\torders(nil, nil)\n}\n",
            ),
        ],
    );
    h.app.settings.languages.use_gopls = true;
    let path = h.dir.join("main.go");
    h.ws().editor.open(&path);
    let wait = |h: &mut Harness, what: &str, f: &dyn Fn(&mut Harness) -> bool| {
        let start = std::time::Instant::now();
        while !f(h) {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(30),
                "gopls: no {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
            h.frame(vec![]);
        }
    };
    wait(&mut h, "start", &|h| {
        h.ws()
            .gopls
            .as_ref()
            .is_some_and(|g| g.status() == Ok(true))
    });
    let enabled = |h: &Harness, label: &str| {
        let id = h.button(label).expect(label);
        let node = &h.nodes.iter().find(|(i, _)| *i == id).unwrap().1;
        !node.is_disabled()
    };
    // On the func itself: Definition is greyed out.
    h.right_click("func orders", 6);
    h.click("Go To");
    wait(&mut h, "definition check", &|h| {
        h.has_button("Definition") && !enabled(h, "Definition")
    });
    // Usages lists the calls, in both files.
    h.click("Usages");
    wait(&mut h, "usages", &|h| {
        h.has_button("main.go:6") && h.has_button("other.go:4")
    });
    h.click("other.go:4");
    h.frame(vec![]);
    assert_eq!(h.active_file(), ("other.go".to_owned(), 4));
    // On a call: Definition goes to the func.
    h.right_click("\torders(nil", 2);
    h.click("Go To");
    wait(&mut h, "menu on a call", &|h| h.has_button("Definition"));
    assert!(enabled(&h, "Definition"));
    h.click("Definition");
    wait(&mut h, "definition", &|h| {
        h.active_file() == ("main.go".to_owned(), 9)
    });
}

// ---- Structure and Notifications (#68) ----------------------------------

impl Harness {
    /// The Structure panel's rows, top to bottom, and the highlighted one.
    pub(super) fn structure(&self) -> (Vec<String>, Option<String>) {
        let rows = self.nodes.iter().filter_map(|(_, n)| {
            let (name, what) = n.label()?.rsplit_once(", ")?;
            let on = n.toggled() == Some(accesskit::Toggled::True);
            ["function", "method", "type", "heading", "key"]
                .contains(&what)
                .then(|| (n.bounds().unwrap().y0 as i64, name.to_owned(), on))
        });
        let mut rows: Vec<_> = rows.collect();
        rows.sort();
        let at = rows.iter().find(|r| r.2).map(|r| r.1.clone());
        (rows.into_iter().map(|r| r.1).collect(), at)
    }

    pub(super) fn has_text(&self, text: &str) -> bool {
        self.nodes
            .iter()
            .any(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
    }
}

#[test]
fn structure_outlines_the_active_file_as_you_type() {
    let go = "package main\n\ntype A struct {\n\tn int\n}\n\nfunc (a *A) Run() {\n\n}\n";
    let files = [
        ("shop.go", go),
        ("notes.md", "# One\n\n## Two\n"),
        ("x.js", "let a\n"),
    ];
    let mut h = Harness::with_files("structure", &files);
    h.shortcut(Key::Num7);
    h.settle();
    assert_eq!(h.ws().layout.side, Some(SideTool::Structure));
    let open = |h: &mut Harness, name: &str| {
        let path = h.dir.join(name);
        h.ws().editor.open(&path);
        h.ws().editor.focus_active();
        h.settle();
    };
    open(&mut h, "shop.go");
    assert_eq!(h.structure(), (vec!["A".into(), "A.Run".into()], None));
    // A click goes there, and it's highlighted.
    h.click("A.Run, method");
    h.settle();
    assert_eq!(h.ws().editor.active_doc().unwrap().cursor.0, 7);
    assert_eq!(h.structure().1.as_deref(), Some("A.Run"));
    // The editor has the keyboard; unsaved edits show at once.
    h.type_line("func b() {}");
    h.settle();
    assert_eq!(h.structure().0, ["A", "b", "A.Run"]);
    open(&mut h, "notes.md");
    assert_eq!(
        h.structure(),
        (vec!["One".into(), "Two".into()], Some("One".into()))
    );
    open(&mut h, "x.js");
    assert!(h.structure().0.is_empty());
    assert!(h.has_text("No structure for JavaScript files"));
    h.ws().editor.docs.clear();
    h.settle();
    assert!(h.has_text("Open a file to see its structure"));
    h.shortcut(Key::Num7);
    assert_eq!(h.ws().layout.side, None);
}

#[test]
fn structure_follows_the_caret_down_a_long_file() {
    let long: String = (0..300).map(|i| format!("func f{i}() {{}}\n")).collect();
    let mut h = Harness::with_files(
        "structure-long",
        &[("long.go", &format!("package p\n{long}"))],
    );
    let path = h.dir.join("long.go");
    h.ws().layout.side = Some(SideTool::Structure);
    h.ws().editor.open(&path);
    h.settle();
    assert!(
        !h.structure().0.contains(&"f250".to_owned()),
        "only what's on screen"
    );
    h.ws().editor.open_at(&path, Some(251));
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(h.structure().1.as_deref(), Some("f250"));
}

#[test]
fn structure_collapses_and_expands_just_the_functions() {
    let go = "package p\n\ntype S struct {\n\tA int\n}\n\nfunc a() {\n\tprintln()\n}\n\nfunc b() {\n\tprintln()\n}\n";
    let mut h = Harness::with_files("structure-fold", &[("f.go", go)]);
    let path = h.dir.join("f.go");
    h.ws().layout.side = Some(SideTool::Structure);
    h.ws().editor.open(&path);
    h.settle();
    h.click("Collapse functions");
    h.frame(vec![]);
    assert_eq!(h.folded(), [6, 10], "a and b, not the struct");
    h.click("Expand functions");
    h.frame(vec![]);
    assert!(h.folded().is_empty());
}

#[test]
fn the_activity_window_opens_from_the_status_bar() {
    let mut h = Harness::new("activity-window");
    h.settle();
    assert!(!h.has_button("Notifications"), "the bell has gone");
    // A success opens nothing; a failure opens Activity, which closes
    // again by itself.
    h.ws()
        .notices
        .log_only(crate::activity::Kind::Git, "Fetched zebra-7", "");
    h.settle();
    assert!(!h.has_button("Hide Activity"), "nothing pops up");
    h.ws().notices.error("Update failed zebra-7", "no network");
    h.settle();
    h.settle();
    assert!(h.has_button("Hide Activity"), "a failure opens it");
    assert!(h.has_text("Update failed zebra-7: no network"));
    h.time += crate::panels::activity::FAILURE_SECS;
    h.settle();
    h.settle();
    assert!(!h.has_button("Hide Activity"), "and it closes by itself");
    // The log is shared by tests running at once, so the icon's name may
    // say there's something to see.
    let icon = [
        "Activity",
        "Activity: something to look at",
        "Activity: something failed",
    ]
    .into_iter()
    .find(|l| h.has_button(l))
    .expect("the Activity icon");
    h.click(icon);
    h.settle();
    h.settle();
    // Opened by you, it stays.
    h.time += crate::panels::activity::FAILURE_SECS * 2.0;
    h.settle();
    assert!(h.has_text("Fetched zebra-7"));
    assert!(h.has_text("Update failed zebra-7: no network"));
    assert!(h.has_button("Hide Activity"));
    h.click("Collapse");
    h.settle();
    assert!(!h.has_text("Fetched zebra-7"), "only the newest line shows");
    h.click("Expand");
    h.click("Close");
    h.settle();
    assert!(!h.has_button("Hide Activity"));
}

// ---- YAML errors, explained (#48) -----------------------------------------

#[test]
fn yaml_problems_are_explained_listed_and_clear_when_fixed() {
    let chart = "apiVersion: apps/v1\nmetadata:\n  name: {{ .Release.Name }}\nspec:\n  env:\n    {{- range $k, $v := .Values.config }}\n    - name: {{ $k }}\n    {{- end }}\n";
    let mut h = Harness::with_files(
        "yaml-errors",
        &[("bad.yaml", "a: b: c\n"), ("chart.yaml", chart)],
    );
    let dir = h.dir.clone();
    let yaml_problems =
        |h: &mut Harness| h.ws().editor.active_doc().unwrap().yaml_problems().to_vec();

    // A Helm template is fine: its {{ }} actions aren't checked.
    h.ws().editor.open(&dir.join("chart.yaml"));
    for _ in 0..5 {
        h.frame(vec![]);
    }
    assert!(
        yaml_problems(&mut h).is_empty(),
        "{:?}",
        yaml_problems(&mut h)
    );

    // A real mistake is found, with an explanation and a position.
    h.ws().editor.open(&dir.join("bad.yaml"));
    h.until("the YAML check", |h| {
        !h.ws()
            .editor
            .active_doc()
            .unwrap()
            .yaml_problems()
            .is_empty()
    });
    let found = yaml_problems(&mut h);
    assert_eq!(found.len(), 1);
    assert!(
        found[0]
            .message
            .starts_with("There's a second ':' on this line"),
        "{}",
        found[0].message
    );
    assert!(
        found[0].message.contains("Put the value in quotes"),
        "{}",
        found[0].message
    );
    assert_eq!(
        (found[0].start, found[0].source.as_deref()),
        ((0, 4), Some("YAML"))
    );

    // It counts in the Errors tab and the title bar, with gopls off.
    assert_eq!(h.ws().problem_counts(), Some((1, 0)));
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::ShowProblems);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.button("Errors 1").is_some(), "the tab shows the count");
    // The list shows what's wrong and how to fix it; clicking goes there.
    let row = h
        .nodes
        .iter()
        .find(|(_, n)| n.label().is_some_and(|l| l.contains("second ':'")))
        .map(|(id, _)| *id)
        .expect("a row in the Errors list");
    h.frame(vec![Event::AccessKitActionRequest(
        accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: row,
            data: None,
        },
    )]);
    h.frame(vec![]);
    assert_eq!(
        h.ws().editor.active_doc().unwrap().cursor,
        (1, 5),
        "line 1, column 5"
    );

    // Fixing it clears the problem (after a pause in typing).
    let id = h.ws().editor.active_doc().unwrap().id;
    h.ws().editor.doc_mut(id).unwrap().select_and_show(4..7);
    h.type_text("!");
    h.until("the problem to clear", |h| {
        h.ws()
            .editor
            .active_doc()
            .unwrap()
            .yaml_problems()
            .is_empty()
    });
    assert_eq!(
        h.ws().problem_counts(),
        None,
        "clean YAML, no gopls: nothing to say"
    );
}

#[test]
fn yaml_fixes_are_previewed_and_applied_as_one_undo_step() {
    let before = "a:\n\tb: 1\n\tc: 2\nd: e: f\nd: 1\n";
    let mut h = Harness::with_files("yaml-fix", &[("bad.yaml", before), ("ok.yaml", "a: 1\n")]);
    let dir = h.dir.clone();
    let text = |h: &mut Harness| h.ws().editor.active_doc().unwrap().text.clone();

    // Found without opening it: the tab and the second colon.
    h.until("the project's YAML check", |h| {
        h.ws().problem_counts() == Some((2, 0))
    });
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::ShowProblems);
    h.frame(vec![]);
    h.frame(vec![]);

    // Fix in the list opens the file and shows the change first.
    h.click_containing("Fix…");
    h.until("the preview", |h| h.button("Apply Fix").is_some());
    assert_eq!(
        h.ws().editor.active_path(),
        Some(dir.join("bad.yaml").as_path())
    );
    assert_eq!(text(&mut h), before, "nothing changed yet");
    h.click("Cancel");
    h.frame(vec![]);
    assert!(h.button("Apply Fix").is_none());
    assert_eq!(text(&mut h), before);

    // The command takes the problem at the caret.
    h.ws().editor.docs.iter_mut().for_each(|d| d.go_to_line(0));
    h.frame(vec![]);
    h.menu(Cmd::FixProblem);
    h.frame(vec![]);
    h.click("Apply Fix");
    h.frame(vec![]);
    let untabbed = "a:\n  b: 1\n  c: 2\nd: e: f\nd: 1\n";
    assert_eq!(text(&mut h), untabbed);
    h.menu(Cmd::Undo);
    h.frame(vec![]);
    assert_eq!(text(&mut h), before, "one undo step");
    h.menu(Cmd::Redo);
    h.until("the second colon only", |h| {
        h.ws().problem_counts() == Some((1, 0))
    });

    // Enter applies. With that fixed, the repeated key shows as a warning.
    h.menu(Cmd::FixProblem);
    h.frame(vec![]);
    h.key_with(Key::Enter, Modifiers::NONE);
    h.until("the warning", |h| h.ws().problem_counts() == Some((0, 1)));
    assert_eq!(
        text(&mut h),
        "a:\n  b: 1\n  c: 2\nd: \"e: f\"\nd: 1\n",
        "Enter didn't reach the text"
    );
    // Nothing more to fix: the command does nothing.
    h.menu(Cmd::FixProblem);
    h.frame(vec![]);
    assert!(h.button("Apply Fix").is_none());
}
