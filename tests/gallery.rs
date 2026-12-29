//! Pictures of every page, for looking at the design (`docs/design.md`).
//! `make gallery` writes them to `dist/gallery`. Not a test of anything.

#![cfg(debug_assertions)]

// Each test file uses only some of it.
#[allow(dead_code)]
mod editor;

use std::path::PathBuf;
use std::process::Command;

use editor::Editor;
use serde_json::json;

const GO: &str = r#"package main

import (
	"fmt"
	"net/http"
)

// Shop sells things.
type Shop struct {
	Name  string
	Items []string
}

// BOOKMARK: where requests come in
func (s *Shop) list(w http.ResponseWriter, r *http.Request) {
	for i, item := range s.Items {
		fmt.Fprintf(w, "%d: %s\n", i, item)
	}
}

func main() {
	shop := &Shop{Name: "Corner", Items: []string{"milk", "eggs"}}
	// TODO: read the address from the settings
	http.HandleFunc("GET /items", shop.list)
	http.ListenAndServe(":8080", nil)
}
"#;

const HELM: &str = r#"# templates/service.yaml
apiVersion: v1
kind: Service
metadata:
  name: rabbitmq
  labels:
    {{- include "rabbitmq-minimal.labels" . | nindent 4 }}
spec:
  type: ClusterIP
  ports:
    - name: amqp
      port: 5672
      targetPort: amqp
      protocol: TCP
    - name: management
      port: 15672
      targetPort: 15672
      protocol: TCP
  enabled: true
  selector:
    {{- include "rabbitmq-minimal.selectorLabels" . | nindent 4 }}
"#;

const FILES: &[(&str, &str)] = &[
    ("main.go", GO),
    ("go.mod", "module shop\n\ngo 1.24\n"),
    (
        "Makefile",
        "# Run the shop\nrun:\n\tgo run .\n\ntest:\n\tgo test ./...\n",
    ),
    ("config.yml", "name: shop\nport: 8080\nport: 9090\n"),
    ("README.md", "# Shop\n\nSells **milk** and eggs.\n"),
    ("chart/service.yaml", HELM),
    (
        "static/site.css",
        ".card { color: teal; }\n.card-title { font-weight: 600; }\n",
    ),
    (
        "templates/items.html",
        "<ul class=\"card\">\n  <li hx-get=\"/items\">Milk</li>\n</ul>\n",
    ),
];

const PAGES: &[&str] = &[
    "Appearance",
    "Editor",
    "Terminal",
    "Go, HTML & HTMX",
    "AI Profiles",
    "Code Suggestions",
    "AI Prompts",
    "MCP Server",
    "Plugins",
    "Version Control",
    "GitHub",
    "About",
];

