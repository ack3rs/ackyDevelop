//! The MCP server in the app (#34): what its tools give and refuse, the
//! question before anything changes, and its Settings page.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, LazyLock};

use serde_json::{Value, json};

use super::*;
use crate::mcp::protocol::Answer;
use crate::mcp::route::Target;
use crate::mcp::server::Call;

pub(super) struct Pending {
    pub(super) answer: Receiver<Answer>,
    pub(super) gone: Arc<AtomicBool>,
}

static NOT_A_REAL_KEY: LazyLock<String> = LazyLock::new(|| ["hunter", "2"].concat());

impl Harness {
    fn send(&mut self, tool: &str, args: Value) -> Pending {
        let project = self.ws().project.name.clone();
        self.send_to(Target::Name(project), tool, args)
    }

    /// A call for the project `to` names.
    pub(super) fn send_to(&mut self, to: Target, tool: &str, args: Value) -> Pending {
        let (reply, answer) = channel();
        let gone = Arc::<AtomicBool>::default();
        let call = Call {
            client: "Tester".into(),
            tool: tool.into(),
            args,
            reply,
            gone: gone.clone(),
            to,
        };
        self.app.mcp.sender().send(call).unwrap();
        self.frame(vec![]);
        self.frame(vec![]);
        Pending { answer, gone }
    }

    pub(super) fn answer(&mut self, pending: &Pending) -> Answer {
        let start = std::time::Instant::now();
        loop {
            if let Ok(answer) = pending.answer.try_recv() {
                return answer;
            }
            assert!(start.elapsed().as_secs() < 30, "no answer");
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.frame(vec![]);
        }
    }

    fn tool(&mut self, tool: &str, args: Value) -> Answer {
        let pending = self.send(tool, args);
        self.answer(&pending)
    }

    /// Press a button on the question, once it can be pressed.
    fn reply(&mut self, button: &str) {
        self.wait(1.0);
        self.click(button);
    }
}

#[test]
fn reading_gives_the_text_in_the_editor_without_asking() {
    let mut h = Harness::with_files("mcp-read", &[("a.txt", "one\ntwo\nthree\n")]);
    h.type_text("// hi ");
    let text = h.tool("read_file", json!({"path": "main.go"})).unwrap();
    assert_eq!(text, "main.go, lines 1-1 of 1\n// hi package main\n");
    let part = json!({"path": "a.txt", "start_line": 2, "line_count": 1});
    assert_eq!(
        h.tool("read_file", part).unwrap(),
        "a.txt, lines 2-2 of 3\ntwo\n"
    );
    let state = h.tool("editor_state", json!({})).unwrap();
    assert!(state.contains("main.go (unsaved, active)"), "{state}");
    assert!(state.contains("line 1"), "{state}");
    assert_eq!(
        h.tool("list_files", json!({"containing": "A.T"})).unwrap(),
        "a.txt"
    );
    let find = json!({"query": "HI"});
    assert_eq!(
        h.tool("search", find).unwrap(),
        "main.go:1: // hi package main"
    );
    assert!(!h.has_button("Allow"));
}

#[test]
fn a_call_for_a_project_not_open_is_refused() {
    let mut h = Harness::with_files("mcp_not_open", &[("a.go", "package a\n")]);
    let name = h.ws().project.name.clone();
    let pending = h.send_to(
        Target::Name("other".into()),
        "read_file",
        json!({"path": "a.go"}),
    );
    assert_eq!(
        h.answer(&pending),
        Err(format!(
            "other isn't open in ackyDevelop. Open projects: {name}"
        ))
    );
    let pending = h.send_to(
        Target::Folder("/x/y".into()),
        "read_file",
        json!({"path": "a.go"}),
    );
    let why = h.answer(&pending).unwrap_err();
    assert!(why.starts_with("y isn't in a project open"), "{why}");
}

