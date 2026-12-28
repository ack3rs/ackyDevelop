//! The project: leaving and quitting, the Project tree, reopening where you
//! left off, and Clone Repository / New Project.

use super::*;

// ---- quitting and leaving the project ----------------------------------

#[test]
fn quitting_with_unsaved_changes_asks_and_save_all_quits() {
    let mut h = Harness::new("quit-save");
    h.type_text("x");
    h.menu(Cmd::Quit);
    h.frame(vec![]);
    assert!(h.has_button("Save All"));
    h.click("Save All");
    assert_eq!(h.file(), "xpackage main\n");
    // The close went out in the click's frame or the one after.
    assert!(h.app.allow_close);
}

#[test]
fn quitting_without_saving_quits_and_leaves_the_file() {
    let mut h = Harness::new("quit-discard");
    h.type_text("x");
    h.menu(Cmd::Quit);
    h.frame(vec![]);
    h.click("Don’t Save");
    assert!(h.app.allow_close);
    assert_eq!(h.file(), "package main\n");
}

#[test]
fn quitting_with_nothing_unsaved_just_quits() {
    let mut h = Harness::new("quit-clean");
    h.menu(Cmd::Quit);
    assert!(h.app.allow_close);
    assert!(h.commands.contains(&ViewportCommand::Close));
}

#[test]
fn the_red_button_with_unsaved_changes_asks_before_closing_the_window() {
    let mut h = Harness::new("close-window-ask");
    h.type_text("x");
    h.run(vec![], true);
    assert!(h.commands.contains(&ViewportCommand::CancelClose));
    h.frame(vec![]);
    assert!(h.has_label_text("Save changes before closing the window?"));
    h.click("Cancel");
    h.frame(vec![]);
    assert!(h.app.root_open, "still open");
    assert!(!h.app.allow_close);
}

#[test]
fn closing_the_project_with_unsaved_changes_asks_first() {
    let mut h = Harness::new("close-project");
    h.type_text("x");
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    h.frame(vec![]);
    h.settle();
    assert!(
        matches!(h.app.win.screen, Screen::Workspace(_)),
        "still open"
    );
    h.click("Cancel");
    assert!(matches!(h.app.win.screen, Screen::Workspace(_)));
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    h.frame(vec![]);
    h.settle();
    h.click("Don’t Save");
    assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
    assert_eq!(h.file(), "package main\n");
}

// ---- Project tree file operations (#32) ---------------------------------

impl Harness {
    pub(super) fn tree_menu(&mut self, name: &str) {
        self.settle();
        let id = self
            .button(name)
            .unwrap_or_else(|| panic!("missing row {name}"));
        let bounds = self
            .nodes
            .iter()
            .find(|(n, _)| *n == id)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        let pos = pos2(
            bounds.x0 as f32 + 60.,
            ((bounds.y0 + bounds.y1) / 2.) as f32,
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
        self.settle();
        assert!(self.has_button("Open"), "missing Project menu for {name}");
    }

    pub(super) fn key(&mut self, key: Key) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }
}

#[test]
fn project_rename_preserves_dirty_tab_and_bookmark() {
    let mut h = Harness::new("project-rename");
    h.type_line("// BOOKMARK: Changed");
    let before = h.doc_text();
    h.tree_menu("main.go");
    h.click("Rename… F2");
    h.type_line("notes.md");
    h.settle();
    assert!(h.dir.join("notes.md").exists());
    assert!(!h.dir.join("main.go").exists());
    assert_eq!(h.doc_text(), before);
    let doc = h.ws().editor.active_doc().unwrap();
    assert_eq!(doc.lang.name(), "Markdown");
    assert!(doc.is_dirty());
    let expected = h.dir.join("notes.md");
    assert_eq!(
        h.ws().bookmarks.index.entries(Kind::Bookmark)[0].path,
        expected
    );
    h.type_text("more");
    assert!(h.doc_text().contains("more"));
    h.shortcut(Key::S);
    assert_eq!(fs::read_to_string(expected).unwrap(), h.doc_text());
}

