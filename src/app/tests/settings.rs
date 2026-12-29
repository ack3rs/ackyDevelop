//! Settings: the window, its pages and the palette finding them.

use super::*;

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
fn about_links_to_the_website_under_the_version() {
    let mut h = Harness::new("about-site");
    h.app.settings_ui.open = true;
    h.app.settings_ui.show_pane(settings_window::Pane::About);
    for _ in 0..4 {
        h.frame(vec![]);
    }
    let bounds = |h: &Harness, text: &str| {
        h.nodes
            .iter()
            .find(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
            .and_then(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("{text}"))
    };
    let version = bounds(&h, concat!("Version ", env!("CARGO_PKG_VERSION")));
    let link = bounds(&h, "www.acky.com/ackydevelop");
    assert!(link.y0 >= version.y1, "under the version");
    assert!(
        (link.x0 - version.x0).abs() < 1.0,
        "lined up with the version"
    );
    h.mouse_click("www.acky.com/ackydevelop");
    assert_eq!(h.app.opened_urls, ["https://www.acky.com/ackydevelop"]);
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
pub(super) fn prompt_harness(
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

pub(super) fn run_rewrite(h: &mut Harness) {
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
    h.frame(vec![]);
    let said = h.ws().notices.said.last().cloned().unwrap();
    assert_eq!(
        (said.title.as_str(), said.body.as_str()),
        ("Rewrite", "+1 line -1 line")
    );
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
    h.frame(vec![]);
    let said = h.ws().notices.said.last().cloned().unwrap();
    assert_eq!(
        (said.title.as_str(), said.body.as_str()),
        ("Rewrite", "+1 line")
    );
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

pub(super) fn ask_explain(h: &mut Harness) {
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
    h.app.settings.ai_profiles[0].endpoint = endpoint;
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
    // Asked of the same profile, as it is now.
    h.app.settings.ai_profiles[0].endpoint = endpoint;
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

// ---- Settings › Code Suggestions and AI Prompts choose a profile ------

pub(super) fn suggestions_page(h: &mut Harness) {
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(settings_window::Pane::Suggestions);
    for _ in 0..4 {
        h.frame(vec![]);
    }
}

fn prompts_page(h: &mut Harness) {
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(settings_window::Pane::AiPrompts);
    for _ in 0..4 {
        h.frame(vec![]);
    }
}

/// A profile of `kind`, nothing else set.
fn profile(
    id: &str,
    name: &str,
    kind: crate::settings::ProviderKind,
) -> crate::ai_profiles::Profile {
    crate::ai_profiles::Profile {
        id: id.into(),
        name: name.into(),
        kind,
        ..Default::default()
    }
}

/// Qwen Fast (completes code), Qwen Instruct (follows prompts), Grok.
fn three_profiles() -> Vec<crate::ai_profiles::Profile> {
    use crate::settings::ProviderKind;
    let mut fast = profile("qwen-fast", "Qwen Fast", ProviderKind::Local);
    fast.local.model = "qwen2.5-coder-0.5b".into();
    let mut instruct = profile("qwen-instruct", "Qwen Instruct", ProviderKind::Local);
    instruct.local.model = "qwen2.5-coder-1.5b-instruct".into();
    let mut grok = profile("grok", "Grok", ProviderKind::Chat);
    grok.endpoint = "https://api.x.ai/v1".into();
    grok.api_key = "k".into();
    grok.model = "grok-4.7".into();
    grok.cloud_ok = true;
    vec![fast, instruct, grok]
}

/// The value an accessible button says it holds.
fn value_of(h: &Harness, label: &str) -> Option<String> {
    let id = h.button(label)?;
    h.nodes
        .iter()
        .find(|(i, _)| *i == id)
        .and_then(|(_, n)| n.value().map(str::to_owned))
}

/// One profile, shown on Settings › AI Profiles.
fn one_profile(h: &mut Harness, kind: crate::settings::ProviderKind) {
    h.app.settings.ai_profiles = vec![profile("p", "P", kind)];
    profiles_page(h);
}

fn the_profile(h: &Harness) -> &crate::ai_profiles::Profile {
    &h.app.settings.ai_profiles[0]
}

#[test]
fn suggestions_pick_a_profile() {
    let mut h = Harness::new("suggest-profile");
    h.app.settings.ai_profiles = three_profiles();
    suggestions_page(&mut h);
    assert_eq!(value_of(&h, "Profile").as_deref(), Some("Choose a profile"));
    h.click("Profile");
    assert!(h.has_button("Set up profiles…"));
    h.click("Qwen Fast");
    assert_eq!(h.app.settings.suggestions.profile, "qwen-fast");
    assert_eq!(value_of(&h, "Profile").as_deref(), Some("Qwen Fast"));
    assert_eq!(h.app.settings.suggestions.delay_ms, 200);
    h.click("Profile");
    h.click("Grok");
    assert_eq!(h.app.settings.suggestions.profile, "grok");
    assert_eq!(
        h.app.settings.suggestions.delay_ms, 650,
        "cloud answers take longer"
    );
    assert!(h.has_text("Code you edit is sent to api.x.ai"));
    h.click("Profile");
    h.click("Set up profiles…");
    assert_eq!(h.app.settings_ui.pane(), settings_window::Pane::AiProfiles);
}

#[test]
fn prompt_picks_its_own_profile() {
    let mut h = Harness::new("prompt-profile");
    h.app.settings.ai_profiles = three_profiles();
    h.app.settings.ai.prompts.push(crate::ai_prompts::Prompt {
        title: "New Web Function".into(),
        prompt: "Write a handler".into(),
        ..Default::default()
    });
    let i = h.app.settings.ai.prompts.len() - 1;
    prompts_page(&mut h);
    assert!(!h.has_text("DEFAULT PROFILE"), "each prompt picks its own");
    assert!(!h.has_button("Default profile"));
    h.click("New Web Function");
    assert!(h.has_text("MODEL"));
    assert_eq!(value_of(&h, "Profile").as_deref(), Some("Choose a profile"));
    h.click("Profile");
    assert!(
        !h.has_button("Default · none chosen"),
        "no default to fall back on"
    );
    h.click("Grok");
    assert_eq!(h.app.settings.ai.prompts[i].profile, "grok");
    assert!(h.has_text("Code this prompt sends goes to api.x.ai"));
    assert_eq!(
        value_of(&h, "New Web Function").as_deref(),
        Some("Function · in the AI panel · Grok"),
        "the list says so"
    );
}

#[test]
fn completion_profiles_are_not_offered_for_prompts() {
    let mut h = Harness::new("prompt-profile-fim");
    h.app.settings.ai_profiles = three_profiles();
    prompts_page(&mut h);
    h.click("Profile");
    assert!(
        !h.has_button("Qwen Fast"),
        "it only completes code: not listed"
    );
    assert!(h.has_button("Qwen Instruct"), "it follows prompts");
    assert!(h.has_button("Grok"));
    assert!(h.has_text("LOCAL · STAYS ON THIS MAC"));
    assert!(
        !h.has_text("Greyed profiles only complete code"),
        "nothing is greyed"
    );
}

#[test]
fn with_no_local_model_that_chats_prompts_list_no_local_group() {
    let mut h = Harness::new("prompt-profile-no-local");
    h.app.settings.ai_profiles = three_profiles();
    h.app
        .settings
        .ai_profiles
        .retain(|p| p.id != "qwen-instruct");
    prompts_page(&mut h);
    h.click("Profile");
    assert!(
        !h.has_text("LOCAL · STAYS ON THIS MAC"),
        "nothing local can run a prompt"
    );
    assert!(!h.has_button("Qwen Fast"));
    assert!(h.has_button("Grok"));
}

#[test]
fn code_suggestions_still_lists_every_profile() {
    let mut h = Harness::new("suggest-profile-all");
    h.app.settings.ai_profiles = three_profiles();
    suggestions_page(&mut h);
    h.click("Profile");
    for name in ["Qwen Fast", "Qwen Instruct", "Grok"] {
        let b = h.button(name).unwrap_or_else(|| panic!("{name} listed"));
        assert!(!h.is_disabled(b), "{name}");
    }
}

#[test]
fn the_never_sent_note_can_be_closed_for_good() {
    const NOTE: &str = "Never sent, whatever a prompt asks for: .env and other secret files. Lines that look like secrets are hidden from a cloud provider.";
    let mut h = Harness::new("prompt-note");
    prompts_page(&mut h);
    assert!(h.has_text(NOTE));
    h.click("Close note");
    assert!(!h.has_text(NOTE));
    assert!(
        h.app
            .settings
            .dismissed
            .contains(&"ai-prompts-never-sent".to_owned())
    );
    let saved =
        crate::settings::Settings::from_toml(&toml::to_string_pretty(&h.app.settings).unwrap())
            .unwrap();
    assert!(
        saved
            .dismissed
            .contains(&"ai-prompts-never-sent".to_owned()),
        "kept"
    );
}

#[test]
fn a_fresh_install_chooses_nothing_for_you() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-none");
    suggestions_page(&mut h);
    assert_eq!(value_of(&h, "Profile").as_deref(), Some("Choose a profile"));
    assert!(h.app.settings.ai_profiles.is_empty());
    assert!(!h.has_text("MODEL ON THIS MAC"), "no provider's settings");
    // A new profile runs on this Mac, with no model chosen and nothing downloaded.
    profiles_page(&mut h);
    h.click("New Profile");
    h.frame(vec![]);
    assert_eq!(the_profile(&h).kind, ProviderKind::Local);
    assert_eq!(the_profile(&h).local.model, "");
    assert_eq!(h.app.settings.suggestions.profile, "", "not chosen for you");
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
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-none-cloud");
    one_profile(&mut h, ProviderKind::Local);
    h.click("Runs on");
    h.click("Anthropic");
    assert!(h.has_text("Send your code to Anthropic?"));
    h.click("Keep On this Mac");
    assert_eq!(the_profile(&h).kind, ProviderKind::Local);
    assert!(!the_profile(&h).cloud_ok);
}

#[test]
fn choosing_a_cloud_provider_asks_first() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-cloud");
    one_profile(&mut h, ProviderKind::Local);
    h.click("Runs on");
    h.click("Anthropic");
    assert!(h.has_text("Send your code to Anthropic?"));
    assert_eq!(
        the_profile(&h).kind,
        ProviderKind::Local,
        "not until you say"
    );
    h.click("Use Anthropic");
    assert_eq!(the_profile(&h).kind, ProviderKind::Anthropic);
    assert!(the_profile(&h).cloud_ok);
    // Agreed for Anthropic only: Google asks for itself.
    h.click("Runs on");
    h.click("Google");
    assert!(h.has_text("Send your code to Google?"));
    h.click("Use Google");
    assert_eq!(the_profile(&h).kind, ProviderKind::Google);
    assert!(the_profile(&h).cloud_ok);
}

#[test]
fn a_cloud_provider_says_where_code_goes() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-host");
    one_profile(&mut h, ProviderKind::Local);
    assert!(!h.has_text("Code you edit is sent to"));
    let p = &mut h.app.settings.ai_profiles[0];
    p.cloud_ok = true;
    p.kind = ProviderKind::Anthropic;
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_text("Code you edit is sent to api.anthropic.com"));
    let p = &mut h.app.settings.ai_profiles[0];
    p.kind = ProviderKind::Fim;
    p.endpoint = "https://codestral.mistral.ai/v1".into();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_text("Code you edit is sent to codestral.mistral.ai"));
}

