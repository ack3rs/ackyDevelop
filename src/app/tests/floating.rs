//! Floating bottom tabs (#57). Other app tests draw extra windows inside the
//! main one; these give each its own input, focus and contents, as macOS
//! does.

use std::cell::{Cell, RefCell};

use egui::{FullOutput, ImmediateViewport};

use super::*;

struct Window {
    id: ViewportId,
    title: String,
    nodes: Vec<(accesskit::NodeId, accesskit::Node)>,
    /// For its next frame.
    events: Vec<Event>,
    close: bool,
    drawn: bool,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Window>> = const { RefCell::new(Vec::new()) };
    static FOCUSED: Cell<Option<ViewportId>> = const { Cell::new(None) };
    static TIME: Cell<f64> = const { Cell::new(0.0) };
    /// Every command sent to a window this frame.
    static COMMANDS: RefCell<Vec<(ViewportId, ViewportCommand)>> = const { RefCell::new(Vec::new()) };
}

/// The window with keyboard focus, if it isn't the main one.
pub(super) fn focused() -> Option<ViewportId> {
    FOCUSED.get()
}

pub(super) fn before_frame(time: f64) {
    TIME.set(time);
    COMMANDS.take();
    WINDOWS.with_borrow_mut(|all| all.iter_mut().for_each(|w| w.drawn = false));
}

pub(super) fn after_frame(out: &FullOutput) {
    note_commands(out);
    WINDOWS.with_borrow_mut(|all| all.retain(|w| w.drawn));
    let gone = |id| WINDOWS.with_borrow(|all| all.iter().all(|w| w.id != id));
    if focused().is_some_and(gone) {
        FOCUSED.set(None);
    }
    // Focus moves when the app asks, like a real window.
    for (id, command) in COMMANDS.with_borrow(Clone::clone) {
        if command == ViewportCommand::Focus {
            FOCUSED.set((id != ViewportId::ROOT).then_some(id));
        }
    }
}

fn note_commands(out: &FullOutput) {
    COMMANDS.with_borrow_mut(|all| {
        for (id, v) in &out.viewport_output {
            all.extend(v.commands.iter().map(|c| (*id, c.clone())));
        }
    });
}

fn render(ctx: &egui::Context, mut window: ImmediateViewport<'_>) {
    let id = window.ids.this;
    let title = window.builder.title.clone().unwrap_or_default();
    let (events, close) = WINDOWS.with_borrow_mut(|all| {
        if !all.iter().any(|w| w.id == id) {
            all.push(Window {
                id,
                title: String::new(),
                nodes: Vec::new(),
                events: Vec::new(),
                close: false,
                drawn: false,
            });
        }
        let w = all.iter_mut().find(|w| w.id == id).unwrap();
        assert!(!w.drawn, "“{title}” drawn twice in a frame");
        w.drawn = true;
        w.title = title;
        (std::mem::take(&mut w.events), std::mem::take(&mut w.close))
    });
    let mut input = RawInput {
        viewport_id: id,
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(700., 400.))),
        time: Some(TIME.get()),
        events,
        ..Default::default()
    };
    input.viewports.entry(ViewportId::ROOT).or_default().focused = Some(focused().is_none());
    let info = input.viewports.entry(id).or_default();
    info.focused = Some(focused() == Some(id));
    if close {
        info.events.push(ViewportEvent::Close);
    }
    let out = ctx.run_ui(input, |ui| (window.viewport_ui_cb)(ui));
    note_commands(&out);
    let nodes = out.platform_output.accesskit_update.as_ref();
    let nodes = nodes.map(|u| u.nodes.clone()).unwrap_or_default();
    WINDOWS.with_borrow_mut(|all| all.iter_mut().find(|w| w.id == id).unwrap().nodes = nodes);
    out.drop_without_applying_deltas();
}

fn titles() -> Vec<String> {
    WINDOWS.with_borrow(|all| all.iter().map(|w| w.title.clone()).collect())
}

fn with_window<T>(title: &str, f: impl FnOnce(&mut Window) -> T) -> T {
    WINDOWS.with_borrow_mut(|all| {
        let w = all.iter_mut().find(|w| w.title == title);
        f(w.unwrap_or_else(|| panic!("no “{title}” window")))
    })
}

fn is_focused(title: &str) -> bool {
    focused() == Some(with_window(title, |w| w.id))
}

fn enter() -> Event {
    Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

impl Harness {
    /// With separate windows.
    fn windowed(name: &str, files: &[(&str, &str)]) -> Self {
        let h = Self::with_files(name, files);
        egui::Context::set_immediate_viewport_renderer(render);
        h.ctx.set_embed_viewports(false);
        h
    }

    /// Where a tab is in the bottom strip (the title bar has a Debug too).
    fn strip(&self, label: &str) -> Option<accesskit::Rect> {
        let tabs = self.nodes.iter().filter(|(_, n)| {
            n.role() == accesskit::Role::Button && n.label().or(n.value()) == Some(label)
        });
        tabs.filter_map(|(_, n)| n.bounds()).find(|b| b.y0 > 100.0)
    }

    /// Right-click a tab and choose Float.
    fn float(&mut self, label: &str) {
        self.settle();
        let b = self
            .strip(label)
            .unwrap_or_else(|| panic!("no {label} tab"));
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
        self.settle();
        self.click("Float");
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }

    /// Send events to a floating window.
    fn window(&mut self, title: &str, events: Vec<Event>) {
        with_window(title, |w| w.events.extend(events));
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// Press the button in a floating window whose label contains `label`.
    fn window_click(&mut self, title: &str, label: &str) {
        let node = with_window(title, |w| {
            let pressable = [accesskit::Role::Button, accesskit::Role::CheckBox];
            let label_of = |n: &accesskit::Node| {
                let l = n.label().or(n.value()).unwrap_or_default().to_owned();
                pressable.contains(&n.role()).then_some(l)
            };
            let exact = |(_, n): &&(_, _)| label_of(n).as_deref() == Some(label);
            let part = |(_, n): &&(_, _)| label_of(n).is_some_and(|l| l.contains(label));
            let found = w.nodes.iter().find(exact);
            found.or(w.nodes.iter().find(part)).map(|(id, _)| *id)
        });
        let request = accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: node.unwrap_or_else(|| panic!("no “{label}” in “{title}”")),
            data: None,
        };
        self.window(title, vec![Event::AccessKitActionRequest(request)]);
    }

    fn focus(&mut self, title: Option<&str>) {
        FOCUSED.set(title.map(|t| with_window(t, |w| w.id)));
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// Terminals running `cat`, which repeats each line.
    fn cats(&mut self, names: &[&str]) -> Vec<u64> {
        let ctx = self.ctx.clone();
        let settings = self.app.settings.terminal.clone();
        let mut ids = Vec::new();
        for name in names {
            let term = &mut self.ws().terminal;
            ids.push(term.open_session(&ctx, name, None, Some("cat"), &settings));
        }
        self.ws().layout.show_bottom(BottomTool::Terminal);
        self.frame(vec![]);
        ids
    }

    fn close_other_terminals(&mut self, keep: &[u64]) {
        let ids: Vec<u64> = self.ws().terminal.tabs.iter().map(|t| t.id).collect();
        for id in ids.into_iter().filter(|id| !keep.contains(id)) {
            self.ws().terminal.close(id);
        }
        self.frame(vec![]);
    }
}

#[test]
fn a_tool_tab_floats_and_comes_back_to_its_place() {
    let mut h = Harness::windowed("float-tool", &[]);
    for tool in [BottomTool::Find, BottomTool::Problems, BottomTool::Debug] {
        h.ws().layout.show_bottom(tool);
    }
    h.ws().search.query.text = "needle".into();
    h.ws().layout.show_bottom(BottomTool::Problems);
    h.float("Errors");
    assert_eq!(titles(), ["Errors"]);
    assert!(!h.has_button("Errors"), "gone from the strip");
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Debug), "neighbour");
    h.float("Find in Files");
    assert_eq!(titles(), ["Errors", "Find in Files"], "several at once");
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Debug), "not shown");
    for _ in 0..2 {
        h.window_click("Errors", "Reattach");
        assert_eq!(titles(), ["Find in Files"]);
        assert_eq!(h.ws().layout.bottom, Some(BottomTool::Problems), "selected");
        assert_eq!(focused(), None, "the main window comes forward");
        h.float("Errors");
        h.ws().layout.show_bottom(BottomTool::Debug);
        assert_eq!(titles(), ["Find in Files", "Errors"], "no duplicates");
    }
    h.window_click("Errors", "Reattach");
    h.window_click("Find in Files", "Reattach");
    let tabs = [BottomTool::Find, BottomTool::Problems, BottomTool::Debug];
    assert_eq!(h.ws().layout.tools, tabs, "in their old places");
    assert_eq!(h.ws().search.query.text, "needle");
}

