//! Inline suggestions. Context stays bounded and each replacement of the
//! watch value cancels the previous HTTP future, including a response body.
use crate::mcp::secrets::{Hidden, holds_one};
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

/// Files never given to a model or an MCP client, by name, case ignored:
/// `*` matches any run of characters. A pattern with a `/` matches the end
/// of the path. Shown in Settings › About, next to your own.
pub const NEVER_SEND: &[&str] = &[
    // Environment files.
    ".env",
    ".env.*",
    "*.env",
    ".envrc",
    ".dev.vars",
    // Credentials and tokens.
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    "credentials",
    ".pgpass",
    ".htpasswd",
    "credentials.json",
    "*-credentials.json",
    "*service-account*.json",
    "client_secret*.json",
    "secrets.toml",
    "secrets.yaml",
    "secrets.yml",
    "secrets.json",
    "kubeconfig",
    "*.kubeconfig",
    ".kube/config",
    ".docker/config.json",
    // Terraform: variables and state hold secrets in plain text.
    "*.tfvars",
    "*.tfvars.json",
    "*.tfstate",
    "*.tfstate.backup",
    // Private keys, certificates and vaults.
    "id_rsa*",
    "id_ed25519*",
    "id_ecdsa*",
    "id_dsa*",
    "*.pem",
    "*.key",
    "*.p8",
    "*.p12",
    "*.pfx",
    "*.keystore",
    "*.jks",
    "*.asc",
    "*.gpg",
    "*.age",
    "*.kdbx",
    "*.ovpn",
    "*.mobileprovision",
];

/// Your own patterns (Settings › About › Never sent), as the app last read
/// them from settings.toml.
static YOURS: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Use `patterns` (comma, space or line separated) as your own never-sent
/// files from now on.
pub fn use_never_send(patterns: &str) {
    let mut yours = YOURS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *yours != patterns {
        patterns.clone_into(&mut yours);
    }
}

/// Files whose contents must never be sent to a model or an MCP client,
/// whatever the settings say (Ackers, 2026-12-14: "NEVER send a .env
/// file"): [`NEVER_SEND`], your own patterns, and ackyDevelop's own
/// settings.toml (which holds the API keys).
pub fn never_send(path: &std::path::Path) -> bool {
    let yours = YOURS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    never_send_with(path, &yours)
}

fn never_send_with(path: &std::path::Path, yours: &str) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let whole = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let matches = |pattern: &str| {
        let pattern = pattern.trim().to_ascii_lowercase();
        if pattern.is_empty() {
            false
        } else if pattern.contains('/') {
            let pattern = pattern.trim_start_matches('/');
            crate::plugins::glob(pattern, &whole)
                || crate::plugins::glob(&format!("*/{pattern}"), &whole)
        } else {
            crate::plugins::glob(&pattern, &name)
        }
    };
    NEVER_SEND.iter().any(|p| matches(p))
        || yours.split([',', ' ', '\n']).any(matches)
        || crate::settings::settings_file().is_some_and(|f| f == path)
}

/// The last check before anything leaves the machine: never a protected
/// file. Secrets in other code are hidden, not refused (#37).
fn refuse(path: &str) -> Result<(), String> {
    if !path.is_empty() && never_send(std::path::Path::new(path)) {
        return Err("Never sent: this file holds secrets".into());
    }
    Ok(())
}