#[test]
fn secrets_never_come_out() {
    let key = &*NOT_A_REAL_KEY;
    let env = format!("DB_PASSWORD={key}\n");
    let yaml = format!("db:\n  password: {key}\n  name: shop\n");
    let mut h = Harness::with_files(
        "mcp-secrets",
        &[(".env", &env), ("prod.env", &env), ("app.yml", &yaml)],
    );
    let (dir, root) = (h.dir.clone(), h.dir.clone());
    std::os::unix::fs::symlink(dir.join(".env"), dir.join("notes.txt")).unwrap();
    for path in [".env", "prod.env", "notes.txt", "./x/../.env"] {
        let e = h.tool("read_file", json!({"path": path})).unwrap_err();
        assert!(
            e.contains("may hold secrets") || e.contains("no such"),
            "{path}: {e}"
        );
    }
    let text = h.tool("read_file", json!({"path": "app.yml"})).unwrap();
    assert!(!text.contains(key) && text.contains("name: shop"), "{text}");
    for query in [key.as_str(), "password"] {
        assert_eq!(
            h.tool("search", json!({"query": query})).unwrap(),
            "No matches"
        );
    }
    let files = h.tool("list_files", json!({})).unwrap();
    assert!(files.contains("app.yml"), "names aren't secret: {files}");
    // Selecting only the value doesn't get round it.
    h.ws().editor.open(&root.join("app.yml"));
    let doc = h.ws().editor.docs.last_mut().unwrap();
    let at = doc.text.find(key.as_str()).unwrap();
    doc.select_and_show(at..at + key.len());
    h.frame(vec![]);
    let state = h.tool("editor_state", json!({})).unwrap();
    assert!(!state.contains(key), "{state}");
    // Nor does guessing at it, a piece at a time.
    let guess = |old: &str| json!({"path": "app.yml", "old_text": old, "new_text": "x"});
    let right = h.tool("edit_file", guess("password: h")).unwrap_err();
    let wrong = h.tool("edit_file", guess("password: z")).unwrap_err();
    assert_eq!(right, wrong);
}

#[test]
fn only_the_projects_files_can_be_reached() {
    let mut h = Harness::new("mcp-outside");
    let outside = h.dir.with_extension("outside");
    fs::write(&outside, "far").unwrap();
    std::os::unix::fs::symlink(&outside, h.dir.join("link.txt")).unwrap();
    fs::create_dir_all(h.dir.join(".git")).unwrap();
    fs::write(h.dir.join(".git/config"), "[core]\n").unwrap();
    fs::create_dir_all(h.dir.join(".acky")).unwrap();
    let up = format!("../{}", outside.file_name().unwrap().display());
    let far = outside.to_str().unwrap().to_owned();
    for path in [
        &up,
        &far,
        "link.txt",
        "/etc/hosts",
        ".git/config",
        ".GIT/config",
    ] {
        let read = h.tool("read_file", json!({"path": path}));
        assert!(read.is_err(), "{path}: {read:?}");
    }
    for path in [
        &up,
        "/tmp/acky-x",
        ".git/hooks/pre-commit",
        ".acky/plugins.toml",
        ".env",
    ] {
        let make = h.tool("create_file", json!({"path": path, "content": "x"}));
        assert!(make.is_err(), "{path}: {make:?}");
        assert!(!h.has_button("Allow"));
    }
    fs::remove_file(outside).unwrap();
}

#[test]
fn an_edit_waits_for_allow_and_can_be_undone() {
    let mut h = Harness::with_files("mcp-edit", &[("a.txt", "one\ntwo\ntwo\n")]);
    let edit = |old: &str, new: &str| json!({"path": "a.txt", "old_text": old, "new_text": new});
    let e = h.tool("edit_file", edit("two", "x")).unwrap_err();
    assert!(e.contains("2 places"), "{e}");
    assert!(h.tool("edit_file", edit("four", "x")).is_err());

    let pending = h.send("edit_file", edit("one", "1"));
    assert!(h.mentions("Tester wants to edit a.txt"));
    assert!(h.mentions("- one") && h.mentions("+ 1"));
    assert!(pending.answer.try_recv().is_err());
    assert_eq!(h.docs(), 1, "nothing has happened yet");
    // Neither typing nor a click already on its way says yes.
    h.frame(vec![]);
    h.click("Allow");
    h.key(Key::Enter);
    assert!(pending.answer.try_recv().is_err());
    h.reply("Deny");
    let e = h.answer(&pending).unwrap_err();
    assert!(e.contains("declined"), "{e}");

    let pending = h.send("edit_file", edit("one", "1"));
    h.reply("Allow");
    h.answer(&pending).unwrap();
    assert!(!h.has_button("Allow"));
    assert_eq!(h.doc_named("a.txt").text, "1\ntwo\ntwo\n");
    assert_eq!(
        fs::read_to_string(h.dir.join("a.txt")).unwrap(),
        "one\ntwo\ntwo\n"
    );
    assert_eq!(h.ws().editor.active, 0, "you stay in your own tab");
    h.tool("open_file", json!({"path": "a.txt"})).unwrap();
    h.menu(Cmd::Undo);
    h.frame(vec![]);
    assert_eq!(h.doc_named("a.txt").text, "one\ntwo\ntwo\n");
}

