//! Drives the real editor from outside, for tests (#34).
//!
//! [`Editor`] starts `ackydevelop --headless`: the whole app, without a
//! window, in a home folder and project of its own. Your settings, recent
//! projects and screen are never touched. Work its interface with `click`,
//! `type_text`, `press` and `look`, as a person would, and connect to its MCP
//! server with [`Editor::bridge`] or [`Editor::http`], as a client would.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const APP: &str = env!("CARGO_BIN_EXE_ackydevelop");
pub const TOKEN: &str = "test-only";
/// Nothing here should take this long, even on a busy computer.
const PATIENCE: Duration = Duration::from_secs(30);

pub struct Editor {
    home: tempfile::TempDir,
    pub project: PathBuf,
    process: Child,
    input: Option<ChildStdin>,
    output: Lines,
    /// Where its MCP server's HTTP is, if it's on.
    pub http: Option<String>,
}

/// What's on screen.
pub struct Screen {
    /// Every piece of text.
    pub text: Vec<String>,
    /// Buttons that can be pressed.
    pub buttons: Vec<String>,
}

impl Screen {
    pub fn says(&self, part: &str) -> bool {
        self.text.iter().any(|t| t.contains(part))
    }

    pub fn has_button(&self, label: &str) -> bool {
        self.buttons.iter().any(|b| b == label)
    }
}

/// Lines of JSON from a program, with a limit on how long to wait for one.
struct Lines(Receiver<Value>);

impl Lines {
    fn new(from: ChildStdout) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                let value = serde_json::from_str(&line)
                    .unwrap_or_else(|_| panic!("stdout must be only JSON: {line}"));
                if tx.send(value).is_err() {
                    return;
                }
            }
        });
        Self(rx)
    }

    fn next(&self) -> Value {
        self.0.recv_timeout(PATIENCE).expect("a reply in time")
    }
}

impl Editor {
    /// An editor with these project files open, its MCP server on or off.
    pub fn start(files: &[(&str, &str)], mcp: bool) -> Self {
        Self::start_after(files, mcp, |_| {})
    }

    /// Like `start`, doing something in the project first.
    pub fn start_after(files: &[(&str, &str)], mcp: bool, first: impl FnOnce(&Path)) -> Self {
        Self::start_at("shop", files, mcp, first)
    }

    /// Like `start_after`, the project at `place` in the home folder.
    pub fn start_at(
        place: &str,
        files: &[(&str, &str)],
        mcp: bool,
        first: impl FnOnce(&Path),
    ) -> Self {
        Self::start_with(place, files, mcp, "", first)
    }