#[test]
fn old_chat_settings_become_a_profile_without_asking() {
    let mut h = Harness::new("provider-old");
    let old = crate::settings::Settings::from_toml(
        "[suggestions]\nenabled = true\nendpoint = \"https://api.x.ai/v1\"\nmodel = \"grok\"\n",
    )
    .unwrap();
    h.app.settings.ai_profiles = old.ai_profiles;
    h.app.settings.suggestions = old.suggestions;
    suggestions_page(&mut h);
    assert_eq!(value_of(&h, "Profile").as_deref(), Some("Grok"));
    profiles_page(&mut h);
    assert!(h.has_text("OPENAI-COMPATIBLE"));
    assert!(h.has_text("Code you edit is sent to api.x.ai"));
    assert!(h.has_text("Endpoint"));
    assert!(!h.has_text("Send your code to"), "already agreed");
}

#[test]
fn apple_intelligence_is_greyed_with_the_fix_until_it_is_ready() {
    let fix = "Run `fm license` in Terminal to agree to Apple's terms";
    crate::suggestions::apple::pretend(Some(Some(fix.into())));
    let mut h = Harness::new("provider-apple");
    one_profile(&mut h, crate::settings::ProviderKind::Local);
    h.click("Runs on");
    let id = h.button("Apple Intelligence").expect("in the list");
    assert!(h.is_disabled(id));
    assert!(h.has_text(fix));
    crate::suggestions::apple::pretend(None);
}

