//! A narrow Language Server Protocol client for gopls (#13): Go
//! completions, go-to-definition and diagnostics. Go only; HTML, CSS and
//! HTMX use the project index (`crate::index`).
//!
//! One gopls process per workspace, started when the first Go file opens.
//! A reader thread parses its messages and updates shared state; the UI
//! thread only writes requests and reads results, never blocks. Open Go
//! tabs are synced with full-text `didChange` whenever their text version
//! changes (always before a completion or definition request, so the
//! server answers for what's on screen). Positions are LSP's default
//! UTF-16 columns, converted from the editor's char offsets here.
//!
//! The handle is cheap to clone (each tab's view keeps one); the process is
//! shut down when the last clone goes.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

use ropey::Rope;
use serde_json::{Value, json};

/// How serious a diagnostic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    /// 0-based line and UTF-16 column, start and end.
    pub start: (usize, usize),
    pub end: (usize, usize),
    pub source: Option<String>,
    /// We can suggest a fix (YAML, #52).
    pub fixable: bool,
}

/// A completion from gopls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    /// What to insert.
    pub text: String,
    /// Shown in the list ("func", "var", "type"…).
    pub kind: &'static str,
    /// The signature or type (`func(s string) int`).
    pub detail: Option<String>,
    /// Replace from this char offset (gopls' edit range), if it gave one.
    pub replace_from: Option<usize>,
    pub additional_edits: Vec<(std::ops::Range<usize>, String)>,
}

/// A place in a file: path, 0-based line and UTF-16 column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
}

/// A request's answer, as the UI sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer<T> {
    Waiting,
    Ready(T),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CompletionKey {
    path: PathBuf,
    version: u64,
    offset: usize,
}

enum Pending {
    Initialize,
    Completion(CompletionKey, Rope),
    Definition(u64),
    References(u64),
}

#[derive(Default)]
struct State {
    ready: bool,
    failed: Option<String>,
    next_id: i64,
    /// Messages written before `initialize` finished.
    queued: Vec<Value>,
    /// Open documents: the text version last sent.
    docs: HashMap<PathBuf, u64>,
    pending: HashMap<i64, Pending>,
    completion: Option<(CompletionKey, Option<Vec<Completion>>)>,
    definitions: HashMap<u64, Option<Location>>,
    references: HashMap<u64, Vec<Location>>,
    next_ticket: u64,
    diagnostics: HashMap<PathBuf, Vec<Diagnostic>>,
    /// Bumped whenever diagnostics change.
    diagnostics_version: u64,
}