#[test]
fn an_edit_is_checked_again_after_allow() {
    let mut h = Harness::with_files("mcp-recheck", &[("a.txt", "one\n")]);
    let edit = json!({"path": "a.txt", "old_text": "one", "new_text": "1"});
    let pending = h.send("edit_file", edit);
    fs::write(h.dir.join("a.txt"), "changed\n").unwrap();
    h.reply("Allow");
    let e = h.answer(&pending).unwrap_err();
    assert!(e.contains("isn't in a.txt"), "{e}");
}

#[test]
fn always_covers_one_kind_until_the_project_closes() {
    let mut h = Harness::with_files("mcp-always", &[("a.txt", "one\n")]);
    let edit = |old: &str, new: &str| json!({"path": "a.txt", "old_text": old, "new_text": new});
    let pending = h.send("edit_file", edit("one", "two"));
    h.reply("Always for this session");
    h.answer(&pending).unwrap();
    h.tool("edit_file", edit("two", "three")).unwrap();
    // Saving is another matter.
    let pending = h.send("save_file", json!({"path": "a.txt"}));
    assert!(h.mentions("Tester wants to save a.txt"));
    h.reply("Allow");
    h.answer(&pending).unwrap();
    assert_eq!(fs::read_to_string(h.dir.join("a.txt")).unwrap(), "three\n");
    let dir = h.dir.clone();
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::CloseProject);
    h.app.reopen(&ctx, dir);
    h.frame(vec![]);
    let _pending = h.send("edit_file", edit("three", "four"));
    assert!(h.has_button("Allow"));
}

#[test]
fn a_new_file_is_made_and_never_replaces_one() {
    let mut h = Harness::new("mcp-create");
    let e = h.tool("create_file", json!({"path": "main.go", "content": "x"}));
    assert!(e.unwrap_err().contains("already exists"));
    let pending = h.send(
        "create_file",
        json!({"path": "in/new.go", "content": "package in\n"}),
    );
    assert!(h.mentions("+ package in"));
    h.reply("Allow");
    h.answer(&pending).unwrap();
    let made = fs::read_to_string(h.dir.join("in/new.go")).unwrap();
    assert_eq!(made, "package in\n");
    assert_eq!(h.docs(), 2);
}

#[test]
fn a_command_runs_in_a_terminal_and_gives_its_output() {
    let mut h = Harness::new("mcp-run");
    let command = format!("pwd; echo SOME_TOKEN={}; exit 3", *NOT_A_REAL_KEY);
    let pending = h.send("run_command", json!({"command": command}));
    assert!(h.mentions("Tester wants to run a command"));
    assert!(h.mentions("exit 3"), "shown in full");
    h.reply("Allow");
    let out = h.answer(&pending).unwrap();
    assert!(out.contains(h.dir.to_str().unwrap()), "{out}");
    assert!(out.contains("exited with code 3"), "{out}");
    assert!(!out.contains(&*NOT_A_REAL_KEY), "{out}");
    let slow = json!({"command": "echo begun; sleep 2; echo ended", "timeout_seconds": 1});
    let pending = h.send("run_command", slow);
    h.reply("Allow");
    let out = h.answer(&pending).unwrap();
    assert!(out.contains("still running"), "{out}");
    let id: u64 = out
        .split("id ")
        .nth(1)
        .unwrap()
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap();
    h.until("the command to end", |h| {
        let out = h.tool("command_output", json!({"id": id})).unwrap();
        out.contains("ended") && out.contains("code 0")
    });
    // Your own terminals aren't the client's to read.
    let ctx = h.ctx.clone();
    let own = h.ws().terminal.new_tab(&ctx, &Default::default());
    assert!(h.tool("command_output", json!({"id": own})).is_err());
}