#[test]
fn floating_the_last_tab_hides_the_panel_and_closing_its_window_brings_it_back() {
    let mut h = Harness::windowed("float-last", &[]);
    let ids = h.cats(&["solo"]);
    h.close_other_terminals(&ids);
    h.float("solo");
    assert_eq!(h.ws().layout.bottom, None);
    assert_eq!(titles(), ["solo"]);
    // The red button doesn't end the program.
    with_window("solo", |w| w.close = true);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(titles().is_empty());
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Terminal));
    assert!(h.has_button("solo"));
    assert!(h.tab_exit("solo").is_none());
    assert_eq!(h.ws().terminal.tabs.len(), 1);
    // ⌃` brings a floating terminal forward when that's all there is,
    // and from there goes back to the editor.
    h.float("solo");
    h.focus(None);
    h.menu(Cmd::ToggleTerminal);
    h.frame(vec![]);
    assert!(is_focused("solo"));
    assert_eq!(h.ws().layout.bottom, None);
    h.menu(Cmd::ToggleTerminal);
    h.frame(vec![]);
    assert_eq!(focused(), None);
    assert_eq!(titles(), ["solo"]);
    // A new terminal opens in the panel.
    h.menu(Cmd::NewTerminal);
    h.frame(vec![]);
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Terminal));
    assert_eq!(h.ws().terminal.tabs.len(), 2);
    assert_eq!(titles(), ["solo"]);
}

#[test]
fn floating_terminals_keep_their_own_input_and_output() {
    let mut h = Harness::windowed("float-terminals", &[]);
    h.cats(&["one", "two", "three"]);
    h.tab_type("one", "before\n");
    h.until("output", |h| h.tab_text("one").contains("before"));
    h.float("one");
    h.float("two");
    assert_eq!(titles(), ["one", "two"]);
    // A new window's terminal is ready to type in.
    h.focus(Some("one"));
    h.window("one", vec![Event::Text("first".into()), enter()]);
    h.focus(Some("two"));
    h.window("two", vec![Event::Text("second".into()), enter()]);
    h.focus(None);
    h.click("three");
    let ctx = h.ctx.clone();
    h.ws().terminal.focus(&ctx);
    h.frame(vec![]);
    h.type_line("third");
    h.until("all three", |h| {
        let twice = |t: String, s: &str| t.matches(s).count() == 2;
        twice(h.tab_text("one"), "first")
            && twice(h.tab_text("two"), "second")
            && twice(h.tab_text("three"), "third")
    });
    assert!(h.tab_text("one").contains("before"), "scrollback kept");
    for (name, others) in [("one", ["second", "third"]), ("two", ["first", "third"])] {
        let text = h.tab_text(name);
        assert!(others.iter().all(|o| !text.contains(o)), "{name}: {text}");
    }
    // Back in order, whichever comes back first.
    h.window_click("two", "Reattach");
    h.window_click("one", "Reattach");
    let names: Vec<_> = h
        .ws()
        .terminal
        .tabs
        .iter()
        .map(|t| t.spec.name.clone())
        .collect();
    assert!(names.ends_with(&["one".into(), "two".into(), "three".into()]));
    let active = h.ws().terminal.active;
    assert_eq!(h.ws().terminal.tabs[active].spec.name, "one");
    assert!(h.tab_text("one").contains("first"));
}