#[test]
fn project_folder_menu_creates_a_plain_file() {
    let mut h = Harness::with_files("project-new-plain", &[("notes/keep.md", "# keep\n")]);
    h.tree_menu("notes");
    h.click("New");
    h.click("Plain File");
    h.type_line("todo.txt");
    h.settle();
    assert!(h.dir.join("notes/todo.txt").exists(), "made");
    assert_eq!(h.ws().editor.active_doc().unwrap().title(), "todo.txt");
}

#[test]
fn project_folder_menu_creates_a_yaml_file() {
    let mut h = Harness::with_files("project-new-yaml", &[("deploy/keep.md", "# keep\n")]);
    h.tree_menu("deploy");
    h.click("New");
    h.click("YAML");
    h.shortcut(Key::A);
    h.type_line("staging");
    h.settle();
    assert!(h.dir.join("deploy/staging.yml").is_file());
    let doc = h.ws().editor.active_doc().unwrap();
    assert_eq!(doc.title(), "staging.yml");
    assert_eq!(doc.lang, crate::highlight::Lang::Yaml);
}

#[test]
fn project_folder_menu_creates_go_file_and_rejects_bad_names() {
    let mut h = Harness::with_files("project-new", &[("internal/orders/existing.go", "safe")]);
    h.click("internal");
    h.tree_menu("orders");
    h.click("New");
    h.click("Go File");
    h.type_line("../bad");
    assert!(!h.dir.join("internal/bad.go").exists());
    h.shortcut(Key::A);
    h.type_line("existing.go");
    assert_eq!(
        fs::read_to_string(h.dir.join("internal/orders/existing.go")).unwrap(),
        "safe"
    );
    h.settle();
    h.type_line("invoice");
    h.settle();
    assert_eq!(h.doc_text(), "package orders\n");
    assert_eq!(h.ws().editor.active_doc().unwrap().title(), "invoice.go");
    assert!(h.has_button("invoice.go"));
}

#[test]
fn project_delete_requires_confirmation_and_save_recreates() {
    let mut h = Harness::new("project-delete");
    h.type_line("// BOOKMARK: Changed");
    let before = h.doc_text();
    h.tree_menu("main.go");
    h.click("Delete Permanently…");
    h.click("Cancel");
    assert!(h.dir.join("main.go").exists());
    h.tree_menu("main.go");
    h.click("Delete Permanently…");
    h.click("Delete Permanently");
    assert!(!h.dir.join("main.go").exists());
    assert_eq!(h.doc_text(), before);
    assert_eq!(
        h.ws().editor.active_doc().unwrap().external,
        Some(External::Deleted)
    );
    assert!(h.ws().bookmarks.index.entries(Kind::Bookmark).is_empty());
    h.shortcut(Key::S);
    assert_eq!(h.file(), before);
}

#[test]
fn deleting_an_open_file_here_is_not_called_outside() {
    let mut h = Harness::with_files(
        "project-delete-log",
        &[("standard-delete-log.yml", "name: shop\n")],
    );
    let path = h.dir.join("standard-delete-log.yml");
    h.ws().editor.open(&path);
    h.frame(vec![]);
    h.tree_menu("standard-delete-log.yml");
    h.click("Delete Permanently…");
    h.click("Delete Permanently");
    assert!(!path.exists());
    // A later disk check (on focus, or every two seconds) is quiet too.
    h.ws().editor.check_disk();
    let lines: Vec<String> = crate::activity::newest_first()
        .into_iter()
        .map(|e| e.text)
        .filter(|t| t.contains("standard-delete-log.yml"))
        .collect();
    assert_eq!(lines, ["Deleted standard-delete-log.yml"], "{lines:?}");
    // The tab stays, saying so: ⌘S puts it back.
    assert_eq!(
        h.ws().editor.active_doc().unwrap().external,
        Some(External::Deleted)
    );
}

