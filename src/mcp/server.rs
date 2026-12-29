//! Where MCP clients connect while the server is on (#34): a socket only
//! this user can open, for the stdio bridge, and HTTP on this computer with
//! a token. Both hand tool calls to the app and wait for its answer.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::protocol::{self, Answer};
use super::route::{self, Target};

/// A tool call waiting for the app.
pub struct Call {
    /// What the client calls itself.
    pub client: String,
    pub tool: String,
    pub args: Value,
    pub reply: Sender<Answer>,
    /// Nobody is waiting any more: the client cancelled or went away.
    pub gone: Arc<AtomicBool>,
    /// The project it's for (#28).
    pub to: Target,
}

/// Told to an HTTP client that didn't name its project.
const NO_PROJECT: &str =
    "Name the project in the URL: add ?project=<project name>, the name of its folder";
/// Told to a bridge from before #28, which doesn't send its folder.
const OLD_BRIDGE: &str = "Restart your MCP client: it's using an older ackyDevelop";

/// Takes calls to the app.
pub type Sink = Arc<dyn Fn(Call) + Send + Sync>;

/// The longest message accepted.
const MAX_BODY: usize = 8 << 20;
const MAX_HEAD: u64 = 32 << 10;
/// Connections answered at once, each way in.
const MAX_OPEN: usize = 64;
/// How often a waiting call checks that its client is still there.
const CHECK: Duration = Duration::from_millis(100);

pub struct Server {
    shared: Arc<Shared>,
    dir: PathBuf,
    port: u16,
    socket: PathBuf,
    /// Where HTTP is, or why it isn't (the port is taken).
    pub http: Result<SocketAddr, String>,
}