/// Say in Activity that lines were hidden from `provider`, for `path`.
/// Suggestions ask after every pause, so the same news isn't repeated.
fn tell_hidden(provider: &Provider, path: &str, hidden: &Hidden, every_time: bool) {
    static LAST: std::sync::Mutex<Option<(String, usize)>> = std::sync::Mutex::new(None);
    let news = (path.to_owned(), hidden.len());
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if hidden.is_empty() || (!every_time && last.as_ref() == Some(&news)) {
        return;
    }
    *last = Some(news);
    let lines = if hidden.len() == 1 {
        "line that looks like a secret"
    } else {
        "lines that look like secrets"
    };
    let to = provider.kind().map_or("the AI provider", |k| k.title());
    let file = std::path::Path::new(path).file_name().map_or_else(
        || "the code".to_owned(),
        |f| f.to_string_lossy().into_owned(),
    );
    crate::activity::note(
        crate::activity::Kind::Ai,
        format!("Hid {} {lines} in {file} from {to}", hidden.len()),
    );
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
    refuse(&r.path)?;
    if provider.on_this_mac() {
        return provider.complete(client, r).await;
    }
    // A secret being typed at the caret: hidden, there's nothing to go on.
    if r.before.rsplit('\n').next().is_some_and(holds_one) {
        return Err("No suggestion: the line at the caret looks like it holds a secret".into());
    }
    let mut hidden = Hidden::default();
    let sent = Request {
        key: r.key,
        language: r.language.clone(),
        path: r.path.clone(),
        header: hidden.hide(&r.header),
        before: hidden.hide(&r.before),
        after: hidden.hide(&r.after),
    };
    let answer = provider.complete(client, &sent).await?;
    tell_hidden(provider, &r.path, &hidden, false);
    Ok(hidden.restore(&answer))
}

