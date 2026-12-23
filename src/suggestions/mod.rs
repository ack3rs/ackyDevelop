//! Inline suggestions. Context stays bounded and each replacement of the
//! watch value cancels the previous HTTP future, including a response body.
use crate::settings::Suggestions;
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver};
use tokio::sync::watch;

pub mod anthropic;
pub mod apple;
#[cfg(test)]
mod bench;
pub mod catalog;
mod chat;
pub mod fim;
mod google;
pub mod local;
pub mod provider;
pub mod server;
#[cfg(test)]
use chat::count_usage;
use provider::Provider;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub version: u64,
    pub caret: usize,
}
#[derive(Clone)]
pub struct Request {
    pub key: Key,
    pub language: String,
    /// The file, relative to the project ("internal/prompts/check.go").
    pub path: String,
    /// The file's package clause and imports, when they're above `before`.
    pub header: String,
    pub before: String,
    pub after: String,
}
pub struct Reply {
    pub key: Key,
    pub result: Result<String, String>,
}
pub struct Service {
    requests: watch::Sender<Option<Request>>,
    pub replies: Receiver<Reply>,
}
impl Service {
    pub fn new(config: Suggestions, ctx: egui::Context) -> Self {
        let (requests, mut input) = watch::channel::<Option<Request>>(None);
        let (out, replies) = mpsc::channel();
        std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(async move {
                let client = reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(std::time::Duration::from_secs(5))
                    .timeout(std::time::Duration::from_secs(20))
                    .build();
                let Ok(client) = client else { return };
                let provider = Provider::from_settings(&config);
                let mut pending = None;
                loop {
                    if pending.is_none() {
                        if input.changed().await.is_err() {
                            break;
                        }
                        pending = input.borrow_and_update().clone();
                    }
                    let Some(request) = pending.take() else {
                        continue;
                    };
                    tokio::select! {
                        changed = input.changed() => {
                            if changed.is_err() { break; }
                            pending = input.borrow_and_update().clone();
                        }
                        result = complete(&client, &provider, &request) => {
                            if out.send(Reply {key:request.key,result}).is_err() { break; }
                            ctx.request_repaint();
                        }
                    }
                }
            });
        });
        Self { requests, replies }
    }
    pub fn request(&self, request: Option<Request>) {
        let _ = self.requests.send(request);
    }
}

/// Files whose contents must never be sent to a suggestion endpoint,
/// whatever the settings say (Ackers, 2026-12-14: "NEVER send a .env file"):
/// environment files, credentials, private keys, and ackyDevelop's own
/// settings.toml (which holds the API key). Other TOML files are sent.
pub fn never_send(path: &std::path::Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".env")
        || name == ".envrc"
        || matches!(
            name.as_str(),
            ".netrc" | ".npmrc" | ".pypirc" | ".git-credentials" | "credentials" | ".pgpass"
        )
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("id_ecdsa")
        || name.starts_with("id_dsa")
        || matches!(
            ext.as_str(),
            "pem" | "key" | "p12" | "pfx" | "keystore" | "jks" | "asc"
        )
        || crate::settings::settings_file().is_some_and(|f| f == path)
}

/// The last check before anything leaves the machine: never a protected
/// file, never code that sets a secret.
fn refuse(r: &Request) -> Result<(), String> {
    if !r.path.is_empty() && never_send(std::path::Path::new(&r.path)) {
        return Err("Suggestions are never requested for this file (secrets)".into());
    }
    if [&r.header, &r.before, &r.after]
        .iter()
        .any(|part| part.lines().any(crate::project_dir::sets_a_secret))
    {
        return Err("Suggestion not requested: the code nearby sets a key or password".into());
    }
    Ok(())
}

/// What the model is told. No concrete example: models copy examples into
/// their answers (an "after `environment.VER`, answer `SION = VERSION`"
/// example came back as every suggestion).
const SYSTEM_PROMPT: &str = "Complete the code at the caret in the file at path. file_header is the \
top of the file (its package and imports), when it isn't already in before_caret; it's context only. \
Complete the code at the caret. before_caret is already in the file: \
never repeat any of it, not even the start of the word at the caret; continue from exactly where \
it ends. Return only the new text to insert at the caret: finish the line, and when the code \
calls for it the statement or block, over several lines indented as the file is. No explanation, \
markdown fences or text that is already in after_caret. An empty answer is allowed.";