#[test]
fn commands_reach_the_floating_window_they_are_for() {
    let mut h = Harness::windowed("float-commands", &[]);
    h.cats(&["one", "two"]);
    h.float("one");
    h.focus(Some("one"));
    let docs = h.docs();
    // ⌘F searches that terminal.
    h.menu(Cmd::Find);
    h.window("one", vec![Event::Text("zz".into())]);
    assert!(!h.ws().editor.find.open && !h.ws().terminal.find.open);
    let labels = with_window("one", |w| format!("{:?}", w.nodes));
    assert!(
        labels.contains("No results") || labels.contains("\"zz\""),
        "{labels}"
    );
    h.window(
        "one",
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    // Typing goes back to the terminal once the bar has closed.
    h.window("one", vec![Event::Text("after".into()), enter()]);
    h.until("the line", |h| {
        h.tab_text("one").matches("after").count() == 2
    });
    // ⌘W puts the tab back; it doesn't end the program or close a file.
    h.menu(Cmd::CloseTab);
    h.frame(vec![]);
    assert!(titles().is_empty());
    assert_eq!(h.docs(), docs);
    assert!(h.tab_exit("one").is_none());
    assert!(h.has_button("one"));
}

#[test]
fn opening_a_floating_tool_brings_its_window_forward() {
    let mut h = Harness::windowed("float-open", &[("notes.txt", "a needle here\n")]);
    h.menu(Cmd::FindInFiles);
    h.frame(vec![]);
    h.float("Find in Files");
    h.focus(None);
    let bottom = h.ws().layout.bottom;
    h.menu(Cmd::FindInFiles);
    h.frame(vec![]);
    assert!(is_focused("Find in Files"));
    assert_eq!(h.ws().layout.bottom, bottom, "the panel stays as it was");
    assert!(!h.has_button("Find in Files"));
    // Its own field has the keyboard.
    h.window("Find in Files", vec![Event::Text("needle".into())]);
    assert_eq!(h.ws().search.query.text, "needle");
    h.until("results", |h| {
        !h.ws().search.results.is_empty() && !h.ws().search.is_running()
    });
    h.frame(vec![]);
    // A result opens in the main window, which comes forward.
    h.window_click("Find in Files", "needle");
    let open = h.ws().editor.active_path().map(Path::to_path_buf);
    assert_eq!(open, Some(h.dir.join("notes.txt")));
    assert_eq!(focused(), None);
    h.type_text("X");
    assert!(h.doc_text().contains('X'), "ready to type in the editor");
    assert_eq!(titles(), ["Find in Files"], "still floating");
    // The tick and the strip's icon say it's showing.
    h.menu(Cmd::ToggleProblems);
    h.frame(vec![]);
    h.float("Errors");
    assert!(h.app.menu_checks().problems);
    h.focus(None);
    h.menu(Cmd::ToggleProblems);
    h.frame(vec![]);
    assert!(is_focused("Errors"), "brought forward, not hidden");
    assert_eq!(titles().len(), 2);
}

#[test]
fn a_reopened_project_has_its_floating_tabs_docked() {
    let mut h = Harness::windowed("float-session", &[]);
    h.ws().layout.show_bottom(BottomTool::Find);
    h.ws().layout.show_bottom(BottomTool::Problems);
    h.float("Find in Files");
    let (ctx, dir) = (h.ctx.clone(), h.dir.clone());
    h.app.handle(&ctx, Action::CloseProject);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
    assert!(titles().is_empty(), "windows go with their project");
    h.app.reopen(&ctx, dir);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(titles().is_empty());
    let tools = [BottomTool::Find, BottomTool::Problems];
    assert_eq!(h.ws().layout.tools, tools);
    assert!(h.has_button("Find in Files"));
}

#[test]
fn the_debug_window_and_its_terminal_work_floating() {
    if crate::dap::find_dlv("").is_none() {
        return;
    }
    let go = "package main\n\nfunc main() {\n\tname := \"ada\"\n\tprintln(name)\n}\n";
    let mut h = Harness::windowed(
        "float-debug",
        &[
            ("go.mod", "module example.com/r\n\ngo 1.21\n"),
            ("Makefile", DEBUG_MAKEFILE),
        ],
    );
    fs::write(h.dir.join("main.go"), go).unwrap();
    h.wait(3.0);
    h.ws().watches.list.push("name".into());
    let path = h.dir.join("main.go");
    h.ws().breakpoints.entry(path).or_default().insert(4);
    h.ws().layout.show_bottom(BottomTool::Debug);
    h.frame(vec![]);
    h.float("Debug");
    h.focus(None);
    h.menu(Cmd::Debug);
    h.debug_until("stop", |h| h.paused_at() == Some(4));
    assert_eq!(titles(), ["Debug"], "stays where it is");
    assert!(h.strip("Debug").is_none());
    assert_eq!(focused(), None, "and doesn't take the keyboard");
    h.debug_until("the watch", |_| {
        with_window("Debug", |w| format!("{:?}", w.nodes).contains("ada"))
    });
    // The link finds the terminal docked…
    h.ws().layout.bottom = None;
    h.window_click("Debug", "Output in");
    assert_eq!(h.ws().layout.bottom, Some(BottomTool::Terminal));
    assert_eq!(focused(), None);
    // …and floating.
    let tab = h.ws().terminal.tabs.last().unwrap().label();
    h.float(&tab);
    h.focus(Some("Debug"));
    h.window_click("Debug", "Output in");
    h.frame(vec![]);
    assert!(is_focused(&tab));
    h.window_click("Debug", "Reattach");
    assert_eq!(h.paused_at(), Some(4), "the session carries on");
    h.menu(Cmd::Stop);
    h.debug_until("the end", |h| h.debug_ended() && !h.tab_busy("debug"));
}

#[test]
fn settings_plugins_is_the_plugin_editor() {
    let mut h = Harness::windowed("plugin-editor-in-settings", &[]);
    h.app.settings.plugins = vec![crate::plugins::Plugin {
        name: "Shout".into(),
        command: "cat".into(),
        ..Default::default()
    }];
    h.app.handle(&h.ctx.clone(), Action::PluginEditor);
    h.settle();
    h.settle();
    let title = titles().pop().expect("the Settings window");
    assert_eq!(title, "Settings", "no window of its own");
    let shows = |label: &str| {
        with_window(&title, |w| {
            w.nodes
                .iter()
                .any(|(_, n)| n.label().is_some_and(|l| l.contains(label)))
        })
    };
    assert!(shows("Shout"), "your plugins, in Settings");
}

#[test]
fn a_plugins_icon_and_pin_are_chosen_in_the_plugin_editor() {
    // Its window drawn inside the main one, so the strip and the list are
    // on one screen.
    let mut h = Harness::with_files("plugin-icon-picker", &[]);
    h.app.settings.plugins = vec![crate::plugins::Plugin {
        name: "Shout".into(),
        command: "cat".into(),
        ..Default::default()
    }];
    h.app.handle(&h.ctx.clone(), Action::PluginEditor);
    h.settle();
    h.settle();
    let pin = h.node_with_text("Tool strip button").expect("the switch");
    h.press_node(pin);
    assert!(h.app.settings.plugins[0].pinned);
    h.settle();
    let in_strip = h
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some("Shout"))
        .count();
    assert_eq!(in_strip, 2, "in the list, and in the strip at once");
    h.click("Change the icon and colour");
    h.click("Lightning");
    assert_eq!(h.app.settings.plugins[0].icon, "lightning");
    h.settle();
    assert!(!h.has_button("Wrench"), "the picker closes");
    // Back to the generic one.
    h.click("Change the icon and colour");
    h.click("Plugin");
    assert_eq!(h.app.settings.plugins[0].icon, "");
}