#[test]
fn what_is_asked_is_shown_for_what_it_is() {
    let mut h = Harness::new("mcp-disguise");
    let command = "echo safe\r\u{1b}[2Krm\u{202e} -rf x";
    let _pending = h.send("run_command", json!({"command": command}));
    assert!(h.mentions("echo safe\\r\\u{1b}[2Krm\\u{202e} -rf x"));
}

#[test]
fn a_question_goes_when_its_client_does() {
    let mut h = Harness::new("mcp-gone");
    let name = h.ws().project.name.clone();
    let one = h.send("run_command", json!({"command": "echo one"}));
    let _two = h.send("run_command", json!({"command": "echo two"}));
    assert!(h.mentions("echo one") && h.mentions("1 more waiting"));
    one.gone.store(true, Ordering::Relaxed);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.mentions("echo two") && !h.mentions("echo one"));
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::CloseProject);
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(!h.has_button("Allow"));
    let pending = h.send_to(Target::Name(name), "list_files", json!({}));
    let e = h.answer(&pending).unwrap_err();
    assert_eq!(e, "No project is open in ackyDevelop");
}

#[test]
fn the_rest_of_the_editor_is_there_too() {
    let go = "package main\n\nfunc main() {}\n\ntype Shop struct{}\n";
    let mut h = Harness::with_files("mcp-rest", &[("shop.go", go), ("bad.yml", "a: 1\na: 2\n")]);
    h.until("the index", |h| {
        h.tool("get_symbols", json!({"containing": "shop"}))
            .unwrap()
            == "shop.go:5: type Shop"
    });
    h.until("the YAML check", |h| {
        let found = h.tool("get_problems", json!({})).unwrap();
        found.contains("bad.yml:2: warning: ")
    });
    h.tool("open_file", json!({"path": "shop.go", "line": 5}))
        .unwrap();
    assert_eq!(h.active_file(), ("shop.go".into(), 5));
    let list = h.tool("list_commands", json!({})).unwrap();
    assert!(list.contains("file.save: Save"), "{list}");
    assert!(list.contains("(not now: "), "{list}");
    assert!(h.tool("run_editor_command", json!({"id": "nope"})).is_err());
    let pending = h.send("run_editor_command", json!({"id": "file.close_tab"}));
    h.reply("Allow");
    h.answer(&pending).unwrap();
    h.frame(vec![]);
    assert_eq!(h.docs(), 1);
}

#[test]
fn settings_turn_it_on_and_show_how_to_connect() {
    let mut h = Harness::new("mcp-settings");
    let place = tempfile::Builder::new()
        .prefix("am")
        .tempdir_in("/tmp")
        .unwrap();
    h.app.mcp.set_dir(place.path().join("mcp"));
    h.app.settings.mcp.port = 0;
    h.frame(vec![]);
    assert!(h.app.mcp.http().is_none(), "nothing listens until it's on");
    assert!(h.app.settings.mcp.token.is_empty());
    h.app.settings.mcp.enabled = true;
    h.frame(vec![]);
    h.frame(vec![]);
    let at = h.app.mcp.http().unwrap().unwrap();
    let token = h.app.settings.mcp.token.clone();
    assert_eq!(token.len(), 64);
    assert!(!format!("{:?}", h.app.settings).contains(&token));
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(crate::panels::settings_window::Pane::Mcp);
    for _ in 0..4 {
        h.frame(vec![]);
    }
    assert!(h.mentions("--mcp") && h.mentions(&format!("http://{at}/mcp")));
    assert!(h.mentions("only in your own settings.toml"));
    assert!(!h.mentions(&token), "hidden until asked for");
    h.click("New token");
    h.frame(vec![]);
    assert_ne!(h.app.settings.mcp.token, token);
    h.app.settings.mcp.enabled = false;
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.app.mcp.http().is_none());
    assert!(std::net::TcpStream::connect(at).is_err());
}

