//! The Activity window from the outside: a plugin that runs on save and
//! rewrites the file says so in the log, and the status bar's icon shows
//! there's something to look at.

// Release builds have no `--headless`.
#![cfg(debug_assertions)]

#[allow(dead_code)]
mod editor;

use editor::Editor;
use serde_json::json;

const YAML: &str = "on:\n  push:\n    tags:\n      - 'v*'\n";

/// Takes every line's leading spaces off, as a formatter that doesn't
/// understand YAML would.
const FLATTEN: &str = r#"[[plugins]]
name = "Flatten"
mode = "file"
files = "*.yaml"
on_save = true
command = "python3 -c \"import sys; p = sys.argv[1]; t = open(p).read(); open(p, 'w').write(''.join(l.lstrip(' ') for l in t.splitlines(True)))\" \"$FILE\""
"#;

#[test]
fn a_plugin_rewriting_a_file_on_save_is_in_the_log() {
    let mut editor = Editor::start_with("ci", &[("build.yaml", YAML)], true, FLATTEN, |_| {});
    let mut client = editor.bridge();
    client
        .tool("open_file", json!({"path": "build.yaml"}))
        .unwrap();
    editor.wait_for("the file", |s| s.says("build.yaml"));
    editor.press("Cmd+S");
    editor.wait_for("the plugin to run", |s| {
        s.buttons
            .iter()
            .any(|b| b == "Activity: something to look at")
    });
    assert_eq!(editor.file("build.yaml"), "on:\npush:\ntags:\n- 'v*'\n");

    editor.click("Activity: something to look at");
    editor.wait_for("the log", |s| {
        s.says("Plugin Flatten rewrote 3 lines (spacing only) in build.yaml")
    });
    let screen = editor.look();
    assert!(screen.says("Saved build.yaml"));
    assert!(screen.says("MCP: "));
    // Open, it's been seen: the icon is quiet again.
    assert!(screen.has_button("Hide Activity"));
    if let Some(to) = std::env::var_os("ACTIVITY_PICTURE") {
        editor.picture(std::path::Path::new(&to)).unwrap();
    }

    editor.click("Clear");
    editor.wait_for("an empty log", |s| s.says("Nothing yet."));
    editor.click("Collapse");
    editor.click("Close");
    editor.wait_for("the window gone", |s| !s.says("Nothing yet."));
}
