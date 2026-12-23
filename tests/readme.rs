//! The README's and the web page's pictures and animations, in
//! `docs/screenshots`. `make screenshots` makes them (the animations need
//! ffmpeg; the debugging one needs Go and Delve), and
//! `make website-screenshots` copies the web page's into `website/public`.
//! Not a test of anything: a script that drives the real app.

#![cfg(debug_assertions)]

// Each test file uses only some of it.
#[allow(dead_code)]
mod editor;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use editor::Editor;
use serde_json::json;

const GO: &str = r#"package main

import (
	"fmt"
	"net/http"
)

// Shop sells a few things.
type Shop struct {
	Name  string
	Items []string
}

func (s *Shop) list(w http.ResponseWriter, r *http.Request) {
	for i, item := range s.Items {
		fmt.Fprintf(w, "%d: %s\n", i, item)
	}
}

func main() {
	shop := &Shop{Name: "Corner", Items: []string{"milk", "eggs"}}
	http.HandleFunc("GET /items", shop.list)
	http.HandleFunc("GET /", home)
	http.ListenAndServe(":8080", nil)
}
"#;

const HOME: &str = r#"package main

import (
	"html/template"
	"net/http"
)

var page = template.Must(template.ParseFiles("templates/home.html"))

func home(w http.ResponseWriter, r *http.Request) {
	page.Execute(w, map[string]string{"Title": "Corner Shop"})
}
"#;

const FILES: &[(&str, &str)] = &[
    ("main.go", GO),
    ("home.go", HOME),
    ("go.mod", "module shop\n\ngo 1.24\n"),
    (
        "Makefile",
        "# Run the shop\nrun:\n\tgo run .\n\ntest:\n\tgo test ./...\n",
    ),
    ("config.yml", "name: shop\nport: 8080\n"),
    ("README.md", "# Shop\n\nSells **milk** and eggs.\n"),
    (
        "static/site.css",
        ".card { color: teal; }\n.card-title { font-weight: 600; }\n",
    ),
    (
        "templates/home.html",
        "<main class=\"card\">\n  <h1 class=\"card-title\">{{ .Title }}</h1>\n  \
         <button hx-get=\"/items\" hx-target=\"#items\">Show items</button>\n  \
         <ul id=\"items\"></ul>\n</main>\n",
    ),
    (
        "templates/items.html",
        "<ul class=\"card\">\n  <li hx-get=\"/items\">Milk</li>\n</ul>\n",
    ),
];

fn git(dir: &Path, args: &[&str]) {
    let who = ["-c", "user.name=Sam", "-c", "user.email=sam@example.com"];
    let done = Command::new("git")
        .args(who)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {done:?}");
}

