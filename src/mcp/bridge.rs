//! `ackydevelop --mcp`: MCP over stdin and stdout, for clients that start a
//! command (#34). It answers for itself except for tool calls, which go to
//! the running editor over its socket. It looks for the editor at each call,
//! so either can be started first, or restarted.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::protocol::{self, Answer};

/// Run until the client closes stdin.
pub fn run() {
    let Some(dir) = super::socket_dir() else {
        eprintln!("ackyDevelop: no home folder");
        return;
    };
    let here = std::env::current_dir().unwrap_or_default();
    let here = here.canonicalize().unwrap_or(here);
    relay(
        &dir,
        &here,
        io::stdin().lock(),
        Arc::new(Mutex::new(io::stdout())),
    );
}

/// Relay for a client working in `folder` until `input` ends, then cancel
/// what's still waiting.
pub fn relay<W: Write + Send + 'static>(
    dir: &Path,
    folder: &Path,
    mut input: impl BufRead,
    output: Arc<Mutex<W>>,
) {
    let mut client = String::new();
    let waiting: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> = Arc::default();
    let mut threads = Vec::new();
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        let message = serde_json::from_slice::<Value>(&line);
        let blank = line.trim_ascii().is_empty();
        line.clear();
        let Ok(message) = message else {
            if !blank {
                let error = json!({"code": -32700, "message": "Not JSON"});
                write(
                    &output,
                    &json!({"jsonrpc": "2.0", "id": null, "error": error}),
                );
            }
            continue;
        };
        if let Some(name) = protocol::client(&message) {
            client = name;
        }
        if let Some(id) = protocol::cancels(&message)
            && let Some(gone) = lock(&waiting).get(&id)
        {
            gone.store(true, Ordering::Relaxed);
        }
        // Each on its own thread: a call can wait on the user.
        let gone = Arc::<AtomicBool>::default();
        let key = message["id"].to_string();
        lock(&waiting).insert(key.clone(), gone.clone());
        let (dir, folder, client) = (dir.to_owned(), folder.to_owned(), client.clone());
        let (output, waiting) = (output.clone(), waiting.clone());
        threads.retain(|t: &std::thread::JoinHandle<()>| !t.is_finished());
        let call = message["method"] == "tools/call" || message.is_array();
        let work = move || {
            let reply = protocol::handle(&message, &|tool, args| {
                ask(&dir, &folder, &client, tool, args, &gone)
            });
            lock(&waiting).remove(&key);
            if let Some(reply) = reply
                && !gone.load(Ordering::Relaxed)
            {
                write(&output, &reply);
            }
        };
        if call {
            threads.push(std::thread::spawn(work));
        } else {
            work();
        }
    }
    for gone in lock(&waiting).values() {
        gone.store(true, Ordering::Relaxed);
    }
    for thread in threads {
        let _ = thread.join();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn write(output: &Mutex<impl Write>, reply: &Value) {
    let mut out = lock(output);
    let _ = writeln!(out, "{reply}");
    let _ = out.flush();
}

/// A running editor: its project, and a connection.
type Editor = (Option<PathBuf>, BufReader<UnixStream>);

/// Have the right editor do it.
fn ask(
    dir: &Path,
    folder: &Path,
    client: &str,
    tool: &str,
    args: Value,
    gone: &AtomicBool,
) -> Answer {
    let (_, mut editor) = choose(editors(dir), folder)?;
    let lost = |_| "Lost the connection to ackyDevelop".to_owned();
    let call = json!({"client": client, "tool": tool, "args": args});
    writeln!(editor.get_mut(), "{call}").map_err(lost)?;
    let _ = editor
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(100)));
    let mut line = Vec::new();
    loop {
        match editor.read_until(b'\n', &mut line) {
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(lost(e)),
        }
        // Dropping the connection tells the editor.
        if gone.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
    }
    let reply: Value = serde_json::from_slice(&line).map_err(|e| lost(e.into()))?;
    match (reply["ok"].as_str(), reply["error"].as_str()) {
        (Some(text), _) => Ok(text.to_owned()),
        (_, Some(text)) => Err(text.to_owned()),
        _ => Err("ackyDevelop sent something unexpected".into()),
    }
}

/// Every editor that's running with its server on.
fn editors(dir: &Path) -> Vec<Editor> {
    let reach = |path: PathBuf| -> Option<Editor> {
        let mut stream = BufReader::new(UnixStream::connect(path).ok()?);
        let wait = Some(Duration::from_secs(2));
        stream.get_ref().set_read_timeout(wait).ok()?;
        writeln!(stream.get_mut(), "{{}}").ok()?;
        let mut line = String::new();
        stream.read_line(&mut line).ok()?;
        let reply: Value = serde_json::from_str(&line).ok()?;
        Some((reply["project"].as_str().map(PathBuf::from), stream))
    };
    let found = super::server::sockets(dir).into_iter();
    found.filter_map(reach).collect()
}

/// The editor whose project `folder` is in (the innermost), or the only one.
fn choose(mut editors: Vec<Editor>, folder: &Path) -> Result<Editor, String> {
    let depth = |e: &Editor| {
        let project = e.0.as_deref().filter(|p| folder.starts_with(p));
        project.map_or(0, |p| p.components().count())
    };
    editors.sort_by_key(depth);
    let Some(best) = editors.pop() else {
        return Err(
            "ackyDevelop isn't running, or its MCP server is off. Open the project and turn the \
             server on in Settings, under MCP Server."
                .into(),
        );
    };
    if depth(&best) == 0 && !editors.is_empty() {
        editors.push(best);
        let open: Vec<String> = editors
            .iter()
            .filter_map(|e| Some(e.0.as_ref()?.display().to_string()))
            .collect();
        return Err(format!(
            "Several ackyDevelop windows are open, and none has {}. Their projects: {}",
            folder.display(),
            open.join(", ")
        ));
    }
    Ok(best)
}