#[test]
fn project_copy_and_cut_handle_name_collisions() {
    let mut h = Harness::with_files("project-copy", &[("dest/main.go", "existing")]);
    h.tree_menu("main.go");
    h.click("Copy");
    h.tree_menu("main.go");
    h.click("Paste");
    assert_eq!(
        fs::read_to_string(h.dir.join("main copy.go")).unwrap(),
        h.file()
    );
    h.tree_menu("main.go");
    h.click("Cut");
    h.tree_menu("dest");
    h.click("Paste");
    assert!(h.dir.join("main.go").exists());
    h.key(Key::Enter);
    h.settle();
    assert_eq!(
        fs::read_to_string(h.dir.join("dest/main.go")).unwrap(),
        "existing"
    );
    assert!(h.dir.join("dest/main copy.go").exists());
    assert!(!h.dir.join("main.go").exists());
    let moved = h.dir.join("dest/main copy.go");
    assert_eq!(h.ws().editor.active_path(), Some(moved.as_path()));
}

#[test]
fn project_row_shortcuts_and_escape_leave_editor_text_alone() {
    let mut h = Harness::new("project-keys");
    let saved = h.file();
    h.click("main.go");
    h.key(Key::F2);
    h.settle();
    h.type_text("cancel.go");
    h.key(Key::Escape);
    h.settle();
    assert_eq!(h.file(), saved);
    assert_eq!(h.doc_text(), saved);
    h.click("main.go");
    h.frame(vec![Event::Key {
        key: Key::F6,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    }]);
    h.settle();
    h.type_line("renamed.go");
    h.settle();
    assert!(h.dir.join("renamed.go").is_file());
    assert_eq!(h.doc_text(), saved);
    h.click("renamed.go");
    h.type_text("hello");
    assert!(h.doc_text().contains("hello"));
}

#[test]
fn project_folder_move_updates_descendants_and_preserves_external_conflict() {
    use crate::file_ops::Operation;
    let mut h = Harness::with_files(
        "project-move",
        &[
            ("src/a.go", "package src\n"),
            ("src/nested/b.go", "// BOOKMARK: B\n"),
        ],
    );
    h.wait_for_scan(1);
    let from = h.dir.join("src");
    let to = h.dir.join("dst");
    h.ws().editor.open(&from.join("a.go"));
    h.ws().editor.focus_active();
    h.settle();
    h.type_text("edited");
    let before = h.doc_text();
    assert!(before.contains("edited"));
    fs::write(from.join("a.go"), "external changes").unwrap();
    h.ws()
        .apply_file_operation(&Operation::Move(from, to.clone()))
        .unwrap();
    assert_eq!(h.doc_text(), before);
    let doc = h.ws().editor.active_doc().unwrap();
    assert_eq!(doc.path.as_ref().unwrap(), &to.join("a.go"));
    assert_eq!(doc.external, Some(External::Changed));
    assert_eq!(
        h.ws().bookmarks.index.entries(Kind::Bookmark)[0].path,
        to.join("nested/b.go")
    );
    h.ws().editor.save_active();
    assert!(h.ws().editor.conflict.is_some());
    assert_eq!(
        fs::read_to_string(to.join("a.go")).unwrap(),
        "external changes"
    );
}

#[test]
fn project_deleted_folder_can_be_restored_by_saving_open_file() {
    let mut h = Harness::with_files(
        "project-restore",
        &[("source/sub/main.go", "package sub\n")],
    );
    let path = h.dir.join("source/sub/main.go");
    h.ws().editor.open(&path);
    h.tree_menu("source");
    h.click("Delete Permanently…");
    h.click("Delete Permanently");
    assert!(!path.exists());
    assert_eq!(
        h.ws().editor.active_doc().unwrap().external,
        Some(External::Deleted)
    );
    h.shortcut(Key::S);
    assert_eq!(fs::read_to_string(path).unwrap(), "package sub\n");
}

// ---- Clone Repository and New Project (#69) --------------------------------------

impl Harness {
    /// The Welcome screen with a dialog open, making things in a new folder.
    pub(super) fn setup(name: &str, button: &str) -> (Self, tempfile::TempDir, std::path::PathBuf) {
        let mut h = Self::new(name);
        h.app.handle(&h.ctx.clone(), Action::CloseProject);
        h.settle();
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        h.click(button);
        h.settle();
        h.dialog().folder = top.to_str().unwrap().into();
        h.settle();
        (h, dir, top)
    }