#[test]
fn appearance_theme_rename_reset_and_undo() {
    let mut h = Harness::windowed("appearance-rename-reset", &[]);
    h.app.settings.theme_mut().palette.cyan = egui::Color32::from_rgb(12, 34, 56);
    h.app.handle(&h.ctx.clone(), Action::Settings);
    h.settle();
    h.window_click("Settings", "Duplicate");
    assert_eq!(h.app.settings.appearance.theme, "Default copy");

    h.window_click("Settings", "Rename…");
    h.window(
        "Settings",
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(
        h.app.settings_ui.open,
        "Escape cancels the rename, not Settings"
    );
    assert_eq!(h.app.settings.appearance.theme, "Default copy");

    h.window_click("Settings", "Rename…");
    h.window(
        "Settings",
        vec![
            Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            },
            Event::Text("Night".into()),
        ],
    );
    h.window("Settings", vec![enter()]);
    assert_eq!(h.app.settings.appearance.theme, "Night");

    h.window_click("Settings", "Reset to Default");
    assert_eq!(
        h.app.settings.theme().palette,
        crate::settings::Palette::default()
    );
    h.window_click("Settings", "Undo");
    assert_eq!(
        h.app.settings.theme().palette.cyan,
        egui::Color32::from_rgb(12, 34, 56)
    );
    assert_eq!(
        h.app.settings.themes["Default"].palette.cyan,
        egui::Color32::from_rgb(12, 34, 56)
    );
    h.window_click("Settings", "Change Accent colour");
    let hex_field = with_window("Settings", |w| {
        w.nodes
            .iter()
            .find(|(_, node)| {
                node.supports_action(accesskit::Action::SetValue) && node.value() == Some("#0C2238")
            })
            .map(|(id, _)| *id)
    })
    .expect("the editable hex field");
    for (text, expected) in [
        ("#12", egui::Color32::from_rgb(12, 34, 56)),
        ("#112233", egui::Color32::from_rgb(17, 34, 51)),
    ] {
        h.window(
            "Settings",
            vec![Event::AccessKitActionRequest(accesskit::ActionRequest {
                action: accesskit::Action::SetValue,
                target_tree: accesskit::TreeId::ROOT,
                target_node: hex_field,
                data: Some(accesskit::ActionData::Value(text.into())),
            })],
        );
        assert_eq!(h.app.settings.theme().palette.cyan, expected);
    }
    h.window_click("Settings", "Default");
    assert_eq!(
        h.app.settings.theme().palette.cyan,
        crate::settings::Palette::default().cyan
    );
    h.app.settings.theme_mut().palette = Default::default();
    h.app.settings.appearance.theme = "Default".into();
    h.app.settings.theme_mut().palette = Default::default();
    h.frame(vec![]);
}

// ---- several windows (#28) ------------------------------------------------

/// Another project, in a folder of its own.
fn second_project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("acky-app-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("main.go"), "package main\n").unwrap();
    dir.canonicalize().unwrap()
}

fn edit_active(ws: &mut Workspace) {
    let id = ws.editor.active_doc().unwrap().id;
    ws.editor
        .doc_mut(id)
        .unwrap()
        .text
        .insert_str(0, "// edited\n");
}

fn title_of(dir: &Path) -> String {
    format!(
        "{} — ackyDevelop",
        dir.file_name().unwrap().to_string_lossy()
    )
}

