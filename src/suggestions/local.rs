//! On this Mac (#18): llama.cpp with Metal, built in. One worker thread
//! owns the model; it loads on the first request, keeps the prompt's
//! evaluated start between requests (most of a file doesn't change while
//! you type), and unloads after five idle minutes. AI Prompts run on a
//! second worker of their own, with an instruct model, so a prompt and a
//! suggestion never cancel each other.
use super::fim::Template;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// Tokens of code around the caret the model reads.
const BUDGET: usize = 2048;
/// Of those, at most this many come from after the caret.
const SUFFIX: usize = 256;
/// The longest suggestion, in tokens.
const MAX_OUT: usize = 64;
const IDLE: Duration = Duration::from_secs(5 * 60);

/// A model that runs here. The real one is llama.cpp; tests use a fake.
pub trait Generator: Send {
    fn load(&mut self, path: &Path) -> Result<(), String>;
    fn unload(&mut self);
    /// `special`: read the template's markers as the model's own tokens
    /// (never for code, which may contain them as text).
    fn tokenize(&self, text: &str, special: bool) -> Vec<i32>;
    /// Keep the first `keep` evaluated tokens, then evaluate `tokens`.
    fn eval(&mut self, keep: usize, tokens: &[i32]) -> Result<(), String>;
    /// The next token and its bytes, evaluated so the one after can
    /// follow; None at the model's end.
    fn next(&mut self) -> Option<(i32, Vec<u8>)>;
    /// Room for this many tokens, from the next load on.
    fn set_context(&mut self, _tokens: u32) {}
    /// The loaded model's own chat template, rendered for a system message
    /// of [`SYSTEM_MARK`] and a user message of [`USER_MARK`]; None for
    /// ChatML.
    fn chat_frame(&self) -> Option<String> {
        None
    }
}

/// Stand-ins for the messages in a rendered chat template: what's around
/// them is the template's own (its markers are special tokens), what goes
/// in their place is text.
pub const SYSTEM_MARK: &str = "\u{E000}system\u{E000}";
pub const USER_MARK: &str = "\u{E000}user\u{E000}";

/// ChatML, which Qwen's instruct models use.
fn chatml() -> String {
    format!(
        "<|im_start|>system\n{SYSTEM_MARK}<|im_end|>\n<|im_start|>user\n{USER_MARK}<|im_end|>\n<|im_start|>assistant\n"
    )
}

/// What a worker is for.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The model's context, in tokens.
    pub context: u32,
    /// The longest answer, in tokens.
    pub max_out: usize,
    /// Each request cancels the one before (suggestions, as you type).
    pub supersede: bool,
    /// As Activity names it.
    pub name: &'static str,
}

pub const FIM: Limits = Limits {
    context: BUDGET as u32 + 256,
    max_out: MAX_OUT,
    supersede: true,
    name: "Code suggestions",
};

pub const CHAT: Limits = Limits {
    context: 8192,
    max_out: 2048,
    supersede: false,
    name: "AI prompts",
};

/// One AI prompt to answer.
#[derive(Clone, Debug)]
pub struct ChatJob {
    pub model: PathBuf,
    pub system: String,
    /// The user message: the prompt's JSON.
    pub user: String,
}

/// One suggestion to make.
#[derive(Clone, Debug)]
pub struct Job {
    pub model: PathBuf,
    pub template: Template,
    /// The file, relative to the project.
    pub path: String,
    pub prefix: String,
    pub suffix: String,
}

type Answer = tokio::sync::oneshot::Sender<Result<String, String>>;

enum Message {
    Job(u64, Job, Answer),
    Chat(u64, ChatJob, Answer),
    /// Unload, say so, and stop.
    Stop(mpsc::Sender<()>),
}

/// The worker's address. With [`Limits::supersede`], each request
/// supersedes the one before.
#[derive(Clone)]
pub struct Handle {
    jobs: mpsc::Sender<Message>,
    newest: Arc<AtomicU64>,
}

impl Handle {
    /// A worker for suggestions.
    pub fn new(generator: Box<dyn Generator>, idle: Duration) -> Self {
        Self::with_limits(generator, idle, FIM)
    }