/// Tokens the endpoint reported, since the app last collected them:
/// prompt, completion, requests.
static USAGE: [std::sync::atomic::AtomicU64; 3] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

/// Tokens used since the last call: (prompt, completion, requests).
pub fn take_usage() -> (u64, u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (
        USAGE[0].swap(0, Relaxed),
        USAGE[1].swap(0, Relaxed),
        USAGE[2].swap(0, Relaxed),
    )
}

/// Suggestions shown, accepted and dismissed since the app last collected
/// them, per model (#35).
static ACCEPTANCE: std::sync::Mutex<
    std::collections::BTreeMap<String, crate::settings::Acceptance>,
> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The counts since the last call, per model.
pub fn take_acceptance() -> std::collections::BTreeMap<String, crate::settings::Acceptance> {
    ACCEPTANCE
        .lock()
        .map(|mut a| std::mem::take(&mut *a))
        .unwrap_or_default()
}

/// Count one suggestion event for `model`.
pub(crate) fn tally(model: &str, n: crate::settings::Acceptance) {
    if let Ok(mut a) = ACCEPTANCE.lock() {
        a.entry(model.to_owned()).or_default().add(n);
    }
}

/// Count one reply's tokens, as its provider reported them.
pub(crate) fn count(prompt: u64, completion: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    USAGE[0].fetch_add(prompt, Relaxed);
    USAGE[1].fetch_add(completion, Relaxed);
    USAGE[2].fetch_add(1, Relaxed);
}

/// What a suggestion request sends, as the user message (chat-style
/// providers).
pub(crate) fn user_json(r: &Request) -> Value {
    json!({"language":r.language,"path":r.path,"file_header":r.header,"before_caret":r.before,"after_caret":r.after})
}

pub(crate) async fn complete(
    client: &reqwest::Client,
    provider: &Provider,
    r: &Request,
) -> Result<String, String> {
    refuse(r)?;
    provider.complete(client, r).await
}

/// Ask once, off the UI thread, with `system` and `user` (sent as JSON), for
/// a longer answer than a suggestion (AI Comments). `path` is the file, which
/// is checked like a suggestion's; `code` must not set a secret.
pub fn ask(
    config: Suggestions,
    system: String,
    path: String,
    user: Value,
    code: &str,
    ctx: egui::Context,
) -> Receiver<Result<String, String>> {
    let (out, answer) = mpsc::channel();
    let checked = refuse(&Request {
        key: Key {
            version: 0,
            caret: 0,
        },
        language: String::new(),
        path,
        header: String::new(),
        before: code.to_owned(),
        after: String::new(),
    });
    std::thread::spawn(move || {
        let result = checked.and_then(|()| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Could not start the request".to_owned())?;
            runtime.block_on(async {
                let client = reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(std::time::Duration::from_secs(5))
                    .timeout(std::time::Duration::from_secs(90))
                    .build()
                    .map_err(|_| "Could not start the request".to_owned())?;
                Provider::from_settings(&config)
                    .chat(&client, &system, &user, 512 * 1024)
                    .await
            })
        });
        let _ = out.send(result);
        ctx.request_repaint();
    });
    answer
}

/// An answer as text to insert: no code fences or control characters, and
/// no longer than any suggestion shown. The editor fits its lines (#24).
fn clean(text: &str) -> String {
    let text = if text.trim_start().starts_with("```") {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        text
    };
    let text = match text.find("\n```") {
        Some(end) => &text[..end],
        None => text.strip_suffix("```").unwrap_or(text),
    };
    text.chars()
        .filter(|c| !c.is_control() || *c == '\t' || *c == '\n')
        .take(2000)
        .collect()
}