impl Harness {
    /// Open a project as the menu or Welcome screen would, from the window
    /// being drawn (the main one, between frames).
    fn open_project(&mut self, dir: &Path) {
        let ctx = self.ctx.clone();
        self.app
            .handle(&ctx, Action::OpenProject(dir.to_path_buf()));
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    /// The workspace in another window.
    fn other_ws(&mut self, i: usize) -> &mut Workspace {
        match &mut self.app.others[i].screen {
            Screen::Workspace(ws) => ws,
            Screen::Welcome(_) => panic!("expected a workspace in window {i}"),
        }
    }
}

#[test]
fn open_recent_from_a_project_opens_a_new_window() {
    let mut h = Harness::windowed("mw-open", &[]);
    let other = second_project("mw-open-b");
    h.open_project(&other);
    assert!(titles().contains(&title_of(&other)), "{:?}", titles());
    let dir = h.dir.clone();
    assert_eq!(
        h.ws().project.path,
        dir,
        "the first window keeps its project"
    );
    assert_eq!(h.other_ws(0).project.path, other);
}

#[test]
fn a_project_already_open_is_focused_not_opened_twice() {
    let mut h = Harness::windowed("mw-twice", &[]);
    let other = second_project("mw-twice-b");
    h.open_project(&other);
    h.focus(None);
    h.open_project(&other);
    let title = title_of(&other);
    assert_eq!(titles().iter().filter(|t| **t == title).count(), 1);
    assert_eq!(h.app.others.len(), 1);
    assert!(is_focused(&title), "its window comes to the front");
    // The main window's own project, asked for again, opens nothing either.
    let dir = h.dir.clone();
    h.open_project(&dir);
    assert_eq!(h.app.others.len(), 1);
}

#[test]
fn new_window_opens_a_welcome_window() {
    let mut h = Harness::windowed("mw-new", &[]);
    h.menu(Cmd::NewWindow);
    h.frame(vec![]);
    assert!(
        titles().contains(&"ackyDevelop".to_owned()),
        "{:?}",
        titles()
    );
    assert!(matches!(h.app.others[0].screen, Screen::Welcome(_)));
    let dir = h.dir.clone();
    assert_eq!(h.ws().project.path, dir, "the first window is unchanged");
}

#[test]
fn from_welcome_a_project_opens_in_the_same_window() {
    let mut h = Harness::windowed("mw-welcome", &[]);
    h.menu(Cmd::NewWindow);
    h.frame(vec![]);
    let other = second_project("mw-welcome-b");
    h.app.others[0]
        .actions
        .push(Action::OpenProject(other.clone()));
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(h.app.others.len(), 1, "no third window");
    assert_eq!(h.other_ws(0).project.path, other);
    assert!(titles().contains(&title_of(&other)), "{:?}", titles());
}

#[test]
fn commands_act_on_the_focused_window_only() {
    let mut h = Harness::windowed("mw-focus", &[]);
    let other = second_project("mw-focus-b");
    h.open_project(&other);
    let (a, b) = (h.dir.join("main.go"), other.join("main.go"));
    h.other_ws(0).editor.open(&b);
    edit_active(h.ws());
    edit_active(h.other_ws(0));
    h.focus(Some(&title_of(&other)));
    h.menu(Cmd::Save);
    h.frame(vec![]);
    assert_eq!(fs::read_to_string(&b).unwrap(), "// edited\npackage main\n");
    assert_eq!(
        fs::read_to_string(&a).unwrap(),
        "package main\n",
        "not the other window's"
    );
}

#[test]
fn a_worktree_opens_in_a_window_of_this_app() {
    let mut h = Harness::windowed("mw-worktree", &[]);
    let tree = second_project("mw-worktree-b");
    h.ws().open_elsewhere = Some(tree.clone());
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(h.other_ws(0).project.path, tree);
    assert!(titles().contains(&title_of(&tree)), "{:?}", titles());
}

#[test]
fn closing_a_second_window_leaves_the_first() {
    let mut h = Harness::windowed("mw-close", &[]);
    let other = second_project("mw-close-b");
    h.open_project(&other);
    with_window(&title_of(&other), |w| w.close = true);
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert!(!titles().contains(&title_of(&other)), "{:?}", titles());
    assert!(h.app.others.is_empty());
    let dir = h.dir.clone();
    assert_eq!(h.ws().project.path, dir);
    assert!(!h.app.allow_close);
}

#[test]
fn close_window_from_the_menu_asks_about_that_windows_unsaved_changes() {
    let mut h = Harness::windowed("mw-close-menu", &[]);
    let other = second_project("mw-close-menu-b");
    h.open_project(&other);
    h.other_ws(0).editor.open(&other.join("main.go"));
    edit_active(h.other_ws(0));
    let title = title_of(&other);
    h.focus(Some(&title));
    h.menu(Cmd::CloseWindow);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(titles().contains(&title), "it asks first");
    h.window_click(&title, "Don’t Save");
    h.frame(vec![]);
    assert!(h.app.others.is_empty());
    assert!(h.app.root_open);
    assert_eq!(
        fs::read_to_string(other.join("main.go")).unwrap(),
        "package main\n"
    );
}

#[test]
fn closing_the_root_window_hides_it_and_the_app_keeps_running() {
    let mut h = Harness::windowed("mw-root", &[]);
    let other = second_project("mw-root-b");
    h.open_project(&other);
    h.focus(None);
    h.run(vec![], true);
    assert!(h.commands.contains(&ViewportCommand::CancelClose));
    h.frame(vec![]);
    assert!(!h.app.root_open);
    assert!(!h.commands.contains(&ViewportCommand::Close));
    assert!(
        titles().contains(&title_of(&other)),
        "the other window stays"
    );
    // A new window fills the root's place rather than making another.
    h.focus(Some(&title_of(&other)));
    h.menu(Cmd::NewWindow);
    assert!(
        h.commands.contains(&ViewportCommand::Visible(true)),
        "{:?}",
        h.commands
    );
    h.frame(vec![]);
    assert!(h.app.root_open);
    assert_eq!(h.app.others.len(), 1);
    assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
}

#[test]
fn closing_the_last_window_leaves_the_app_running_with_no_windows() {
    let mut h = Harness::windowed("mw-last", &[]);
    h.run(vec![], true);
    assert!(h.commands.contains(&ViewportCommand::CancelClose));
    assert!(
        h.commands.contains(&ViewportCommand::Visible(false)),
        "{:?}",
        h.commands
    );
    h.frame(vec![]);
    assert!(!h.app.root_open);
    assert!(!h.app.allow_close);
    assert!(!h.commands.contains(&ViewportCommand::Close));
    // Its project is closed, not kept running out of sight.
    assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
}

/// #147: the hidden root window is reused for the next window, and it
/// isn't left zoomed or full screen as the last one was.
#[test]
fn the_next_window_in_the_hidden_root_starts_unzoomed_at_the_default_size() {
    let mut h = Harness::windowed("mw-reset", &[]);
    h.fullscreen = true;
    h.run(vec![], true);
    h.frame(vec![]);
    assert!(!h.app.root_open);
    h.menu(Cmd::NewWindow);
    assert!(h.commands.contains(&ViewportCommand::Visible(true)));
    for reset in [
        ViewportCommand::Fullscreen(false),
        ViewportCommand::Maximized(false),
        ViewportCommand::InnerSize(crate::app::app_window::DEFAULT_SIZE),
    ] {
        assert!(h.commands.contains(&reset), "{reset:?}: {:?}", h.commands);
    }
}

/// A project with a saved place goes there instead, full screen if it was.
#[test]
fn a_project_reopened_in_the_hidden_root_goes_where_it_was() {
    let mut h = Harness::windowed("mw-reset-saved", &[]);
    let dir = h.dir.clone();
    let window = crate::session::Window {
        x: 40.0,
        y: 50.0,
        width: 900.0,
        height: 600.0,
        fullscreen: true,
        ..Default::default()
    };
    h.run(vec![], true);
    h.frame(vec![]);
    assert!(!h.app.root_open);
    let mut saved = crate::session::load(&dir);
    saved.window = Some(window);
    crate::session::save(&dir, &saved);
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::OpenProject(dir));
    let mut sent = Vec::new();
    for _ in 0..3 {
        h.frame(vec![]);
        sent.extend(h.commands.clone());
    }
    assert!(h.app.root_open);
    let default = ViewportCommand::InnerSize(crate::app::app_window::DEFAULT_SIZE);
    assert!(!sent.contains(&default), "{sent:?}");
    assert!(
        sent.contains(&ViewportCommand::InnerSize(egui::vec2(900.0, 600.0))),
        "{sent:?}"
    );
    assert!(
        sent.contains(&ViewportCommand::Fullscreen(true)),
        "{sent:?}"
    );
}

/// #145: clicking the Dock icon with no window open brings back a Welcome
/// window, in the hidden root.
#[test]
fn a_dock_click_with_no_window_open_opens_a_welcome_window() {
    let mut h = Harness::windowed("mw-reopen", &[]);
    h.run(vec![], true);
    h.frame(vec![]);
    assert!(!h.app.root_open);
    // What the app delegate's reopen method notes, on this thread.
    crate::menu::REOPENED.set(true);
    h.frame(vec![]);
    assert!(
        h.commands.contains(&ViewportCommand::Visible(true)),
        "{:?}",
        h.commands
    );
    h.frame(vec![]);
    assert!(h.app.root_open);
    assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
    assert!(!crate::menu::reopened(), "once");
    h.frame(vec![]);
    assert!(h.app.others.is_empty(), "no second window");
}