#[test]
#[ignore = "makes pictures: run `make gallery`"]
fn every_page() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/gallery");
    std::fs::create_dir_all(&to).unwrap();
    let mut editor = Editor::start_with("shop", FILES, true, editor::PLUGINS, |project| {
        std::fs::create_dir_all(project.join(".acky")).unwrap();
        std::fs::write(project.join(".acky/plugins.toml"), editor::PROJECT_PLUGINS).unwrap();
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=Sam", "-c", "user.email=sam@example.com"];
            let mut git = Command::new("git");
            let done = git.args(who).args(args).current_dir(project).output();
            assert!(done.unwrap().status.success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "Open the shop"]);
        std::fs::write(project.join("main.go"), GO.replace("Corner", "Corner Shop")).unwrap();
    });

    let mut client = editor.bridge();
    let shot = |editor: &mut Editor, name: &str| {
        std::thread::sleep(std::time::Duration::from_millis(500));
        editor.picture(&to.join(format!("{name}.png"))).unwrap();
    };
    client
        .tool("open_file", json!({"path": "config.yml"}))
        .unwrap();
    client
        .tool("open_file", json!({"path": "main.go", "line": 14}))
        .unwrap();
    editor.wait_for("the branch", |s| s.says("main"));
    shot(&mut editor, "workspace");
    client
        .tool("open_file", json!({"path": "chart/service.yaml"}))
        .unwrap();
    shot(&mut editor, "yaml-helm");
    client
        .tool("open_file", json!({"path": "main.go", "line": 14}))
        .unwrap();
    // Breadcrumbs: a part's list open (the Project panel hidden, so the
    // only "templates" on screen is the crumb).
    editor.run("view.project");
    client
        .tool("open_file", json!({"path": "templates/items.html"}))
        .unwrap();
    editor.click("Path › templates");
    shot(&mut editor, "breadcrumbs");
    editor.press("Escape");
    editor.run("view.project");
    client
        .tool("open_file", json!({"path": "main.go", "line": 14}))
        .unwrap();
    for (name, command) in [
        ("structure", "view.structure"),
        ("bookmarks", "view.bookmarks"),
        ("commit", "view.commit"),
        ("project", "view.project"),
        ("terminal", "view.terminal"),
        ("errors", "view.problems"),
        ("git", "view.git"),
        ("debug", "view.debug"),
        ("find-in-files", "edit.find_in_files"),
    ] {
        editor.run(command);
        shot(&mut editor, name);
    }
    editor.run("edit.find");
    shot(&mut editor, "find");
    editor.press("Escape");
    editor.run("git.branches");
    shot(&mut editor, "branches");
    editor.press("Escape");
    editor.run("go.command_palette");
    shot(&mut editor, "palette");
    editor.press("Escape");
    editor.run("plugins.editor");
    shot(&mut editor, "plugin-editor");
    editor.click("Change the icon and colour");
    shot(&mut editor, "plugin-editor-icons");
    editor.press("Escape");
    editor.click("prettier");
    shot(&mut editor, "plugin-editor-patterns");
    editor.click("Lint templates");
    shot(&mut editor, "plugin-editor-review");
    editor.click("Format JSON");
    editor.click("$  Variables");
    shot(&mut editor, "plugin-editor-variables");
    editor.press("Escape");
    // Closes Settings.
    editor.press("Escape");
    let edit =
        json!({"path": "main.go", "old_text": "\"milk\", \"eggs\"", "new_text": "\"bread\""});
    std::thread::scope(|s| {
        let answer = s.spawn(|| client.tool("edit_file", edit));
        editor.wait_for("question", |s| s.has_button("Deny"));
        shot(&mut editor, "mcp-question");
        editor.click("Deny");
        answer.join().unwrap().unwrap_err();
    });
    editor.run("app.settings");
    for page in PAGES {
        editor.click(page);
        let name = page
            .to_lowercase()
            .replace([',', '&'], "")
            .replace(' ', "-");
        shot(
            &mut editor,
            &format!("settings-{}", name.replace("--", "-")),
        );
    }
    editor.run("app.settings");
    editor.run("file.close_project");
    drop(client);
    let mut editor = Editor::start(&[], false);
    editor.run("file.close_project");
    shot(&mut editor, "welcome");
}

#[test]
#[ignore = "makes pictures: run `make gallery`"]
fn code_menu() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/gallery");
    std::fs::create_dir_all(&to).unwrap();
    let mut editor = Editor::start_with("menu", FILES, true, "", |_| {});
    let mut client = editor.bridge();
    client
        .tool("open_file", json!({"path": "main.go", "line": 30}))
        .unwrap();
    editor.wait_for("main.go", |s| s.says("Shop sells things."));
    // Let the scroll to line 30 finish, or the click lands below the line.
    std::thread::sleep(std::time::Duration::from_millis(800));
    editor.right_click_code("\tfor i, item", 9);
    editor.wait_for("the menu", |s| s.has_button("Go To"));
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor.picture(&to.join("code-menu.png")).unwrap();
}

#[test]
#[ignore = "makes pictures: run `make gallery`"]
fn code_menu_go_to() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/gallery");
    std::fs::create_dir_all(&to).unwrap();
    let mut editor = Editor::start_with("menu-goto", FILES, true, "", |_| {});
    let mut client = editor.bridge();
    client
        .tool("open_file", json!({"path": "main.go", "line": 30}))
        .unwrap();
    editor.wait_for("main.go", |s| s.says("Shop sells things."));
    // Let the scroll to line 30 finish, or the click lands below the line.
    std::thread::sleep(std::time::Duration::from_millis(800));
    editor.right_click_code("\tfor i, item", 9);
    editor.wait_for("the menu", |s| s.has_button("Go To"));
    editor.click("Go To");
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor.picture(&to.join("code-menu-goto.png")).unwrap();
}

#[test]
#[ignore = "makes pictures: run `make gallery`"]
fn structure_folded() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/gallery");
    std::fs::create_dir_all(&to).unwrap();
    let mut editor = Editor::start_with("folds", FILES, true, "", |_| {});
    let mut client = editor.bridge();
    client
        .tool("open_file", json!({"path": "main.go"}))
        .unwrap();
    editor.wait_for("main.go", |s| s.says("Shop sells things."));
    editor.run("view.structure");
    editor.click("Collapse functions");
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor.picture(&to.join("structure-folded.png")).unwrap();
}

#[test]
#[ignore = "makes pictures: run `make gallery`"]
fn ai_prompts() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/gallery");
    std::fs::create_dir_all(&to).unwrap();
    // Each prompt on the profile that suits it: a model on this Mac for
    // the small jobs, a cloud one for the hard ones. No real keys.
    let settings = r#"
