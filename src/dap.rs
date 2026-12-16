//! A Debug Adapter Protocol client for Delve (#30), the same framing as
//! LSP. One debug session at a time.
//!
//! `make debug` (#60): Delve runs headless in a terminal tab and prints its
//! address; [`Debugger::attach`] connects to it. The program's output and
//! typing stay in that terminal.
//!
//! Start: connect, `initialize`, `attach` (mode remote), then on
//! `initialized` send the breakpoints and `configurationDone`, which starts
//! the program. When it stops: `stackTrace` for the stopped
//! goroutine, then `scopes` and `variables` for the top frame, and
//! `evaluate` for each watch. Variables
//! expand on request. A reader thread fills in shared state; the UI never
//! waits.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// Breakpoints: 0-based lines per file.
pub type Breakpoints = BTreeMap<PathBuf, BTreeSet<usize>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    pub path: Option<PathBuf>,
    /// 0-based.
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub kind: String,
    /// Non-zero when it has children to expand.
    pub children: i64,
    /// What to watch to see it again: `user.Name` for a field `Name`.
    /// Empty when Delve has no expression for it.
    pub expr: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goroutine {
    pub id: i64,
    pub name: String,
}

/// Where the debuggee is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Run {
    /// Connecting and starting the program.
    #[default]
    Starting,
    Running,
    /// Stopped: why, and on which goroutine.
    Stopped {
        reason: String,
        thread: i64,
    },
    /// Finished (exit code if known) or failed (the error).
    Ended(String),
}

#[derive(Default)]
struct State {
    run: Run,
    next_seq: i64,
    pending: HashMap<i64, Pending>,
    frames: Vec<Frame>,
    /// The frame shown (its variables).
    frame: Option<i64>,
    goroutines: Vec<Goroutine>,
    /// Variables by reference (the top frame's locals under `locals`).
    vars: HashMap<i64, Vec<Variable>>,
    locals: Option<i64>,
    /// Expressions to work out at each stop (#60), and what they came to in
    /// the shown frame.
    watches: Vec<String>,
    watched: HashMap<String, Result<Variable, String>>,
    /// Bumped on every change (to repaint and re-read).
    version: u64,
    breakpoints: Breakpoints,
    /// Sent `configurationDone` (breakpoints after this go straight in).
    configured: bool,
}

impl State {
    /// The program moved: what was known about where it stopped is out of
    /// date.
    fn leave(&mut self) {
        self.frames.clear();
        self.frame = None;
        self.vars.clear();
        self.locals = None;
        self.watched.clear();
    }
}

enum Pending {
    Initialize,
    Attach,
    StackTrace,
    Scopes,
    Variables(i64),
    /// A watch, and the frame it was worked out in.
    Watch(String, i64),
    Threads,
    Continue,
    Other,
}

struct Conn {
    state: Mutex<State>,
    stream: Mutex<TcpStream>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        if let Ok(mut s) = self.stream.lock() {
            let _ = write(
                &mut *s,
                &json!({"seq": 0, "type": "request", "command": "disconnect",
                "arguments": {"terminateDebuggee": true}}),
            );
        }
    }
}

/// A debug session. Clone freely; it ends when the last clone goes.
#[derive(Clone)]
pub struct Debugger {
    conn: Arc<Conn>,
}

/// Find dlv: the setting, then PATH, then Go's bin folders.
pub fn find_dlv(setting: &str) -> Option<PathBuf> {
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
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.into_iter()
        .map(|d| d.join("dlv"))
        .find(|p| p.is_file())
}

/// How to install Delve.
pub const INSTALL: &str = "go install github.com/go-delve/delve/cmd/dlv@latest";

fn write(w: &mut impl Write, msg: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg)?;
    write!(w, "Content-Length: {}\r\n\r\n", body.len())?;
    w.write_all(&body)?;
    w.flush()
}