#[test]
fn apple_intelligence_can_be_picked_when_ready() {
    crate::suggestions::apple::pretend(Some(None));
    let mut h = Harness::new("provider-apple-ready");
    one_profile(&mut h, crate::settings::ProviderKind::Local);
    h.click("Runs on");
    let id = h.button("Apple Intelligence").expect("in the list");
    assert!(!h.is_disabled(id));
    h.click("Apple Intelligence");
    h.frame(vec![]);
    assert_eq!(the_profile(&h).kind, crate::settings::ProviderKind::Apple);
    assert!(h.has_text("● Ready · on this Mac"));
    crate::suggestions::apple::pretend(None);
}

#[test]
fn each_provider_shows_its_own_settings() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-rows");
    one_profile(&mut h, ProviderKind::Local);
    h.app.settings.ai_profiles[0].cloud_ok = true;
    let shows = |h: &mut Harness, kind: ProviderKind, yes: &[&str], no: &[&str]| {
        h.app.settings.ai_profiles[0].kind = kind;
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
        &["MODEL ON THIS MAC"],
        &["API key", "Server"],
    );
}

#[test]
fn ai_prompts_work_with_a_provider_that_needs_no_endpoint() {
    use crate::settings::ProviderKind;
    let mut h = Harness::with_files("provider-menu", &[("add.go", COMMENT_ME)]);
    h.app.settings.ai_profiles = vec![crate::ai_profiles::Profile {
        id: "claude".into(),
        name: "Claude".into(),
        kind: ProviderKind::Anthropic,
        api_key: "k".into(),
        cloud_ok: true,
        ..Default::default()
    }];
    h.app.settings.ai.profile = "claude".into();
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
    one_profile(&mut h, crate::settings::ProviderKind::Local);
    for t in [
        "Ultra-lightweight · Qwen2.5-Coder 0.5B",
        "Balanced · Qwen2.5-Coder 1.5B",
        "Higher quality · Mellum 4B",
        "Quick · Qwen2.5-Coder 1.5B Instruct",
        "Better · Qwen2.5-Coder 7B Instruct",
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
    h.app.settings.ai_profiles = vec![profile("p", "P", crate::settings::ProviderKind::Local)];
    h.app.settings.ai_profiles[0].local.model = "custom".into();
    h.app.settings.ai_profiles[0].local.custom_path = "/nowhere/model.gguf".into();
    profiles_page(&mut h);
    assert!(h.has_text("● Choose a GGUF file"));
    h.app.settings.ai_profiles[0].local.custom_path = gguf.path().display().to_string();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_text("● Ready · runs on Metal"));
}