fn commit(dir: &Path, file: &str, text: &str, message: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// The shop: a few commits, branches to pick from, and work in progress
/// for the project tree's colours.
fn shop(project: &Path) {
    git(project, &["init", "-q", "-b", "main"]);
    git(project, &["add", "."]);
    git(project, &["commit", "-q", "-m", "Open the shop"]);
    for branch in ["feat/basket", "feat/search", "fix/prices", "release/1.0"] {
        git(project, &["branch", branch]);
    }
    commit(
        project,
        "static/site.css",
        ".card { color: teal; }\n",
        "Plainer cards",
    );
    // Work in progress: changed, new and ignored files.
    fs::write(
        project.join("main.go"),
        GO.replace("\"Corner\"", "\"Corner Shop\""),
    )
    .unwrap();
    fs::write(project.join("basket.go"), "package main\n\n// Basket holds a customer's items.\ntype Basket struct{ Items []string }\n").unwrap();
    fs::write(project.join(".gitignore"), "shop\n*.log\n").unwrap();
    fs::write(project.join("server.log"), "listening on :8080\n").unwrap();
}

/// Projects for the Welcome screen, with something to say about each:
/// problems last time, work not committed, ahead and behind, and counts
/// from GitHub (made up, and fresh, so gh is never asked).
fn other_projects(dev: &Path) -> Vec<PathBuf> {
    let mut made = Vec::new();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut stats = String::new();
    for (name, problems, prs, issues) in [
        ("weather-api", Some((2, 1)), Some(3), Some(12)),
        ("htmx-todo", None, Some(1), Some(4)),
        ("notes", Some((0, 3)), None, None),
        ("blog", None, None, Some(2)),
    ] {
        let dir = dev.join(name);
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        commit(&dir, "main.go", "package main\n", "Start");
        git(
            &dir,
            &[
                "remote",
                "add",
                "origin",
                &format!("git@github.com:example/{name}.git"),
            ],
        );
        match name {
            "weather-api" => {
                // Two ahead, one behind what it tracks.
                git(&dir, &["branch", "upstream"]);
                commit(&dir, "a.go", "package main\n", "Forecasts");
                commit(&dir, "b.go", "package main\n", "Alerts");
                git(&dir, &["switch", "-q", "upstream"]);
                commit(&dir, "c.go", "package main\n", "Fix units");
                git(&dir, &["switch", "-q", "main"]);
                git(&dir, &["branch", "-q", "--set-upstream-to=upstream"]);
                fs::write(dir.join("main.go"), "package main\n\n// changed\n").unwrap();
            }
            "htmx-todo" => {
                for f in ["index.html", "todo.go", "todo_test.go"] {
                    fs::write(dir.join(f), "\n").unwrap();
                }
            }
            "blog" => {
                git(&dir, &["branch", "upstream"]);
                git(&dir, &["branch", "-q", "--set-upstream-to=upstream"]);
                git(&dir, &["switch", "-q", "upstream"]);
                for f in ["post-1.md", "post-2.md", "post-3.md"] {
                    commit(&dir, f, "# Post\n", "Write a post");
                }
                git(&dir, &["switch", "-q", "main"]);
            }
            _ => {}
        }
        stats.push_str(&format!("[projects.{:?}]\n", dir.display().to_string()));
        if let Some((e, w)) = problems {
            stats.push_str(&format!("problems = [{e}, {w}]\n"));
        }
        if let Some(n) = prs {
            stats.push_str(&format!("prs = {n}\n"));
        }
        if let Some(n) = issues {
            stats.push_str(&format!("issues = {n}\n"));
        }
        stats.push_str(&format!("gh_checked = {now}\n\n"));
        made.push(dir);
    }
    let config = config_dir(dev.parent().unwrap());
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("project-stats.toml"), stats).unwrap();
    made
}

fn config_dir(home: &Path) -> PathBuf {
    home.join(if cfg!(target_os = "macos") {
        "Library/Application Support/ackyDevelop"
    } else {
        ".config/ackydevelop"
    })
}

/// Frames for one animation, made into a GIF when it's done.
struct Animation {
    frames: tempfile::TempDir,
    count: usize,
}

impl Animation {
    fn new() -> Self {
        Self {
            frames: tempfile::tempdir().unwrap(),
            count: 0,
        }
    }

    /// The app as it is now, held for `tenths` tenths of a second.
    fn frame(&mut self, editor: &mut Editor, tenths: usize) {
        std::thread::sleep(Duration::from_millis(150));
        let first = self.path(self.count);
        editor.picture(&first).unwrap();
        for n in 1..tenths {
            fs::copy(&first, self.path(self.count + n)).unwrap();
        }
        self.count += tenths;
    }

    fn path(&self, n: usize) -> PathBuf {
        self.frames.path().join(format!("{n:04}.png"))
    }

    fn save(self, to: &Path) {
        let filter = "scale=1280:-1:flags=lanczos,split[a][b];\
                      [a]palettegen=stats_mode=diff[p];\
                      [b][p]paletteuse=dither=none:diff_mode=rectangle";
        let done = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-framerate", "10", "-i"])
            .arg(self.frames.path().join("%04d.png"))
            .args(["-vf", filter, "-loop", "0"])
            .arg(to)
            .status()
            .expect("ffmpeg, for the animations (brew install ffmpeg)");
        assert!(done.success(), "ffmpeg made {}", to.display());
    }
}