struct Shared {
    stop: AtomicBool,
    token: String,
    /// The open projects, by name, for the bridge to choose between copies
    /// of the app.
    projects: Mutex<Vec<(String, PathBuf)>>,
    /// HTTP clients' names, by the session id given when they said hello.
    /// Each session's client, and when it said hello.
    sessions: Mutex<HashMap<String, (String, Instant)>>,
    /// HTTP calls waiting, by session and request, for cancelling.
    waiting: Mutex<HashMap<(String, String), Arc<AtomicBool>>>,
    sink: Sink,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Server {
    /// Listen. `dir` holds the sockets, one for each running editor.
    pub fn start(dir: &Path, port: u16, token: &str, sink: Sink) -> Result<Self, String> {
        let fail = |e: io::Error| format!("Couldn't start the MCP server: {e}");
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(fail)?;
        // Nobody else may look inside, whatever it was before.
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(fail)?;
        sweep(dir);
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let socket = dir.join(format!("{}-{n}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).map_err(fail)?;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).map_err(fail)?;
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            token: token.to_owned(),
            projects: Mutex::default(),
            sessions: Mutex::default(),
            waiting: Mutex::default(),
            sink,
        });
        listen(
            shared.clone(),
            move || listener.accept().map(|(s, _)| s),
            bridged,
        );
        let mut server = Self {
            shared,
            dir: dir.to_owned(),
            port,
            socket,
            http: Err(String::new()),
        };
        server.start_http();
        Ok(server)
    }

    /// Try for the port, if HTTP isn't up: another window may have let go of it.
    pub fn start_http(&mut self) {
        if self.http.is_ok() {
            return;
        }
        if self.shared.token.is_empty() {
            self.http = Err("No token is set".into());
            return;
        }
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, self.port));
        self.http = match listener.and_then(|l| Ok((l.local_addr()?, l))) {
            Ok((at, listener)) => {
                let accept = move || listener.accept().map(|(s, _)| s);
                listen(self.shared.clone(), accept, http);
                Ok(at)
            }
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => Err(format!(
                "Port {} is in use, perhaps by another app",
                self.port
            )),
            Err(e) => Err(format!("Couldn't listen on port {}: {e}", self.port)),
        };
    }

    /// The projects open in the app's windows, by name.
    pub fn set_projects(&self, open: Vec<(String, PathBuf)>) {
        *lock(&self.shared.projects) = open;
    }

    /// Whether it was started with these.
    pub fn is_for(&self, dir: &Path, port: u16, token: &str) -> bool {
        self.dir == dir && self.port == port && self.shared.token == token
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // Each listener sees `stop` once something connects.
        let _ = UnixStream::connect(&self.socket);
        if let Ok(at) = &self.http {
            let _ = TcpStream::connect_timeout(at, Duration::from_secs(1));
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// Clear the sockets of editors that crashed.
fn sweep(dir: &Path) {
    for path in sockets(dir) {
        let refused =
            UnixStream::connect(&path).is_err_and(|e| e.kind() == io::ErrorKind::ConnectionRefused);
        if refused {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn sockets(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = entries
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "sock"))
        .collect();
    found.sort();
    found
}

/// Answer each connection on its own thread until told to stop.
fn listen<S: Send + 'static>(
    shared: Arc<Shared>,
    accept: impl Fn() -> io::Result<S> + Send + 'static,
    answer: fn(&Shared, S),
) {
    std::thread::spawn(move || {
        let open = Arc::new(AtomicUsize::new(0));
        loop {
            let stream = accept();
            if shared.stop.load(Ordering::Relaxed) {
                return;
            }
            let Ok(stream) = stream else {
                // Out of files, most likely: don't spin.
                std::thread::sleep(CHECK);
                continue;
            };
            if open.fetch_add(1, Ordering::Relaxed) >= MAX_OPEN {
                open.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let (shared, open) = (shared.clone(), open.clone());
            std::thread::spawn(move || {
                answer(&shared, stream);
                open.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
}

impl Shared {
    /// Have the app do it, for as long as `there` says the client waits.
    fn call(
        &self,
        client: &str,
        tool: &str,
        args: Value,
        to: Target,
        gone: Arc<AtomicBool>,
        there: impl Fn() -> bool,
    ) -> Answer {
        let (reply, answer) = mpsc::channel();
        (self.sink)(Call {
            client: name(client),
            tool: tool.to_owned(),
            args,
            reply,
            gone: gone.clone(),
            to,
        });
        loop {
            match answer.recv_timeout(CHECK) {
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !there() {
                gone.store(true, Ordering::Relaxed);
            }
            if gone.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if self.stop.load(Ordering::Relaxed) {
                break;
            }
        }
        gone.store(true, Ordering::Relaxed);
        Err("ackyDevelop's MCP server was turned off".into())
    }
}

/// A client's name as it can be shown: it goes in the question to the user.
fn name(given: &str) -> String {
    let shown: String = given
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ' || (c.is_alphanumeric() && !c.is_ascii()))
        .take(40)
        .collect();
    match shown.trim() {
        "" => "An MCP client".into(),
        shown => shown.to_owned(),
    }
}

/// The bridge's side: a line of JSON each way, one call at a time.
fn bridged(shared: &Shared, stream: UnixStream) {
    let Ok(mut out) = stream.try_clone() else {
        return;
    };
    let mut lines = BufReader::new(stream);
    loop {
        let mut line = Vec::new();
        let limit = (MAX_BODY + 4096) as u64;
        match (&mut lines).take(limit).read_until(b'\n', &mut line) {
            Ok(n) if n > 0 && line.ends_with(b"\n") => {}
            _ => return,
        }
        let Ok(ask) = serde_json::from_slice::<Value>(&line) else {
            return;
        };
        let folder = ask["folder"].as_str().map(PathBuf::from);
        let reply = if let Some(tool) = ask["tool"].as_str() {
            let Some(folder) = folder else {
                let reply = json!({"error": OLD_BRIDGE});
                if writeln!(out, "{reply}").is_err() {
                    return;
                }
                continue;
            };
            let client = ask["client"].as_str().unwrap_or_default();
            let socket = lines.get_ref();
            let there = || {
                still_there(
                    |on| socket.set_nonblocking(on),
                    || {
                        let mut one = [0];
                        (&*socket).read(&mut one)
                    },
                )
            };
            let (args, to) = (ask["args"].clone(), Target::Folder(folder));
            match shared.call(client, tool, args, to, Arc::default(), there) {
                Ok(text) => json!({"ok": text}),
                Err(text) => json!({"error": text}),
            }
        } else if let Some(folder) = folder {
            // How well this app's projects fit the bridge's folder.
            let projects = lock(&shared.projects);
            let depth = projects.iter().map(|(_, p)| route::depth(p, &folder));
            let mut names: Vec<&str> = projects.iter().map(|(n, _)| n.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            json!({"depth": depth.max().unwrap_or(0), "names": names})
        } else {
            // An older bridge's question: nothing it can choose by.
            json!({"project": null})
        };
        if writeln!(out, "{reply}").is_err() {
            return;
        }
    }
}

/// Whether the other end is still connected. `look` reads without waiting.
fn still_there(
    nonblocking: impl Fn(bool) -> io::Result<()>,
    look: impl Fn() -> io::Result<usize>,
) -> bool {
    let _ = nonblocking(true);
    let seen = look();
    let _ = nonblocking(false);
    match seen {
        Ok(n) => n > 0,
        Err(e) => matches!(
            e.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
        ),
    }
}

/// One HTTP request, then the connection closes.
fn http(shared: &Shared, stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let (status, headers, body) = match answer(shared, &stream) {
        Ok(reply) => reply,
        Err(None) => return,
        Err(Some(status)) => (status, String::new(), String::new()),
    };
    let why = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Content Too Large",
    };
    let head = format!(
        "HTTP/1.1 {status} {why}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n{headers}\r\n",
        body.len()
    );
    let mut out = &stream;
    if out.write_all(head.as_bytes()).is_ok() && out.write_all(body.as_bytes()).is_ok() {
        // Let the client read that before the connection goes: closing with
        // some of its request unread would cut the reply off.
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
        let _ = io::copy(&mut out.take(MAX_BODY as u64), &mut io::sink());
    }
}

type Reply = (u16, String, String);

/// Read and answer a request. Err: the status that refuses it, or None to
/// hang up.
fn answer(shared: &Shared, stream: &TcpStream) -> Result<Reply, Option<u16>> {
    let mut input = BufReader::new(stream);
    let mut head = (&mut input).take(MAX_HEAD);
    let mut line = || -> Result<String, Option<u16>> {
        let mut line = String::new();
        match head.read_line(&mut line) {
            Ok(_) if line.ends_with('\n') => Ok(line.trim_end().to_owned()),
            Ok(0) => Err(None),
            Ok(_) => Err(Some(400)),
            Err(_) => Err(None),
        }
    };
    let first = line()?;
    let mut headers: HashMap<String, String> = HashMap::new();
    loop {
        let line = line()?;
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').ok_or(Some(400))?;
        let name = name.to_ascii_lowercase();
        // Two of one of these would let a check look at the wrong one.
        if headers.insert(name, value.trim().to_owned()).is_some() && line_matters(&line) {
            return Err(Some(400));
        }
    }
    let header = |name: &str| headers.get(name).map(String::as_str);
    // A web page can send requests here. One from elsewhere says so in
    // Origin, or in Host if its own name was pointed at this computer.
    let origin = header("origin").map(|o| o.split_once("://").map_or("", |(_, host)| host));
    if !local(header("host").unwrap_or_default()) || origin.is_some_and(|o| !local(o)) {
        return Err(Some(403));
    }
    let key = header("authorization").and_then(|a| a.split_once(' '));
    if !key.is_some_and(|(kind, key)| {
        kind.eq_ignore_ascii_case("bearer") && same(key.trim(), &shared.token)
    }) {
        return Err(Some(401));
    }
    let mut first = first.split(' ');
    let method = first.next().unwrap_or_default();
    let path = first.next().unwrap_or_default();
    let (page, query) = path.split_once('?').unwrap_or((path, ""));
    if page != "/mcp" {
        return Err(Some(404));
    }
    let project = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("project="))
        .map(decode)
        .filter(|name| !name.is_empty());
    let session = header("mcp-session-id").unwrap_or_default().to_owned();
    match method {
        "POST" => {}
        "DELETE" => {
            lock(&shared.sessions).remove(&session);
            return Ok((200, String::new(), String::new()));
        }
        _ => return Ok((405, "Allow: POST, DELETE\r\n".into(), String::new())),
    }
    let chunked = header("transfer-encoding").is_some_and(|t| t.eq_ignore_ascii_case("chunked"));
    let length = match header("content-length") {
        Some(n) => n.parse::<usize>().map_err(|_| Some(400))?,
        None => 0,
    };
    if length > MAX_BODY {
        return Err(Some(413));
    }
    if header("expect").is_some() {
        let mut out = stream;
        let _ = out.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }
    let body = if chunked {
        chunks(&mut input)?
    } else {
        let mut body = vec![0; length];
        input.read_exact(&mut body).map_err(|_| None)?;
        body
    };
    let message: Value = serde_json::from_slice(&body).map_err(|_| Some(400))?;
    let mut headers = String::new();
    if let Some(name) = protocol::client(&message) {
        let id = random().map_err(|_| None)?;
        headers = format!("Mcp-Session-Id: {id}\r\n");
        let mut sessions = lock(&shared.sessions);
        if sessions.len() >= 200
            && let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(id, _)| id.clone())
        {
            sessions.remove(&oldest);
        }
        sessions.insert(id, (name, Instant::now()));
    }
    if let Some(id) = protocol::cancels(&message)
        && let Some(gone) = lock(&shared.waiting).get(&(session.clone(), id))
    {
        gone.store(true, Ordering::Relaxed);
    }
    // A session this server doesn't know (forgotten, or from before a
    // restart): the client must say hello again. No session at all is
    // fine, for clients that never keep one.
    if !session.is_empty()
        && protocol::client(&message).is_none()
        && !lock(&shared.sessions).contains_key(&session)
    {
        return Err(Some(404));
    }
    let client = lock(&shared.sessions)
        .get(&session)
        .map(|(name, _)| name.clone())
        .unwrap_or_default();
    let there = || still_there(|on| stream.set_nonblocking(on), || stream.peek(&mut [0]));
    let reply = protocol::handle(&message, &|tool, args| {
        let gone = Arc::<AtomicBool>::default();
        let key = (session.clone(), message["id"].to_string());
        let Some(project) = project.clone() else {
            return Err(NO_PROJECT.to_owned());
        };
        lock(&shared.waiting).insert(key.clone(), gone.clone());
        let answer = shared.call(&client, tool, args, Target::Name(project), gone, there);
        lock(&shared.waiting).remove(&key);
        answer
    });
    Ok(match reply {
        Some(reply) => (200, headers, reply.to_string()),
        None => (202, headers, String::new()),
    })
}

/// A project's name as it goes after `?project=`: anything but letters,
/// digits and `-._~` as `%XX`, so the URL Settings shows always works.
pub fn url_name(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `%XX` decoded. A `+` stays a `+`: `c++` is a project's name.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = || std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok();
        match bytes[i] {
            b'%' if let Some(n) = hex().and_then(|h| u8::from_str_radix(h, 16).ok()) => {
                out.push(n);
                i += 3;
                continue;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A header that decides whether, or how, a request is read.
fn line_matters(line: &str) -> bool {
    let name = line.split(':').next().unwrap_or_default();
    [
        "host",
        "origin",
        "authorization",
        "content-length",
        "transfer-encoding",
    ]
    .iter()
    .any(|n| name.eq_ignore_ascii_case(n))
}

/// Whether a host, with or without a port, is this computer.
fn local(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    };
    ["localhost", "127.0.0.1", "[::1]"]
        .iter()
        .any(|h| name.eq_ignore_ascii_case(h))
}

/// Compare without giving away, by the time taken, how much is right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0
}

/// A body sent in pieces.
fn chunks(input: &mut impl BufRead) -> Result<Vec<u8>, Option<u16>> {
    let mut body = Vec::new();
    loop {
        let mut size = String::new();
        input.take(1024).read_line(&mut size).map_err(|_| None)?;
        let size = size.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size, 16).map_err(|_| Some(400))?;
        if size > MAX_BODY - body.len() {
            return Err(Some(413));
        }
        let from = body.len();
        body.resize(from + size, 0);
        input.read_exact(&mut body[from..]).map_err(|_| None)?;
        input.read_exact(&mut [0; 2]).map_err(|_| None)?;
        if size == 0 {
            return Ok(body);
        }
    }
}

/// 32 random bytes in hex: a token, or a session.
pub fn random() -> io::Result<String> {
    let mut bytes = [0; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
pub mod tests {
    use super::super::bridge;
    use super::super::route::Target;
    use super::*;

    /// An app that answers with what it was asked; `wait` never answers.
    pub fn server(dir: &Path) -> (Server, mpsc::Receiver<Call>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let sink: Sink = Arc::new(move |call: Call| {
            if call.args["path"] == "wait" {
                let _ = tx.lock().unwrap().send(call);
                return;
            }
            let text = format!("{} {} {}", call.client, call.tool, call.args["path"]);
            let _ = call.reply.send(Ok(text));
        });
        (Server::start(dir, 0, "sesame", sink).unwrap(), rx)
    }

    fn folder() -> tempfile::TempDir {
        // Short: a socket's path can't be long.
        tempfile::Builder::new()
            .prefix("am")
            .tempdir_in("/tmp")
            .unwrap()
    }

    fn read(id: u32, path: &str) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
               "params": {"name": "read_file", "arguments": {"path": path}}})
    }

    /// Send a request as written. Gives the status and body.
    fn send(at: SocketAddr, request: &str) -> (u16, String) {
        let mut s = TcpStream::connect(at).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut text = String::new();
        s.read_to_string(&mut text).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, body.to_owned())
    }

    fn post(at: SocketAddr, headers: &str, body: &str) -> (u16, String) {
        post_to(at, "/mcp?project=p", headers, body)
    }

    fn post_to(at: SocketAddr, path: &str, headers: &str, body: &str) -> (u16, String) {
        let len = body.len();
        let head = format!("POST {path} HTTP/1.1\r\nHost: {at}\r\nContent-Length: {len}");
        send(at, &format!("{head}\r\n{headers}\r\n{body}"))
    }

    /// Tell `server` which projects are open, named after their folders.
    pub fn open(server: &Server, paths: &[&str]) {
        let open = paths.iter().map(|p| {
            let name = Path::new(p)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (name, PathBuf::from(p))
        });
        server.set_projects(open.collect());
    }

    const NO_PROJECT: &str =
        "Name the project in the URL: add ?project=<project name>, the name of its folder";

    #[test]
    fn http_calls_need_a_project_in_the_url() {
        let dir = folder();
        let (server, rx) = server(dir.path());
        let at = server.http.clone().unwrap();
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                           "params": {"clientInfo": {"name": "Tester"}}});
        let (status, body) = post_to(at, "/mcp", KEY, &hello.to_string());
        assert_eq!(status, 200);
        assert!(body.contains("serverInfo"), "hello is answered: {body}");
        let (status, body) = post_to(at, "/mcp", KEY, &read(2, "wait").to_string());
        assert_eq!(status, 200);
        assert!(body.contains(NO_PROJECT), "{body}");
        assert!(rx.try_recv().is_err(), "never reaches the app");
    }

    /// The call a request to `path` makes, as the app gets it.
    fn call_for(path: &str) -> Option<Target> {
        let dir = folder();
        let (server, rx) = server(dir.path());
        let at = server.http.clone().unwrap();
        let path = path.to_owned();
        let thread =
            std::thread::spawn(move || post_to(at, &path, KEY, &read(1, "wait").to_string()));
        let to = rx.recv_timeout(Duration::from_secs(2)).ok().map(|call| {
            let _ = call.reply.send(Ok("done".into()));
            call.to
        });
        thread.join().unwrap();
        to
    }

    #[test]
    fn http_calls_carry_the_projects_name() {
        assert_eq!(
            call_for("/mcp?project=scansan-api"),
            Some(Target::Name("scansan-api".into()))
        );
    }

    #[test]
    fn names_go_into_a_url_and_come_back_the_same() {
        for name in [
            "my api",
            "c++",
            "a&b",
            "50%off",
            "x#y",
            "café",
            "plain-name_1.2",
        ] {
            let shown = url_name(name);
            assert!(!shown.contains([' ', '&', '#', '+']), "{shown}");
            assert_eq!(decode(&shown), name);
        }
        assert_eq!(url_name("scansan-api"), "scansan-api");
        assert_eq!(decode("c++"), "c++", "a plus is a plus");
    }

    #[test]
    fn the_project_in_the_url_is_decoded() {
        assert_eq!(
            call_for("/mcp?project=my%20api"),
            Some(Target::Name("my api".into()))
        );
        assert_eq!(
            call_for("/mcp?x=1&project=a%2Fb"),
            Some(Target::Name("a/b".into()))
        );
        assert_eq!(call_for("/mcp?project="), None, "empty is no project");
    }

    /// One line to the server's socket, and its answer.
    fn probe(server: &Server, line: &Value) -> Value {
        let mut s = BufReader::new(UnixStream::connect(&server.socket).unwrap());
        writeln!(s.get_mut(), "{line}").unwrap();
        let mut answer = String::new();
        s.read_line(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    }

    #[test]
    fn the_bridge_probe_answers_how_deep_the_folder_is() {
        let dir = folder();
        let (server, _rx) = server(dir.path());
        open(&server, &["/p/one", "/q/two"]);
        assert_eq!(
            probe(&server, &json!({"folder": "/p/one/src"})),
            json!({"depth": 3, "names": ["one", "two"]})
        );
        assert_eq!(probe(&server, &json!({"folder": "/elsewhere"}))["depth"], 0);
        // What an older bridge asks: it learns nothing to choose by.
        assert_eq!(probe(&server, &json!({})), json!({"project": null}));
    }

    #[test]
    fn an_old_bridge_is_told_to_restart() {
        let dir = folder();
        let (server, rx) = server(dir.path());
        open(&server, &["/p/one"]);
        let old = json!({"client": "Old", "tool": "read_file", "args": {"path": "wait"}});
        assert_eq!(
            probe(&server, &old),
            json!({"error": "Restart your MCP client: it's using an older ackyDevelop"})
        );
        assert!(rx.try_recv().is_err(), "never reaches the app");
    }

    const KEY: &str = "Authorization: Bearer sesame\r\n";

    #[test]
    fn http_needs_the_token_and_a_local_page() {
        let dir = folder();
        let (server, _rx) = server(dir.path());
        let at = server.http.clone().unwrap();
        assert!(at.ip().is_loopback());
        let body = read(1, "a.go").to_string();
        assert_eq!(post(at, "", &body).0, 401);
        assert_eq!(post(at, "Authorization: Bearer sesam\r\n", &body).0, 401);
        assert_eq!(post(at, "Authorization: Bearer sesame2\r\n", &body).0, 401);
        // A web page can reach this port, by name too, but not use it.
        let evil = format!("{KEY}Origin: https://evil.example\r\n");
        assert_eq!(post(at, &evil, &body).0, 403);
        let named = format!(
            "POST /mcp HTTP/1.1\r\nHost: evil.example\r\n{KEY}Content-Length: 2\r\n\r\n{{}}"
        );
        assert_eq!(send(at, &named).0, 403);
        let (status, body) = post(at, KEY, &body);
        assert_eq!(status, 200);
        let reply: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            reply["result"]["content"][0]["text"],
            "An MCP client read_file \"a.go\""
        );
    }

    #[test]
    fn http_speaks_mcp() {
        let dir = folder();
        let (server, _rx) = server(dir.path());
        let at = server.http.clone().unwrap();
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert_eq!(post(at, KEY, &note.to_string()), (202, String::new()));
        assert_eq!(post(at, KEY, "{nope").0, 400);
        let get = format!("GET /mcp HTTP/1.1\r\nHost: {at}\r\n{KEY}\r\n");
        assert_eq!(send(at, &get).0, 405, "nothing to stream");
        let other = format!("POST / HTTP/1.1\r\nHost: {at}\r\n{KEY}Content-Length: 0\r\n\r\n");
        assert_eq!(send(at, &other).0, 404);
        let huge =
            format!("POST /mcp HTTP/1.1\r\nHost: {at}\r\n{KEY}Content-Length: 99999999999\r\n\r\n");
        assert_eq!(send(at, &huge).0, 413);
        // In pieces, as some clients send it.
        let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();
        let (a, b) = ping.split_at(10);
        let pieces = format!(
            "POST /mcp HTTP/1.1\r\nHost: {at}\r\n{KEY}Transfer-Encoding: chunked\r\n\r\n\
             a\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
            b.len()
        );
        assert_eq!(send(at, &pieces).0, 200);
        // The client's name is remembered from when it said hello.
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                           "params": {"clientInfo": {"name": "Tester\u{1b}[2J"}}})
        .to_string();
        let mut s = TcpStream::connect(at).unwrap();
        let len = hello.len();
        write!(
            s,
            "POST /mcp HTTP/1.1\r\nHost: {at}\r\n{KEY}Content-Length: {len}\r\n\r\n{hello}"
        )
        .unwrap();
        let mut text = String::new();
        s.read_to_string(&mut text).unwrap();
        let mut lines = text.lines();
        let session = lines
            .find_map(|l| l.strip_prefix("Mcp-Session-Id: "))
            .unwrap();
        let headers = format!("{KEY}mcp-session-id: {session}\r\n");
        let (_, body) = post(at, &headers, &read(2, "a").to_string());
        assert!(body.contains("Tester[2J read_file"), "{body}");
    }

    /// Say hello as `name`: the session id it's given.
    fn session(at: SocketAddr, name: &str) -> String {
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                           "params": {"clientInfo": {"name": name}}});
        let mut s = TcpStream::connect(at).unwrap();
        let body = hello.to_string();
        let len = body.len();
        write!(
            s,
            "POST /mcp HTTP/1.1\r\nHost: {at}\r\n{KEY}Content-Length: {len}\r\n\r\n{body}"
        )
        .unwrap();
        let mut text = String::new();
        s.read_to_string(&mut text).unwrap();
        text.lines()
            .find_map(|l| l.strip_prefix("Mcp-Session-Id: "))
            .unwrap()
            .to_owned()
    }

    #[test]
    fn an_unknown_session_is_told_to_start_again() {
        let dir = folder();
        let (server, _rx) = server(dir.path());
        let at = server.http.clone().unwrap();
        let headers = format!("{KEY}mcp-session-id: made-up\r\n");
        assert_eq!(post(at, &headers, &read(2, "a").to_string()).0, 404);
        // Without a session (a client that never keeps one) still works.
        assert_eq!(post(at, KEY, &read(2, "a").to_string()).0, 200);
    }

    #[test]
    fn a_full_table_forgets_only_the_oldest_session() {
        let dir = folder();
        let (server, _rx) = server(dir.path());
        let at = server.http.clone().unwrap();
        let first = session(at, "First");
        let second = session(at, "Second");
        for k in 0..199 {
            session(at, &format!("C{k}"));
        }
        let ask = |id: &str| {
            post(
                at,
                &format!("{KEY}mcp-session-id: {id}\r\n"),
                &read(2, "a").to_string(),
            )
        };
        assert_eq!(ask(&first).0, 404, "the oldest goes");
        let (status, body) = ask(&second);
        assert_eq!(status, 200);
        assert!(body.contains("Second read_file"), "{body}");
    }

    #[test]
    fn a_client_that_hangs_up_is_noticed() {
        let dir = folder();
        let (server, rx) = server(dir.path());
        let at = server.http.clone().unwrap();
        let body = read(1, "wait").to_string();
        let mut s = TcpStream::connect(at).unwrap();
        let len = body.len();
        write!(
            s,
            "POST /mcp?project=p HTTP/1.1\r\nHost: {at}\r\n{KEY}Content-Length: {len}\r\n\r\n{body}"
        )
        .unwrap();
        let call = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!call.gone.load(Ordering::Relaxed), "still waiting");
        drop(s);
        until(|| call.gone.load(Ordering::Relaxed));
    }

    #[test]
    fn cancelling_over_http_reaches_the_app() {
        let dir = folder();
        let (server, rx) = server(dir.path());
        let at = server.http.clone().unwrap();
        let body = read(5, "wait").to_string();
        let thread = std::thread::spawn(move || post(at, KEY, &body));
        let call = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let cancel = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                            "params": {"requestId": 5}});
        assert_eq!(post(at, KEY, &cancel.to_string()).0, 202);
        until(|| call.gone.load(Ordering::Relaxed));
        assert!(thread.join().unwrap().1.contains("Cancelled"));
    }

    fn until(done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn stopping_closes_both_ways_in() {
        let dir = folder();
        let (one, _rx) = server(dir.path());
        let at = one.http.clone().unwrap();
        let socket = one.socket.clone();
        let mode = |p: &Path| fs_mode(p) & 0o777;
        assert_eq!(
            (mode(dir.path()), mode(&socket)),
            (0o700, 0o600),
            "only this user"
        );
        drop(one);
        assert!(!socket.exists());
        until(|| TcpStream::connect(at).is_err());
        // The port being taken leaves the bridge working.
        let (first, _rx) = server(dir.path());
        let port = first.http.clone().unwrap().port();
        let sink: Sink = Arc::new(|_| {});
        let mut second = Server::start(dir.path(), port, "x", sink).unwrap();
        assert!(second.http.clone().unwrap_err().contains("in use"));
        assert!(second.socket.exists() && second.socket != first.socket);
        // It takes over once the first window has gone.
        drop(first);
        until(|| TcpStream::connect(("127.0.0.1", port)).is_err());
        second.start_http();
        assert_eq!(second.http.clone().unwrap().port(), port);
    }

    fn fs_mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode()
    }

    /// Run the bridge over `lines`, as a client in `folder`.
    fn bridge(dir: &Path, folder: &Path, lines: &[Value]) -> Vec<Value> {
        let (mut client, end) = UnixStream::pair().unwrap();
        let out = Arc::new(Mutex::new(Vec::new()));
        let (at, folder, shown) = (dir.to_owned(), folder.to_owned(), out.clone());
        let thread = std::thread::spawn(move || {
            bridge::relay(&at, &folder, BufReader::new(end), shown);
        });
        for line in lines {
            writeln!(client, "{line}").unwrap();
        }
        let count = |out: &[u8]| out.iter().filter(|b| **b == b'\n').count();
        until(|| count(&out.lock().unwrap()) == lines.len());
        drop(client);
        thread.join().unwrap();
        let text = String::from_utf8(out.lock().unwrap().clone()).unwrap();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn hello() -> Value {
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
               "params": {"clientInfo": {"name": "Tester"}}})
    }

    /// What a bridge in `folder` is told when it reads a file.
    fn ask(dir: &Path, folder: &str) -> String {
        let replies = bridge(dir, Path::new(folder), &[hello(), read(2, "a")]);
        assert!(
            replies[0]["result"]["serverInfo"].is_object(),
            "always answers hello"
        );
        replies[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn the_bridge_finds_the_app_with_the_clients_project() {
        let dir = folder();
        assert!(ask(dir.path(), "/p/one").contains("isn't running"));
        let (one, _a) = server(dir.path());
        open(&one, &["/p/one"]);
        assert_eq!(ask(dir.path(), "/p/one"), "Tester read_file \"a\"");
        // A second copy of the app, with a project inside the first's.
        let sink: Sink = Arc::new(|call| {
            let _ = call.reply.send(Ok("from two".into()));
        });
        let two = Server::start(dir.path(), 0, "x", sink).unwrap();
        open(&two, &["/p/one/two"]);
        assert_eq!(ask(dir.path(), "/p/one/two/src"), "from two");
        assert_eq!(ask(dir.path(), "/p/one/src"), "Tester read_file \"a\"");
        // One that crashed left its socket: it's passed over, then cleared.
        drop(two);
        let stale = dir.path().join("1.sock");
        drop(UnixListener::bind(&stale).unwrap());
        assert_eq!(ask(dir.path(), "/p/one"), "Tester read_file \"a\"");
        let (_three, _b) = server(dir.path());
        assert!(!stale.exists());
    }

    #[test]
    fn a_folder_in_no_open_project_is_refused_even_with_one_copy() {
        let dir = folder();
        let (one, _a) = server(dir.path());
        open(&one, &["/p/one", "/q/two"]);
        assert_eq!(
            ask(dir.path(), "/x/elsewhere"),
            "elsewhere isn't in a project open in ackyDevelop. Open projects: one, two"
        );
    }

    #[test]
    fn two_copies_with_the_same_project_are_refused() {
        let dir = folder();
        let (one, _a) = server(dir.path());
        let (two, _b) = server(dir.path());
        open(&one, &["/p/one"]);
        open(&two, &["/p/one"]);
        assert_eq!(
            ask(dir.path(), "/p/one/src"),
            "Two copies of ackyDevelop have this project open"
        );
    }

    #[test]
    fn cancelling_through_the_bridge_reaches_the_app() {
        let dir = folder();
        let (server, rx) = server(dir.path());
        open(&server, &["/x"]);
        let cancel = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                            "params": {"requestId": 5}});
        // Pings are answered while a call waits.
        let ping = json!({"jsonrpc": "2.0", "id": 6, "method": "ping"});
        let (mut client, server_end) = UnixStream::pair().unwrap();
        let out = Arc::new(Mutex::new(Vec::new()));
        let (at, shown) = (dir.path().to_owned(), out.clone());
        let thread = std::thread::spawn(move || {
            let input = BufReader::new(server_end);
            bridge::relay(&at, Path::new("/x"), input, shown);
        });
        writeln!(client, "{}\n{ping}", read(5, "wait")).unwrap();
        let call = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(call.to, Target::Folder("/x".into()), "the bridge's folder");
        until(|| !out.lock().unwrap().is_empty());
        writeln!(client, "{cancel}").unwrap();
        until(|| call.gone.load(Ordering::Relaxed));
        // Leaving cancels whatever is waiting.
        writeln!(client, "{}", read(8, "wait")).unwrap();
        let call = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(client);
        thread.join().unwrap();
        until(|| call.gone.load(Ordering::Relaxed));
        let text = String::from_utf8(out.lock().unwrap().clone()).unwrap();
        assert_eq!(text, "{\"id\":6,\"jsonrpc\":\"2.0\",\"result\":{}}\n");
    }
}