    pub fn with_limits(mut generator: Box<dyn Generator>, idle: Duration, limits: Limits) -> Self {
        let (jobs, inbox) = mpsc::channel();
        let newest = Arc::new(AtomicU64::new(0));
        let latest = newest.clone();
        generator.set_context(limits.context);
        std::thread::Builder::new()
            .name(
                if limits.supersede {
                    "suggestions-local"
                } else {
                    "prompts-local"
                }
                .into(),
            )
            .spawn(move || work(generator, inbox, latest, idle, limits))
            .expect("couldn't start the local model's thread");
        Self { jobs, newest }
    }

    pub fn chat(&self, job: ChatJob) -> tokio::sync::oneshot::Receiver<Result<String, String>> {
        let (send, receive) = tokio::sync::oneshot::channel();
        let generation = self.newest.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.jobs.send(Message::Chat(generation, job, send));
        receive
    }

    pub fn complete(&self, job: Job) -> tokio::sync::oneshot::Receiver<Result<String, String>> {
        let (send, receive) = tokio::sync::oneshot::channel();
        let generation = self.newest.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.jobs.send(Message::Job(generation, job, send));
        receive
    }

    /// Unload the model and stop the worker, waiting up to two seconds.
    pub fn shutdown(&self) {
        let (done, wait) = mpsc::channel();
        self.newest.fetch_add(1, Ordering::SeqCst);
        if self.jobs.send(Message::Stop(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(2));
        }
    }
}

/// The one engine the app uses.
pub fn engine() -> &'static Handle {
    ENGINE.get_or_init(|| Handle::new(real(), IDLE))
}

static ENGINE: OnceLock<Handle> = OnceLock::new();

/// The engine AI Prompts use.
pub fn chat_engine() -> &'static Handle {
    CHAT_ENGINE.get_or_init(|| Handle::with_limits(real(), IDLE, CHAT))
}

static CHAT_ENGINE: OnceLock<Handle> = OnceLock::new();

/// Before the app exits: llama.cpp's Metal backend aborts at exit while a
/// model is still loaded.
pub fn shutdown() {
    for engine in [ENGINE.get(), CHAT_ENGINE.get()].into_iter().flatten() {
        engine.shutdown();
    }
}

/// Set once a model has loaded: exit then unloads it first.
static EXIT_HOOK: std::sync::Once = std::sync::Once::new();

/// Have exit() unload the model before llama.cpp tidies up. A quit that
/// comes as an Apple Event (the Dock's Quit, logging out, another app
/// closing this one) calls exit() from inside AppKit, so main() never
/// reaches its own `shutdown()`. Exit runs its handlers newest first, so
/// one added after llama.cpp has started runs before its own tidying.
fn unload_at_exit() {
    extern "C" fn at_exit() {
        shutdown();
    }
    EXIT_HOOK.call_once(|| {
        // SAFETY: registers a plain function; it only messages the worker.
        unsafe {
            libc::atexit(at_exit);
        }
    });
}