#[test]
#[ignore = "makes the README's pictures: run `make screenshots`"]
fn readme_pictures() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/screenshots");
    fs::create_dir_all(&to).unwrap();
    let mut others = Vec::new();
    let mut editor =
        Editor::start_with("Developer/shop", FILES, true, editor::PLUGINS, |project| {
            shop(project);
            let dev = project.parent().unwrap();
            let home = dev.parent().unwrap();
            // A plain prompt: not this computer's name and its user's.
            for profile in [".profile", ".bash_profile", ".bashrc"] {
                fs::write(home.join(profile), "PS1='\\W $ '\n").unwrap();
            }
            others = other_projects(dev);
            // Each with when it was last opened, a little longer ago down the list.
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let ages = [600, 2 * 3600, 26 * 3600, 3 * 86_400, 9 * 86_400];
            let recent: Vec<String> = std::iter::once(project.to_path_buf())
                .chain(others.iter().cloned())
                .zip(ages)
                .map(|(p, age)| format!("{}\t{}", p.display(), now - age))
                .collect();
            fs::write(
                config_dir(home).join("recent-projects.txt"),
                recent.join("\n") + "\n",
            )
            .unwrap();
        });
    let shot = |editor: &mut Editor, name: &str| {
        std::thread::sleep(Duration::from_millis(500));
        editor.picture(&to.join(format!("{name}.png"))).unwrap();
    };

    // The workspace: Go and an HTMX template open, the tree coloured by Git.
    let mut client = editor.bridge();
    client
        .tool("open_file", json!({"path": "templates/home.html"}))
        .unwrap();
    client
        .tool("open_file", json!({"path": "main.go", "line": 21}))
        .unwrap();
    editor.wait_for("the branch", |s| s.says("main"));
    // Time for Git's status, for the tree's colours.
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(100));
        editor.look();
    }
    shot(&mut editor, "workspace");

    // Breadcrumbs: the templates folder listed from the strip (the Project
    // panel hidden, so the only "templates" is the crumb).
    editor.run("view.project");
    client
        .tool("open_file", json!({"path": "templates/home.html"}))
        .unwrap();
    editor.click("Path › templates");
    shot(&mut editor, "breadcrumbs");
    editor.press("Escape");
    editor.run("view.project");
    client
        .tool("open_file", json!({"path": "main.go", "line": 21}))
        .unwrap();

    // The command palette, typed into.
    let mut palette = Animation::new();
    palette.frame(&mut editor, 8);
    editor.run("go.command_palette");
    palette.frame(&mut editor, 5);
    for typed in ["c", "o", "m", "m", "i", "t"] {
        editor.type_text(typed);
        palette.frame(&mut editor, 2);
    }
    palette.frame(&mut editor, 6);
    for _ in 0..2 {
        editor.press("ArrowDown");
        palette.frame(&mut editor, 4);
    }
    palette.frame(&mut editor, 10);
    editor.press("Escape");
    palette.frame(&mut editor, 6);
    palette.save(&to.join("palette.gif"));

    // The branch popup: down through the branches, into one's options.
    let mut branches = Animation::new();
    branches.frame(&mut editor, 6);
    editor.run("git.branches");
    branches.frame(&mut editor, 8);
    // From the current branch to feat/search.
    for _ in 0..3 {
        editor.press("ArrowDown");
        branches.frame(&mut editor, 3);
    }
    editor.press("ArrowRight");
    branches.frame(&mut editor, 16);
    editor.press("Escape");
    branches.frame(&mut editor, 4);
    editor.press("Escape");
    branches.frame(&mut editor, 6);
    branches.save(&to.join("branches.gif"));

    // Find in files, typed into.
    let mut find = Animation::new();
    find.frame(&mut editor, 6);
    editor.run("edit.find_in_files");
    find.frame(&mut editor, 5);
    for typed in ["c", "a", "r", "d"] {
        editor.type_text(typed);
        find.frame(&mut editor, 3);
    }
    find.frame(&mut editor, 20);
    find.save(&to.join("find-in-files.gif"));
    editor.press("Escape");

    // Git: the log.
    editor.run("view.git");
    shot(&mut editor, "git");
    editor.run("view.git");

    // The Activity window, over the editor, with what the tour did so far
    // and a save.
    editor.run("file.save");
    let icon = editor
        .look()
        .buttons
        .into_iter()
        .find(|b| b.starts_with("Activity"))
        .expect("the Activity icon");
    editor.click(&icon);
    editor.wait_for("the log", |s| s.says("MCP: "));
    shot(&mut editor, "activity");
    editor.click("Close");

    // The Plugin Editor, a Python script open.
    editor.run("plugins.editor");
    shot(&mut editor, "plugin-editor");
    editor.run("file.close_tab");

    // Settings › Appearance.
    editor.run("app.settings");
    editor.click("Appearance");
    shot(&mut editor, "settings-appearance");
    editor.press("Escape");

    // The Welcome screen, with every project's badges in.
    editor.run("file.close_project");
    editor.wait_for("the badges", |s| s.says("↑2 ↓1") && s.says("↓3"));
    shot(&mut editor, "welcome");
    drop(client);
}