fn read(r: &mut impl BufRead) -> Option<Value> {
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
    std::io::Read::read_exact(r, &mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

/// The address in a line Delve prints when it's ready for an editor to
/// connect (`dlv … --headless`). Only on this machine (#60).
pub fn address(line: &str) -> Option<SocketAddr> {
    let (_, rest) = line.split_once("API server listening at: ")?;
    let addr: SocketAddr = rest.trim().parse().ok()?;
    addr.ip().is_loopback().then_some(addr)
}

const NO_CALLS: &str = "Watches can’t call functions";

/// `call f()` runs the program's code and `dlv …` the debugger's commands.
/// A watch does neither: it's worked out at every stop.
fn runs_code(expr: &str) -> bool {
    matches!(expr.split_whitespace().next(), Some("call" | "dlv"))
}

/// Delve's reason a watch has no value, in our words where it's a common one.
fn watch_error(expr: &str, detail: &str) -> String {
    let why = detail
        .strip_prefix("Unable to evaluate expression: ")
        .unwrap_or(detail);
    if let Some((_, name)) = why.split_once("could not find symbol value for ") {
        return format!("Nothing called {name} in this function");
    }
    if why.contains("function calls not allowed") {
        return NO_CALLS.to_owned();
    }
    if why.is_empty() {
        return format!("Couldn’t work out {expr}");
    }
    why.to_owned()
}

/// How long connecting to Delve may take. It's on this machine, so it
/// either answers at once or isn't there.
const CONNECT: std::time::Duration = std::time::Duration::from_millis(500);

impl Debugger {
    /// Connect to Delve waiting at `addr` and start its program (#60).
    pub fn attach(
        addr: SocketAddr,
        breakpoints: Breakpoints,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let stream = TcpStream::connect_timeout(&addr, CONNECT)
            .map_err(|e| format!("Couldn't reach Delve at {addr}: {e}"))?;
        let debugger = Self::over(stream, breakpoints, wake)?;
        debugger.request(
            "attach",
            json!({"request": "attach", "mode": "remote", "stopOnEntry": false}),
            Pending::Attach,
        );
        Ok(debugger)
    }

    /// A session over a connection to Delve, introduced but not yet told
    /// what to run.
    fn over(
        stream: TcpStream,
        breakpoints: Breakpoints,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let reader = stream.try_clone().map_err(|e| e.to_string())?;
        let conn = Arc::new(Conn {
            state: Mutex::new(State {
                breakpoints,
                ..Default::default()
            }),
            stream: Mutex::new(stream),
            wake: Box::new(wake),
        });
        let reader_weak = Arc::downgrade(&conn);
        let debugger = Self { conn };
        std::thread::spawn(move || {
            let mut reader = BufReader::new(reader);
            while let Some(msg) = read(&mut reader) {
                let Some(conn) = reader_weak.upgrade() else {
                    return;
                };
                let d = Debugger { conn };
                d.handle(msg);
                (d.conn.wake)();
            }
            if let Some(conn) = reader_weak.upgrade() {
                if let Ok(mut s) = conn.state.lock()
                    && !matches!(s.run, Run::Ended(_))
                {
                    s.run = Run::Ended("The debugger stopped".to_owned());
                    s.version += 1;
                }
                (conn.wake)();
            }
        });
        debugger.request(
            "initialize",
            json!({"clientID": "ackydevelop", "adapterID": "go", "linesStartAt1": true,
                   "columnsStartAt1": true, "pathFormat": "path", "supportsVariableType": true}),
            Pending::Initialize,
        );
        Ok(debugger)
    }

    fn request(&self, command: &str, arguments: Value, pending: Pending) {
        let seq = match self.conn.state.lock() {
            Ok(mut s) => {
                s.next_seq += 1;
                let seq = s.next_seq;
                s.pending.insert(seq, pending);
                seq
            }
            Err(_) => return,
        };
        if let Ok(mut stream) = self.conn.stream.lock() {
            let _ = write(
                &mut *stream,
                &json!({"seq": seq, "type": "request", "command": command, "arguments": arguments}),
            );
        }
    }

    fn handle(&self, msg: Value) {
        let kind = msg.get("type").and_then(Value::as_str).unwrap_or_default();
        match kind {
            "event" => self.event(
                msg.get("event").and_then(Value::as_str).unwrap_or_default(),
                msg.get("body").cloned().unwrap_or(Value::Null),
            ),
            "response" => {
                let seq = msg.get("request_seq").and_then(Value::as_i64).unwrap_or(-1);
                let ok = msg.get("success").and_then(Value::as_bool).unwrap_or(false);
                let body = msg.get("body").cloned().unwrap_or(Value::Null);
                let pending = self
                    .conn
                    .state
                    .lock()
                    .ok()
                    .and_then(|mut s| s.pending.remove(&seq));
                if !ok {
                    let message = msg
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("failed")
                        .to_owned();
                    let detail = body
                        .get("error")
                        .and_then(|e| e.get("format"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    if let Some(Pending::Attach | Pending::Initialize) = pending
                        && let Ok(mut s) = self.conn.state.lock()
                    {
                        // dlv often repeats the message in the detail.
                        let why = if detail.is_empty() {
                            message
                        } else if detail.starts_with(&message) {
                            detail
                        } else {
                            format!("{message}: {detail}")
                        };
                        s.run = Run::Ended(why);
                        s.version += 1;
                    } else if let Some(Pending::Watch(expr, frame)) = pending {
                        let why = watch_error(&expr, &detail);
                        self.got_watch(expr, frame, Err(why));
                    }
                    return;
                }
                match pending {
                    Some(Pending::StackTrace) => self.got_frames(&body),
                    Some(Pending::Scopes) => {
                        let locals = body
                            .get("scopes")
                            .and_then(Value::as_array)
                            .and_then(|a| a.first())
                            .and_then(|s| s.get("variablesReference"))
                            .and_then(Value::as_i64);
                        if let Some(r) = locals {
                            if let Ok(mut s) = self.conn.state.lock() {
                                s.locals = Some(r);
                            }
                            self.expand(r);
                        }
                    }
                    Some(Pending::Variables(r)) => {
                        let vars = body
                            .get("variables")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .map(|v| Variable {
                                        name: v
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_owned(),
                                        value: v
                                            .get("value")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_owned(),
                                        kind: v
                                            .get("type")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_owned(),
                                        children: v
                                            .get("variablesReference")
                                            .and_then(Value::as_i64)
                                            .unwrap_or(0),
                                        expr: v
                                            .get("evaluateName")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_owned(),
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        if let Ok(mut s) = self.conn.state.lock() {
                            s.vars.insert(r, vars);
                            s.version += 1;
                        }
                    }
                    Some(Pending::Watch(expr, frame)) => {
                        let text = |key: &str| {
                            let v = body.get(key).and_then(Value::as_str);
                            v.unwrap_or_default().to_owned()
                        };
                        let value = Variable {
                            name: expr.clone(),
                            expr: expr.clone(),
                            value: text("result"),
                            kind: text("type"),
                            children: body
                                .get("variablesReference")
                                .and_then(Value::as_i64)
                                .unwrap_or(0),
                        };
                        self.got_watch(expr, frame, Ok(value));
                    }
                    // Delve says a step has set the program going with an
                    // event, but Resume only with this answer.
                    Some(Pending::Continue) => self.going(),
                    Some(Pending::Threads) => {
                        let list = body
                            .get("threads")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(|t| {
                                        Some(Goroutine {
                                            id: t.get("id")?.as_i64()?,
                                            name: t.get("name")?.as_str()?.to_owned(),
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        if let Ok(mut s) = self.conn.state.lock() {
                            s.goroutines = list;
                            s.version += 1;
                        }
                    }
                    Some(Pending::Attach | Pending::Initialize | Pending::Other) | None => {}
                }
            }
            _ => {}
        }
    }

    fn event(&self, event: &str, body: Value) {
        match event {
            "initialized" => {
                let bps = self
                    .conn
                    .state
                    .lock()
                    .map(|s| s.breakpoints.clone())
                    .unwrap_or_default();
                for (path, lines) in &bps {
                    self.send_breakpoints(path, lines);
                }
                self.request("configurationDone", json!({}), Pending::Other);
                if let Ok(mut s) = self.conn.state.lock() {
                    s.configured = true;
                    if s.run == Run::Starting {
                        s.run = Run::Running;
                    }
                    s.version += 1;
                }
            }
            "stopped" => {
                let thread = body.get("threadId").and_then(Value::as_i64).unwrap_or(1);
                let reason = body
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("paused")
                    .to_owned();
                if let Ok(mut s) = self.conn.state.lock() {
                    s.run = Run::Stopped { reason, thread };
                    s.leave();
                    s.version += 1;
                }
                self.request(
                    "stackTrace",
                    json!({"threadId": thread, "startFrame": 0, "levels": 50}),
                    Pending::StackTrace,
                );
                self.request("threads", json!({}), Pending::Threads);
            }
            "continued" => self.going(),
            "exited" => {
                let code = body.get("exitCode").and_then(Value::as_i64).unwrap_or(0);
                if let Ok(mut s) = self.conn.state.lock() {
                    s.run = Run::Ended(format!("Exited with code {code}"));
                    s.leave();
                    s.version += 1;
                }
            }
            "terminated" => {
                if let Ok(mut s) = self.conn.state.lock() {
                    if !matches!(s.run, Run::Ended(_)) {
                        s.run = Run::Ended("Finished".to_owned());
                    }
                    s.leave();
                    s.version += 1;
                }
                // Delve waits for this before it exits and deletes its
                // build; `make` in the terminal waits for Delve (#60).
                self.stop();
            }
            _ => {}
        }
    }

    /// The program is running again.
    fn going(&self) {
        if let Ok(mut s) = self.conn.state.lock() {
            s.run = Run::Running;
            s.leave();
            s.version += 1;
        }
    }

    fn got_frames(&self, body: &Value) {
        let frames: Vec<Frame> = body
            .get("stackFrames")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|f| {
                        Some(Frame {
                            id: f.get("id")?.as_i64()?,
                            name: f
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("?")
                                .to_owned(),
                            path: f
                                .get("source")
                                .and_then(|s| s.get("path"))
                                .and_then(Value::as_str)
                                .map(PathBuf::from),
                            line: (f.get("line").and_then(Value::as_u64).unwrap_or(1) as usize)
                                .saturating_sub(1),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let top = frames.first().map(|f| f.id);
        if let Ok(mut s) = self.conn.state.lock() {
            s.frames = frames;
            s.frame = top;
            s.version += 1;
        }
        if let Some(id) = top {
            self.request("scopes", json!({"frameId": id}), Pending::Scopes);
        }
        self.work_out_watches();
    }

    /// The expressions to work out at each stop (#60).
    pub fn set_watches(&self, watches: &[String]) {
        if let Ok(mut s) = self.conn.state.lock() {
            if s.watches == watches {
                return;
            }
            s.watches = watches.to_vec();
        }
        self.work_out_watches();
    }

    /// Ask for the watches not known yet in the shown frame.
    fn work_out_watches(&self) {
        let Some((frame, watches)) = self.conn.state.lock().ok().and_then(|s| {
            let new = s.watches.iter().filter(|w| !s.watched.contains_key(*w));
            Some((s.frame?, new.cloned().collect::<Vec<_>>()))
        }) else {
            return;
        };
        for expr in watches {
            if runs_code(&expr) {
                self.got_watch(expr, frame, Err(NO_CALLS.to_owned()));
                continue;
            }
            self.request(
                "evaluate",
                json!({"expression": expr, "frameId": frame, "context": "watch"}),
                Pending::Watch(expr, frame),
            );
        }
    }

    fn got_watch(&self, expr: String, frame: i64, value: Result<Variable, String>) {
        if let Ok(mut s) = self.conn.state.lock()
            && s.frame == Some(frame)
        {
            s.watched.insert(expr, value);
            s.version += 1;
        }
    }

    /// What a watch came to in the shown frame, once known.
    pub fn watch(&self, expr: &str) -> Option<Result<Variable, String>> {
        self.conn.state.lock().ok()?.watched.get(expr).cloned()
    }

    /// Show another frame's variables.
    pub fn select_frame(&self, id: i64) {
        if let Ok(mut s) = self.conn.state.lock() {
            s.frame = Some(id);
            s.locals = None;
            s.watched.clear();
            s.version += 1;
        }
        self.request("scopes", json!({"frameId": id}), Pending::Scopes);
        self.work_out_watches();
    }

    /// Load a variable's children (once).
    pub fn expand(&self, reference: i64) {
        if reference <= 0
            || self
                .conn
                .state
                .lock()
                .is_ok_and(|s| s.vars.contains_key(&reference))
        {
            return;
        }
        self.request(
            "variables",
            json!({"variablesReference": reference}),
            Pending::Variables(reference),
        );
    }

    fn send_breakpoints(&self, path: &Path, lines: &BTreeSet<usize>) {
        let bps: Vec<Value> = lines.iter().map(|l| json!({"line": l + 1})).collect();
        self.request(
            "setBreakpoints",
            json!({"source": {"path": path}, "breakpoints": bps}),
            Pending::Other,
        );
    }

    /// Update one file's breakpoints while debugging.
    pub fn set_breakpoints(&self, path: &Path, lines: &BTreeSet<usize>) {
        let configured = match self.conn.state.lock() {
            Ok(mut s) => {
                // Edits that move breakpoints leave the program's alone.
                if s.breakpoints.get(path).unwrap_or(&BTreeSet::new()) == lines {
                    return;
                }
                s.breakpoints.insert(path.to_path_buf(), lines.clone());
                s.configured
            }
            Err(_) => false,
        };
        if configured {
            self.send_breakpoints(path, lines);
        }
    }

    fn stopped_thread(&self) -> Option<i64> {
        match self.conn.state.lock().ok()?.run {
            Run::Stopped { thread, .. } => Some(thread),
            _ => None,
        }
    }

    fn step(&self, command: &str) {
        if let Some(thread) = self.stopped_thread() {
            self.request(command, json!({"threadId": thread}), Pending::Other);
        }
    }

    pub fn continue_(&self) {
        if let Some(thread) = self.stopped_thread() {
            self.request("continue", json!({"threadId": thread}), Pending::Continue);
        }
    }

    pub fn step_over(&self) {
        self.step("next");
    }

    pub fn step_into(&self) {
        self.step("stepIn");
    }

    pub fn step_out(&self) {
        self.step("stepOut");
    }

    pub fn pause(&self) {
        if self.run() == Run::Running {
            self.request("pause", json!({"threadId": 1}), Pending::Other);
        }
    }

    /// End the session (and the program).
    pub fn stop(&self) {
        self.request(
            "disconnect",
            json!({"terminateDebuggee": true}),
            Pending::Other,
        );
    }

    /// Not ended yet.
    pub fn live(&self) -> bool {
        !matches!(self.run(), Run::Ended(_))
    }

    pub fn run(&self) -> Run {
        self.conn
            .state
            .lock()
            .map(|s| s.run.clone())
            .unwrap_or_default()
    }

    pub fn version(&self) -> u64 {
        self.conn.state.lock().map_or(0, |s| s.version)
    }

    pub fn frames(&self) -> Vec<Frame> {
        self.conn
            .state
            .lock()
            .map(|s| s.frames.clone())
            .unwrap_or_default()
    }

    pub fn frame(&self) -> Option<i64> {
        self.conn.state.lock().ok()?.frame
    }

    pub fn goroutines(&self) -> Vec<Goroutine> {
        self.conn
            .state
            .lock()
            .map(|s| s.goroutines.clone())
            .unwrap_or_default()
    }

    /// The shown frame's local variables, once loaded.
    pub fn locals(&self) -> Option<Vec<Variable>> {
        let s = self.conn.state.lock().ok()?;
        s.vars.get(&s.locals?).cloned()
    }

    /// A variable's children, once loaded.
    pub fn children(&self, reference: i64) -> Option<Vec<Variable>> {
        self.conn.state.lock().ok()?.vars.get(&reference).cloned()
    }

    /// Where execution is stopped: the shown frame's file and line.
    pub fn position(&self) -> Option<(PathBuf, usize)> {
        let s = self.conn.state.lock().ok()?;
        if !matches!(s.run, Run::Stopped { .. }) {
            return None;
        }
        let f = s.frames.iter().find(|f| Some(f.id) == s.frame)?;
        Some((f.path.clone()?, f.line))
    }
}

/// Breakpoints saved per project in `.acky/cache/breakpoints.toml`.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Saved {
    #[serde(default)]
    files: BTreeMap<String, Vec<usize>>,
}

const SAVED: &str = "breakpoints.toml";

pub fn load_breakpoints(root: &Path) -> Breakpoints {
    std::fs::read_to_string(crate::project_dir::cache_path(root, SAVED))
        .ok()
        .and_then(|t| toml::from_str::<Saved>(&t).ok())
        .map(|s| {
            s.files
                .into_iter()
                .map(|(rel, lines)| (root.join(rel), lines.into_iter().collect()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_breakpoints(root: &Path, bps: &Breakpoints) {
    let files = bps
        .iter()
        .filter(|(_, l)| !l.is_empty())
        .filter_map(|(p, l)| {
            Some((
                p.strip_prefix(root).ok()?.to_string_lossy().into_owned(),
                l.iter().copied().collect(),
            ))
        })
        .collect();
    if let (Ok(file), Ok(text)) = (
        crate::project_dir::cache_file(root, SAVED),
        toml::to_string(&Saved { files }),
    ) {
        let _ = crate::project_dir::write_atomic(&file, &text);
    }
}

/// Watches saved per project in `.acky/cache/watches.toml`.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SavedWatches {
    #[serde(default)]
    watches: Vec<String>,
}

const WATCHES: &str = "watches.toml";

pub fn load_watches(root: &Path) -> Vec<String> {
    std::fs::read_to_string(crate::project_dir::cache_path(root, WATCHES))
        .ok()
        .and_then(|t| toml::from_str::<SavedWatches>(&t).ok())
        .map(|s| s.watches)
        .unwrap_or_default()
}

pub fn save_watches(root: &Path, watches: &[String]) {
    if let (Ok(file), Ok(text)) = (
        crate::project_dir::cache_file(root, WATCHES),
        toml::to_string(&SavedWatches {
            watches: watches.to_vec(),
        }),
    ) {
        let _ = crate::project_dir::write_atomic(&file, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(
                start.elapsed() < Duration::from_secs(180),
                "debugger: no {what}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn reads_delves_address_only_for_this_machine() {
        let at = |line: &str| address(line).map(|a| a.to_string());
        assert_eq!(
            at("API server listening at: 127.0.0.1:51234\r").as_deref(),
            Some("127.0.0.1:51234")
        );
        // Shell integration's marks can come first on the line.
        assert_eq!(
            at("\x1b]133;C\x07API server listening at: [::1]:4000").as_deref(),
            Some("[::1]:4000")
        );
        assert_eq!(at("API server listening at: 10.0.0.5:4000"), None);
        assert_eq!(at("API server listening at: 0.0.0.0:4000"), None);
        assert_eq!(at("API server listening at: [::]:4000"), None);
        assert_eq!(at("API server listening at: 127.0.0.1:<port>"), None);
        // `dlv dap` waits to be told what to launch: not for attaching.
        assert_eq!(at("DAP server listening at: 127.0.0.1:4000"), None);
    }

    #[test]
    fn watches_round_trip_per_project() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_watches(dir.path()).is_empty());
        let watches = ["user.Name".to_owned(), "m[\"a\"]".to_owned()];
        save_watches(dir.path(), &watches);
        assert_eq!(load_watches(dir.path()), watches);
        assert!(dir.path().join(".acky/cache/watches.toml").is_file());
    }

    #[test]
    fn breakpoints_round_trip_per_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut bps = Breakpoints::new();
        bps.entry(root.join("main.go")).or_default().extend([3, 9]);
        save_breakpoints(root, &bps);
        assert_eq!(load_breakpoints(root), bps);
    }

    #[test]
    fn debugs_a_main_package_end_to_end() {
        let Some(dlv) = find_dlv("") else { return };
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("go.mod"), "module example.com/d\n\ngo 1.21\n").unwrap();
        let src = "package main\n\nimport \"fmt\"\n\nfunc main() {\n\ttotal := 0\n\tfor i := 1; i <= 3; i++ {\n\t\ttotal += i\n\t}\n\tfmt.Println(\"total\", total)\n}\n";
        let main = root.join("main.go");
        std::fs::write(&main, src).unwrap();
        let mut bps = Breakpoints::new();
        bps.entry(main.clone()).or_default().insert(7); // total += i
        let mut delve = std::process::Command::new(dlv)
            .args(["debug", ".", "--headless", "--listen=127.0.0.1:0"])
            .arg(format!("--output={}", root.join("built").display()))
            .current_dir(&root)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(delve.stdout.take().unwrap());
        let mut line = String::new();
        while address(&line).is_none() {
            line.clear();
            assert_ne!(output.read_line(&mut line).unwrap(), 0, "Delve's address");
        }
        let d = Debugger::attach(address(&line).unwrap(), bps, || {}).unwrap();
        // Hits the breakpoint (the first debug build can be slow).
        let (path, line) = until("stop", || d.position());
        assert_eq!((path, line), (main.clone(), 7));
        let locals = until("locals", || d.locals());
        // Watches: values in the function it's in, at each stop.
        let watched = |d: &Debugger, expr: &str| until(expr, || d.watch(expr));
        d.set_watches(&["i*10", "nope", "call main()", "main()"].map(str::to_owned));
        assert_eq!(watched(&d, "i*10").unwrap().value, "10");
        assert_eq!(
            watched(&d, "nope").unwrap_err(),
            "Nothing called nope in this function"
        );
        for call in ["call main()", "main()"] {
            let why = watched(&d, call).unwrap_err();
            assert_eq!(why, "Watches can’t call functions");
        }
        let value = |name: &str, vars: &[Variable]| {
            vars.iter()
                .find(|v| v.name == name)
                .map(|v| v.value.clone())
        };
        assert_eq!(value("total", &locals).as_deref(), Some("0"));
        assert_eq!(value("i", &locals).as_deref(), Some("1"));
        // Step over twice: the loop's post statement, then back to the body
        // with i = 2… each step stops again.
        for _ in 0..2 {
            let before = d.version();
            d.step_over();
            until("a step", || {
                (d.version() != before && d.position().is_some()).then_some(())
            });
        }
        let locals = until("locals after stepping", || d.locals());
        assert_eq!(value("total", &locals).as_deref(), Some("1"), "{locals:?}");
        let i: i64 = value("i", &locals).unwrap().parse().unwrap();
        assert_eq!(watched(&d, "i*10").unwrap().value, (i * 10).to_string());
        // Clear the breakpoint and continue to the end.
        d.set_breakpoints(&main, &BTreeSet::new());
        d.continue_();
        until("the old values to go", || {
            d.watch("i*10").is_none().then_some(())
        });
        let ended = until("the end", || match d.run() {
            Run::Ended(why) => Some(why),
            _ => None,
        });
        assert!(ended.contains("code 0") || ended == "Finished", "{ended}");
        // Delve exits, leaving the program's output where it was started
        // and no build.
        let mut rest = String::new();
        std::io::Read::read_to_string(&mut output, &mut rest).unwrap();
        assert!(rest.contains("total 6"), "{rest}");
        assert!(delve.wait().is_ok());
        assert!(!root.join("built").exists());
    }
}