[suggestions]
enabled = true
automatic = false
profile = "ollama"

[[ai_profiles]]
id = "ollama"
name = "Ollama"
kind = "chat"
endpoint = "http://localhost:11434/v1"
model = "qwen2.5-coder:7b"

[[ai_profiles]]
id = "grok"
name = "Grok"
kind = "chat"
endpoint = "https://api.x.ai/v1"
api_key = "gallery-key"
model = "grok-4.7"
cloud_ok = true

[[ai.prompts]]
title = "AI Comments"
builtin = true
answer = "comments"
prompt = "Comment the function."
profile = "ollama"

[[ai.prompts]]
title = "Explain"
profile = "grok"
description = "Says what the code does, in plain words"
prompt = "Explain what this code does for someone new to the project."
works_on = "function"
before = 20
after = 10
imports = true

[[ai.prompts]]
title = "Find Bugs"
profile = "grok"
prompt = "Find bugs in this file."
works_on = "file"

[[ai.prompts]]
title = "Tidy Selection"
profile = "ollama"
prompt = "Tidy this code."
works_on = "selection"
answer = "replace"
"#;
    let mut editor = Editor::start_with("prompts", FILES, true, settings, |_| {});
    let mut client = editor.bridge();
    client
        .tool("open_file", json!({"path": "main.go", "line": 30}))
        .unwrap();
    editor.wait_for("main.go", |s| s.says("Shop sells things."));
    // Let the scroll to line 30 finish, or the click lands below the line.
    std::thread::sleep(std::time::Duration::from_millis(800));
    editor.right_click_code("\tfor i, item", 9);
    editor.wait_for("the menu", |s| s.has_button("AI"));
    editor.click("AI");
    editor.wait_for("the AI menu", |s| s.has_button("Edit AI Prompts…"));
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor.picture(&to.join("code-menu-ai.png")).unwrap();
    editor.click("Edit AI Prompts…");
    editor.wait_for("the page", |s| s.says("WHAT WOULD BE SENT"));
    editor.click("Explain");
    std::thread::sleep(std::time::Duration::from_millis(500));
    // Not settings-ai-prompts.png: the every-page tour makes that one.
    editor
        .picture(&to.join("settings-ai-prompts-explain.png"))
        .unwrap();
    editor.click("Works on");
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor
        .picture(&to.join("settings-ai-prompts-works-on.png"))
        .unwrap();
    editor.press("Escape");
    editor.scroll("Duplicate", 900.0);
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor
        .picture(&to.join("settings-ai-prompts-sends.png"))
        .unwrap();
    editor.scroll("Works on", -900.0);
    editor.click("AI Comments");
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor
        .picture(&to.join("settings-ai-prompts-builtin.png"))
        .unwrap();
    editor.scroll("Duplicate", 900.0);
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor
        .picture(&to.join("settings-ai-prompts-builtin-sends.png"))
        .unwrap();
}

/// Settings › AI Profiles with a profile of each kind (no real keys).
const PROFILES: &str = r#"
[suggestions]
enabled = true
profile = "qwen-fast"

[ai]
profile = "qwen-instruct"

[[ai_profiles]]
id = "qwen-fast"
name = "Qwen Fast"
kind = "local"
local = { model = "qwen2.5-coder-0.5b" }

[[ai_profiles]]
id = "qwen-instruct"
name = "Qwen Instruct"
kind = "local"
local = { model = "qwen2.5-coder-1.5b-instruct" }

[[ai_profiles]]
id = "ollama"
name = "Ollama"
kind = "chat"
endpoint = "http://localhost:11434/v1"
model = "qwen2.5-coder:7b"

[[ai_profiles]]
id = "grok"
name = "Grok"
kind = "chat"
endpoint = "https://api.x.ai/v1"
api_key = "gallery-key"
model = "grok-4.7"
cloud_ok = true

[[ai_profiles]]
id = "claude"
name = "Claude"
kind = "anthropic"
api_key = "gallery-key"
model = "claude-sonnet-5-5"
cloud_ok = true
"#;

#[test]
#[ignore = "makes pictures: run `make gallery`"]
fn ai_profiles() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/gallery");
    std::fs::create_dir_all(&to).unwrap();
    let mut editor = Editor::start_with("profiles", FILES, true, PROFILES, |_| {});
    editor.run("app.settings");
    editor.click("AI Profiles");
    editor.wait_for("the list", |s| s.has_button("Qwen Instruct"));
    editor.click("Qwen Instruct");
    std::thread::sleep(std::time::Duration::from_millis(800));
    editor
        .picture(&to.join("settings-ai-profiles-local.png"))
        .unwrap();
    editor.click("Grok");
    std::thread::sleep(std::time::Duration::from_millis(800));
    editor
        .picture(&to.join("settings-ai-profiles-cloud.png"))
        .unwrap();
}

