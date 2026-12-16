//! The MCP server from a client's side (#34): the real program, over both
//! ways in, with the questions answered by pressing their buttons.
//! `make mcp-test` runs only these.

// Release builds have no `--headless`.
#![cfg(debug_assertions)]

#[allow(dead_code)]
mod editor;

use editor::{Client, Editor, TOKEN, exists, post};
use serde_json::json;

const FILES: &[(&str, &str)] = &[
    ("main.go", "package main\n\nfunc main() {}\n"),
    ("notes.txt", "milk\neggs\n"),
    (".env", "DB_PASSWORD=not-a-real-one\n"),
];

/// Everything a client does, whichever way it's connected.
fn tour(editor: &mut Editor, client: &mut Client) {
    let reply = client.request("tools/list", json!({}));
    let tools = reply["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"read_file") && names.contains(&"run_command"));

    let state = client.tool("editor_state", json!({})).unwrap();
    assert!(state.contains("Project: shop"), "{state}");
    let files = client.tool("list_files", json!({})).unwrap();
    assert_eq!(files.lines().filter(|l| l.ends_with(".go")).count(), 1);
    let text = client.tool("read_file", json!({"path": "notes.txt"}));
    assert!(text.unwrap().ends_with("milk\neggs\n"));
    assert!(client.tool("read_file", json!({"path": ".env"})).is_err());
    let found = client.tool("search", json!({"query": "not-a-real"}));
    assert_eq!(found.unwrap(), "No matches");

    // Edit, look at it in the editor, then save.
    let edit = json!({"path": "notes.txt", "old_text": "eggs", "new_text": "bread"});
    let no = client.tool_then(editor, "edit_file", edit.clone(), "Deny");
    assert!(no.unwrap_err().contains("declined"));
    let yes = client.tool_then(editor, "edit_file", edit, "Allow");
    assert!(yes.unwrap().contains("isn't saved"));
    assert_eq!(editor.file("notes.txt"), "milk\neggs\n");
    let save = json!({"path": "notes.txt"});
    let saved = client.tool_then(editor, "save_file", save, "Allow");
    assert_eq!(saved.unwrap(), "Saved notes.txt");
    assert_eq!(editor.file("notes.txt"), "milk\nbread\n");

    let new = json!({"path": "docs/new.txt", "content": "hello\n"});
    let made = client.tool_then(editor, "create_file", new, "Allow");
    made.unwrap();
    assert_eq!(editor.file("docs/new.txt"), "hello\n");

    let run = json!({"command": "echo ran in $(basename $PWD); exit 4"});
    let out = client.tool_then(editor, "run_command", run, "Allow");
    let out = out.unwrap();
    assert!(
        out.contains("ran in shop") && out.contains("code 4"),
        "{out}"
    );
}

#[test]
fn the_whole_tour_through_the_bridge() {
    let mut editor = Editor::start(FILES, true);
    let mut client = editor.bridge();
    tour(&mut editor, &mut client);
}

#[test]
fn the_whole_tour_over_http() {
    let mut editor = Editor::start(FILES, true);
    let mut client = editor.http();
    tour(&mut editor, &mut client);
}

#[test]
fn what_you_type_is_what_a_client_reads() {
    let mut editor = Editor::start(FILES, true);
    let mut client = editor.bridge();
    let open = json!({"path": "main.go", "line": 1});
    client.tool("open_file", open).unwrap();
    editor.type_text("// mine ");
    let text = client.tool("read_file", json!({"path": "main.go"}));
    assert!(text.unwrap().contains("// mine package main"));
    assert!(!editor.file("main.go").contains("mine"));
    editor.press("Cmd+S");
    assert!(editor.file("main.go").starts_with("// mine package main"));
}

#[test]
fn it_is_off_until_switched_on() {
    let mut editor = Editor::start(FILES, false);
    assert_eq!(editor.http, None);
    assert!(editor.look().has_button("MCP off"));
    let mut client = editor.bridge();
    let e = client.tool("editor_state", json!({})).unwrap_err();
    assert!(e.contains("its MCP server is off"), "{e}");
}

#[test]
fn the_token_is_needed_and_hidden_on_screen() {
    let mut editor = Editor::start(FILES, true);
    let at = editor.http.clone().unwrap();
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();
    assert_eq!(post(&at, "", &ping).0, 401);
    let key = format!("Authorization: Bearer {TOKEN}\r\n");
    assert_eq!(post(&at, &key, &ping).0, 200);
    let page = format!("{key}Origin: https://example.com\r\n");
    assert_eq!(post(&at, &page, &ping).0, 403);
    editor.click("MCP on");
    editor.wait_for("how to connect", |s| s.says(&format!("http://{at}/mcp")));
    assert!(!editor.look().says(TOKEN));
}

#[test]
fn a_client_outlives_the_editor() {
    let mut editor = Editor::start(FILES, true);
    let mut client = editor.bridge();
    client.tool("editor_state", json!({})).unwrap();
    editor.kill();
    let e = client.tool("editor_state", json!({})).unwrap_err();
    assert!(e.contains("isn't running"), "{e}");
}

#[test]
fn a_client_that_leaves_takes_its_question_with_it() {
    let mut editor = Editor::start(FILES, true);
    let client = editor.bridge();
    let run = json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
                     "params": {"name": "run_command", "arguments": {"command": "touch ran"}}});
    client.leave_after(&run, || {
        editor.wait_for("question", |s| s.says("Harness wants to run a command"));
    });
    editor.wait_for("empty screen", |s| !s.has_button("Allow"));
    assert!(!exists(&editor.project.join("ran")));
}

#[test]
fn a_picture_shows_the_question() {
    let mut editor = Editor::start(FILES, true);
    let plain = editor.project.join("../plain.png");
    if let Err(e) = editor.picture(&plain) {
        assert!(e.contains("No graphics"), "{e}");
        return;
    }
    let mut client = editor.bridge();
    let asked = editor.project.join("../asked.png");
    let run = json!({"command": "echo hello"});
    std::thread::scope(|s| {
        let answer = s.spawn(|| client.tool("run_command", run));
        editor.wait_for("question", |s| s.has_button("Deny"));
        editor.picture(&asked).unwrap();
        editor.click("Deny");
        answer.join().unwrap().unwrap_err();
    });
    let (plain, asked) = (std::fs::read(plain).unwrap(), std::fs::read(asked).unwrap());
    assert!(plain.starts_with(b"\x89PNG") && plain != asked);
}