#[test]
fn quit_asks_each_window_and_cancel_stops_it() {
    let mut h = Harness::windowed("mw-quit", &[]);
    let other = second_project("mw-quit-b");
    h.open_project(&other);
    h.other_ws(0).editor.open(&other.join("main.go"));
    edit_active(h.ws());
    edit_active(h.other_ws(0));
    h.menu(Cmd::Quit);
    h.frame(vec![]);
    h.settle();
    h.click("Don’t Save");
    for _ in 0..3 {
        h.frame(vec![]);
    }
    let title = title_of(&other);
    assert!(is_focused(&title), "the next window asking comes forward");
    h.window_click(&title, "Cancel");
    for _ in 0..3 {
        h.frame(vec![]);
        assert!(!h.commands.contains(&ViewportCommand::Close));
    }
    assert!(!h.app.allow_close);
    assert_eq!(h.app.others.len(), 1);
    assert!(h.app.root_open);
}

#[test]
fn quit_with_two_windows_closes_the_app_once_both_are_answered() {
    let mut h = Harness::windowed("mw-quit-all", &[]);
    let other = second_project("mw-quit-all-b");
    h.open_project(&other);
    h.other_ws(0).editor.open(&other.join("main.go"));
    edit_active(h.other_ws(0));
    h.menu(Cmd::Quit);
    h.frame(vec![]);
    h.frame(vec![]);
    h.window_click(&title_of(&other), "Save All");
    h.frame(vec![]);
    assert!(h.app.allow_close);
    assert_eq!(
        fs::read_to_string(other.join("main.go")).unwrap(),
        "// edited\npackage main\n"
    );
}

#[test]
fn a_closed_windows_file_dialog_never_lands_elsewhere() {
    let mut h = Harness::windowed("mw-dialog", &[]);
    let other = second_project("mw-dialog-b");
    let elsewhere = second_project("mw-dialog-c");
    h.open_project(&other);
    let (tx, rx) = std::sync::mpsc::channel();
    h.app.others[0].dialog = Some((rx, DialogFor::OpenFolder));
    with_window(&title_of(&other), |w| w.close = true);
    for _ in 0..3 {
        h.frame(vec![]);
    }
    let _ = tx.send(Some(elsewhere.clone()));
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert!(h.app.others.is_empty());
    assert!(!titles().contains(&title_of(&elsewhere)));
    let dir = h.dir.clone();
    assert_eq!(h.ws().project.path, dir);
}

// ---- no windows open (#28) --------------------------------------------------

/// Close the only window: the app runs on with nothing on screen.
fn no_windows(name: &str) -> Harness {
    let mut h = Harness::windowed(name, &[]);
    h.run(vec![], true);
    h.frame(vec![]);
    assert!(!h.app.root_open);
    h
}

#[test]
fn wakes_only_when_no_window_is_visible() {
    assert!(crate::menu::wakes(false, 0));
    assert!(!crate::menu::wakes(true, 0));
    assert!(!crate::menu::wakes(false, 1));
}

#[test]
fn with_no_windows_new_window_from_the_menu_brings_one_back() {
    let mut h = no_windows("mw-none-new");
    h.menu(Cmd::NewWindow);
    assert!(
        h.commands.contains(&ViewportCommand::Visible(true)),
        "{:?}",
        h.commands
    );
    h.frame(vec![]);
    assert!(h.app.root_open);
    assert!(h.app.others.is_empty(), "one window, not two");
    assert!(matches!(h.app.win.screen, Screen::Welcome(_)));
}

#[test]
fn with_no_windows_open_recent_opens_the_project_in_a_window() {
    let mut h = no_windows("mw-none-recent");
    let other = second_project("mw-none-recent-b");
    h.open_project(&other);
    assert!(h.app.root_open);
    assert!(h.app.others.is_empty());
    assert_eq!(h.ws().project.path, other);
}

#[test]
fn with_no_windows_open_shows_a_window_for_the_folder_dialog() {
    let mut h = no_windows("mw-none-open");
    h.menu(Cmd::Open);
    h.frame(vec![]);
    assert!(h.app.root_open, "the dialog has a window to belong to");
    assert!(h.app.others.is_empty());
}

#[test]
fn with_no_windows_settings_opens_and_no_empty_window_shows() {
    let mut h = no_windows("mw-none-settings");
    h.menu(Cmd::Settings);
    assert!(
        !h.commands.contains(&ViewportCommand::Visible(true)),
        "{:?}",
        h.commands
    );
    assert!(
        h.commands.contains(&ViewportCommand::Visible(false)),
        "{:?}",
        h.commands
    );
    h.frame(vec![]);
    assert!(!h.app.root_open);
    assert!(h.app.settings_ui.open);
}

#[test]
fn a_command_in_a_floated_tab_acts_on_that_tabs_window() {
    let mut h = Harness::windowed("mw-float-focus", &[]);
    let other = second_project("mw-float-focus-b");
    h.open_project(&other);
    h.other_ws(0).layout.show_bottom(BottomTool::Find);
    h.other_ws(0).float(Tab::Tool(BottomTool::Find));
    for _ in 0..4 {
        h.frame(vec![]);
    }
    h.focus(Some("Find in Files"));
    h.menu(Cmd::CloseTab);
    h.frame(vec![]);
    assert_eq!(h.docs(), 1, "the main window's tab stays open");
}

#[test]
fn a_window_that_reuses_the_root_slot_takes_its_own_title() {
    let mut h = no_windows("mw-root-title");
    h.menu(Cmd::NewWindow);
    let welcome = ViewportCommand::Title("ackyDevelop".to_owned());
    assert!(h.commands.contains(&welcome), "{:?}", h.commands);
}

#[test]
fn only_a_platform_with_a_menu_bar_runs_on_with_no_windows() {
    assert_eq!(
        crate::menu::runs_without_windows(),
        cfg!(target_os = "macos")
    );
}

// ---- one MCP server for every window (#28) ----------------------------------

use crate::mcp::route::Target;
use serde_json::json;

fn named(dir: &Path) -> Target {
    Target::Name(dir.file_name().unwrap().to_string_lossy().into_owned())
}

/// A button whose label is `label` in the window called `title`.
fn window_has(title: &str, label: &str) -> bool {
    with_window(title, |w| {
        w.nodes
            .iter()
            .any(|(_, n)| n.role() == accesskit::Role::Button && n.label() == Some(label))
    })
}

impl Harness {
    /// The MCP server on for real, its sockets somewhere short-lived.
    fn mcp_on(&mut self) -> tempfile::TempDir {
        let place = tempfile::Builder::new()
            .prefix("am")
            .tempdir_in("/tmp")
            .unwrap();
        self.app.mcp.set_dir(place.path().join("mcp"));
        self.app.settings.mcp.port = 0;
        self.app.settings.mcp.enabled = true;
        self.frame(vec![]);
        assert!(self.app.mcp.is_on());
        place
    }
}