#[test]
#[ignore = "makes pictures: run `make gallery`"]
fn code_suggestions() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/gallery");
    std::fs::create_dir_all(&to).unwrap();
    let mut editor = Editor::start_with("suggest", FILES, true, PROFILES, |_| {});
    editor.run("app.settings");
    editor.click("Code Suggestions");
    std::thread::sleep(std::time::Duration::from_millis(800));
    editor
        .picture(&to.join("settings-suggestions-local.png"))
        .unwrap();
    editor.click("Profile");
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor
        .picture(&to.join("settings-suggestions-picker.png"))
        .unwrap();
    editor.press("Escape");
    editor.click("AI Prompts");
    editor.wait_for("the page", |s| s.says("MODEL"));
    editor.click("Profile");
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor
        .picture(&to.join("settings-ai-prompts-profiles.png"))
        .unwrap();
}

/// The branch popup, with recent branches, folders and a remote.
#[test]
#[ignore]
fn branch_popup() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/gallery");
    std::fs::create_dir_all(&to).unwrap();
    let mut editor = Editor::start_with("shop", FILES, true, "", |project| {
        let git = |dir: &std::path::Path, args: &[&str]| {
            let who = ["-c", "user.name=Sam", "-c", "user.email=sam@example.com"];
            let done = Command::new("git")
                .args(who)
                .args(args)
                .current_dir(dir)
                .output();
            assert!(done.unwrap().status.success(), "git {args:?}");
        };
        let remote = project.with_extension("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "-q", "--bare", "-b", "main"]);
        git(project, &["init", "-q", "-b", "main"]);
        git(project, &["add", "."]);
        git(project, &["commit", "-q", "-m", "Open the shop"]);
        git(
            project,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        for b in ["feat/basket", "feat/search", "fix/prices"] {
            git(project, &["checkout", "-q", "-b", b, "main"]);
            git(project, &["commit", "-q", "--allow-empty", "-m", b]);
        }
        git(
            project,
            &["push", "-q", "-u", "origin", "main", "feat/basket"],
        );
        git(project, &["checkout", "-q", "feat/basket"]);
        git(
            project,
            &["commit", "-q", "--allow-empty", "-m", "Total the basket"],
        );
        git(project, &["checkout", "-q", "fix/prices"]);
        git(project, &["checkout", "-q", "main"]);
    });
    editor.wait_for("the branch", |s| s.says("main"));
    editor.run("git.branches");
    std::thread::sleep(std::time::Duration::from_millis(800));
    editor.picture(&to.join("branch-popup.png")).unwrap();
    // Up from the first branch wraps round to the last: the list's end.
    for _ in 0..7 {
        editor.press("ArrowUp");
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    editor.picture(&to.join("branch-popup-end.png")).unwrap();
}

/// The Projects page, with recent projects in two folders.
#[test]
#[ignore]
fn welcome_projects() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/gallery");
    std::fs::create_dir_all(&to).unwrap();
    let mut editor = Editor::start_with("Projects/Corner/shop", FILES, false, "", |project| {
        let home = project.ancestors().nth(3).unwrap().to_owned();
        let git = |dir: &std::path::Path, args: &[&str]| {
            let who = ["-c", "user.name=Sam", "-c", "user.email=sam@example.com"];
            let done = Command::new("git")
                .args(who)
                .args(args)
                .current_dir(dir)
                .output();
            assert!(done.unwrap().status.success(), "git {args:?}");
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut list = String::new();
        for (folder, name, branch, hours) in [
            ("Corner", "till", "main", 2),
            ("Corner", "stock-api", "feat/barcodes", 26),
            ("Garden", "planner", "main", 72),
            ("Garden", "infrastructure", "master", 200),
        ] {
            let dir = home.join("Projects").join(folder).join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("main.go"), "package main\n").unwrap();
            git(&dir, &["init", "-q", "-b", branch]);
            git(&dir, &["add", "."]);
            git(&dir, &["commit", "-q", "-m", "Start"]);
            list.push_str(&format!("{}\t{}\n", dir.display(), now - hours * 3600));
        }
        let config = home.join("Library/Application Support/ackyDevelop");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("recent-projects.txt"), list).unwrap();
    });
    editor.run("file.close_project");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    editor.picture(&to.join("welcome-projects.png")).unwrap();
}