    pub(super) fn mentions(&self, part: &str) -> bool {
        let shown = |n: &accesskit::Node| n.label().or(n.value()).map(|t| t.contains(part));
        self.nodes.iter().any(|(_, n)| shown(n) == Some(true))
    }

    pub(super) fn dialog(&mut self) -> &mut crate::panels::new_project::Dialog {
        match &mut self.app.win.screen {
            Screen::Welcome(w) => w.dialog.as_mut().expect("a dialog"),
            Screen::Workspace(_) => panic!("expected Welcome"),
        }
    }
}

#[test]
fn cloning_from_welcome_opens_the_project() {
    let source = crate::git::tests::repo("acky-source-");
    let (mut h, _dir, top) = Harness::setup("welcome-clone", "\u{e278} Clone Repository");
    assert_eq!(h.enabled("Clone"), Some(false));
    // A failure keeps the dialog, with git's words, and leaves nothing.
    // The cursor's in the address: Enter will do.
    h.type_text("/nowhere/app.git");
    h.settle();
    h.key(Key::Enter);
    // The error shows as git prints it; git removes its folder as it exits.
    h.until("the error", |h| {
        h.mentions("does not exist") && !h.dialog().running()
    });
    assert_eq!(fs::read_dir(&top).unwrap().count(), 0);
    h.dialog().address = source.path().to_str().unwrap().into();
    h.dialog().name = "mine".into();
    h.settle();
    h.click("Clone");
    h.until("the project", |h| {
        matches!(h.app.win.screen, Screen::Workspace(_))
    });
    assert_eq!(h.ws().project.path, top.join("mine"));
    assert!(top.join("mine/main.go").is_file());
}

#[test]
fn a_running_clone_can_be_cancelled() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let (mut h, _dir, top) = Harness::setup("welcome-cancel", "\u{e278} Clone Repository");
    h.dialog().address = format!("git://127.0.0.1:{port}/app");
    h.settle();
    h.click("Clone");
    h.settle();
    assert_eq!(h.enabled("Clone"), Some(false), "one at a time");
    h.key(Key::Escape);
    h.settle();
    assert!(h.dialog().running(), "only Cancel stops it");
    h.click("Cancel");
    h.settle();
    assert!(!h.dialog().running(), "back to the form");
    assert_eq!(fs::read_dir(&top).unwrap().count(), 0);
    h.click("Cancel");
    h.settle();
    assert!(!h.has_button("Clone"), "closed");
}

#[test]
fn a_new_go_project_is_made_and_opened() {
    let (mut h, _dir, top) = Harness::setup("welcome-new", "\u{e3d4} New Project");
    assert_eq!(h.enabled("Create"), Some(false));
    fs::create_dir(top.join("taken")).unwrap();
    h.dialog().name = "taken".into();
    h.settle();
    assert!(h.mentions("already exists"));
    assert_eq!(h.enabled("Create"), Some(false));
    h.dialog().name = "shop".into();
    h.settle();
    let go = h.node_with_text("Go module").unwrap();
    h.press_node(go);
    h.settle();
    h.click("Create");
    h.until("the project", |h| {
        matches!(h.app.win.screen, Screen::Workspace(_))
    });
    assert_eq!(h.ws().project.path, top.join("shop"));
    let module = fs::read_to_string(top.join("shop/go.mod")).unwrap();
    assert!(module.starts_with("module shop\n"), "{module}");
    assert!(top.join("shop/.git").is_dir());
}

// ---- reopening a project where you left it (#50) ------------------------