#[test]
fn the_suggestions_page_follows_the_design() {
    let mut h = Harness::new("provider-design");
    h.app.settings.ai_profiles = three_profiles();
    h.app.settings.suggestions.profile = "qwen-fast".into();
    suggestions_page(&mut h);
    for t in [
        "Suggestions use one of your AI Profiles. Local ones keep your code on this Mac; cloud ones send it as you type.",
        "Never sent to any provider: .env files, keys or credentials. Lines that look like secrets are hidden from a cloud provider.",
        "WHEN TO ASK",
        "Lines before / after the caret",
        "Set up in AI Profiles",
    ] {
        assert!(h.has_text(t), "{t}");
    }
    assert!(
        !h.has_text("MODEL ON THIS MAC"),
        "set up in AI Profiles now"
    );
    assert!(!h.has_button("Provider"), "no provider of its own");
    assert_eq!(value_of(&h, "Profile").as_deref(), Some("Qwen Fast"));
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
    h.app.settings.ai_profiles = vec![profile("p", "P", ProviderKind::Anthropic)];
    h.app.settings.ai_profiles[0].cloud_ok = true;
    profiles_page(&mut h);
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
    one_profile(&mut h, ProviderKind::Local);
    h.click("Runs on");
    assert!(!h.has_text("Ollama / LM Studio"), "one option, not two");
    h.click("OpenAI-compatible");
    assert!(
        !h.has_text("Send your code to OpenAI-compatible?"),
        "nowhere to send it yet"
    );
    assert_eq!(the_profile(&h).kind, ProviderKind::Chat);
    assert!(!the_profile(&h).cloud_ok);
    h.click("LM Studio");
    assert_eq!(the_profile(&h).endpoint, "http://localhost:1234/v1");
    h.click("Ollama");
    assert_eq!(the_profile(&h).endpoint, "http://localhost:11434/v1");
    h.frame(vec![]);
    assert!(!h.has_text("Code you edit is sent to"), "it stays here");
    assert!(h.has_button("Refresh"), "the server's own models");
    assert!(the_profile(&h).on_this_mac());
}