#[test]
fn settings_show_the_url_for_the_project_you_are_in() {
    let mut h = Harness::new("mcp-url");
    let place = tempfile::Builder::new()
        .prefix("am")
        .tempdir_in("/tmp")
        .unwrap();
    h.app.mcp.set_dir(place.path().join("mcp"));
    h.app.settings.mcp.port = 0;
    h.app.settings.mcp.enabled = true;
    h.frame(vec![]);
    let at = h.app.mcp.http().unwrap().unwrap();
    let name = h.ws().project.name.clone();
    h.app.settings_ui.open = true;
    h.app
        .settings_ui
        .show_pane(crate::panels::settings_window::Pane::Mcp);
    for _ in 0..4 {
        h.frame(vec![]);
    }
    assert!(h.mentions(&format!("http://{at}/mcp?project={name}")));
    let path = format!("?project={}", h.dir.display());
    assert!(!h.mentions(&path), "never the path");
    let ctx = h.ctx.clone();
    h.app.handle(&ctx, Action::CloseProject);
    for _ in 0..4 {
        h.frame(vec![]);
    }
    assert!(h.mentions(&format!("http://{at}/mcp?project=<project name>")));
    assert!(h.mentions("Put the project's folder name after ?project="));
}

#[test]
fn the_settings_file_is_only_for_its_owner() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.toml");
    fs::write(&file, "").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    Settings::default().save_to(&file);
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn the_status_bar_says_whether_it_is_on_and_opens_its_settings() {
    let mut h = Harness::new("mcp-status");
    let place = tempfile::Builder::new()
        .prefix("am")
        .tempdir_in("/tmp")
        .unwrap();
    h.app.mcp.set_dir(place.path().join("mcp"));
    h.app.settings.mcp.port = 0;
    h.frame(vec![]);
    assert!(h.has_button("MCP off"));
    h.app.settings.mcp.enabled = true;
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_button("MCP on") && !h.has_button("MCP off"));
    h.click("MCP on");
    assert!(h.app.settings_ui.open);
    assert_eq!(
        h.app.settings_ui.pane(),
        crate::panels::settings_window::Pane::Mcp
    );
    // Another window has the port: the bridge still works.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    h.app.settings.mcp.port = taken.local_addr().unwrap().port();
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_button("MCP on, no HTTP"));
}

#[test]
fn a_call_whose_window_has_gone_is_told_the_project_closed() {
    let (reply, answer) = channel();
    let call = Call {
        client: "Tester".into(),
        tool: "read_file".into(),
        args: json!({}),
        reply,
        gone: Arc::default(),
        to: Target::Name("gone".into()),
    };
    // Routed to a window that has closed since: none to hand it to.
    hand_over(std::iter::empty(), egui::ViewportId::ROOT, call);
    assert_eq!(
        answer.try_recv().expect("answered, not dropped"),
        Err("The project was closed".into())
    );
}

#[test]
fn saving_everything_leaves_protected_files_alone() {
    let mut h = Harness::with_files(
        "mcp-save-protected",
        &[
            ("a.txt", "one\n"),
            (".env", "KEY=1\n"),
            (".acky/x.toml", "x\n"),
        ],
    );
    for rel in ["a.txt", ".env", ".acky/x.toml"] {
        let path = h.dir.join(rel);
        h.ws().editor.open(&path);
        h.frame(vec![]);
        let active = h.ws().editor.active;
        h.ws().editor.docs[active].replace_ranges(&[(0..0, "edited ".to_owned())], None);
    }
    let pending = h.send("save_file", json!({}));
    assert!(h.mentions("Tester wants to save a.txt"));
    h.reply("Allow");
    let said = h.answer(&pending).unwrap();
    assert_eq!(
        fs::read_to_string(h.dir.join("a.txt")).unwrap(),
        "edited one\n"
    );
    assert_eq!(fs::read_to_string(h.dir.join(".env")).unwrap(), "KEY=1\n");
    assert_eq!(
        fs::read_to_string(h.dir.join(".acky/x.toml")).unwrap(),
        "x\n"
    );
    assert!(said.contains(".env"), "say what was left: {said}");
}

#[test]
fn saving_only_protected_files_says_why_nothing_was_saved() {
    let mut h = Harness::with_files("mcp-save-only-env", &[(".env", "KEY=1\n")]);
    let path = h.dir.join(".env");
    h.ws().editor.open(&path);
    h.frame(vec![]);
    let active = h.ws().editor.active;
    h.ws().editor.docs[active].replace_ranges(&[(0..0, "X".to_owned())], None);
    let said = h.tool("save_file", json!({})).unwrap();
    assert!(said.contains(".env is off limits"), "{said}");
    assert_eq!(fs::read_to_string(h.dir.join(".env")).unwrap(), "KEY=1\n");
}