struct Conn {
    state: Mutex<State>,
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        // Polite first; gopls exits quickly. Then make sure.
        if let Ok(mut stdin) = self.stdin.lock() {
            let _ = write_message(
                &mut *stdin,
                &json!({"jsonrpc": "2.0", "id": -1, "method": "shutdown"}),
            );
            let _ = write_message(&mut *stdin, &json!({"jsonrpc": "2.0", "method": "exit"}));
        }
        if let Ok(mut child) = self.child.lock() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

/// A running gopls. Clone freely.
#[derive(Clone)]
pub struct Gopls {
    conn: Arc<Conn>,
}

/// Find gopls: the setting, then PATH, then Go's bin folders.
pub fn find_gopls(setting: &str) -> Option<PathBuf> {
    let setting = setting.trim();
    if !setting.is_empty() {
        let p = PathBuf::from(setting);
        return p.is_file().then_some(p);
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(gopath) = std::env::var_os("GOPATH") {
        dirs.extend(std::env::split_paths(&gopath).map(|p| p.join("bin")));
    }
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join("go/bin"));
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/local/go/bin"].map(PathBuf::from));
    dirs.into_iter()
        .map(|d| d.join("gopls"))
        .find(|p| p.is_file())
}

/// PATH for gopls: ours plus where `go` usually lives, since an app
/// started from the Dock gets a bare PATH and gopls runs `go`.
pub(crate) fn child_path() -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for extra in ["/opt/homebrew/bin", "/usr/local/go/bin", "/usr/local/bin"] {
        let extra = PathBuf::from(extra);
        if !dirs.contains(&extra) {
            dirs.push(extra);
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

fn uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn path_of(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&raw[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

/// Char offset → (line, UTF-16 column).
pub fn position(text: &Rope, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len_chars());
    let line = text.char_to_line(offset);
    let start = text.line_to_char(line);
    let column = text.slice(start..offset).chars().map(char::len_utf16).sum();
    (line, column)
}

/// (line, UTF-16 column) → char offset, clamped to the line.
pub fn offset(text: &Rope, line: usize, column: usize) -> usize {
    if line >= text.len_lines() {
        return text.len_chars();
    }
    let start = text.line_to_char(line);
    let mut units = 0;
    let mut at = start;
    for ch in text.line(line).chars() {
        if units >= column || ch == '\n' || ch == '\r' {
            break;
        }
        units += ch.len_utf16();
        at += 1;
    }
    at
}

fn write_message(w: &mut impl Write, msg: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg)?;
    write!(w, "Content-Length: {}\r\n\r\n", body.len())?;
    w.write_all(&body)?;
    w.flush()
}

fn read_message(r: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            length = v.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0; length?];
    r.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn kind_name(kind: u64) -> &'static str {
    match kind {
        2..=4 => "func",
        5 | 10 => "field",
        6 => "var",
        7 | 8 | 22 | 25 => "type",
        9 => "package",
        14 => "keyword",
        21 | 20 => "const",
        _ => "",
    }
}

fn completions(result: &Value, text: &Rope) -> Vec<Completion> {
    let items = result
        .get("items")
        .or(Some(result))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out: Vec<(String, Completion)> = items
        .iter()
        .filter_map(|item| {
            let edit = item.get("textEdit");
            let insert = edit
                .and_then(|e| e.get("newText"))
                .or_else(|| item.get("insertText"))
                .or_else(|| item.get("label"))?
                .as_str()?
                .to_owned();
            let replace_from = edit
                .and_then(|e| e.get("range").or_else(|| e.get("replace")))
                .and_then(|r| r.get("start"))
                .and_then(|s| {
                    Some(offset(
                        text,
                        s.get("line")?.as_u64()? as usize,
                        s.get("character")?.as_u64()? as usize,
                    ))
                });
            let mut additional_edits = Vec::new();
            if let Some(edits) = item.get("additionalTextEdits").and_then(Value::as_array) {
                for edit in edits {
                    let position = |key: &str| {
                        let p = edit.get("range")?.get(key)?;
                        Some(offset(
                            text,
                            p.get("line")?.as_u64()? as usize,
                            p.get("character")?.as_u64()? as usize,
                        ))
                    };
                    additional_edits.push((
                        position("start")?..position("end")?,
                        edit.get("newText")?.as_str()?.to_owned(),
                    ));
                }
            }
            let sort = item
                .get("sortText")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            Some((
                sort,
                Completion {
                    text: insert,
                    kind: kind_name(item.get("kind").and_then(Value::as_u64).unwrap_or(0)),
                    detail: item
                        .get("detail")
                        .and_then(Value::as_str)
                        .filter(|d| !d.is_empty())
                        .map(str::to_owned),
                    replace_from,
                    additional_edits,
                },
            ))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter().map(|(_, c)| c).collect()
}

fn location(result: &Value) -> Option<Location> {
    let first = match result {
        Value::Array(a) => a.first()?,
        v => v,
    };
    let uri = first
        .get("uri")
        .or_else(|| first.get("targetUri"))?
        .as_str()?;
    let range = first
        .get("range")
        .or_else(|| first.get("targetSelectionRange"))?;
    let start = range.get("start")?;
    Some(Location {
        path: path_of(uri)?,
        line: start.get("line")?.as_u64()? as usize,
        column: start.get("character")?.as_u64()? as usize,
    })
}

/// Every location in a references answer, by file and line.
fn locations(result: &Value) -> Vec<Location> {
    let mut found: Vec<Location> = result
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(location)
        .collect();
    found.sort_by(|a, b| (&a.path, a.line, a.column).cmp(&(&b.path, b.line, b.column)));
    found
}

fn diagnostics(params: &Value) -> Option<(PathBuf, Vec<Diagnostic>)> {
    let path = path_of(params.get("uri")?.as_str()?)?;
    let list = params
        .get("diagnostics")?
        .as_array()?
        .iter()
        .filter_map(|d| {
            let range = d.get("range")?;
            let pos = |p: &Value| {
                Some((
                    p.get("line")?.as_u64()? as usize,
                    p.get("character")?.as_u64()? as usize,
                ))
            };
            Some(Diagnostic {
                severity: match d.get("severity").and_then(Value::as_u64) {
                    Some(1) | None => Severity::Error,
                    Some(2) => Severity::Warning,
                    _ => Severity::Info,
                },
                message: d.get("message")?.as_str()?.to_owned(),
                start: pos(range.get("start")?)?,
                end: pos(range.get("end")?)?,
                source: d.get("source").and_then(Value::as_str).map(str::to_owned),
                fixable: false,
            })
        })
        .collect();
    Some((path, list))
}

impl Gopls {
    /// Start gopls for `root`. `wake` runs when answers or diagnostics
    /// arrive (to repaint).
    pub fn start(
        executable: &Path,
        root: &Path,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let mut child = Command::new(executable)
            .arg("serve")
            .current_dir(root)
            .env("PATH", child_path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Couldn't start gopls: {e}"))?;
        let stdin = child.stdin.take().ok_or("gopls has no stdin")?;
        let stdout = child.stdout.take().ok_or("gopls has no stdout")?;
        let conn = Arc::new(Conn {
            state: Mutex::new(State::default()),
            stdin: Mutex::new(stdin),
            child: Mutex::new(child),
            wake: Box::new(wake),
        });
        let gopls = Self { conn: conn.clone() };
        // The reader holds a weak reference, so dropping the last handle
        // still shuts gopls down.
        let weak = Arc::downgrade(&conn);
        drop(conn);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Some(msg) = read_message(&mut reader) {
                let Some(conn) = weak.upgrade() else { return };
                handle(&conn, msg);
                (conn.wake)();
            }
            if let Some(conn) = weak.upgrade() {
                if let Ok(mut state) = conn.state.lock() {
                    state
                        .failed
                        .get_or_insert_with(|| "gopls stopped".to_owned());
                    state.ready = false;
                }
                (conn.wake)();
            }
        });
        gopls.request_raw(
            "initialize",
            json!({
                "processId": std::process::id(),
                "rootUri": uri(root),
                "workspaceFolders": [{"uri": uri(root), "name": "root"}],
                "capabilities": {
                    "general": {"positionEncodings": ["utf-16"]},
                    "textDocument": {
                        "synchronization": {"didSave": true},
                        "completion": {
                            "completionItem": {"snippetSupport": false},
                            "contextSupport": false
                        },
                        "definition": {"linkSupport": false},
                        "publishDiagnostics": {"relatedInformation": false}
                    },
                    "workspace": {"workspaceFolders": true}
                },
                "initializationOptions": {}
            }),
            Pending::Initialize,
            true,
        );
        Ok(gopls)
    }

    /// Ready to answer, or why it isn't running.
    pub fn status(&self) -> Result<bool, String> {
        let state = self.conn.state.lock().map_err(|e| e.to_string())?;
        match &state.failed {
            Some(e) => Err(e.clone()),
            None => Ok(state.ready),
        }
    }

    fn send(&self, msg: Value, force: bool) {
        if let Ok(mut state) = self.conn.state.lock()
            && !state.ready
            && !force
        {
            state.queued.push(msg);
            return;
        }
        if let Ok(mut stdin) = self.conn.stdin.lock() {
            let _ = write_message(&mut *stdin, &msg);
        }
    }

    fn notify(&self, method: &str, params: Value) {
        self.send(
            json!({"jsonrpc": "2.0", "method": method, "params": params}),
            false,
        );
    }

    fn request_raw(&self, method: &str, params: Value, pending: Pending, force: bool) {
        let id = match self.conn.state.lock() {
            Ok(mut state) => {
                state.next_id += 1;
                let id = state.next_id;
                state.pending.insert(id, pending);
                id
            }
            Err(_) => return,
        };
        self.send(
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
            force,
        );
    }

    /// Make sure gopls has this version of the file (open it the first
    /// time). Cheap when nothing changed.
    pub fn sync(&self, path: &Path, version: u64, text: impl FnOnce() -> String) {
        let sent = self
            .conn
            .state
            .lock()
            .ok()
            .and_then(|s| s.docs.get(path).copied());
        if sent == Some(version) {
            return;
        }
        let text = text();
        if let Ok(mut state) = self.conn.state.lock() {
            state.docs.insert(path.to_path_buf(), version);
        }
        let lsp_version = (version % i32::MAX as u64) as i32;
        if sent.is_none() {
            self.notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri(path), "languageId": "go", "version": lsp_version, "text": text
                }}),
            );
        } else {
            self.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri(path), "version": lsp_version},
                    "contentChanges": [{"text": text}]
                }),
            );
        }
    }

    pub fn saved(&self, path: &Path) {
        if self.is_open(path) {
            self.notify(
                "textDocument/didSave",
                json!({"textDocument": {"uri": uri(path)}}),
            );
        }
    }

    pub fn is_open(&self, path: &Path) -> bool {
        self.conn
            .state
            .lock()
            .is_ok_and(|s| s.docs.contains_key(path))
    }

    /// Close files that are no longer open in a tab.
    pub fn keep_open(&self, open: &[&Path]) {
        let closed: Vec<PathBuf> = match self.conn.state.lock() {
            Ok(mut state) => {
                let closed = state
                    .docs
                    .keys()
                    .filter(|p| !open.contains(&p.as_path()))
                    .cloned()
                    .collect();
                state.docs.retain(|p, _| open.contains(&p.as_path()));
                closed
            }
            Err(_) => return,
        };
        for path in closed {
            self.notify(
                "textDocument/didClose",
                json!({"textDocument": {"uri": uri(&path)}}),
            );
        }
    }

    /// Completions at `offset` in `path` (text version `version`). Asks
    /// gopls the first time for each position; `Waiting` until it answers.
    pub fn complete(
        &self,
        path: &Path,
        version: u64,
        text: &Rope,
        offset: usize,
    ) -> Answer<Vec<Completion>> {
        let key = CompletionKey {
            path: path.to_path_buf(),
            version,
            offset,
        };
        if let Ok(state) = self.conn.state.lock()
            && let Some((k, answer)) = &state.completion
            && *k == key
        {
            return match answer {
                Some(items) => Answer::Ready(items.clone()),
                None => Answer::Waiting,
            };
        }
        self.sync(path, version, || text.to_string());
        if let Ok(mut state) = self.conn.state.lock() {
            state.completion = Some((key.clone(), None));
        }
        let (line, character) = position(text, offset);
        self.request_raw(
            "textDocument/completion",
            json!({
                "textDocument": {"uri": uri(path)},
                "position": {"line": line, "character": character}
            }),
            Pending::Completion(key, text.clone()),
            false,
        );
        Answer::Waiting
    }

    /// Ask where the thing at `offset` is defined. Collect the answer with
    /// [`Gopls::definition_answer`].
    pub fn definition(&self, path: &Path, version: u64, text: &Rope, offset: usize) -> u64 {
        self.sync(path, version, || text.to_string());
        let ticket = match self.conn.state.lock() {
            Ok(mut state) => {
                state.next_ticket += 1;
                state.next_ticket
            }
            Err(_) => return 0,
        };
        let (line, character) = position(text, offset);
        self.request_raw(
            "textDocument/definition",
            json!({
                "textDocument": {"uri": uri(path)},
                "position": {"line": line, "character": character}
            }),
            Pending::Definition(ticket),
            false,
        );
        ticket
    }

    /// Ask where the thing at `offset` is used, not counting where it's
    /// declared. Collect the answer with [`Gopls::references_answer`].
    pub fn references(&self, path: &Path, version: u64, text: &Rope, offset: usize) -> u64 {
        self.sync(path, version, || text.to_string());
        let ticket = match self.conn.state.lock() {
            Ok(mut state) => {
                state.next_ticket += 1;
                state.next_ticket
            }
            Err(_) => return 0,
        };
        let (line, character) = position(text, offset);
        self.request_raw(
            "textDocument/references",
            json!({
                "textDocument": {"uri": uri(path)},
                "position": {"line": line, "character": character},
                "context": {"includeDeclaration": false}
            }),
            Pending::References(ticket),
            false,
        );
        ticket
    }

    /// The answer to a references request: `Waiting`, or every place.
    pub fn references_answer(&self, ticket: u64) -> Answer<Vec<Location>> {
        match self.conn.state.lock() {
            Ok(mut state) => match state.references.remove(&ticket) {
                Some(found) => Answer::Ready(found),
                None if state.failed.is_some() => Answer::Ready(Vec::new()),
                None => Answer::Waiting,
            },
            Err(_) => Answer::Ready(Vec::new()),
        }
    }

    /// The answer to a definition request: `Waiting`, or where (None when
    /// gopls found nothing).
    pub fn definition_answer(&self, ticket: u64) -> Answer<Option<Location>> {
        match self.conn.state.lock() {
            Ok(mut state) => match state.definitions.remove(&ticket) {
                Some(found) => Answer::Ready(found),
                None if state.failed.is_some() => Answer::Ready(None),
                None => Answer::Waiting,
            },
            Err(_) => Answer::Ready(None),
        }
    }

    /// All diagnostics, by file, and a version that changes with them.
    pub fn diagnostics(&self) -> (u64, HashMap<PathBuf, Vec<Diagnostic>>) {
        match self.conn.state.lock() {
            Ok(state) => (state.diagnostics_version, state.diagnostics.clone()),
            Err(_) => (0, HashMap::new()),
        }
    }

    pub fn diagnostics_version(&self) -> u64 {
        self.conn.state.lock().map_or(0, |s| s.diagnostics_version)
    }

    /// Diagnostics for one file.
    pub fn diagnostics_for(&self, path: &Path) -> Vec<Diagnostic> {
        self.conn
            .state
            .lock()
            .ok()
            .and_then(|s| s.diagnostics.get(path).cloned())
            .unwrap_or_default()
    }
}