#[test]
fn calls_go_to_the_window_with_their_project() {
    let mut h = Harness::windowed("mw-mcp-route", &[("only_a.txt", "from a\n")]);
    let other = second_project("mw-mcp-route-b");
    fs::write(other.join("only_b.txt"), "from b\n").unwrap();
    h.open_project(&other);
    let here = named(&h.dir.clone());
    let read = |path: &str| json!({"path": path});
    let pending = h.send_to(here.clone(), "read_file", read("only_a.txt"));
    assert!(h.answer(&pending).unwrap().contains("from a"));
    let pending = h.send_to(named(&other), "read_file", read("only_b.txt"));
    assert!(h.answer(&pending).unwrap().contains("from b"));
    // Each answers for its own project only.
    let pending = h.send_to(here, "read_file", read("only_b.txt"));
    assert!(h.answer(&pending).is_err());
}

#[test]
fn a_question_for_a_background_window_brings_it_forward_and_shows_there() {
    let mut h = Harness::windowed("mw-mcp-ask", &[]);
    let other = second_project("mw-mcp-ask-b");
    h.open_project(&other);
    h.focus(None);
    let title = title_of(&other);
    assert!(!is_focused(&title));
    let command = json!({"command": "echo hi"});
    let _pending = h.send_to(named(&other), "run_command", command);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(is_focused(&title), "its window comes to the front to ask");
    assert!(window_has(&title, "Allow"), "asked in that window");
    assert!(!h.has_button("Allow"), "not in the main window");
}

#[test]
fn always_in_one_window_allows_nothing_in_another() {
    let mut h = Harness::windowed("mw-mcp-always", &[]);
    let other = second_project("mw-mcp-always-b");
    h.open_project(&other);
    h.focus(None);
    let here = named(&h.dir.clone());
    let pending = h.send_to(here, "run_command", json!({"command": "echo one"}));
    h.wait(1.0);
    h.click("Always for this session");
    assert!(h.answer(&pending).is_ok());
    let command = json!({"command": "echo two"});
    let pending = h.send_to(named(&other), "run_command", command);
    for _ in 0..4 {
        h.frame(vec![]);
    }
    assert!(pending.answer.try_recv().is_err(), "still asking");
    assert!(window_has(&title_of(&other), "Allow"));
}

#[test]
fn closing_a_window_answers_its_waiting_calls() {
    let mut h = Harness::windowed("mw-mcp-close", &[]);
    let other = second_project("mw-mcp-close-b");
    h.open_project(&other);
    let command = json!({"command": "echo hi"});
    let pending = h.send_to(named(&other), "run_command", command);
    with_window(&title_of(&other), |w| w.close = true);
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert!(h.app.others.is_empty());
    assert_eq!(h.answer(&pending), Err("The project was closed".into()));
}

#[test]
fn with_no_windows_the_server_runs_and_refuses_then_works_again() {
    let mut h = Harness::windowed("mw-mcp-none", &[("a.txt", "hello\n")]);
    let _place = h.mcp_on();
    let dir = h.dir.clone();
    h.run(vec![], true);
    h.frame(vec![]);
    assert!(!h.app.root_open);
    assert!(h.app.mcp.is_on(), "still running with no windows");
    let pending = h.send_to(named(&dir), "read_file", json!({"path": "a.txt"}));
    assert_eq!(
        h.answer(&pending),
        Err("No project is open in ackyDevelop".into())
    );
    h.open_project(&dir);
    let pending = h.send_to(named(&dir), "read_file", json!({"path": "a.txt"}));
    assert!(h.answer(&pending).unwrap().contains("hello"));
}

#[test]
fn turning_it_off_answers_every_window() {
    let mut h = Harness::windowed("mw-mcp-off", &[]);
    let _place = h.mcp_on();
    let other = second_project("mw-mcp-off-b");
    h.open_project(&other);
    let here = named(&h.dir.clone());
    let one = h.send_to(here, "run_command", json!({"command": "echo one"}));
    let command = json!({"command": "echo two"});
    let two = h.send_to(named(&other), "run_command", command);
    h.app.settings.mcp.enabled = false;
    h.frame(vec![]);
    assert!(!h.app.mcp.is_on());
    let off = Err("The MCP server was turned off".to_owned());
    assert_eq!(h.answer(&one), off);
    assert_eq!(h.answer(&two), off);
}

#[test]
fn close_window_is_greyed_with_no_windows_open() {
    let mut h = Harness::windowed("mw-close-grey", &[]);
    let ctx = h.ctx.clone();
    let state = h.app.command_state(&ctx);
    assert!(commands::available(Cmd::CloseWindow, &state).is_ok());
    h.run(vec![], true);
    h.frame(vec![]);
    assert!(!h.app.root_open);
    let state = h.app.command_state(&ctx);
    assert_eq!(
        commands::available(Cmd::CloseWindow, &state),
        Err("No window open")
    );
}

#[test]
fn a_cancelled_quit_keeps_the_tabs_of_windows_that_said_dont_save() {
    let mut h = Harness::windowed("mw-quit-keep", &[]);
    let other = second_project("mw-quit-keep-b");
    h.open_project(&other);
    h.other_ws(0).editor.open(&other.join("main.go"));
    edit_active(h.ws());
    edit_active(h.other_ws(0));
    let tabs = h.ws().editor.docs.len();
    h.menu(Cmd::Quit);
    h.frame(vec![]);
    h.settle();
    h.click("Don’t Save");
    for _ in 0..3 {
        h.frame(vec![]);
    }
    h.window_click(&title_of(&other), "Cancel");
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(h.ws().editor.docs.len(), tabs, "its tabs are still there");
    assert!(h.ws().editor.any_dirty(), "and its unsaved edits");
    // Quit again: it asks again.
    h.focus(None);
    h.menu(Cmd::Quit);
    h.frame(vec![]);
    h.settle();
    assert!(h.has_button("Don’t Save"), "asked again");
}

/// Focus sent to window `id` over a few frames.
fn raised(h: &mut Harness, id: ViewportId) -> bool {
    let mut seen = false;
    for _ in 0..3 {
        seen |= COMMANDS.with_borrow(|all| {
            all.iter()
                .any(|(to, c)| *to == id && *c == ViewportCommand::Focus)
        });
        h.frame(vec![]);
    }
    seen
}