/// The models the chosen provider offers, off the UI thread.
pub fn models(config: Suggestions, ctx: egui::Context) -> Receiver<Result<Vec<String>, String>> {
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not start model discovery".to_owned())
            .and_then(|runtime| {
                runtime.block_on(async {
                    let client = reqwest::Client::builder()
                        .redirect(reqwest::redirect::Policy::none())
                        .timeout(std::time::Duration::from_secs(15))
                        .build()
                        .map_err(|_| "Could not start model discovery".to_owned())?;
                    Provider::from_settings(&config).models(&client).await
                })
            });
        let _ = send.send(result);
        ctx.request_repaint();
    });
    recv
}
fn model_score(id: &str) -> i32 {
    let id = id.to_ascii_lowercase();
    if id.contains("code") {
        100
    } else if id.contains("non-reasoning") {
        90
    } else if id.contains("fast")
        || id.contains("mini")
        || id.contains("flash")
        || id.contains("haiku")
    {
        80
    } else if id.contains("reasoning") || id.contains("multi-agent") {
        10
    } else {
        50
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use chat::endpoint;
    use std::{
        io::{BufRead, Read, Write},
        net::TcpListener,
    };

    #[test]
    fn with_no_provider_every_request_says_choose_one() {
        let p = Provider::from_settings(&crate::settings::Suggestions::default());
        assert_eq!(p.kind(), None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let client = reqwest::Client::new();
        let want = Err("Choose a provider in Settings › Code Suggestions".to_owned());
        let r = request("main.go", "x := ", "");
        assert_eq!(runtime.block_on(p.complete(&client, &r)), want);
        let user = serde_json::json!({});
        assert_eq!(runtime.block_on(p.chat(&client, "", &user, 1)), want);
        assert_eq!(
            runtime.block_on(p.models(&client)).map(|_| String::new()),
            want
        );
    }

    #[test]
    fn a_one_off_ask_never_sends_code_that_sets_a_secret_or_a_secret_file() {
        let config = Suggestions {
            enabled: true,
            endpoint: "http://127.0.0.1:9/v1".into(),
            model: "m".into(),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let code = "deploy() {\n  export API_TOKEN=hunter2\n}";
        let answer = ask(
            config.clone(),
            "s".into(),
            "main.go".into(),
            json!({}),
            code,
            ctx.clone(),
        );
        let error = answer.recv().unwrap().unwrap_err();
        assert!(error.contains("sets a key or password"), "{error}");
        let answer = ask(config, "s".into(), ".env".into(), json!({}), "A=1", ctx);
        let error = answer.recv().unwrap().unwrap_err();
        assert!(error.contains("secrets"), "{error}");
    }

    #[test]
    fn on_this_mac_says_what_it_still_needs() {
        let mut config = Suggestions {
            enabled: true,
            provider: Some(crate::settings::ProviderKind::Local),
            ..Default::default()
        };
        config.local.model = "custom".into();
        config.local.custom_path = "/nowhere/model.gguf".into();
        assert_eq!(
            suggest(&config, request("main.go", "x := ", "")),
            Err("Choose a GGUF file in Settings › Code Suggestions".into())
        );
        config.local.model = "gone".into();
        assert_eq!(
            suggest(&config, request("main.go", "x := ", "")),
            Err("Choose a model in Settings › Code Suggestions".into())
        );
    }

    #[test]
    fn ask_with_a_provider_that_cannot_chat_says_so() {
        for kind in [
            crate::settings::ProviderKind::Fim,
            crate::settings::ProviderKind::Local,
        ] {
            let config = Suggestions {
                enabled: true,
                provider: Some(kind),
                ..Default::default()
            };
            let answer = ask(
                config,
                "s".into(),
                "main.go".into(),
                json!({}),
                "x := 1",
                egui::Context::default(),
            );
            let error = answer.recv().unwrap().unwrap_err();
            assert_eq!(
                error,
                format!(
                    "AI Prompts need a chat provider: Code Suggestions is set to {}",
                    kind.title()
                )
            );
        }
    }

    /// One request as a fixture server saw it.
    pub struct Seen {
        /// "POST /v1/completions HTTP/1.1"
        pub line: String,
        /// Lower-case names.
        pub headers: Vec<(String, String)>,
        pub body: Value,
    }
    impl Seen {
        pub fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        }
    }

    /// A real HTTP server on 127.0.0.1 that answers every request with
    /// `answer(&seen)` = (status, body) and records it. It stops after three
    /// seconds without a request. Returns its base URL, no trailing slash.
    pub fn serve(
        answer: impl Fn(&Seen) -> (u16, String) + Send + 'static,
    ) -> (String, Receiver<Seen>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (send, recv) = mpsc::channel();
        std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let mut idle = std::time::Instant::now();
            loop {
                let Ok((stream, _)) = listener.accept() else {
                    if idle.elapsed() > std::time::Duration::from_secs(3) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let mut reader = std::io::BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let mut headers = Vec::new();
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h == "\r\n" || h.is_empty() {
                        break;
                    }
                    if let Some((n, v)) = h.split_once(':') {
                        headers.push((n.trim().to_lowercase(), v.trim().to_owned()));
                    }
                }
                let len = headers
                    .iter()
                    .find(|(n, _)| n == "content-length")
                    .map_or(0, |(_, v)| v.parse::<usize>().unwrap());
                let mut bytes = vec![0; len];
                reader.read_exact(&mut bytes).unwrap();
                let seen = Seen {
                    line: line.trim_end().to_owned(),
                    headers,
                    body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
                };
                let (status, reply) = answer(&seen);
                let mut stream = &stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    reply.len(),
                    reply
                );
                let _ = send.send(seen);
                idle = std::time::Instant::now();
            }
        });
        (format!("http://{address}"), recv)
    }

    /// `serve`, answering every request with `reply`.
    pub fn fixture(reply: Value) -> (String, Receiver<Seen>) {
        let reply = reply.to_string();
        serve(move |_| (200, reply.clone()))
    }

    /// Run one suggestion through `config`'s provider, as the editor would.
    pub fn suggest(config: &Suggestions, r: Request) -> Result<String, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let client = reqwest::Client::new();
            complete(&client, &Provider::from_settings(config), &r).await
        })
    }

    pub fn request(path: &str, before: &str, after: &str) -> Request {
        Request {
            key: Key {
                version: 1,
                caret: 0,
            },
            language: "Go".into(),
            path: path.into(),
            header: String::new(),
            before: before.into(),
            after: after.into(),
        }
    }

    /// A real HTTP endpoint that records the wire request without printing it.
    pub fn mock() -> (String, Receiver<Value>, std::thread::JoinHandle<()>) {
        delayed(std::time::Duration::ZERO)
    }
    fn delayed(
        delay: std::time::Duration,
    ) -> (String, Receiver<Value>, std::thread::JoinHandle<()>) {
        answering(delay, "suggested()")
    }
    /// Like `mock_reply`, answering after `delay`.
    pub fn mock_reply_after(
        delay: std::time::Duration,
        content: &str,
    ) -> (String, Receiver<Value>, std::thread::JoinHandle<()>) {
        answering(delay, content)
    }
    /// Like `mock`, answering with `content`.
    pub fn mock_reply(content: &str) -> (String, Receiver<Value>, std::thread::JoinHandle<()>) {
        answering(std::time::Duration::ZERO, content)
    }
    fn answering(
        delay: std::time::Duration,
        content: &str,
    ) -> (String, Receiver<Value>, std::thread::JoinHandle<()>) {
        let reply = json!({
            "choices": [{"message": {"content": content}}],
            "usage": {"prompt_tokens": 120, "completion_tokens": 7, "total_tokens": 127}
        })
        .to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (send, recv) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let mut stream = loop {
                if let Ok((s, _)) = listener.accept() {
                    break s;
                }
                assert!(
                    std::time::Instant::now() < until,
                    "suggestion endpoint was never called"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            // On macOS an accepted socket inherits the listener's
            // non-blocking mode, so reads failed at once (WouldBlock) when
            // the request hadn't arrived yet under load.
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut reader = std::io::BufReader::new(&stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST /v1/chat/completions "));
            let mut len = 0;
            let mut auth = false;
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse::<usize>().unwrap();
                }
                if line.to_lowercase().starts_with("authorization:") {
                    auth = line.trim_end() == "authorization: Bearer fixture-key";
                }
            }
            assert!(auth);
            let mut bytes = vec![0; len];
            reader.read_exact(&mut bytes).unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            send.send(body).unwrap();
            std::thread::sleep(delay);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            );
        });
        (format!("http://{address}/v1"), recv, thread)
    }

    #[test]
    fn cancelling_in_flight_discards_the_response() {
        let (endpoint, wire, server) = delayed(std::time::Duration::from_millis(150));
        let service = Service::new(
            Suggestions {
                enabled: true,
                endpoint,
                api_key: "fixture-key".into(),
                model: "test".into(),
                ..Default::default()
            },
            egui::Context::default(),
        );
        service.request(Some(Request {
            key: Key {
                version: 1,
                caret: 0,
            },
            language: "Go".into(),
            path: String::new(),
            header: String::new(),
            before: "".into(),
            after: "".into(),
        }));
        wire.recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        service.request(None);
        server.join().unwrap();
        assert!(
            service
                .replies
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_err()
        );
    }

    #[test]
    fn secrets_are_never_sent() {
        use std::path::Path;
        for name in [
            ".env",
            ".env.local",
            ".env.production",
            "prod.env",
            ".ENV",
            ".envrc",
            ".netrc",
            ".npmrc",
            "credentials",
            "id_rsa",
            "id_ed25519.pub",
            "server.pem",
            "tls.key",
            "cert.p12",
        ] {
            assert!(never_send(Path::new(name)), "{name}");
            assert!(never_send(&Path::new("/p/config").join(name)), "{name}");
        }
        for name in [
            "main.go",
            "environment.go",
            "envs/list.go",
            "keys.go",
            "README.md",
            "Cargo.toml",
        ] {
            assert!(!never_send(Path::new(name)), "{name}");
        }
        let request = |path: &str, before: &str| Request {
            key: Key {
                version: 1,
                caret: 0,
            },
            language: "Go".into(),
            path: path.into(),
            header: String::new(),
            before: before.into(),
            after: String::new(),
        };
        assert!(refuse(&request(".env", "")).is_err());
        assert!(refuse(&request("deploy/.env.prod", "")).is_err());
        assert!(refuse(&request("Makefile", "export GROK_API_KEY=xai-123\n")).is_err());
        assert!(refuse(&request("run.sh", "DB_PASSWORD=hunter2\n")).is_err());
        // Ordinary code that only names a secret is fine.
        assert!(refuse(&request("main.go", "key := os.Getenv(\"GROK_API_KEY\")\n")).is_ok());
        assert!(refuse(&request("main.go", "if a == b {\n")).is_ok());
        assert!(
            refuse(&request("Makefile", "API_KEY=\n")).is_ok(),
            "empty value"
        );
    }

    #[test]
    fn replies_count_their_tokens() {
        count_usage(&json!({"usage": {"prompt_tokens": 1000, "completion_tokens": 20}}));
        count_usage(&json!({"choices": []}));
        // Other tests' replies may be counted at the same time.
        let (prompt, completion, requests) = take_usage();
        assert!(prompt >= 1000 && completion >= 20 && requests >= 2);
    }

    #[test]
    fn the_prompt_has_no_example_to_copy() {
        // An example answer in the prompt came back as every suggestion.
        assert!(!SYSTEM_PROMPT.contains("VERSION"), "{SYSTEM_PROMPT}");
        assert!(!SYSTEM_PROMPT.contains("answer `"), "{SYSTEM_PROMPT}");
    }

    #[test]
    fn endpoint_and_response_rules() {
        assert_eq!(
            endpoint("https://api.x.ai/v1").unwrap().as_str(),
            "https://api.x.ai/v1/chat/completions"
        );
        assert_eq!(
            endpoint("http://localhost:8080/v1/chat/completions")
                .unwrap()
                .path(),
            "/v1/chat/completions"
        );
        assert!(endpoint("https://user:secret@example.test").is_err());
        assert!(endpoint("file:///tmp/test").is_err());
        assert_eq!(
            endpoint("https://api.x.ai/v1/chat/completions/")
                .unwrap()
                .path(),
            "/v1/chat/completions"
        );
        assert!(model_score("grok-4.20-non-reasoning") > model_score("grok-4.20-reasoning"));
        assert_eq!(clean("```go\nvalue()\n```"), "value()");
        assert_eq!(
            clean("```go\nif ok {\n\tgo()\n}\n```\nThis runs go."),
            "if ok {\n\tgo()\n}"
        );
        assert_eq!(
            clean("a()\r\n\tb()\u{7}"),
            "a()\n\tb()",
            "several lines (#24)"
        );
        assert_eq!(clean(&"x".repeat(5000)).len(), 2000);
    }
}