/// How many leading tokens two lists share.
pub fn common_prefix(a: &[i32], b: &[i32]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

/// Trim the code to the budget: the suffix to its first 256 tokens, then
/// the prefix from the front, so what's nearest the caret stays.
pub fn budget(mut prefix: Vec<i32>, mut suffix: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
    suffix.truncate(SUFFIX);
    let room = BUDGET - suffix.len();
    if prefix.len() > room {
        prefix.drain(..prefix.len() - room);
    }
    (prefix, suffix)
}

/// The template's frame around the code, as (text, is-code) pieces.
fn prompt(g: &dyn Generator, job: &Job) -> Vec<i32> {
    let (prefix, suffix) = budget(
        g.tokenize(&job.prefix, false),
        g.tokenize(&job.suffix, false),
    );
    let mark = |text: &str| g.tokenize(text, true);
    let path = |text: String| g.tokenize(&text, false);
    let mut out = Vec::with_capacity(prefix.len() + suffix.len() + 32);
    match job.template {
        Template::Mellum => {
            out.extend(mark("<filename>"));
            out.extend(path(format!("{}\n", job.path)));
            out.extend(mark("<fim_suffix>"));
            out.extend(suffix);
            out.extend(mark("<fim_prefix>"));
            out.extend(prefix);
            out.extend(mark("<fim_middle>"));
        }
        _ => {
            if !job.path.is_empty() {
                out.extend(mark("<|file_sep|>"));
                out.extend(path(format!("{}\n", job.path)));
            }
            out.extend(mark("<|fim_prefix|>"));
            out.extend(prefix);
            out.extend(mark("<|fim_suffix|>"));
            out.extend(suffix);
            out.extend(mark("<|fim_middle|>"));
        }
    }
    out
}

/// A chat's tokens: the template's frame read as the model's own tokens,
/// the messages as text.
fn chat_prompt(g: &dyn Generator, job: &ChatJob) -> Vec<i32> {
    let frame = g.chat_frame().unwrap_or_else(chatml);
    let mut out = Vec::new();
    let mut rest = frame.as_str();
    loop {
        let next = [(SYSTEM_MARK, &job.system), (USER_MARK, &job.user)]
            .into_iter()
            .filter_map(|(mark, text)| rest.find(mark).map(|at| (at, mark, text)))
            .min_by_key(|(at, ..)| *at);
        let Some((at, mark, text)) = next else {
            out.extend(g.tokenize(rest, true));
            return out;
        };
        out.extend(g.tokenize(&rest[..at], true));
        out.extend(g.tokenize(text, false));
        rest = &rest[at + mark.len()..];
    }
}

fn work(
    mut g: Box<dyn Generator>,
    inbox: mpsc::Receiver<Message>,
    newest: Arc<AtomicU64>,
    idle: Duration,
    limits: Limits,
) {
    let mut loaded: Option<PathBuf> = None;
    // The tokens the model has evaluated, in order.
    let mut cache: Vec<i32> = Vec::new();
    loop {
        let (generation, model, chat, answer) = match inbox.recv_timeout(idle) {
            Ok(Message::Job(generation, job, answer)) => {
                (generation, job.model.clone(), Err(job), answer)
            }
            Ok(Message::Chat(generation, job, answer)) => {
                (generation, job.model.clone(), Ok(job), answer)
            }
            Ok(Message::Stop(done)) => {
                if loaded.take().is_some() {
                    g.unload();
                }
                let _ = done.send(());
                return;
            }
            Err(RecvTimeoutError::Timeout) => {
                if loaded.take().is_some() {
                    g.unload();
                    cache.clear();
                    crate::activity::note(
                        crate::activity::Kind::Ai,
                        format!("{}: unloaded the local model after idling", limits.name),
                    );
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => {
                if loaded.is_some() {
                    g.unload();
                }
                return;
            }
        };
        let stale = || limits.supersede && newest.load(Ordering::SeqCst) != generation;
        if stale() {
            let _ = answer.send(Err("Cancelled".into()));
            continue;
        }
        if loaded.as_ref() != Some(&model) {
            if loaded.take().is_some() {
                g.unload();
            }
            cache.clear();
            let started = std::time::Instant::now();
            if let Err(e) = g.load(&model) {
                let _ = answer.send(Err(e));
                continue;
            }
            crate::activity::note(
                crate::activity::Kind::Ai,
                format!(
                    "{}: loaded the local model in {} ms",
                    limits.name,
                    started.elapsed().as_millis()
                ),
            );
            loaded = Some(model);
            unload_at_exit();
        }
        let tokens = match &chat {
            Ok(job) => chat_prompt(g.as_ref(), job),
            Err(job) => prompt(g.as_ref(), job),
        };
        if tokens.len() + limits.max_out > limits.context as usize {
            let _ = answer.send(Err("The code is too long for this model".into()));
            continue;
        }
        // One token at least is evaluated, for the logits to sample from.
        let keep = common_prefix(&cache, &tokens).min(tokens.len().saturating_sub(1));
        if let Err(e) = g.eval(keep, &tokens[keep..]) {
            cache.clear();
            let _ = answer.send(Err(e));
            continue;
        }
        cache = tokens;
        let mut bytes = Vec::new();
        let mut cancelled = false;
        for _ in 0..limits.max_out {
            if stale() {
                cancelled = true;
                break;
            }
            let Some((token, piece)) = g.next() else {
                break;
            };
            cache.push(token);
            bytes.extend_from_slice(&piece);
        }
        let text = String::from_utf8_lossy(&bytes);
        let reply = if cancelled {
            Err("Cancelled".into())
        } else if chat.is_ok() {
            Ok(text.trim().to_owned())
        } else {
            Ok(super::fim::strip(&text))
        };
        let _ = answer.send(reply);
    }
}

#[cfg(not(target_os = "macos"))]
pub fn real() -> Box<dyn Generator> {
    struct Unsupported;
    impl Generator for Unsupported {
        fn load(&mut self, _: &Path) -> Result<(), String> {
            Err("On this Mac needs macOS".into())
        }
        fn unload(&mut self) {}
        fn tokenize(&self, _: &str, _: bool) -> Vec<i32> {
            Vec::new()
        }
        fn eval(&mut self, _: usize, _: &[i32]) -> Result<(), String> {
            Err("On this Mac needs macOS".into())
        }
        fn next(&mut self) -> Option<(i32, Vec<u8>)> {
            None
        }
    }
    Box::new(Unsupported)
}

#[cfg(target_os = "macos")]
pub fn real() -> Box<dyn Generator> {
    Box::new(llama::Llama::default())
}

#[cfg(target_os = "macos")]
mod llama {
    use super::Generator;
    use llama_cpp_2::context::LlamaContext;
    use llama_cpp_2::context::params::LlamaContextParams;
    use llama_cpp_2::llama_backend::LlamaBackend;
    use llama_cpp_2::llama_batch::LlamaBatch;
    use llama_cpp_2::model::LlamaModel;
    use llama_cpp_2::model::params::LlamaModelParams;
    use llama_cpp_2::sampling::LlamaSampler;
    use llama_cpp_2::token::LlamaToken;
    use std::mem::ManuallyDrop;
    use std::num::NonZeroU32;
    use std::path::Path;
    use std::ptr::NonNull;
    use std::sync::OnceLock;

    /// llama.cpp is set up once per process.
    fn backend() -> Result<&'static LlamaBackend, String> {
        static BACKEND: OnceLock<Result<LlamaBackend, String>> = OnceLock::new();
        BACKEND
            .get_or_init(|| {
                // Nothing on the console: llama.cpp and ggml (its Metal set-up
                // lists every kernel it compiles) both log, through separate
                // hooks. Switched off before it starts, as starting logs too.
                llama_cpp_2::send_logs_to_tracing(
                    llama_cpp_2::LogOptions::default().with_logs_enabled(false),
                );
                LlamaBackend::init().map_err(|e| format!("Couldn't start llama.cpp: {e}"))
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The context borrows the model. The model is owned through a raw
    /// pointer, not a `Box`: moving a `Box` claims it's the only pointer to
    /// the model, which the context's borrow makes untrue (#98). `Drop`
    /// ends the context first, then frees the model.
    struct Loaded {
        ctx: ManuallyDrop<LlamaContext<'static>>,
        sampler: LlamaSampler,
        /// The next position to evaluate.
        at: i32,
        model: NonNull<LlamaModel>,
    }

    // SAFETY: Loaded owns the model alone, as the Box it replaced did, and
    // LlamaModel is Send; the context already was.
    unsafe impl Send for Loaded {}

    impl Loaded {
        fn model(&self) -> &LlamaModel {
            // SAFETY: from Box::into_raw, freed only in Drop.
            unsafe { self.model.as_ref() }
        }
    }

    impl Drop for Loaded {
        fn drop(&mut self) {
            // SAFETY: the context goes first and is never used again; then
            // nothing borrows the model, which came from Box::into_raw.
            unsafe {
                ManuallyDrop::drop(&mut self.ctx);
                drop(Box::from_raw(self.model.as_ptr()));
            }
        }
    }

    #[derive(Default)]
    pub struct Llama {
        loaded: Option<Loaded>,
        /// Tokens of context; 0 for suggestions' own.
        context: u32,
    }

    impl Generator for Llama {
        fn load(&mut self, path: &Path) -> Result<(), String> {
            self.unload();
            let backend = backend()?;
            let params = LlamaModelParams::default().with_n_gpu_layers(999);
            let model = LlamaModel::load_from_file(backend, path, &params)
                .map_err(|e| format!("Couldn't load the model: {e}"))?;
            let model = NonNull::from(Box::leak(Box::new(model)));
            // SAFETY: the model lives until Loaded's Drop, which ends the
            // context first.
            let model_ref: &'static LlamaModel = unsafe { model.as_ref() };
            let ctx = model_ref.new_context(
                backend,
                LlamaContextParams::default()
                    .with_n_ctx(NonZeroU32::new(if self.context == 0 {
                        super::FIM.context
                    } else {
                        self.context
                    }))
                    .with_n_batch(512),
            );
            let ctx = match ctx {
                Ok(ctx) => ctx,
                Err(e) => {
                    // SAFETY: the failed context borrowed nothing; nothing
                    // else has the pointer.
                    drop(unsafe { Box::from_raw(model.as_ptr()) });
                    return Err(format!("Couldn't start the model: {e}"));
                }
            };
            self.loaded = Some(Loaded {
                ctx: ManuallyDrop::new(ctx),
                sampler: LlamaSampler::greedy(),
                at: 0,
                model,
            });
            Ok(())
        }

        fn unload(&mut self) {
            self.loaded = None;
        }

        fn set_context(&mut self, tokens: u32) {
            self.context = tokens;
        }

        fn chat_frame(&self) -> Option<String> {
            use llama_cpp_2::model::LlamaChatMessage;
            let model = self.loaded.as_ref()?.model();
            let template = model.chat_template(None).ok()?;
            let messages = [
                LlamaChatMessage::new("system".into(), super::SYSTEM_MARK.into()).ok()?,
                LlamaChatMessage::new("user".into(), super::USER_MARK.into()).ok()?,
            ];
            let frame = model.apply_chat_template(&template, &messages, true).ok()?;
            // A template that dropped either message can't be used.
            (frame.contains(super::SYSTEM_MARK) && frame.contains(super::USER_MARK))
                .then_some(frame)
        }

        fn tokenize(&self, text: &str, special: bool) -> Vec<i32> {
            let Some(l) = &self.loaded else {
                return Vec::new();
            };
            l.model()
                .vocab()
                .tokenize(text.as_bytes(), false, special)
                .into_iter()
                .map(|t| t.0)
                .collect()
        }

        fn eval(&mut self, keep: usize, tokens: &[i32]) -> Result<(), String> {
            let l = self.loaded.as_mut().ok_or("The model isn't loaded")?;
            l.ctx
                .clear_kv_cache_seq(Some(0), Some(keep as u32), None)
                .map_err(|e| format!("The model's cache: {e}"))?;
            l.at = keep as i32;
            let mut batch = LlamaBatch::new(512, 1);
            let chunks = tokens.chunks(512).count();
            for (n, chunk) in tokens.chunks(512).enumerate() {
                batch.clear();
                for (i, t) in chunk.iter().enumerate() {
                    let last = n + 1 == chunks && i + 1 == chunk.len();
                    batch
                        .add(LlamaToken(*t), l.at, &[0], last)
                        .map_err(|e| format!("The model's batch: {e}"))?;
                    l.at += 1;
                }
                l.ctx
                    .decode(&mut batch)
                    .map_err(|e| format!("The model couldn't read the code: {e}"))?;
            }
            l.sampler = LlamaSampler::greedy();
            Ok(())
        }

        fn next(&mut self) -> Option<(i32, Vec<u8>)> {
            let l = self.loaded.as_mut()?;
            let token = l.sampler.sample(&l.ctx, -1);
            let vocab = l.model().vocab();
            if vocab.is_eog(token) {
                return None;
            }
            let piece = vocab.token_to_piece(token, false, None);
            let mut batch = LlamaBatch::new(1, 1);
            batch.add(token, l.at, &[0], true).ok()?;
            l.ctx.decode(&mut batch).ok()?;
            l.at += 1;
            Some((token.0, piece))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A model whose tokens are characters, answering with `output`.
    #[derive(Clone, Default)]
    struct Fake {
        output: String,
        /// Each eval: how many cached tokens stayed, and how many were added.
        evals: Arc<Mutex<Vec<(usize, usize)>>>,
        produced: Arc<Mutex<usize>>,
        loads: Arc<Mutex<usize>>,
        unloads: Arc<Mutex<usize>>,
        per_token: Duration,
        at: usize,
        /// The model's own chat template, rendered with the two markers.
        frame: Option<String>,
        /// Every token evaluated, as text.
        seen: Arc<Mutex<String>>,
    }
    impl Generator for Fake {
        fn chat_frame(&self) -> Option<String> {
            self.frame.clone()
        }
        fn load(&mut self, _: &Path) -> Result<(), String> {
            *self.loads.lock().unwrap() += 1;
            Ok(())
        }
        fn unload(&mut self) {
            *self.unloads.lock().unwrap() += 1;
        }
        fn tokenize(&self, text: &str, _special: bool) -> Vec<i32> {
            text.chars().map(|c| c as i32).collect()
        }
        fn eval(&mut self, keep: usize, tokens: &[i32]) -> Result<(), String> {
            self.evals.lock().unwrap().push((keep, tokens.len()));
            self.seen
                .lock()
                .unwrap()
                .extend(tokens.iter().filter_map(|t| char::from_u32(*t as u32)));
            self.at = 0;
            Ok(())
        }
        fn next(&mut self) -> Option<(i32, Vec<u8>)> {
            std::thread::sleep(self.per_token);
            let c = self.output.chars().nth(self.at)?;
            self.at += 1;
            *self.produced.lock().unwrap() += 1;
            Some((c as i32, c.to_string().into_bytes()))
        }
    }

    fn job(prefix: &str) -> Job {
        Job {
            model: "/models/qwen.gguf".into(),
            template: Template::Qwen,
            path: "main.go".into(),
            prefix: prefix.into(),
            suffix: "\n}".into(),
        }
    }

    fn answer(h: &Handle, j: Job) -> Result<String, String> {
        futures_lite(h.complete(j))
    }

    /// Waits on a oneshot without a runtime.
    fn futures_lite(
        rx: tokio::sync::oneshot::Receiver<Result<String, String>>,
    ) -> Result<String, String> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(rx)
            .unwrap_or_else(|_| Err("Gone".into()))
    }

    fn chat(user: &str) -> ChatJob {
        ChatJob {
            model: "/models/qwen-instruct.gguf".into(),
            system: "sys".into(),
            user: user.into(),
        }
    }

    fn chat_answer(h: &Handle, j: ChatJob) -> Result<String, String> {
        futures_lite(h.chat(j))
    }

    #[test]
    fn chat_uses_chatml_and_its_own_limit() {
        let fake = Fake {
            output: "c".repeat(3000),
            ..Default::default()
        };
        let h = Handle::with_limits(Box::new(fake.clone()), Duration::from_secs(60), CHAT);
        assert_eq!(chat_answer(&h, chat("user")).unwrap(), "c".repeat(2048));
        assert_eq!(
            *fake.seen.lock().unwrap(),
            "<|im_start|>system\nsys<|im_end|>\n<|im_start|>user\nuser<|im_end|>\n<|im_start|>assistant\n"
        );
    }

    #[test]
    fn chat_uses_the_models_own_template() {
        let fake = Fake {
            output: "  ok \n".into(),
            frame: Some(format!("[S]{SYSTEM_MARK}[U]{USER_MARK}[A]")),
            ..Default::default()
        };
        let h = Handle::with_limits(Box::new(fake.clone()), Duration::from_secs(60), CHAT);
        assert_eq!(chat_answer(&h, chat("user")).unwrap(), "ok");
        assert_eq!(*fake.seen.lock().unwrap(), "[S]sys[U]user[A]");
    }

    #[test]
    fn chats_do_not_cancel_each_other() {
        let fake = Fake {
            output: "a".repeat(30),
            per_token: Duration::from_millis(5),
            ..Default::default()
        };
        let h = Handle::with_limits(Box::new(fake), Duration::from_secs(60), CHAT);
        let first = h.chat(chat("one"));
        let second = h.chat(chat("two"));
        assert_eq!(futures_lite(first).unwrap(), "a".repeat(30));
        assert_eq!(futures_lite(second).unwrap(), "a".repeat(30));
    }

    #[test]
    fn prompts_and_suggestions_have_their_own_workers() {
        assert!(!std::ptr::eq(engine(), chat_engine()));
    }

    #[test]
    fn too_long_for_the_model() {
        let fake = Fake {
            output: "x".into(),
            ..Default::default()
        };
        let tight = Limits {
            context: 200,
            max_out: 100,
            ..CHAT
        };
        let h = Handle::with_limits(Box::new(fake), Duration::from_secs(60), tight);
        assert_eq!(
            chat_answer(&h, chat(&"u".repeat(150))),
            Err("The code is too long for this model".into())
        );
    }

    #[test]
    fn the_kv_cache_is_reused_for_the_same_start() {
        let fake = Fake {
            output: "x()\n".into(),
            ..Default::default()
        };
        let h = Handle::new(Box::new(fake.clone()), Duration::from_secs(60));
        assert_eq!(answer(&h, job("func main() {\n\tfm")).unwrap(), "x()\n");
        assert_eq!(answer(&h, job("func main() {\n\tfmt")).unwrap(), "x()\n");
        let evals = fake.evals.lock().unwrap().clone();
        assert_eq!(evals.len(), 2);
        assert_eq!(evals[0].0, 0, "nothing cached at first");
        // The frame, then "func main() {\n\tfm": all kept the second time.
        let start = "<|file_sep|>main.go\n<|fim_prefix|>func main() {\n\tfm"
            .chars()
            .count();
        assert_eq!(evals[1].0, start);
        assert_eq!(
            evals[1].1,
            "t<|fim_suffix|>\n}<|fim_middle|>".chars().count()
        );
        assert_eq!(*fake.loads.lock().unwrap(), 1, "loaded once");
    }

    #[test]
    fn a_newer_request_stops_decoding() {
        let fake = Fake {
            output: "a".repeat(60),
            per_token: Duration::from_millis(10),
            ..Default::default()
        };
        let h = Handle::new(Box::new(fake.clone()), Duration::from_secs(60));
        let first = h.complete(job("a"));
        std::thread::sleep(Duration::from_millis(60));
        let second = h.complete(job("ab"));
        assert_eq!(futures_lite(first), Err("Cancelled".into()));
        assert_eq!(futures_lite(second).unwrap(), "a".repeat(60));
        assert!(
            *fake.produced.lock().unwrap() < 120,
            "the first stopped early"
        );
    }

    #[test]
    fn it_goes_on_past_the_line_to_64_tokens() {
        let fake = Fake {
            output: "Println(\"hi\")\n\treturn".into(),
            ..Default::default()
        };
        let h = Handle::new(Box::new(fake.clone()), Duration::from_secs(60));
        assert_eq!(
            answer(&h, job("fmt.")).unwrap(),
            "Println(\"hi\")\n\treturn"
        );
        let long = Fake {
            output: "b".repeat(100),
            ..Default::default()
        };
        let h = Handle::new(Box::new(long), Duration::from_secs(60));
        assert_eq!(answer(&h, job("x")).unwrap(), "b".repeat(64));
    }

    #[test]
    fn the_prompt_fits_the_context() {
        let prefix: Vec<i32> = (0..5000).collect();
        let suffix: Vec<i32> = (0..1000).map(|n| -n).collect();
        let (p, s) = budget(prefix.clone(), suffix.clone());
        assert_eq!(p.len() + s.len(), 2048);
        assert_eq!(s, suffix[..256]);
        assert_eq!(p, prefix[5000 - 1792..]);
        // Short ones are left alone, and a short suffix gives room back.
        let (p, s) = budget((0..3000).collect(), vec![7; 10]);
        assert_eq!((p.len(), s.len()), (2038, 10));
        assert_eq!(budget(vec![1, 2], vec![3]), (vec![1, 2], vec![3]));
    }

    #[test]
    fn it_unloads_after_idle() {
        let fake = Fake {
            output: "y\n".into(),
            ..Default::default()
        };
        let h = Handle::new(Box::new(fake.clone()), Duration::from_millis(50));
        answer(&h, job("a")).unwrap();
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(*fake.unloads.lock().unwrap(), 1);
        answer(&h, job("a")).unwrap();
        assert_eq!(*fake.loads.lock().unwrap(), 2, "loaded again when asked");
        let evals = fake.evals.lock().unwrap().clone();
        assert_eq!(evals[1].0, 0, "the cache went with the model");
    }

    /// llama.cpp's Metal backend aborts at exit while a model is loaded.
    #[test]
    fn shutdown_unloads_the_model() {
        let fake = Fake {
            output: "y\n".into(),
            ..Default::default()
        };
        let h = Handle::new(Box::new(fake.clone()), Duration::from_secs(60));
        answer(&h, job("a")).unwrap();
        h.shutdown();
        assert_eq!(*fake.unloads.lock().unwrap(), 1);
        assert!(
            futures_lite(h.complete(job("a"))).is_err(),
            "nothing answers after shutdown"
        );
    }

    /// A quit that comes as an Apple Event (the Dock's Quit, logging out)
    /// calls exit() from inside AppKit, so main() never gets to unload:
    /// loading a model also has exit unload it first.
    #[test]
    fn loading_a_model_has_exit_unload_it() {
        let fake = Fake {
            output: "y\n".into(),
            ..Default::default()
        };
        let h = Handle::new(Box::new(fake.clone()), Duration::from_secs(60));
        answer(&h, job("a")).unwrap();
        assert!(EXIT_HOOK.is_completed());
        h.shutdown();
    }

    #[test]
    fn common_prefix_counts_matching_tokens() {
        assert_eq!(common_prefix(&[1, 2, 3], &[1, 2, 4]), 2);
        assert_eq!(common_prefix(&[], &[1]), 0);
        assert_eq!(common_prefix(&[1, 2], &[1, 2, 3]), 2);
    }

    /// Needs the 0.5B model downloaded in Settings: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn real_model_loads_unloads_and_loads_again() {
        let p = crate::suggestions::catalog::find("qwen2.5-coder-0.5b").unwrap();
        let model = crate::suggestions::catalog::path(p).unwrap();
        assert!(model.exists(), "download the 0.5B model first");
        let mut g = real();
        for _ in 0..3 {
            g.load(&model).unwrap();
            let tokens = g.tokenize("package main", false);
            assert!(!tokens.is_empty());
            g.eval(0, &tokens).unwrap();
            assert!(g.next().is_some());
            g.unload();
        }
        // Loading over a loaded model frees the first one.
        g.load(&model).unwrap();
        g.load(&model).unwrap();
    }

    /// Needs the 1.5B Instruct model downloaded: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn real_instruct_model_follows_a_prompt() {
        let p = crate::suggestions::catalog::find("qwen2.5-coder-1.5b-instruct").unwrap();
        let model = crate::suggestions::catalog::path(p).unwrap();
        assert!(model.exists(), "download the 1.5B Instruct model first");
        let h = Handle::with_limits(real(), Duration::from_secs(60), CHAT);
        let text = chat_answer(
            &h,
            ChatJob {
                model,
                system: "Answer with one word only.".into(),
                user: "What language is `func main() {}` written in?".into(),
            },
        )
        .unwrap();
        h.shutdown();
        assert!(text.to_lowercase().contains("go"), "{text:?}");
    }

    #[test]
    #[ignore]
    fn real_model_completes_a_go_line() {
        let p = crate::suggestions::catalog::find("qwen2.5-coder-0.5b").unwrap();
        let model = crate::suggestions::catalog::path(p).unwrap();
        assert!(model.exists(), "download the 0.5B model first");
        let h = Handle::new(real(), Duration::from_secs(60));
        let started = std::time::Instant::now();
        let text = answer(
            &h,
            Job {
                model,
                template: Template::Qwen,
                path: "main.go".into(),
                prefix: "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Print".into(),
                suffix: "\n}\n".into(),
            },
        )
        .unwrap();
        eprintln!("{text:?} in {} ms", started.elapsed().as_millis());
        // Said in Activity, not on the console.
        assert!(crate::activity::newest_first().iter().any(|e| {
            e.text
                .starts_with("Code suggestions: loaded the local model in")
        }));
        h.shutdown();
        assert!(
            text.starts_with("ln(") || text.starts_with("f("),
            "{text:?}"
        );
    }
}