#[test]
fn a_reopened_project_has_its_tabs_positions_and_panels_back() {
    let long: String = (0..200).map(|i| format!("// line {i}\n")).collect();
    let mut h = Harness::with_files("session", &[("long.go", &long), ("b.go", "package b\n")]);
    let dir = h.dir.clone();
    // Far down long.go, so it's scrolled there.
    h.ws().editor.open_at(&dir.join("long.go"), Some(150));
    // Scrolling there is animated; let it settle.
    for _ in 0..10 {
        h.frame(vec![]);
    }
    // b.go active; Bookmarks on the side; no bottom panel.
    h.ws().editor.open(&dir.join("b.go"));
    h.ws().layout.side = Some(SideTool::Bookmarks);
    h.ws().layout.bottom = None;
    h.frame(vec![]);
    let (before, active) = h.ws().editor.session_tabs();
    assert_eq!(before.len(), 3);
    assert_eq!(before[1].line, 150);
    assert!(
        before[1].scroll[1] > 100.0,
        "scrolled down: {:?}",
        before[1]
    );

    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::CloseProject);
    h.frame(vec![]);
    assert!(dir.join(".acky/cache/session.toml").is_file());
    h.app.reopen(&ctx, dir.clone());
    // Each tab scrolls back when it's next shown.
    for path in ["main.go", "long.go", "b.go"] {
        h.ws().editor.open(&dir.join(path));
        for _ in 0..3 {
            h.frame(vec![]);
        }
    }
    let (after, now_active) = h.ws().editor.session_tabs();
    assert_eq!(after, before, "same tabs, order, carets and scroll");
    assert_eq!(now_active, active, "b.go was active");
    assert_eq!(h.ws().layout.side, Some(SideTool::Bookmarks));
    assert_eq!(h.ws().layout.bottom, None);

    // A caret mid-line comes back at its column; a file deleted since is
    // skipped.
    h.app.handle(&ctx, Action::CloseProject);
    std::fs::remove_file(dir.join("b.go")).unwrap();
    std::fs::write(
        dir.join(".acky/cache/session.toml"),
        "active = 1\n[[tabs]]\npath = \"long.go\"\nline = 20\ncolumn = 3\n\
         [[tabs]]\npath = \"b.go\"\n",
    )
    .unwrap();
    h.app.reopen(&ctx, dir.clone());
    h.frame(vec![]);
    let (tabs, _) = h.ws().editor.session_tabs();
    let long_go = tabs.iter().find(|t| t.path == "long.go").unwrap();
    assert_eq!((long_go.line, long_go.column), (20, 3));
    assert!(tabs.iter().all(|t| t.path != "b.go"));
}

/// How a menu item is clicked: a quick click arrives as press and release
/// in one frame, which is what an idle window gets from a real mouse (#88).
#[derive(Clone, Copy, Debug)]
enum Click {
    Quick,
    Slow,
}

impl Harness {
    /// Put keyboard focus in the code editor, as clicking into a file does.
    fn focus_editor(&mut self) {
        self.mouse(egui::pos2(700., 300.), egui::PointerButton::Primary, 1);
        let editor = self.ctx.memory(|m| m.focused());
        assert!(
            editor.is_some_and(|id| format!("{id:?}").contains("code_editor")),
            "the editor has focus: {editor:?}"
        );
    }

    /// Right-click `row`, open New and pick `label` with the mouse.
    fn pick_new(&mut self, row: &str, label: &str, click: Click) {
        self.tree_menu(row);
        let pos = super::git::button_centre(self, "New");
        self.frame(vec![Event::PointerMoved(pos)]);
        self.settle();
        let pos = super::git::button_centre(self, label);
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        match click {
            Click::Quick => self.frame(vec![Event::PointerMoved(pos), button(true), button(false)]),
            Click::Slow => {
                self.frame(vec![Event::PointerMoved(pos), button(true)]);
                self.frame(vec![button(false)]);
            }
        }
        for _ in 0..3 {
            self.settle();
        }
    }
}