/// A message from gopls.
fn handle(conn: &Conn, msg: Value) {
    let method = msg.get("method").and_then(Value::as_str);
    let id = msg.get("id").cloned();
    match (method, id) {
        // A request from the server (progress, registrations…): answer
        // with an empty result so it doesn't wait.
        (Some(_), Some(id)) => {
            if let Ok(mut stdin) = conn.stdin.lock() {
                let _ = write_message(
                    &mut *stdin,
                    &json!({"jsonrpc": "2.0", "id": id, "result": null}),
                );
            }
        }
        (Some("textDocument/publishDiagnostics"), None) => {
            if let Some((path, list)) = msg.get("params").and_then(diagnostics)
                && let Ok(mut state) = conn.state.lock()
            {
                if list.is_empty() {
                    state.diagnostics.remove(&path);
                } else {
                    state.diagnostics.insert(path, list);
                }
                state.diagnostics_version += 1;
            }
        }
        (Some(_), None) => {}
        (None, Some(id)) => {
            let Some(id) = id.as_i64() else { return };
            let result = msg.get("result").cloned().unwrap_or(Value::Null);
            let error = msg.get("error").cloned();
            let Ok(mut state) = conn.state.lock() else {
                return;
            };
            match state.pending.remove(&id) {
                Some(Pending::Initialize) => {
                    if let Some(e) = error {
                        state.failed = Some(format!(
                            "gopls didn't start: {}",
                            e.get("message").and_then(Value::as_str).unwrap_or("error")
                        ));
                        return;
                    }
                    state.ready = true;
                    let queued = std::mem::take(&mut state.queued);
                    drop(state);
                    if let Ok(mut stdin) = conn.stdin.lock() {
                        let _ = write_message(
                            &mut *stdin,
                            &json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
                        );
                        for m in queued {
                            let _ = write_message(&mut *stdin, &m);
                        }
                    }
                }
                Some(Pending::Completion(key, text)) => {
                    if state.completion.as_ref().is_some_and(|(k, _)| *k == key) {
                        state.completion = Some((key, Some(completions(&result, &text))));
                    }
                }
                Some(Pending::Definition(ticket)) => {
                    state.definitions.insert(ticket, location(&result));
                }
                Some(Pending::References(ticket)) => {
                    state.references.insert(ticket, locations(&result));
                }
                None => {}
            }
        }
        (None, None) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_parse_sorted_by_file_and_line() {
        let at = |file: &str, line: u64| {
            json!({"uri": format!("file:///p/{file}"),
                   "range": {"start": {"line": line, "character": 2}, "end": {"line": line, "character": 8}}})
        };
        let result = json!([at("b.go", 3), at("a.go", 9), at("a.go", 1)]);
        let found: Vec<_> = locations(&result)
            .into_iter()
            .map(|l| (l.path.to_string_lossy().into_owned(), l.line, l.column))
            .collect();
        assert_eq!(
            found,
            [
                ("/p/a.go".into(), 1, 2),
                ("/p/a.go".into(), 9, 2),
                ("/p/b.go".into(), 3, 2)
            ]
        );
        assert!(locations(&Value::Null).is_empty(), "none found");
    }

    #[test]
    fn utf16_positions_round_trip() {
        let text = Rope::from_str("a😀b\nxé\n");
        assert_eq!(position(&text, 2), (0, 3), "emoji is two UTF-16 units");
        assert_eq!(offset(&text, 0, 3), 2);
        assert_eq!(position(&text, 6), (1, 2));
        assert_eq!(offset(&text, 1, 99), 6, "clamped to the line");
        assert_eq!(offset(&text, 9, 0), text.len_chars());
    }

    #[test]
    fn uris_round_trip_with_spaces() {
        let p = Path::new("/Users/me/My Project/main.go");
        let u = uri(p);
        assert_eq!(u, "file:///Users/me/My%20Project/main.go");
        assert_eq!(path_of(&u).unwrap(), p);
    }

    #[test]
    fn messages_are_framed() {
        let mut buf = Vec::new();
        write_message(&mut buf, &json!({"a": 1})).unwrap();
        assert!(buf.starts_with(b"Content-Length: 7\r\n\r\n"));
        let back = read_message(&mut std::io::Cursor::new(buf)).unwrap();
        assert_eq!(back, json!({"a": 1}));
    }

    #[test]
    fn completion_results_parse_with_edit_ranges() {
        let text = Rope::from_str("fmt.Pr");
        let result = json!({"items": [
            {"label": "Println", "kind": 3, "detail": "func(a ...any) (n int, err error)",
             "sortText": "00001",
             "textEdit": {"range": {"start": {"line": 0, "character": 4}, "end": {"line": 0, "character": 6}}, "newText": "Println"}},
            {"label": "Print", "kind": 3, "sortText": "00000", "insertText": "Print"}
        ]});
        let items = completions(&result, &text);
        assert_eq!(items[0].text, "Print", "sorted by sortText");
        assert_eq!(items[1].replace_from, Some(4));
        assert_eq!(items[1].kind, "func");
    }

    /// End to end with the real gopls, when it's installed.
    #[test]
    fn gopls_completes_defines_and_diagnoses() {
        let Some(exe) = find_gopls("") else { return };
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("go.mod"), "module example.com/t\n\ngo 1.21\n").unwrap();
        let src = "package main\n\nimport \"fmt\"\n\nfunc helper() int { return 1 }\n\nfunc main() {\n\tfmt.Pr\n\t_ = helper()\n}\n";
        let path = root.join("main.go");
        std::fs::write(&path, src).unwrap();
        let gopls = Gopls::start(&exe, &root, || {}).unwrap();
        let text = Rope::from_str(src);
        let wait = |what: &str, f: &mut dyn FnMut() -> bool| {
            let start = std::time::Instant::now();
            while !f() {
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(30),
                    "gopls: no {what}"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        // Completion after `fmt.Pr`.
        let at = src.find("fmt.Pr").unwrap() + 6;
        let mut items = Vec::new();
        wait(
            "completions",
            &mut || match gopls.complete(&path, 1, &text, at) {
                Answer::Ready(list) => {
                    items = list;
                    true
                }
                Answer::Waiting => false,
            },
        );
        assert!(items.iter().any(|c| c.text == "Println"), "{items:?}");
        assert_eq!(items[0].replace_from, Some(src.find("Pr").unwrap()));
        // Definition of helper().
        let call = src.rfind("helper").unwrap() + 2;
        let ticket = gopls.definition(&path, 1, &text, call);
        let mut found = None;
        wait(
            "definition",
            &mut || match gopls.definition_answer(ticket) {
                Answer::Ready(loc) => {
                    found = loc;
                    true
                }
                Answer::Waiting => false,
            },
        );
        let loc = found.expect("helper is defined");
        assert_eq!(loc.path, path);
        assert_eq!(loc.line, 4);
        // `fmt.Pr` doesn't compile: an error diagnostic arrives.
        wait("diagnostics", &mut || {
            gopls
                .diagnostics_for(&path)
                .iter()
                .any(|d| d.severity == Severity::Error)
        });
    }
}