#[test]
fn window_commands_in_a_floated_tab_leave_its_main_window_behind() {
    let mut h = Harness::windowed("mw-float-window", &[]);
    let other = second_project("mw-float-window-b");
    h.open_project(&other);
    h.other_ws(0).layout.show_bottom(BottomTool::Find);
    h.other_ws(0).float(Tab::Tool(BottomTool::Find));
    for _ in 0..4 {
        h.frame(vec![]);
    }
    let main = h.app.others[0].viewport;
    h.focus(Some("Find in Files"));
    h.app.queue(Cmd::NewWindow);
    assert!(!raised(&mut h, main), "New Window doesn't raise it first");
    h.focus(Some("Find in Files"));
    h.app.queue(Cmd::CloseWindow);
    assert!(!raised(&mut h, main), "nor does Close Window");
    assert_eq!(h.app.others.len(), 1, "it closed; the new one is open");
}

#[test]
fn waking_from_no_windows_shows_the_window_once_its_project_is_drawn() {
    let mut h = no_windows("mw-none-blank");
    let other = second_project("mw-none-blank-b");
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::OpenProject(other.clone()));
    let mut shown_with = None;
    for _ in 0..8 {
        let waiting = h.app.root_reveal.is_some() || !h.app.root_open;
        h.frame(vec![]);
        if waiting && h.app.root_open && h.app.root_reveal.is_none() {
            shown_with = Some(matches!(h.app.win.screen, Screen::Workspace(_)));
            break;
        }
        assert!(
            !(h.app.root_open && h.app.root_reveal.is_none()),
            "shown before anything was drawn in it"
        );
    }
    assert_eq!(shown_with, Some(true), "shown, with its project drawn");
}

// ---- final review fixes ------------------------------------------------------

#[test]
fn a_call_in_flight_when_mcp_is_turned_off_never_runs() {
    let mut h = Harness::windowed("mw-mcp-flight", &[]);
    let _place = h.mcp_on();
    let (reply, answer) = std::sync::mpsc::channel();
    let call = crate::mcp::server::Call {
        client: "Tester".into(),
        tool: "run_command".into(),
        args: json!({"command": "echo late"}),
        reply,
        gone: Default::default(),
        to: named(&h.dir.clone()),
    };
    h.app.mcp.sender().send(call).unwrap();
    h.app.settings.mcp.enabled = false;
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(!h.has_button("Allow"), "no question once it's off");
    assert_eq!(
        answer.try_recv(),
        Ok(Err("The MCP server was turned off".into()))
    );
}

#[test]
fn a_quit_that_stops_without_cancel_still_asks_before_closing() {
    let mut h = Harness::windowed("mw-quit-stuck", &[]);
    let other = second_project("mw-quit-stuck-b");
    h.open_project(&other);
    h.other_ws(0).editor.open(&other.join("main.go"));
    edit_active(h.ws());
    edit_active(h.other_ws(0));
    h.menu(Cmd::Quit);
    h.frame(vec![]);
    h.settle();
    h.click("Don’t Save");
    for _ in 0..3 {
        h.frame(vec![]);
    }
    // The quit ends some other way than Cancel.
    h.app.quitting = false;
    h.app.others[0].leaving = None;
    for _ in 0..2 {
        h.frame(vec![]);
    }
    h.focus(None);
    h.menu(Cmd::CloseWindow);
    h.frame(vec![]);
    h.settle();
    assert!(h.has_button("Don’t Save"), "its edits are asked about");
}

#[test]
fn activity_lines_say_which_window_s_project_they_came_from() {
    let mut h = Harness::windowed("mw-activity", &[]);
    let other = second_project("mw-activity-b");
    h.open_project(&other);
    h.other_ws(0).editor.open(&other.join("main.go"));
    edit_active(h.ws());
    edit_active(h.other_ws(0));
    // Each window saves from its own frame.
    h.app.win.actions.push(Action::Command(Cmd::SaveAll));
    h.app.others[0].actions.push(Action::Command(Cmd::SaveAll));
    for _ in 0..3 {
        h.frame(vec![]);
    }
    let name = |dir: &Path| dir.file_name().unwrap().to_string_lossy().into_owned();
    let mut saved: Vec<_> = crate::activity::newest_first()
        .into_iter()
        .filter(|e| e.text == "Saved main.go")
        .filter_map(|e| e.project)
        .filter(|p| p.contains("mw-activity"))
        .collect();
    saved.sort();
    let mut want = vec![name(&h.dir), name(&other)];
    want.sort();
    assert_eq!(saved, want);
    assert!(crate::activity::many_projects());
}

/// #152: `open -a ackyDevelop main.go` with its project open: a tab in
/// that window, no new window.
#[test]
fn a_file_handed_over_opens_in_the_window_with_its_project() {
    let mut h = Harness::windowed("open-with-file", &[("pkg/util.go", "package pkg\n")]);
    let file = h.dir.join("pkg/util.go");
    crate::menu::OPENED.with_borrow_mut(|o| o.push(file.clone()));
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.ws().editor.active_path(), Some(file.as_path()));
    assert!(h.app.others.is_empty() && h.app.opening.is_empty());
}

/// #152: a file from elsewhere opens its folder in a new window, with the
/// file in a tab; a folder that's open already only comes forward.
#[test]
fn a_file_from_elsewhere_opens_its_folder_in_a_new_window() {
    let mut h = Harness::windowed("open-with-other", &[]);
    let other = h.dir.with_file_name(format!("{}-other", h.dir.display()));
    let _ = std::fs::remove_dir_all(&other);
    std::fs::create_dir_all(&other).unwrap();
    let other = other.canonicalize().unwrap();
    std::fs::write(other.join("notes.md"), "# notes\n").unwrap();
    crate::menu::OPENED.with_borrow_mut(|o| o.push(other.join("notes.md")));
    for _ in 0..4 {
        h.frame(vec![]);
    }
    assert_eq!(h.app.others.len(), 1);
    let Screen::Workspace(ws) = &h.app.others[0].screen else {
        panic!("no project in the new window");
    };
    assert_eq!(ws.project.path, other);
    assert_eq!(
        ws.editor.active_path(),
        Some(other.join("notes.md").as_path())
    );
    let dir = h.dir.clone();
    crate::menu::OPENED.with_borrow_mut(|o| o.push(dir));
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert_eq!(h.app.others.len(), 1, "no window for a project that's open");
    let _ = std::fs::remove_dir_all(&other);
}

/// #152: a folder handed over with no window open comes up in the hidden
/// root, woken for it.
#[test]
fn a_folder_handed_over_with_no_window_open_opens_in_the_root() {
    let mut h = Harness::windowed("open-with-hidden", &[]);
    let dir = h.dir.clone();
    h.run(vec![], true);
    h.frame(vec![]);
    assert!(!h.app.root_open);
    crate::menu::OPENED.with_borrow_mut(|o| o.push(dir.clone()));
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert!(h.app.root_open);
    let Screen::Workspace(ws) = &h.app.win.screen else {
        panic!("no project in the root");
    };
    assert_eq!(ws.project.path, dir);
}