#[test]
fn a_remote_openai_compatible_endpoint_asks_before_sending() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("provider-allow");
    let mut p = profile("p", "P", ProviderKind::Chat);
    p.endpoint = "http://192.168.1.5:11434/v1".into();
    p.model = "qwen".into();
    h.app.settings.ai_profiles = vec![p];
    profiles_page(&mut h);
    assert!(h.has_text(
        "Code you edit would go to 192.168.1.5:11434. Nothing is sent until you allow it"
    ));
    let ready = |h: &Harness| the_profile(h).config(&Default::default()).missing();
    assert!(ready(&h).is_some(), "nothing sent yet");
    h.click("Allow");
    assert!(h.has_text("Send your code to OpenAI-compatible?"));
    h.click("Use OpenAI-compatible");
    assert!(the_profile(&h).cloud_ok);
    assert_eq!(ready(&h), None);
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

fn profiles_page(h: &mut Harness) {
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(settings_window::Pane::AiProfiles);
    for _ in 0..4 {
        h.frame(vec![]);
    }
}

fn local_profile(id: &str, name: &str) -> crate::ai_profiles::Profile {
    crate::ai_profiles::Profile {
        id: id.into(),
        name: name.into(),
        kind: crate::settings::ProviderKind::Local,
        ..Default::default()
    }
}

#[test]
fn new_profiles_get_unique_names() {
    let mut h = Harness::new("profiles-new");
    profiles_page(&mut h);
    assert!(h.has_text("None yet: New Profile adds one"));
    h.click("New Profile");
    // The new row is called "New Profile" too: the button is the top one.
    let header = h
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::Button && n.label() == Some("New Profile"))
        .min_by(|a, b| {
            let y = |n: &accesskit::Node| n.bounds().map_or(f64::MAX, |r| r.y0);
            y(&a.1).total_cmp(&y(&b.1))
        })
        .map(|(id, _)| *id)
        .unwrap();
    h.frame(vec![Event::AccessKitActionRequest(
        accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: header,
            data: None,
        },
    )]);
    h.frame(vec![]);
    let p = &h.app.settings.ai_profiles;
    assert_eq!(p.len(), 2);
    assert_eq!(
        (p[0].name.as_str(), p[0].id.as_str()),
        ("New Profile", "new-profile")
    );
    assert_eq!(
        (p[1].name.as_str(), p[1].id.as_str()),
        ("New Profile 2", "new-profile-2")
    );
    assert!(h.has_text("Not used yet"), "the new one is chosen");
}

#[test]
fn a_profile_can_run_on_another_provider() {
    let mut h = Harness::new("profiles-kind");
    h.app.settings.ai_profiles = vec![local_profile("mine", "Mine")];
    profiles_page(&mut h);
    h.click("Runs on");
    h.click("Anthropic");
    h.frame(vec![]);
    h.click("Use Anthropic");
    h.frame(vec![]);
    let p = &h.app.settings.ai_profiles[0];
    assert_eq!(p.kind, crate::settings::ProviderKind::Anthropic);
    assert!(p.cloud_ok);
    assert_eq!(
        h.app.settings.suggestions.provider, None,
        "suggestions untouched"
    );
    assert!(h.has_text("ANTHROPIC"), "its own fields show");
}