/// Ask once, off the UI thread, with `system` and `user` (sent as JSON), for
/// a longer answer than a suggestion (AI Comments). `path` is the file, which
/// is checked like a suggestion's. Off this Mac, lines in `user` that look
/// like secrets are hidden, and put back in the answer (#37).
pub fn ask(
    config: Suggestions,
    system: String,
    path: String,
    mut user: Value,
    ctx: egui::Context,
) -> Receiver<Result<String, String>> {
    let (out, answer) = mpsc::channel();
    let checked = refuse(&path);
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
                let provider = Provider::from_settings(&config);
                let mut hidden = Hidden::default();
                if !provider.on_this_mac() {
                    hidden.hide_json(&mut user);
                }
                let answer = provider.chat(&client, &system, &user, 512 * 1024).await?;
                tell_hidden(&provider, &path, &hidden, true);
                Ok(hidden.restore(&answer))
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
/// Try `config`'s provider with a fixed, tiny request: never your code.
/// A model that `chats` is asked to reply "OK"; one that only completes
/// code gets a small Go function to finish. Says how long it took, or why
/// it failed in the provider's own words. Cloud consent still applies.
pub fn test(
    config: Suggestions,
    chats: bool,
    ctx: egui::Context,
) -> Receiver<Result<String, String>> {
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not start the test".to_owned())
            .and_then(|runtime| {
                runtime.block_on(async {
                    let client = reqwest::Client::builder()
                        .redirect(reqwest::redirect::Policy::none())
                        .timeout(std::time::Duration::from_secs(60))
                        .build()
                        .map_err(|_| "Could not start the test".to_owned())?;
                    let provider = Provider::from_settings(&config);
                    let started = std::time::Instant::now();
                    if chats {
                        provider
                            .chat(
                                &client,
                                "Reply with the single word OK.",
                                &json!("Reply with the single word OK."),
                                64 * 1024,
                            )
                            .await?;
                    } else {
                        let r = Request {
                            key: Key {
                                version: 0,
                                caret: 0,
                            },
                            language: "Go".into(),
                            path: "add.go".into(),
                            header: "package main".into(),
                            before: "func add(a, b int) int {\n\treturn ".into(),
                            after: "\n}\n".into(),
                        };
                        provider.complete(&client, &r).await?;
                    }
                    let ms = started.elapsed().as_millis();
                    Ok(format!("Works: answered in {:.1}s", ms as f64 / 1000.0))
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
        let want = Err("Choose a profile in Settings › Code Suggestions".to_owned());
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
    fn a_one_off_ask_hides_secrets_and_never_sends_a_secret_file() {
        let (base, seen) = fixture(json!({"content":[{"type":"text","text":
            "deploy() {\n  [secret 1 hidden by ackyDevelop]\n  run\n}"}]}));
        let config = Suggestions {
            enabled: true,
            provider: Some(crate::settings::ProviderKind::Anthropic),
            anthropic: crate::settings::Remote {
                endpoint: base,
                api_key: "fixture-key".into(),
                model: "m".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let code = "deploy() {\n  export API_TOKEN=hunter2\n}";
        let answer = ask(
            config.clone(),
            "s".into(),
            "main.go".into(),
            json!({"code": code}),
            ctx.clone(),
        );
        let answer = answer.recv().unwrap().unwrap();
        let body = seen.recv().unwrap().body.to_string();
        assert!(!body.contains("hunter2"), "{body}");
        assert!(body.contains("[secret 1 hidden by ackyDevelop]"), "{body}");
        assert_eq!(answer, "deploy() {\n  export API_TOKEN=hunter2\n  run\n}");
        let answer = ask(config, "s".into(), ".env".into(), json!({}), ctx);
        let error = answer.recv().unwrap().unwrap_err();
        assert!(error.contains("secrets"), "{error}");
    }

    #[test]
    fn a_suggestion_never_sends_a_secret_but_keeps_it_in_the_code() {
        let (base, seen) = fixture(json!({"content":[{"type":"text","text":"Close()"}]}));
        let config = Suggestions {
            enabled: true,
            provider: Some(crate::settings::ProviderKind::Anthropic),
            anthropic: crate::settings::Remote {
                endpoint: base,
                api_key: "fixture-key".into(),
                model: "m".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let before = "const apiKey = \"sk-abcdefghijklmnopqrstu\"\ndb.";
        assert_eq!(
            suggest(&config, request("main.go", before, "")).unwrap(),
            "Close()"
        );
        let body = seen.recv().unwrap().body.to_string();
        assert!(!body.contains("sk-abc"), "{body}");
        // Typing a secret: nothing to suggest, and nothing sent.
        let typing = "x := 1\nconst apiKey = \"sk-abcdefghijklmnopqrstu";
        assert!(suggest(&config, request("main.go", typing, "")).is_err());
        assert!(seen.try_recv().is_err());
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
            Err("Choose a GGUF file in Settings › AI Profiles".into())
        );
        config.local.model = "gone".into();
        assert_eq!(
            suggest(&config, request("main.go", "x := ", "")),
            Err("Choose a model in Settings › AI Profiles".into())
        );
    }

    fn ask_now(config: Suggestions) -> Result<String, String> {
        ask(
            config,
            "s".into(),
            "main.go".into(),
            json!({}),
            egui::Context::default(),
        )
        .recv()
        .unwrap()
    }

    #[test]
    fn local_instruct_models_answer_prompts() {
        let mut config = Suggestions {
            enabled: true,
            provider: Some(crate::settings::ProviderKind::Local),
            ..Default::default()
        };
        config.local.model = "qwen2.5-coder-0.5b".into();
        assert_eq!(
            ask_now(config.clone()),
            Err("This model only completes code: choose one that follows prompts".into())
        );
        // An instruct model goes to the engine: here it isn't downloaded.
        config.local.model = "custom".into();
        config.local.custom_path = "/nowhere/model.gguf".into();
        assert_eq!(
            ask_now(config),
            Err("Choose a GGUF file in Settings › AI Profiles".into())
        );
    }

    #[test]
    fn ask_with_a_provider_that_cannot_chat_says_so() {
        let config = Suggestions {
            enabled: true,
            provider: Some(crate::settings::ProviderKind::Fim),
            ..Default::default()
        };
        assert_eq!(
            ask_now(config),
            Err("FIM endpoint only completes code: choose a profile that follows prompts".into())
        );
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

    /// What `test` reports for `config`, waited for.
    fn tested(config: Suggestions, chats: bool) -> Result<String, String> {
        test(config, chats, egui::Context::default())
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap()
    }

    fn chat_at(base: &str) -> Suggestions {
        Suggestions {
            provider: Some(crate::settings::ProviderKind::Chat),
            endpoint: format!("{base}/v1"),
            model: "grok-4.7".into(),
            ..Suggestions::default()
        }
    }

    #[test]
    fn a_test_asks_for_a_short_reply_and_says_it_worked() {
        let (base, seen) = fixture(json!({"choices":[{"message":{"content":"OK"}}]}));
        let said = tested(chat_at(&base), true).unwrap();
        assert!(said.starts_with("Works: answered in "), "{said}");
        let asked = seen.recv().unwrap();
        assert_eq!(asked.body["model"], "grok-4.7");
        let sent = asked.body.to_string();
        assert!(sent.contains("Reply with the single word OK"), "{sent}");
    }

    #[test]
    fn a_failed_test_says_what_the_provider_said() {
        let (base, _seen) = serve(|_| {
            (400, r#"{"code":"Client specified an invalid argument","error":"Model not found: grok-4.7"}"#.into())
        });
        let e = tested(chat_at(&base), true).unwrap_err();
        assert!(e.ends_with("HTTP 400: Model not found: grok-4.7"), "{e}");
    }

    #[test]
    fn a_completion_only_model_is_tested_with_a_completion() {
        let (base, seen) = fixture(json!({"choices":[{"text":"a + b"}]}));
        let mut config = chat_at(&base);
        config.provider = Some(crate::settings::ProviderKind::Fim);
        config.fim.endpoint = format!("{base}/v1");
        config.fim.model = "codestral".into();
        let said = tested(config, false).unwrap();
        assert!(said.starts_with("Works: answered in "), "{said}");
        assert!(seen.recv().unwrap().body.to_string().contains("func add"));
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
    fn your_own_never_sent_patterns_count_too() {
        use std::path::Path;
        let yours = "*.secret, private/*\nnotes.txt";
        assert!(never_send_with(Path::new("/p/db.SECRET"), yours));
        assert!(never_send_with(Path::new("/p/private/plan.md"), yours));
        assert!(never_send_with(Path::new("/p/notes.txt"), yours));
        assert!(!never_send_with(Path::new("/p/notes.md"), yours));
        assert!(!never_send_with(Path::new("/p/public/plan.md"), yours));
        assert!(!never_send_with(Path::new("/p/db.secret"), ""));
        assert!(!never_send_with(Path::new("/p/main.go"), " , \n"));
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
            // #41
            "AuthKey_ABC123DEF4.p8",
            "prod.tfvars",
            "terraform.tfstate",
            "terraform.tfstate.backup",
            ".dev.vars",
            "secrets.toml",
            "secrets.yaml",
            "kubeconfig",
            "my-service-account-1234.json",
            "app-credentials.json",
            "client_secret_123.apps.googleusercontent.com.json",
            ".htpasswd",
            "Passwords.kdbx",
            "backup.tar.gpg",
            "notes.age",
            "office.ovpn",
            "Dev.mobileprovision",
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
            "config.json",
            "main.tf",
            "terraform.go",
            "variables.tf",
            "secrets.go",
            "credentials.go",
            "service.json",
            "config",
            "keyboard.p8x",
        ] {
            assert!(!never_send(Path::new(name)), "{name}");
        }
        // By path: a config is only kubeconfig or Docker's in their folders.
        assert!(never_send(Path::new("/Users/me/.kube/config")));
        assert!(never_send(Path::new(".docker/config.json")));
        assert!(!never_send(Path::new("/p/web/config.json")));
        assert!(!never_send(Path::new("/p/kube/config")));
        assert!(refuse(".env").is_err());
        assert!(refuse("deploy/.env.prod").is_err());
        assert!(refuse("main.go").is_ok());
        assert!(refuse("").is_ok());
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

    /// #42: plain http sends the API key and the code unencrypted, so it's
    /// for a server on this Mac only; anywhere else needs https.
    #[test]
    fn plain_http_is_only_for_a_server_on_this_mac() {
        for here in [
            "http://localhost:11434/v1",
            "http://LOCALHOST:1234/v1",
            "http://127.0.0.1:1234/v1",
            "http://127.0.0.5:8080/v1",
            "http://[::1]:8080/v1",
        ] {
            assert!(endpoint(here).is_ok(), "{here}");
        }
        for away in [
            "http://192.168.1.20:11434/v1",
            "http://studio.local:11434/v1",
            "http://api.example.com/v1",
            "http://localhost.example.com/v1",
            "http://10.0.0.2/v1",
        ] {
            let err = endpoint(away).unwrap_err();
            assert!(err.contains("https://"), "{away}: {err}");
        }
        assert!(endpoint("https://192.168.1.20:11434/v1").is_ok());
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