/// Answers inline suggestion requests (the OpenAI chat format) with
/// `answer`, on a port of its own. Returns the endpoint.
fn suggestion_server(answer: &'static str) -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                let lower = line.to_ascii_lowercase();
                if let Some(n) = lower.strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap_or(0);
                }
                line.clear();
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let reply = json!({
                "choices": [{"message": {"role": "assistant", "content": answer}}],
                "usage": {"prompt_tokens": 412, "completion_tokens": 14},
            })
            .to_string();
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    format!("http://{at}/v1")
}

/// Wait longer than `Editor::wait_for` will: for a build, say.
fn wait_long(editor: &mut Editor, what: &str, there: impl Fn(&editor::Screen) -> bool) {
    let start = std::time::Instant::now();
    while !there(&editor.look()) {
        if start.elapsed() >= Duration::from_secs(180) {
            let _ = editor.picture(&std::env::temp_dir().join("ackydevelop-wait-failed.png"));
        }
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "no {what}. On screen:\n  {}",
            editor.look().text.join("\n  ")
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

const DEPLOY: &str = "# Where the shop runs\napiVersion: v1\nkind: Service\nname: shop\nport: 8080\nreplicas 3\nlabels:\n  {{- include \"shop.labels\" . | nindent 4 }}\nenv:\n  - name: MODE\n    value: live\n";

const DEBUG_MAKEFILE: &str = "# Run the shop\nrun:\n\tgo run .\n\ntest:\n\tgo test ./...\n\n\
DLV ?= dlv\n\ndebug: ## Run under the debugger\n\t$(DLV) debug . --headless --listen=127.0.0.1:0 --output=/tmp/shop-debug\n";

#[test]
#[ignore = "makes the web page's pictures: run `make screenshots`"]
fn site_pictures() {
    let to = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/screenshots");
    fs::create_dir_all(&to).unwrap();
    // Several lines (#24): the count, then what to say when there's none.
    let endpoint = suggestion_server(
        ".Fprintf(w, \"%d items\\n\", len(s.Items))\n\tif len(s.Items) == 0 {\n\t\tfmt.Fprintln(w, \"Nothing in stock yet\")\n\t}",
    );
    let extra = format!(
        "[suggestions]\nenabled = true\nendpoint = \"{endpoint}\"\nmodel = \"local\"\ndelay_ms = 300\n"
    );
    let mut files: Vec<(&str, &str)> = FILES
        .iter()
        .copied()
        .filter(|(path, _)| *path != "Makefile")
        .collect();
    files.retain(|(path, _)| *path != "templates/items.html");
    files.push(("Makefile", DEBUG_MAKEFILE));
    files.push((
        "templates/items.html",
        "<ul class=\"card\">\n  <li hx-get=\"/items\">Milk</li>\n  <li><a hx-get=\"\">Eggs</a></li>\n</ul>\n",
    ));
    let mut editor = Editor::start_with("Developer/shop", &files, true, &extra, |project| {
        shop(project);
        let home = project.parent().unwrap().parent().unwrap();
        for profile in [".profile", ".bash_profile", ".bashrc"] {
            fs::write(home.join(profile), "PS1='\\W $ '\n").unwrap();
        }
        // A breakpoint where the shop has just been made (0-based lines).
        let cache = project.join(".acky/cache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(
            cache.join("breakpoints.toml"),
            "[files]\n\"main.go\" = [21]\n",
        )
        .unwrap();
    });
    let shot = |editor: &mut Editor, name: &str| {
        std::thread::sleep(Duration::from_millis(500));
        editor.picture(&to.join(format!("{name}.png"))).unwrap();
    };
    let mut client = editor.bridge();
    editor.wait_for("the branch", |s| s.says("main"));

    // Routes: typing hx-get=" in a template lists the Go routes.
    client
        .tool(
            "open_file",
            json!({"path": "templates/items.html", "line": 3}),
        )
        .unwrap();
    let mut routes = Animation::new();
    // Into the empty hx-get="": back from the end over `">Eggs</a></li>`.
    editor.press("End");
    for _ in 0..15 {
        editor.press("ArrowLeft");
    }
    routes.frame(&mut editor, 8);
    editor.press("Ctrl+Space");
    editor.wait_for("the routes", |s| s.says("/items"));
    routes.frame(&mut editor, 10);
    editor.press("ArrowDown");
    routes.frame(&mut editor, 14);
    routes.save(&to.join("routes.gif"));
    editor.press("Escape");
    editor.run("edit.undo");
    editor.run("file.close_tab");

    // An inline suggestion: dimmed at the cursor, Tab takes it.
    client
        .tool("open_file", json!({"path": "main.go", "line": 17}))
        .unwrap();
    let mut suggestion = Animation::new();
    editor.press("End");
    suggestion.frame(&mut editor, 6);
    editor.press("Enter");
    // Not "fmt.": that opens Go's list of what's in fmt, over the suggestion.
    for typed in ["f", "m", "t"] {
        editor.type_text(typed);
        suggestion.frame(&mut editor, 2);
    }
    // It's drawn, not text a screen reader gets: give it time to arrive.
    std::thread::sleep(Duration::from_millis(1500));
    suggestion.frame(&mut editor, 16);
    editor.press("Tab");
    suggestion.frame(&mut editor, 14);
    suggestion.save(&to.join("suggestion.gif"));
    // Back to the file as it was: Debug saves before it builds.
    for _ in 0..12 {
        editor.run("edit.undo");
    }
    assert!(
        !editor.look().says("Fprintf(w, \"%d items"),
        "the suggestion is undone"
    );

    // YAML: the error explained, and the fix shown before it's made.
    // Written now, so the pictures before have no error in them.
    fs::write(editor.project.join("deploy.yml"), DEPLOY).unwrap();
    client
        .tool("open_file", json!({"path": "deploy.yml", "line": 6}))
        .unwrap();
    let mut yaml = Animation::new();
    // The check runs a moment after the file opens; its message is drawn.
    std::thread::sleep(Duration::from_millis(1500));
    yaml.frame(&mut editor, 14);
    editor.press("Alt+Enter");
    yaml.frame(&mut editor, 24);
    editor.click("Apply Fix");
    yaml.frame(&mut editor, 12);
    yaml.save(&to.join("yaml.gif"));
    editor.run("file.save");
    editor.run("file.close_tab");

    // Debugging: stopped at the breakpoint, the shop in Variables.
    client
        .tool("open_file", json!({"path": "main.go", "line": 22}))
        .unwrap();
    editor.run("run.debug");
    wait_long(&mut editor, "the breakpoint", |s| {
        s.says("Variables") && s.says("Corner")
    });
    shot(&mut editor, "debug");
    editor.run("run.stop");

    // A command in a terminal tab of its own, floated into a window.
    editor.click("Close Debug");
    editor.click("Close debug");
    // Run as a client would, which asks first: Allow.
    client
        .tool_then(
            &mut editor,
            "run_command",
            json!({
                "command": "git --no-pager log --oneline --graph --all && git status --short \
                            && go build -o /tmp/shop . && echo 'built shop'",
                "timeout_seconds": 60,
            }),
            "Allow",
        )
        .unwrap();
    let tab = editor
        .look()
        .buttons
        .into_iter()
        .find(|b| b.starts_with("MCP: git"))
        .unwrap_or_else(|| panic!("the command's tab: {:?}", editor.look().buttons));
    editor.right_click(&tab);
    editor.click("Float");
    std::thread::sleep(Duration::from_millis(800));
    shot(&mut editor, "terminal");

    drop(client);
}