#[test]
fn a_profile_in_use_cannot_be_deleted() {
    let mut h = Harness::new("profiles-delete");
    h.app.settings.ai_profiles = vec![local_profile("a", "A"), local_profile("b", "B")];
    h.app.settings.suggestions.profile = "a".into();
    profiles_page(&mut h);
    assert!(h.has_text("Code Suggestions"), "used by");
    let id = h.button("Delete").expect("Delete");
    assert!(h.is_disabled(id));
    h.app.settings.suggestions.profile = "b".into();
    h.frame(vec![]);
    h.click("Delete");
    let ids: Vec<_> = h
        .app
        .settings
        .ai_profiles
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(ids, ["b"]);
}

#[test]
fn renaming_a_profile_keeps_what_uses_it() {
    let mut h = Harness::new("profiles-rename");
    h.app.settings.ai_profiles = vec![local_profile("a", "A")];
    h.app.settings.ai.profile = "a".into();
    profiles_page(&mut h);
    h.click("Duplicate");
    assert_eq!(h.app.settings.ai_profiles[1].name, "A copy");
    assert_eq!(h.app.settings.ai_profiles[1].id, "a-copy");
    h.app.settings.ai_profiles[0].name = "Renamed".into();
    h.frame(vec![]);
    assert_eq!(h.app.settings.ai.profile, "a");
}

#[test]
fn a_new_kind_asks_again_before_sending() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("profiles-consent");
    let mut p = profile("p", "P", ProviderKind::Anthropic);
    p.api_key = "a".into();
    p.cloud_ok = true;
    h.app.settings.ai_profiles = vec![p];
    profiles_page(&mut h);
    h.click("Runs on");
    h.click("Google");
    assert!(
        h.has_text("Send your code to Google?"),
        "agreed for Anthropic only"
    );
    h.click("Keep Anthropic");
    assert_eq!(the_profile(&h).kind, ProviderKind::Anthropic);
    assert!(the_profile(&h).cloud_ok, "still agreed for Anthropic");
    h.click("Runs on");
    h.click("On this Mac");
    h.frame(vec![]);
    assert!(!the_profile(&h).cloud_ok);
}

#[test]
fn switching_kind_and_back_keeps_the_key() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("profiles-key");
    let mut p = profile("grok", "Grok", ProviderKind::Chat);
    p.endpoint = "https://api.x.ai/v1".into();
    p.api_key = "xai-key".into();
    p.model = "grok-4.7".into();
    p.cloud_ok = true;
    h.app.settings.ai_profiles = vec![p];
    // Left over in memory from before profiles: never put into a profile.
    h.app.settings.suggestions.api_key = "legacy".into();
    h.app.settings.suggestions.anthropic.api_key = "legacy".into();
    profiles_page(&mut h);
    h.click("Runs on");
    h.click("On this Mac");
    h.frame(vec![]);
    assert_eq!(the_profile(&h).kind, ProviderKind::Local);
    h.click("Runs on");
    h.click("OpenAI-compatible");
    h.frame(vec![]);
    let p = the_profile(&h);
    assert_eq!(p.kind, ProviderKind::Chat);
    assert_eq!(p.api_key, "xai-key");
    assert_eq!(p.endpoint, "https://api.x.ai/v1");
    assert_eq!(p.model, "grok-4.7");
    h.click("Runs on");
    h.click("Anthropic");
    h.click("Use Anthropic");
    assert_eq!(the_profile(&h).kind, ProviderKind::Anthropic);
    assert_eq!(
        the_profile(&h).api_key,
        "",
        "not the xAI key, nor a stale one"
    );
}

#[test]
fn the_profile_list_has_no_reorder_note() {
    let mut h = Harness::new("profiles-no-drag");
    h.app.settings.ai_profiles = three_profiles();
    profiles_page(&mut h);
    assert!(h.has_text("Qwen Fast"));
    assert!(
        !h.has_text("Drag to reorder"),
        "grouped by where they run, not by hand"
    );
}

impl Harness {
    /// Click the middle of a button with the mouse, as a person would.
    fn mouse_click(&mut self, label: &str) {
        let id = self
            .button(label)
            .or_else(|| {
                let found = self.nodes.iter().find(|(_, n)| n.label() == Some(label));
                found.map(|(i, _)| *i)
            })
            .unwrap_or_else(|| panic!("no {label}"));
        let b = self
            .nodes
            .iter()
            .find(|(i, _)| *i == id)
            .and_then(|(_, n)| n.bounds())
            .unwrap();
        let pos = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        self.mouse(pos, egui::PointerButton::Primary, 1);
    }
}