    /// As `start_at`, with `extra` added to the end of settings.toml.
    pub fn start_with(
        place: &str,
        files: &[(&str, &str)],
        mcp: bool,
        extra: &str,
        first: impl FnOnce(&Path),
    ) -> Self {
        // Short: the server's socket goes in here, and its path has a limit.
        let home = tempfile::Builder::new()
            .prefix("acky")
            .tempdir_in("/tmp")
            .unwrap();
        let project = home.path().canonicalize().unwrap().join(place);
        fs::create_dir_all(&project).unwrap();
        for (path, text) in files {
            let path = project.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        // A plain terminal prompt, so no picture shows this computer's name
        // or its user's (macOS's default is `host:dir user$`). `first` may
        // write its own.
        for profile in [".profile", ".bash_profile", ".bashrc"] {
            fs::write(home.path().join(profile), "PS1='\\W $ '\n").unwrap();
        }
        first(&project);
        let config = if cfg!(target_os = "macos") {
            "Library/Application Support/ackyDevelop"
        } else {
            ".config/ackydevelop"
        };
        let config = home.path().join(config);
        fs::create_dir_all(&config).unwrap();
        let settings = format!(
            "[languages]\nuse_gopls = false\n\n[terminal]\nshell = \"/bin/sh\"\n\n\
             [mcp]\nenabled = {mcp}\nport = 0\ntoken = \"{TOKEN}\"\n\n{extra}"
        );
        fs::write(config.join("settings.toml"), settings).unwrap();
        let mut process = Command::new(APP)
            .arg("--headless")
            .arg(&project)
            .env("HOME", home.path().canonicalize().unwrap())
            .env_remove("XDG_CONFIG_HOME")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = Lines::new(process.stdout.take().unwrap());
        let ready = output.next();
        Self {
            home,
            project,
            input: process.stdin.take(),
            process,
            output,
            http: ready["http"].as_str().map(str::to_owned),
        }
    }

    fn ask(&mut self, what: Value) -> Result<Value, String> {
        writeln!(self.input.as_mut().unwrap(), "{what}").unwrap();
        let reply = self.output.next();
        match reply["error"].as_str() {
            Some(e) => Err(e.to_owned()),
            None => Ok(reply),
        }
    }

    pub fn look(&mut self) -> Screen {
        let seen = self.ask(json!({"do": "look"})).unwrap();
        let list = |name: &str| {
            let list = seen[name].as_array().unwrap().iter();
            list.map(|t| t.as_str().unwrap().to_owned()).collect()
        };
        Screen {
            text: list("text"),
            buttons: list("buttons"),
        }
    }

    /// Press a button, waiting for it to be there and ready.
    pub fn click(&mut self, label: &str) {
        self.wait_for(&format!("the “{label}” button"), |s| {
            s.has_button(label)
        });
        self.ask(json!({"do": "click", "label": label})).unwrap();
    }

    /// Right-click a button, for its context menu.
    pub fn right_click(&mut self, label: &str) {
        self.wait_for(&format!("the “{label}” button"), |s| {
            s.has_button(label)
        });
        self.ask(json!({"do": "menu", "label": label})).unwrap();
    }

    /// Right-click the code: the line starting with `code`, `column`
    /// characters in.
    pub fn right_click_code(&mut self, code: &str, column: usize) {
        self.ask(json!({"do": "menu", "code": code, "column": column}))
            .unwrap();
    }

    /// Type into whatever has the keyboard.
    pub fn type_text(&mut self, text: &str) {
        self.ask(json!({"do": "type", "text": text})).unwrap();
    }

    /// Press a key: `"Enter"`, `"Cmd+S"`.
    pub fn press(&mut self, key: &str) {
        self.ask(json!({"do": "press", "key": key})).unwrap();
    }

    /// Save a picture of the app, at Retina size. Err: this computer has no
    /// graphics to draw it with.
    /// The wheel over the button labelled `label`, `by` points down.
    pub fn scroll(&mut self, label: &str, by: f32) {
        self.ask(json!({"do": "scroll", "label": label, "by": by}))
            .unwrap();
    }

    pub fn picture(&mut self, to: &Path) -> Result<(), String> {
        self.ask(json!({"do": "shot", "to": to})).map(|_| ())
    }

    /// Run one of the editor's commands: `"app.settings"`.
    pub fn run(&mut self, id: &str) {
        self.ask(json!({"do": "run", "id": id})).unwrap();
    }

    pub fn wait_for(&mut self, what: &str, there: impl Fn(&Screen) -> bool) {
        let start = Instant::now();
        loop {
            let screen = self.look();
            if there(&screen) {
                return;
            }
            let text = screen.text.join("\n  ");
            assert!(
                start.elapsed() < PATIENCE,
                "no {what}. On screen:\n  {text}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn file(&self, path: &str) -> String {
        fs::read_to_string(self.project.join(path)).unwrap()
    }

    /// A client that started `ackydevelop --mcp`, and has said hello.
    pub fn bridge(&self) -> Client {
        let mut process = Command::new(APP)
            .arg("--mcp")
            .env("HOME", self.home.path().canonicalize().unwrap())
            .env_remove("XDG_CONFIG_HOME")
            .current_dir(&self.project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = Lines::new(process.stdout.take().unwrap());
        let input = process.stdin.take();
        Client::hello(Way::Bridge(process, input, output))
    }

    /// A client using HTTP, that has said hello.
    pub fn http(&self) -> Client {
        let at = self.http.clone().expect("the server is on");
        Client::hello(Way::Http(at, None))
    }

    /// Close it, as a crash would: nothing is tidied up.
    pub fn kill(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        // It ends when its input does.
        drop(self.input.take());
        let start = Instant::now();
        while matches!(self.process.try_wait(), Ok(None)) {
            if start.elapsed() > Duration::from_secs(5) {
                self.kill();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

enum Way {
    Bridge(Child, Option<ChildStdin>, Lines),
    /// The address, and the session it gave.
    Http(String, Option<String>),
}

/// An MCP client.
pub struct Client {
    way: Way,
    next: u64,
}

impl Client {
    fn hello(way: Way) -> Self {
        let mut client = Self { way, next: 0 };
        let hello = client.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "Harness", "version": "1"}}),
        );
        assert_eq!(hello["result"]["serverInfo"]["name"], "ackyDevelop");
        client.notify("notifications/initialized", json!({}));
        client
    }

    /// Send a request and wait for its reply.
    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        let reply = self
            .send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .expect("a reply");
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        let note = json!({"jsonrpc": "2.0", "method": method, "params": params});
        if let Way::Bridge(_, input, _) = &mut self.way {
            writeln!(input.as_mut().unwrap(), "{note}").unwrap();
        } else {
            assert_eq!(self.send(&note), None);
        }
    }

    /// Use a tool. Err: the tool said it failed.
    pub fn tool(&mut self, name: &str, args: Value) -> Result<String, String> {
        let reply = self.request("tools/call", json!({"name": name, "arguments": args}));
        let result = &reply["result"];
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("not a tool's answer: {reply}"))
            .to_owned();
        match result["isError"].as_bool() {
            Some(false) => Ok(text),
            _ => Err(text),
        }
    }

    /// Use a tool that asks, pressing `button` on the question.
    pub fn tool_then(
        &mut self,
        editor: &mut Editor,
        name: &str,
        args: Value,
        button: &str,
    ) -> Result<String, String> {
        std::thread::scope(|s| {
            let answer = s.spawn(|| self.tool(name, args));
            editor.click(button);
            answer.join().unwrap()
        })
    }

    /// Send a message through the bridge, do something, then go without
    /// waiting for a reply.
    pub fn leave_after(mut self, message: &Value, then: impl FnOnce()) {
        let Way::Bridge(_, input, _) = &mut self.way else {
            panic!("only for the bridge");
        };
        writeln!(input.as_mut().unwrap(), "{message}").unwrap();
        then();
    }

    fn send(&mut self, message: &Value) -> Option<Value> {
        match &mut self.way {
            Way::Bridge(_, input, output) => {
                writeln!(input.as_mut().unwrap(), "{message}").unwrap();
                Some(output.next())
            }
            Way::Http(at, session) => {
                let mut headers = format!("Authorization: Bearer {TOKEN}\r\n");
                if let Some(session) = session {
                    headers += &format!("Mcp-Session-Id: {session}\r\n");
                }
                let (status, head, body) = post(at, &headers, &message.to_string());
                let given = head
                    .lines()
                    .find_map(|l| l.strip_prefix("Mcp-Session-Id: "));
                if let Some(given) = given {
                    *session = Some(given.to_owned());
                }
                match status {
                    200 => Some(serde_json::from_str(&body).unwrap()),
                    202 => None,
                    _ => panic!("HTTP {status}: {body}"),
                }
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Way::Bridge(process, input, _) = &mut self.way {
            drop(input.take());
            let _ = process.wait();
        }
    }
}

/// POST to an editor's `/mcp`, for its project: the status, headers and
/// body.
pub fn post(at: &str, headers: &str, body: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(at).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let len = body.len();
    write!(
        stream,
        "POST /mcp?project=shop HTTP/1.1\r\nHost: {at}\r\nContent-Length: {len}\r\n{headers}\r\n{body}"
    )
    .unwrap();
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, head.to_owned(), body.to_owned())
}

/// Whether `path` is there.
pub fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// Plugins for the pictures of the Plugin Editor (#12), as settings.toml
/// has them.
pub const PLUGINS: &str = r##"[[plugins]]
name = "Format JSON"
mode = "selection"
shortcut = "Cmd+Alt+J"
files = "*.json, *.jsonc"
icon = "braces"
pinned = true
command = """
#!/usr/bin/env python3
# Pretty-print the selected JSON, keys sorted.
import json, sys

data = json.load(sys.stdin)
print(json.dumps(data, indent=2, sort_keys=True))
"""

[[plugins]]
name = "goimports"
mode = "file"
files = "*.go"
on_save = true
icon = "package"
command = "goimports -w \"$FILE\""

[[plugins]]
name = "prettier"
mode = "file"
files = "*.html, *.css, *.js, *.json, *.md, *.yaml, *.yml"
on_save = true
icon = "brush"
command = "prettier --write \"$FILE\""

[[plugins]]
name = "Sort lines"
mode = "selection"
shortcut = "Cmd+Alt+S"
icon = "sort"
command = "sort"

[[plugins]]
name = "Wrap in <details>"
mode = "selection"
icon = "code"
command = """
#!/bin/bash
echo "<details>"
cat
echo "</details>"
"""

[[plugins]]
name = "Title Case"
mode = "selection"
icon = "letters"
command = "#!/usr/bin/env ruby\nputs STDIN.read.split.map(&:capitalize).join(' ')\n"

[[plugins]]
name = "Base64 encode"
mode = "selection"
icon = "lock"
enabled = false
command = "base64"
"##;

/// A project's plugins for the same pictures: not yet approved.
pub const PROJECT_PLUGINS: &str = r#"[[plugins]]
name = "Lint templates"
mode = "file"
files = "templates/*.html"
on_save = true
icon = "check"
command = "make lint-templates"
"#;
