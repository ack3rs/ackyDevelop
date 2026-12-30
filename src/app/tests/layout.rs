//! The window's layout: corners, menus and commands, the palette, the
//! bottom panel's tabs and the open files.

use super::*;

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

// ---- menu bar and commands (#8) -----------------------------------------

impl Harness {
    /// Pick a menu item (the menu bar itself only exists in the real app).
    pub(super) fn menu(&mut self, cmd: Cmd) {
        self.app.queue(cmd);
        self.frame(vec![]);
    }

    pub(super) fn docs(&mut self) -> usize {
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

// ---- command palette (#9) ------------------------------------------------

impl Harness {
    pub(super) fn press(&mut self, key: Key, modifiers: Modifiers) {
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

// ---- Back and Forward (#75) --------------------------------------------

#[test]
fn back_and_forward_go_through_the_files_shown() {
    use crate::settings::OpenFiles;
    let mut h = Harness::with_files(
        "back-forward",
        &[
            ("a.go", "package a\n\nfunc A() {}\n\n// end\n"),
            ("b.go", "package b\n"),
            ("c.go", "package c\n"),
        ],
    );
    // As in #75: no tabs and no list.
    h.app.settings.editor.open_files = OpenFiles::List;
    h.app.settings.editor.open_files_list = false;
    let [a, b, c] = ["a.go", "b.go", "c.go"].map(|f| h.dir.join(f));
    h.ws().editor.open_at(&a, Some(4));
    h.settle();
    // The harness showed main.go first.
    assert!(h.has_button("Back to main.go (⌥⌘←)"));
    h.ws().editor.open(&b);
    h.settle();
    h.ws().editor.open(&c);
    h.settle();

    h.click("Back to b.go (⌥⌘←)");
    h.settle();
    assert_eq!(h.ws().editor.active_path(), Some(b.as_path()));
    // The shortcut, and back to the line a.go was left on.
    h.key_with(Key::ArrowLeft, Modifiers::COMMAND | Modifiers::ALT);
    h.settle();
    assert_eq!(h.ws().editor.active_path(), Some(a.as_path()));
    assert_eq!(h.ws().editor.active_doc().unwrap().cursor.0, 5);
    assert!(!h.has_button("Back to b.go (⌥⌘←)"));

    h.click("Forward to b.go (⌥⌘→)");
    h.settle();
    assert_eq!(h.ws().editor.active_path(), Some(b.as_path()));
    h.menu(Cmd::Forward);
    h.settle();
    assert_eq!(h.ws().editor.active_path(), Some(c.as_path()));
    assert!(
        h.button("Forward (⌥⌘→)")
            .is_some_and(|id| h.is_disabled(id))
    );

    // A file closed since is stepped over.
    let id = h
        .ws()
        .editor
        .docs
        .iter()
        .find(|d| d.path.as_deref() == Some(b.as_path()))
        .unwrap()
        .id;
    h.ws().editor.request_close(id);
    h.settle();
    h.click("Back to a.go (⌥⌘←)");
    h.settle();
    assert_eq!(h.ws().editor.active_path(), Some(a.as_path()));

    // Showing another file from here drops the way forward.
    h.ws().editor.open(&b);
    h.settle();
    assert!(
        h.button("Forward (⌥⌘→)")
            .is_some_and(|id| h.is_disabled(id))
    );
}

#[test]
fn an_open_files_row_has_the_project_menu() {
    use crate::settings::OpenFiles;
    let mut h = Harness::with_files("open-files-menu", &[("cmd/a.go", "package a\n")]);
    let a = h.dir.join("cmd/a.go");
    let (cmd, b) = (h.dir.join("cmd"), h.dir.join("cmd/b.go"));
    h.ws().editor.open(&a);
    h.app.settings.editor.open_files = OpenFiles::List;
    h.settle();
    // cmd is closed in the tree, so the only a.go is the list's.
    assert!(!h.ws().file_tree.is_expanded(&cmd));
    h.tree_menu("a.go");
    for item in [
        "Reveal in Finder",
        "Copy Path",
        "Rename… F2",
        "Move to Trash ⌘⌫",
    ] {
        assert!(h.has_button(item), "missing {item}");
    }
    h.click("Copy Relative Path");
    assert_eq!(h.copied.last().map(String::as_str), Some("cmd/a.go"));

    // Rename… is typed in the tree, so the file is shown there.
    h.tree_menu("a.go");
    h.click("Rename… F2");
    h.settle();
    assert!(h.ws().file_tree.is_expanded(&cmd));
    h.key_with(Key::A, Modifiers::COMMAND);
    h.type_text("b.go");
    h.key(Key::Enter);
    h.settle();
    assert!(b.exists() && !a.exists());
    assert_eq!(
        h.ws().editor.active_path(),
        Some(b.as_path()),
        "the open file follows"
    );
}

// ---- Open Files: Close All, the close items, keys and order (#135, #45) ----

/// List mode with a.go, b.go and c.go open after main.go; b.go edited.
fn open_files_list(name: &str) -> Harness {
    use crate::settings::OpenFiles;
    let mut h = Harness::with_files(
        name,
        &[
            ("cmd/a.go", "package a\n"),
            ("cmd/b.go", "package b\n"),
            ("cmd/c.go", "package c\n"),
        ],
    );
    // In cmd, closed in the tree, so the only rows by these names are the
    // list's.
    for f in ["cmd/a.go", "cmd/b.go", "cmd/c.go"] {
        let path = h.dir.join(f);
        h.ws().editor.open(&path);
    }
    let b = h.dir.join("cmd/b.go");
    let id = h.ws().editor.doc_at(&b).unwrap().id;
    h.ws()
        .editor
        .doc_mut(id)
        .unwrap()
        .text
        .insert_str(0, "// edited\n");
    h.app.settings.editor.open_files = OpenFiles::List;
    h.settle();
    h
}

fn open_titles(h: &mut Harness) -> Vec<String> {
    h.ws().editor.docs.iter().map(|d| d.title()).collect()
}

#[test]
fn close_all_in_the_open_files_header_asks_about_unsaved_files() {
    let mut h = open_files_list("open-files-close-all");
    // The edited row says so.
    assert!(h.has_button("b.go, unsaved"));
    h.click("Close All");
    h.settle();
    assert_eq!(open_titles(&mut h), ["b.go"], "saved ones go at once");
    assert!(h.has_text("Save changes to “b.go”?"));
    h.click("Don’t Save");
    h.settle();
    assert!(open_titles(&mut h).is_empty());
}

#[test]
fn cancel_keeps_the_unsaved_files_close_all_would_close() {
    let mut h = open_files_list("open-files-close-cancel");
    let c = h.dir.join("cmd/c.go");
    let id = h.ws().editor.doc_at(&c).unwrap().id;
    h.ws()
        .editor
        .doc_mut(id)
        .unwrap()
        .text
        .insert_str(0, "// edited\n");
    h.settle();
    h.click("Close All");
    h.settle();
    h.click("Cancel");
    h.settle();
    assert_eq!(
        open_titles(&mut h),
        ["b.go", "c.go"],
        "nothing more is asked"
    );
    assert!(!h.has_text("Save changes to “c.go”?"));
}

#[test]
fn an_open_files_row_has_the_close_items() {
    let mut h = open_files_list("open-files-close-items");
    h.tree_menu("a.go");
    for item in [
        "Close ⌘W",
        "Close Others",
        "Close All",
        "Close Saved",
        "Reveal in Project",
    ] {
        assert!(h.has_button(item), "missing {item}");
    }
    h.click("Close Saved");
    h.settle();
    assert_eq!(open_titles(&mut h), ["b.go"], "only the unsaved one stays");

    let mut h = open_files_list("open-files-close-others");
    h.tree_menu("c.go");
    h.click("Close Others");
    h.settle();
    h.click("Don’t Save");
    h.settle();
    assert_eq!(open_titles(&mut h), ["c.go"]);
}

#[test]
fn open_files_rows_answer_the_keyboard() {
    let mut h = open_files_list("open-files-keys");
    h.click("a.go");
    h.settle();
    let a = h.dir.join("cmd/a.go");
    assert_eq!(h.ws().editor.active_path(), Some(a.as_path()));
    // Down twice to c.go, past the unsaved b.go, and Enter shows it.
    h.key(Key::ArrowDown);
    h.key(Key::ArrowDown);
    h.key(Key::Enter);
    h.settle();
    let c = h.dir.join("cmd/c.go");
    assert_eq!(h.ws().editor.active_path(), Some(c.as_path()));
    // Back on a row, Delete closes that file, and ⌘W the next one.
    h.click("a.go");
    h.settle();
    h.key(Key::Delete);
    h.settle();
    assert_eq!(open_titles(&mut h), ["main.go", "b.go", "c.go"]);
    // (b.go, not main.go: that's in the Project tree too.)
    h.click("b.go, unsaved");
    h.settle();
    h.key(Key::ArrowDown);
    h.settle();
    h.key_with(Key::W, Modifiers::COMMAND);
    h.settle();
    assert_eq!(
        open_titles(&mut h),
        ["main.go", "b.go"],
        "⌘W closed the focused c.go"
    );
}

#[test]
fn dragging_an_open_files_row_reorders_the_files() {
    let mut h = open_files_list("open-files-drag");
    // The highest button by that name: main.go is in the Project tree
    // too, below the list.
    let centre = |h: &Harness, label: &str| {
        let b = h
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == accesskit::Role::Button && n.label() == Some(label))
            .filter_map(|(_, n)| n.bounds())
            .min_by(|a, b| a.y0.total_cmp(&b.y0))
            .unwrap_or_else(|| panic!("no {label}"));
        egui::pos2(
            ((b.x0 + b.x1) / 2.0) as f32 - 20.0,
            ((b.y0 + b.y1) / 2.0) as f32,
        )
    };
    let (from, to) = (centre(&h, "c.go"), centre(&h, "main.go"));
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
    h.settle();
    assert_eq!(open_titles(&mut h), ["c.go", "main.go", "a.go", "b.go"]);
    // The session keeps the order.
    let (tabs, _) = h.ws().editor.session_tabs();
    assert_eq!(tabs[0].path, std::path::PathBuf::from("cmd/c.go"));
}

#[test]
fn tabs_have_the_close_items_too() {
    use crate::settings::OpenFiles;
    let mut h = open_files_list("tabs-close-items");
    h.app.settings.editor.open_files = OpenFiles::Tabs;
    h.settle();
    let b = h
        .nodes
        .iter()
        .find(|(_, n)| n.role() == accesskit::Role::Tab && n.label() == Some("a.go"))
        .and_then(|(_, n)| n.bounds())
        .expect("a.go's tab");
    let pos = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    for pressed in [true, false] {
        h.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    h.settle();
    for item in [
        "Close ⌘W",
        "Close Others",
        "Close All",
        "Close Saved",
        "Reveal in Project",
        "Copy Path",
    ] {
        assert!(h.has_button(item), "missing {item}");
    }
    h.click("Reveal in Project");
    h.settle();
    assert_eq!(h.ws().layout.side, Some(SideTool::Project));
}

#[test]
fn the_status_bar_counts_unsaved_files_when_the_list_is_hidden() {
    // Items are named by their tips.
    const UNSAVED: &str = "1 file with unsaved changes\nClick to see them";
    let mut h = open_files_list("open-files-unsaved");
    // The list is showing them: no count.
    h.ws().layout.side = Some(SideTool::Project);
    h.settle();
    assert!(!h.has_text(UNSAVED));
    h.ws().layout.side = None;
    h.settle();
    assert!(h.has_text(UNSAVED));
    h.click(UNSAVED);
    h.settle();
    assert_eq!(h.ws().layout.side, Some(SideTool::Project));
}