#[test]
fn profiles_can_be_picked_with_the_mouse() {
    let mut h = Harness::new("profiles-mouse");
    h.app.settings.ai_profiles = three_profiles();
    // The list on AI Profiles.
    profiles_page(&mut h);
    h.mouse_click("Grok");
    assert_eq!(
        value_of(&h, "Runs on").as_deref(),
        Some("OpenAI-compatible"),
        "Grok shown"
    );
    h.mouse_click("Qwen Instruct");
    assert!(value_of(&h, "Runs on").is_some_and(|v| v.starts_with("On this Mac")));
    // Code Suggestions' field.
    suggestions_page(&mut h);
    h.mouse_click("Profile");
    h.mouse_click("Qwen Fast");
    assert_eq!(h.app.settings.suggestions.profile, "qwen-fast");
    h.mouse_click("Profile");
    h.mouse_click("Grok");
    assert_eq!(h.app.settings.suggestions.profile, "grok");
    // A prompt's field.
    prompts_page(&mut h);
    h.mouse_click("Profile");
    h.mouse_click("Qwen Instruct");
    let builtin = h
        .app
        .settings
        .ai
        .prompts
        .iter()
        .find(|p| p.builtin)
        .unwrap();
    assert_eq!(builtin.profile, "qwen-instruct");
}

#[test]
fn where_code_goes_can_be_closed_for_each_host() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("sent-banner");
    h.app.settings.ai_profiles = three_profiles();
    let mut claude = profile("claude", "Claude", ProviderKind::Anthropic);
    claude.cloud_ok = true;
    h.app.settings.ai_profiles.push(claude);
    h.app.settings.suggestions.profile = "grok".into();
    suggestions_page(&mut h);
    assert!(h.has_text("Code you edit is sent to api.x.ai"));
    h.click("Close warning");
    assert!(!h.has_text("Code you edit is sent to api.x.ai"));
    assert!(
        h.app
            .settings
            .dismissed
            .contains(&"sent-to:api.x.ai".to_owned())
    );
    // Closed for that host everywhere, but another host still says so.
    profiles_page(&mut h);
    h.click("Grok");
    assert!(!h.has_text("Code you edit is sent to api.x.ai"));
    h.click("Claude");
    assert!(h.has_text("Code you edit is sent to api.anthropic.com"));
}

#[test]
fn a_host_not_yet_allowed_cannot_be_closed() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("sent-banner-allow");
    let mut p = profile("p", "P", ProviderKind::Chat);
    p.endpoint = "http://192.168.1.5:11434/v1".into();
    h.app.settings.ai_profiles = vec![p];
    profiles_page(&mut h);
    assert!(h.has_button("Allow"));
    assert!(!h.has_button("Close warning"), "it must be answered");
}

#[test]
fn where_a_prompt_sends_code_can_be_closed() {
    let mut h = Harness::new("prompt-sent-note");
    h.app.settings.ai_profiles = three_profiles();
    h.app.settings.ai.prompts[0].profile = "grok".into();
    prompts_page(&mut h);
    assert!(h.has_text("Code this prompt sends goes to api.x.ai"));
    h.click("Close warning");
    assert!(!h.has_text("Code this prompt sends goes to api.x.ai"));
    assert!(
        h.app
            .settings
            .dismissed
            .contains(&"sent-to:api.x.ai".to_owned())
    );
    // The same host is closed on Code Suggestions too.
    h.app.settings.suggestions.profile = "grok".into();
    suggestions_page(&mut h);
    assert!(!h.has_text("Code you edit is sent to api.x.ai"));
}