#[test]
fn every_new_type_asks_for_a_name_and_makes_the_file() {
    use crate::file_ops::Template;
    let mut h = Harness::with_files("new-every-type", &[("notes/keep.md", "# keep\n")]);
    let notes = h.dir.join("notes");
    let main = h.dir.join("main.go");
    let mut n = 0;
    for &(kind, label, default) in Template::MENU {
        for open in [false, true] {
            for click in [Click::Quick, Click::Slow] {
                n += 1;
                let case = format!("{label}, folder open: {open}, {click:?} click");
                h.ws().file_tree.set_open(&notes, open);
                h.settle();
                // Back in main.go, so the breadcrumbs don't show a second
                // "notes" for the right-click to find.
                h.ws().editor.open(&main);
                h.settle();
                h.focus_editor();
                h.pick_new("notes", label, click);
                assert!(h.ws().file_tree.is_drafting(), "{case}: no name box");
                assert!(
                    h.nodes.iter().any(|(_, n)| n.value() == Some(default)),
                    "{case}: the box shows {default}"
                );

                let name = format!("item{n}");
                h.type_line(&name);
                h.settle();
                let path = notes.join(kind.filename(&name));
                assert!(!h.ws().file_tree.is_drafting(), "{case}: the box closes");
                if kind == Template::Folder {
                    assert!(path.is_dir(), "{case}: {} is a folder", path.display());
                } else {
                    let text = std::fs::read_to_string(&path)
                        .unwrap_or_else(|e| panic!("{case}: {}: {e}", path.display()));
                    assert_eq!(text, kind.contents(&path), "{case}: the template");
                    assert_eq!(
                        h.ws().editor.active_path(),
                        Some(path.as_path()),
                        "{case}: the new file is open"
                    );
                }
            }
        }
    }
}

#[test]
fn new_from_the_project_row_makes_it_at_the_top() {
    let mut h = Harness::with_files("new-at-top", &[("notes/keep.md", "# keep\n")]);
    let notes = h.dir.join("notes");
    h.ws().file_tree.set_open(&notes, true);
    h.settle();
    h.focus_editor();
    let root = h.dir.file_name().unwrap().to_string_lossy().into_owned();
    h.pick_new(&root, "Go File", Click::Quick);
    assert!(h.ws().file_tree.is_drafting(), "no name box from the root");
    h.type_line("top");
    h.settle();
    let top = h.dir.join("top.go");
    assert_eq!(
        std::fs::read_to_string(&top).unwrap(),
        crate::file_ops::Template::Go.contents(&top)
    );
}

#[test]
fn escape_or_a_click_elsewhere_drops_the_new_name() {
    let mut h = Harness::with_files("new-cancel", &[("notes/keep.md", "# keep\n")]);
    let notes = h.dir.join("notes");
    h.ws().file_tree.set_open(&notes, true);
    h.settle();
    h.focus_editor();

    h.pick_new("notes", "Go File", Click::Quick);
    assert!(h.ws().file_tree.is_drafting());
    h.key(Key::Escape);
    h.settle();
    assert!(!h.ws().file_tree.is_drafting(), "Escape closes the box");

    h.pick_new("notes", "Plain File", Click::Quick);
    assert!(h.ws().file_tree.is_drafting());
    h.mouse(egui::pos2(700., 300.), egui::PointerButton::Primary, 1);
    h.settle();
    assert!(
        !h.ws().file_tree.is_drafting(),
        "a click elsewhere closes the box"
    );

    let left: Vec<_> = std::fs::read_dir(h.dir.join("notes"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["keep.md"], "nothing was made");
}

#[test]
fn a_quick_click_on_rename_keeps_the_name_box() {
    let mut h = Harness::with_files("rename-quick", &[("notes/keep.md", "# keep\n")]);
    let notes = h.dir.join("notes");
    h.ws().file_tree.set_open(&notes, true);
    h.settle();
    h.focus_editor();
    h.tree_menu("keep.md");
    let pos = super::git::button_centre(&h, "Rename… F2");
    let button = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![Event::PointerMoved(pos), button(true), button(false)]);
    for _ in 0..3 {
        h.settle();
    }
    assert!(h.ws().file_tree.is_drafting(), "no name box for Rename…");
    h.type_line("kept.md");
    h.settle();
    assert!(notes.join("kept.md").exists());
    assert!(!notes.join("keep.md").exists());
}