#[test]
fn a_profile_can_be_tested_and_says_why_it_failed() {
    use crate::settings::ProviderKind;
    let (base, _seen) = crate::suggestions::tests::serve(|_| {
        (
            400,
            r#"{"code":"Client specified an invalid argument","error":"Model not found: grok-4.7"}"#
                .into(),
        )
    });
    let mut h = Harness::new("profile-test");
    let mut p = profile("grok", "Grok", ProviderKind::Chat);
    p.endpoint = format!("{base}/v1");
    p.model = "grok-4.7".into();
    h.app.settings.ai_profiles = vec![p];
    profiles_page(&mut h);
    h.click("Test");
    let why = "Suggestion endpoint returned HTTP 400: Model not found: grok-4.7";
    for _ in 0..300 {
        if h.has_text(why) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.frame(vec![]);
    }
    assert!(h.has_text(why), "the provider's reason is shown");
    assert!(
        crate::activity::newest_first()
            .iter()
            .any(|e| e.text.contains("Grok") && e.text.contains("Model not found")),
        "and logged to Activity"
    );
    // Changing the profile clears an answer that no longer applies.
    h.app.settings.ai_profiles[0].model = "grok-4.3".into();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(!h.has_text(why));
}

#[test]
fn a_new_local_profile_with_an_instruct_model_can_run_ai_comments() {
    use crate::settings::ProviderKind;
    let mut h = Harness::new("instruct-profile");
    let mut mellum = profile("local-high", "Local High", ProviderKind::Local);
    mellum.local.model = "mellum-4b".into();
    h.app.settings.ai_profiles = vec![mellum];
    profiles_page(&mut h);
    h.mouse_click("New Profile");
    let i = h.app.settings.ai_profiles.len() - 1;
    // As the user did: On this Mac, then the Quick Instruct model.
    h.app.settings.ai_profiles[i].kind = ProviderKind::Local;
    h.frame(vec![]);
    h.frame(vec![]);
    h.mouse_click("Quick · Qwen2.5-Coder 1.5B Instruct");
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(
        h.app.settings.ai_profiles[i].local.model, "qwen2.5-coder-1.5b-instruct",
        "the pick sticks"
    );
    assert!(h.app.settings.ai_profiles[i].can_chat());
    let name = h.app.settings.ai_profiles[i].name.clone();
    prompts_page(&mut h);
    h.mouse_click("AI Comments");
    h.mouse_click("Profile");
    let item = h.button(&name).expect("listed");
    assert!(!h.is_disabled(item), "{name} can be picked");
    h.mouse_click(&name);
    let id = h.app.settings.ai_profiles[i].id.clone();
    assert_eq!(h.app.settings.ai.prompts[0].profile, id);
}

#[test]
fn local_models_say_what_they_can_be_used_for() {
    let mut h = Harness::new("local-uses");
    h.app.settings.ai_profiles = three_profiles();
    profiles_page(&mut h);
    let fast = value_of(&h, "Qwen Fast").unwrap_or_default();
    assert!(fast.starts_with("Suggestions only · "), "{fast}");
    let instruct = value_of(&h, "Qwen Instruct").unwrap_or_default();
    assert!(!instruct.contains("Suggestions only"), "{instruct}");
    h.click("Qwen Fast");
    assert!(h.has_text(
        "Code Suggestions can use any of these. AI Prompts need one marked AI PROMPTS TOO: the others only complete code."
    ));
}

#[test]
fn ai_profile_changes_are_logged_to_activity() {
    let logged = |text: &str| {
        crate::activity::newest_first()
            .iter()
            .any(|e| e.text == text && e.kind == crate::activity::Kind::Ai)
    };
    let mut h = Harness::new("profile-activity");
    let mut grok = profile(
        "logged-grok",
        "Logged Grok",
        crate::settings::ProviderKind::Chat,
    );
    grok.endpoint = "https://api.x.ai/v1".into();
    grok.model = "grok-4.3".into();
    h.app.settings.ai_profiles = vec![grok];
    profiles_page(&mut h);
    // Allowing code to go to a host.
    h.click("Allow");
    h.click("Use OpenAI-compatible");
    assert!(logged("Logged Grok may send your code to api.x.ai"));
    h.click("Duplicate");
    assert!(logged(
        "Added AI profile Logged Grok copy, a copy of Logged Grok"
    ));
    h.click("Delete");
    assert!(logged("Deleted AI profile Logged Grok copy"));
    h.click("New Profile");
    let name = h.app.settings.ai_profiles.last().unwrap().name.clone();
    assert!(logged(&format!("Added AI profile {name}")));
    h.mouse_click("Quick · Qwen2.5-Coder 1.5B Instruct");
    h.frame(vec![]);
    assert!(logged(&format!(
        "{name} now uses Qwen2.5-Coder 1.5B Instruct"
    )));
}
