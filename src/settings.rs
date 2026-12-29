//! User settings, saved as TOML next to the recent-projects list.
//! Missing fields fall back to defaults, so old files keep working.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use egui::Color32;
use serde::{Deserialize, Serialize};

/// The folder for settings and the recent-projects list.
pub fn config_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(if cfg!(target_os = "macos") {
        home.join("Library/Application Support/ackyDevelop")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
            .join("ackydevelop")
    })
}

/// settings.toml.
pub fn settings_file() -> Option<PathBuf> {
    Some(config_dir()?.join("settings.toml"))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: Appearance,
    pub editor: Editor,
    pub terminal: Terminal,
    pub languages: Languages,
    pub palette: PaletteHistory,
    pub git: Git,
    /// The GitHub integration: Welcome badges and the Pull Requests panel.
    pub github: GitHub,
    pub suggestions: Suggestions,
    /// Your AI profiles: each a model and how to reach it, chosen by name
    /// by Code Suggestions and AI Prompts. Keys included, only here.
    pub ai_profiles: Vec<crate::ai_profiles::Profile>,
    pub mcp: Mcp,
    /// Your AI prompts (#29), for Right-click › AI.
    pub ai: crate::ai_prompts::Ai,
    /// Tokens code suggestions have used (kept apart from `suggestions`,
    /// whose changes restart the request service).
    pub suggestion_usage: SuggestionUsage,
    /// How often suggestions were taken, per provider and model (#35).
    pub suggestion_acceptance: SuggestionAcceptance,
    /// Notices closed with their ×, by id ("suggestions-warning").
    pub dismissed: Vec<String>,
    /// Your own plugins (#40); a project's are in its `.acky/plugins.toml`.
    pub plugins: Vec<crate::plugins::Plugin>,
    /// Seconds before a plugin's command is ended, for plugins that don't
    /// set their own `timeout` (#12).
    pub plugin_timeout_secs: u32,
    /// Project plugin files you've approved, by project folder: the text
    /// that was approved. A changed file needs approving again.
    pub approved_plugins: BTreeMap<String, String>,
    /// The project files those plugins run (#49), as they were when you
    /// approved them: by project folder, each file's path and SHA-256. A
    /// changed script needs approving again too.
    pub approved_plugin_scripts: BTreeMap<String, BTreeMap<String, String>>,
    /// Your own files never sent to a model or an MCP client (#41), on top
    /// of the built-in ones: names or paths, `*` for any run of characters,
    /// separated by commas, spaces or lines. Only here, never in a project.
    pub never_send: String,
    /// Every theme by name (#11). Always has [`DEFAULT_THEME`]. Read by
    /// [`Settings::from_toml`], which forgives bad values in a theme.
    #[serde(skip_deserializing)]
    pub themes: BTreeMap<String, Theme>,
    /// What was wrong in the file's themes, and the fallback used.
    #[serde(skip)]
    pub problems: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::default(),
            editor: Editor::default(),
            terminal: Terminal::default(),
            languages: Languages::default(),
            palette: PaletteHistory::default(),
            git: Git::default(),
            github: GitHub::default(),
            suggestion_usage: SuggestionUsage::default(),
            suggestion_acceptance: SuggestionAcceptance::default(),
            dismissed: Vec::new(),
            plugins: Vec::new(),
            plugin_timeout_secs: 30,
            approved_plugins: BTreeMap::new(),
            approved_plugin_scripts: BTreeMap::new(),
            never_send: String::new(),
            suggestions: Suggestions::default(),
            ai_profiles: Vec::new(),
            mcp: Mcp::default(),
            ai: crate::ai_prompts::Ai::default(),
            themes: built_in_themes().collect(),
            problems: Vec::new(),
        }
    }
}

/// The built-in theme: the signed-off look. Always present.
pub const DEFAULT_THEME: &str = "Default";

/// A built-in light theme, an example to duplicate and change. Always
/// present, never the default.
pub const LIGHT_THEME: &str = "Light";

/// Whether `name` is one of the themes the app ships, which can't be
/// renamed or deleted.
pub fn is_built_in(name: &str) -> bool {
    name == DEFAULT_THEME || name == LIGHT_THEME
}

/// The themes the app ships, as they come.
pub fn built_in_themes() -> impl Iterator<Item = (String, Theme)> {
    [
        (DEFAULT_THEME.to_owned(), Theme::default()),
        (LIGHT_THEME.to_owned(), Theme::light()),
    ]
    .into_iter()
}

/// The font egui bundles, used when a theme names none or one that isn't
/// installed.
pub const BUNDLED_FONT: &str = "Hack";

/// A theme (#11): colours, fonts and spacing for the whole interface.
/// Editing preferences (tab width, line height) are not part of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// Labels, tabs and buttons. An installed font's name, or a path.
    pub ui_font: String,
    pub ui_font_size: f32,
    /// Font and size in the side and bottom tool panels, independent of editor zoom.
    pub panel_font: String,
    pub panel_font_size: f32,
    /// The editor, diffs and other code.
    pub editor_font: String,
    pub editor_font_size: f32,
    pub terminal_font: String,
    pub terminal_font_size: f32,
    /// Gap between widgets, [horizontal, vertical], in points.
    pub item_spacing: [f32; 2],
    /// Space inside buttons, [horizontal, vertical], in points.
    pub button_padding: [f32; 2],
    pub palette: Palette,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            ui_font: BUNDLED_FONT.to_owned(),
            ui_font_size: 13.0,
            panel_font: BUNDLED_FONT.to_owned(),
            panel_font_size: 13.0,
            editor_font: BUNDLED_FONT.to_owned(),
            editor_font_size: 13.0,
            terminal_font: BUNDLED_FONT.to_owned(),
            terminal_font_size: 13.0,
            item_spacing: [6.0, 4.0],
            button_padding: [8.0, 3.0],
            palette: Palette::default(),
        }
    }
}

impl Theme {
    /// The built-in Light theme: Default's fonts and spacing with
    /// [`Palette::light`].
    pub fn light() -> Self {
        Self {
            palette: Palette::light(),
            ..Self::default()
        }
    }

    /// The colours a theme called `name` came with: Light's for Light,
    /// Default's for every other.
    pub fn built_in_palette(name: &str) -> Palette {
        if name == LIGHT_THEME {
            Palette::light()
        } else {
            Palette::default()
        }
    }
}

/// Tokens used by code suggestions, as the endpoint reported them, since
/// `since` (Unix seconds; 0 = never reset).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SuggestionUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub requests: u64,
    pub since: u64,
}

impl SuggestionUsage {
    pub fn add(&mut self, prompt: u64, completion: u64, requests: u64) {
        self.prompt_tokens += prompt;
        self.completion_tokens += completion;
        self.requests += requests;
    }

    /// Back to zero, counting from now.
    pub fn reset(&mut self) {
        *self = Self {
            since: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            ..Self::default()
        };
    }
}

/// One model's suggestions (#35): shown, taken with Tab, and turned down
/// with Esc or by typing on. Counts only, never code. A suggestion that
/// goes because you switched tab or window is in `shown` alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Acceptance {
    pub shown: u64,
    pub accepted: u64,
    pub dismissed: u64,
}

impl Acceptance {
    pub fn add(&mut self, other: Acceptance) {
        self.shown += other.shown;
        self.accepted += other.accepted;
        self.dismissed += other.dismissed;
    }

    /// Accepted out of shown, as a whole percentage; None before any.
    pub fn rate(&self) -> Option<u64> {
        (self.shown > 0).then(|| (self.accepted * 100 + self.shown / 2) / self.shown)
    }
}

/// [`Acceptance`] per model, keyed by [`Suggestions::model_label`], since
/// `since` (Unix seconds; 0 = never reset). Kept on this Mac only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SuggestionAcceptance {
    pub models: BTreeMap<String, Acceptance>,
    pub since: u64,
}

impl SuggestionAcceptance {
    pub fn add(&mut self, counts: BTreeMap<String, Acceptance>) {
        for (model, n) in counts {
            self.models.entry(model).or_default().add(n);
        }
    }

    /// Back to zero, counting from now.
    pub fn reset(&mut self) {
        *self = Self {
            since: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            ..Self::default()
        };
    }
}

/// Where code suggestions come from (#13): one provider at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    /// A model built in, running on this Mac (llama.cpp with Metal).
    Local,
    /// Apple's on-device model (#22), through macOS's `fm` tool.
    Apple,
    /// Any OpenAI-compatible endpoint (#35): in the cloud, or a server on
    /// this Mac such as Ollama or LM Studio (once their own provider,
    /// `local-server`, still read from old settings).
    #[serde(alias = "local-server")]
    Chat,
    /// A fill-in-the-middle /completions endpoint.
    Fim,
    Anthropic,
    Google,
}
impl ProviderKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Local => "On this Mac",
            Self::Apple => "Apple Intelligence",
            Self::Chat => "OpenAI-compatible",
            Self::Fim => "FIM endpoint",
            Self::Anthropic => "Anthropic",
            Self::Google => "Google",
        }
    }
    /// Sends code off this Mac (OpenAI-compatible unless its endpoint is
    /// on this Mac: see [`Suggestions::endpoint_on_this_mac`]).
    pub fn is_cloud(self) -> bool {
        matches!(
            self,
            Self::Chat | Self::Fim | Self::Anthropic | Self::Google
        )
    }
    /// The suggestion delay a provider starts with: local models answer fast.
    pub fn default_delay(self) -> u32 {
        if self.is_cloud() { 650 } else { 200 }
    }
    /// Can answer AI Prompts, which need a chat model.
    pub fn can_chat(self) -> bool {
        matches!(
            self,
            Self::Chat | Self::Anthropic | Self::Google | Self::Apple
        )
    }
}

/// A provider reached over the network: its own key, model and, where it
/// can change, endpoint. Keys stay in the global settings.toml.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remote {
    /// Empty: the provider's own address.
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
    /// FIM only: the prompt template's name; empty picks it from the model.
    pub template: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServerKind {
    #[default]
    Ollama,
    LmStudio,
    /// Any other server on this Mac that speaks OpenAI's /v1 (llama-server,
    /// vLLM, Jan…).
    Other,
}
impl ServerKind {
    pub fn default_address(self) -> &'static str {
        match self {
            Self::Ollama => "http://localhost:11434",
            Self::LmStudio | Self::Other => "http://localhost:1234",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
            Self::Other => "Your server",
        }
    }
}

/// A model server on this Mac: what an OpenAI-compatible endpoint there
/// stands for, so models that fill in the middle can (see `on_this_mac`).
/// Settings from before that kept one of these in `[suggestions.server]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub kind: ServerKind,
    /// Empty: the server's usual address.
    pub address: String,
    pub model: String,
    /// The OpenAI-compatible key, for a server started with one
    /// (llama-server --api-key). Never written here: it's `api_key`.
    #[serde(skip)]
    pub api_key: String,
}
impl Server {
    /// The server behind an OpenAI-compatible endpoint on this Mac:
    /// Ollama on its port 11434, LM Studio on 1234, else another.
    pub fn on_this_mac(endpoint: &str, model: &str, api_key: &str) -> Self {
        let base = endpoint.trim().trim_end_matches('/');
        let base = base.strip_suffix("/chat/completions").unwrap_or(base);
        let base = base.strip_suffix("/completions").unwrap_or(base);
        let base = base.trim_end_matches('/');
        let base = base.strip_suffix("/v1").unwrap_or(base);
        let port = reqwest::Url::parse(base).ok().and_then(|u| u.port());
        Self {
            kind: match port {
                Some(11434) => ServerKind::Ollama,
                Some(1234) => ServerKind::LmStudio,
                _ => ServerKind::Other,
            },
            address: base.to_owned(),
            model: model.trim().to_owned(),
            api_key: api_key.trim().to_owned(),
        }
    }
    pub fn address(&self) -> String {
        let a = self.address.trim().trim_end_matches('/');
        if a.is_empty() {
            self.kind.default_address().to_owned()
        } else {
            a.to_owned()
        }
    }
}

/// The model built in (On this Mac).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Local {
    /// A catalog id ("qwen2.5-coder-0.5b"), "custom" for `custom_path`, or
    /// empty until you choose one.
    pub model: String,
    pub custom_path: String,
}

/// Stored only in the user's global settings file.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Suggestions {
    pub enabled: bool,
    /// The AI profile suggestions use, by id; empty until you choose one.
    pub profile: String,
    /// Ask after a pause in typing. Off: only the trigger shortcut asks.
    pub automatic: bool,
    /// The rest of these are what the chosen profile fills in (see
    /// [`crate::ai_profiles::Profile::config`]); read from files from before
    /// profiles, to make profiles of, and never written.
    /// None until you choose one (or, from before providers (#13), a chat
    /// endpoint); see `provider()`.
    #[serde(skip_serializing)]
    pub provider: Option<ProviderKind>,
    /// You agreed, once, to code going to a cloud provider.
    #[serde(skip_serializing)]
    pub cloud_ok: bool,
    /// The OpenAI-compatible chat provider's endpoint, key and model.
    #[serde(skip_serializing)]
    pub endpoint: String,
    #[serde(skip_serializing)]
    pub api_key: String,
    #[serde(skip_serializing)]
    pub model: String,
    pub delay_ms: u32,
    pub trigger_shortcut: String,
    /// Lines of code sent from before and after the caret. The file's
    /// package and imports are always sent too.
    pub lines_before: u32,
    pub lines_after: u32,
    #[serde(skip_serializing)]
    pub fim: Remote,
    #[serde(skip_serializing)]
    pub anthropic: Remote,
    #[serde(skip_serializing)]
    pub google: Remote,
    #[serde(skip_serializing)]
    pub local: Local,
}
impl Default for Suggestions {
    fn default() -> Self {
        Self {
            enabled: false,
            profile: String::new(),
            automatic: true,
            provider: None,
            cloud_ok: false,
            endpoint: String::new(),
            api_key: String::new(),
            model: String::new(),
            // Until a provider is chosen; choosing one brings its own.
            delay_ms: 200,
            trigger_shortcut: String::new(),
            lines_before: 80,
            lines_after: 20,
            fim: Remote::default(),
            anthropic: Remote::default(),
            google: Remote::default(),
            local: Local::default(),
        }
    }
}
impl Suggestions {
    /// The provider in use, if you've chosen one. Settings from before
    /// providers keep their chat endpoint. Nothing is chosen for you.
    pub fn provider(&self) -> Option<ProviderKind> {
        self.provider
            .or((!self.endpoint.trim().is_empty()).then_some(ProviderKind::Chat))
    }
    /// Switch provider; a delay still at the old provider's default (or,
    /// before any, at the starting one) moves to the new one's.
    pub fn choose(&mut self, kind: ProviderKind) {
        let at_default = match self.provider() {
            Some(old) => {
                self.delay_ms == old.default_delay()
                    || self.provider.is_none() && self.delay_ms == 650
            }
            None => self.delay_ms == Self::default().delay_ms,
        };
        if at_default {
            self.delay_ms = kind.default_delay();
        }
        self.provider = Some(kind);
    }
    /// What the chosen provider still needs before it can be asked, said
    /// as the fix; None when it's ready.
    pub fn missing(&self) -> Option<String> {
        const WHERE: &str = "in Settings › AI Profiles";
        let blank = |s: &str| s.trim().is_empty();
        let configure = || Some(format!("Configure an endpoint and model {WHERE}"));
        let Some(kind) = self.provider() else {
            return Some("Choose a profile in Settings › Code Suggestions".to_owned());
        };
        match kind {
            ProviderKind::Local if self.local.model == "custom" => {
                let path = std::path::Path::new(self.local.custom_path.trim());
                (!path.is_file()).then(|| format!("Choose a GGUF file {WHERE}"))
            }
            ProviderKind::Local => match crate::suggestions::catalog::find(&self.local.model) {
                Some(p) if crate::suggestions::catalog::is_installed(p) => None,
                Some(_) => Some(format!("Download the model {WHERE}")),
                None => Some(format!("Choose a model {WHERE}")),
            },
            ProviderKind::Apple => crate::suggestions::apple::status(),
            ProviderKind::Chat if blank(&self.endpoint) || blank(&self.model) => configure(),
            ProviderKind::Chat if !self.endpoint_on_this_mac() && !self.cloud_agreed() => {
                let host = self.sends_to().unwrap_or_else(|| "your endpoint".into());
                Some(format!("Allow your code to go to {host} {WHERE}"))
            }
            ProviderKind::Fim if blank(&self.fim.endpoint) || blank(&self.fim.model) => configure(),
            ProviderKind::Anthropic if blank(&self.anthropic.api_key) => {
                Some(format!("Add your Anthropic API key {WHERE}"))
            }
            ProviderKind::Google if blank(&self.google.api_key) => {
                Some(format!("Add your Google API key {WHERE}"))
            }
            ProviderKind::Google if blank(&self.google.model) => {
                Some(format!("Choose a Google model {WHERE}"))
            }
            _ => None,
        }
    }
    /// The provider and model in use, as suggestions are counted (#35):
    /// "Anthropic · claude-haiku-5-5". None before a provider is chosen.
    pub fn model_label(&self) -> Option<String> {
        let kind = self.provider()?;
        let model = match kind {
            ProviderKind::Local if self.local.model == "custom" => {
                std::path::Path::new(self.local.custom_path.trim())
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            }
            ProviderKind::Local => crate::suggestions::catalog::find(&self.local.model)
                .map_or_else(|| self.local.model.clone(), |p| p.title.to_owned()),
            ProviderKind::Apple => String::new(),
            ProviderKind::Chat => self.model.clone(),
            ProviderKind::Fim => self.fim.model.clone(),
            ProviderKind::Anthropic => crate::suggestions::anthropic::model(&self.anthropic).into(),
            ProviderKind::Google => self.google.model.clone(),
        };
        let provider = kind.title();
        let model = model.trim();
        Some(if model.is_empty() {
            provider.to_owned()
        } else {
            format!("{provider} · {model}")
        })
    }
    /// Where code goes, for a cloud provider: "api.anthropic.com".
    pub fn sends_to(&self) -> Option<String> {
        let host = |url: &str, otherwise: &str| {
            reqwest::Url::parse(url.trim())
                .ok()
                .and_then(|u| {
                    let host = u.host_str()?.to_owned();
                    Some(match u.port() {
                        Some(port) => format!("{host}:{port}"),
                        None => host,
                    })
                })
                .unwrap_or_else(|| otherwise.to_owned())
        };
        match self.provider()? {
            ProviderKind::Chat if self.endpoint_on_this_mac() => None,
            ProviderKind::Chat => Some(host(&self.endpoint, "your endpoint")),
            ProviderKind::Fim => Some(host(&self.fim.endpoint, "your endpoint")),
            ProviderKind::Anthropic => Some(host(&self.anthropic.endpoint, "api.anthropic.com")),
            ProviderKind::Google => Some(host(
                &self.google.endpoint,
                "generativelanguage.googleapis.com",
            )),
            _ => None,
        }
    }
    /// What's needed before the provider's models can be listed: its
    /// endpoint or key. None when it can be asked.
    pub fn missing_to_list(&self) -> Option<&'static str> {
        let blank = |s: &str| s.trim().is_empty();
        let Some(kind) = self.provider() else {
            return Some("provider");
        };
        match kind {
            ProviderKind::Chat if blank(&self.endpoint) => Some("endpoint"),
            ProviderKind::Chat if !self.endpoint_on_this_mac() && !self.cloud_agreed() => {
                Some("consent")
            }
            ProviderKind::Fim if blank(&self.fim.endpoint) => Some("endpoint"),
            ProviderKind::Anthropic if blank(&self.anthropic.api_key) => Some("key"),
            ProviderKind::Google if blank(&self.google.api_key) => Some("key"),
            ProviderKind::Chat
            | ProviderKind::Fim
            | ProviderKind::Anthropic
            | ProviderKind::Google => None,
            _ => Some("provider"),
        }
    }
    /// Code may go to a cloud provider without asking: you agreed, or you
    /// set up a chat endpoint before providers existed.
    /// The OpenAI-compatible endpoint is a server on this Mac (localhost,
    /// 127.0.0.0/8 or ::1), such as Ollama or LM Studio: code stays here.
    pub fn endpoint_on_this_mac(&self) -> bool {
        reqwest::Url::parse(self.endpoint.trim()).is_ok_and(|url| on_this_mac(&url))
    }
    pub fn cloud_agreed(&self) -> bool {
        self.cloud_ok || self.provider.is_none() && !self.endpoint.trim().is_empty()
    }
}
/// The URL is for a server on this Mac: localhost, 127.0.0.0/8 or ::1.
pub fn on_this_mac(url: &reqwest::Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

impl std::fmt::Debug for Suggestions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Suggestions")
            .field("enabled", &self.enabled)
            .field("provider", &self.provider())
            .finish_non_exhaustive()
    }
}

/// The MCP server (#34). The token is kept only here, in your own
/// settings.toml.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mcp {
    pub enabled: bool,
    /// For HTTP, on this computer only.
    pub port: u16,
    /// Made the first time the server is turned on.
    pub token: String,
}
impl Default for Mcp {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 47600,
            token: String::new(),
        }
    }
}
impl std::fmt::Debug for Mcp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mcp")
            .field("enabled", &self.enabled)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// Version control (#15).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Git {
    /// Update Project rebases local commits onto the upstream instead of
    /// merging (off: merge, GoLand's default).
    pub rebase_on_update: bool,
    /// A push the remote rejects for being behind runs Update Project and
    /// pushes once more.
    pub update_on_rejected_push: bool,
}

impl Default for Git {
    fn default() -> Self {
        Self {
            rebase_on_update: false,
            update_on_rejected_push: true,
        }
    }
}

/// The GitHub integration, through the GitHub CLI (`gh`). Off, nothing
/// asks GitHub: no Welcome badges for pull requests and issues, and no Pull
/// Requests panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitHub {
    pub enabled: bool,
    /// Open pull requests and issues next to each project on the Welcome
    /// screen.
    pub welcome_badges: bool,
    /// The Pull Requests tool in an open project's left strip.
    pub panel: bool,
    /// Open pull requests and issues in an open project's status bar (#92).
    pub status_bar: bool,
    /// How often an open Pull Requests panel, and the status bar's
    /// counts, check again.
    pub refresh_minutes: u32,
    /// The merge last chosen in the Merge dialog.
    pub merge_method: MergeMethod,
}

impl Default for GitHub {
    fn default() -> Self {
        Self {
            enabled: true,
            welcome_badges: true,
            panel: true,
            status_bar: true,
            refresh_minutes: 2,
            merge_method: MergeMethod::default(),
        }
    }
}

impl GitHub {
    /// The Welcome screen asks GitHub and shows its badges.
    pub fn badges_on(&self) -> bool {
        self.enabled && self.welcome_badges
    }

    /// An open project has the Pull Requests panel.
    pub fn panel_on(&self) -> bool {
        self.enabled && self.panel
    }

    /// An open project's status bar counts its pull requests and issues.
    pub fn status_bar_on(&self) -> bool {
        self.enabled && self.status_bar
    }
}

/// How a pull request is merged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MergeMethod {
    #[default]
    Squash,
    Merge,
    Rebase,
}

/// What the command palette (#9) remembers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaletteHistory {
    /// Ids of recently run commands, newest first. Unknown ids (commands
    /// renamed or removed) are ignored.
    pub recent: Vec<String>,
}

impl PaletteHistory {
    /// Most remembered.
    const KEEP: usize = 20;

    /// Note that `id` ran: it moves to the front.
    pub fn ran(&mut self, id: &str) {
        self.recent.retain(|r| r != id);
        self.recent.insert(0, id.to_owned());
        self.recent.truncate(Self::KEEP);
    }
}

/// The palette colours. Every other UI shade is derived from these
/// (see `theme::Colours::from_palette`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Palette {
    #[serde(with = "hex")]
    pub text: Color32,
    #[serde(with = "hex")]
    pub background: Color32,
    #[serde(with = "hex")]
    pub deleted: Color32,
    /// Green: Run, added files and success. Named for what it first
    /// coloured; code comments have `code_comments` now.
    #[serde(with = "hex")]
    pub comments: Color32,
    /// Comments in code.
    #[serde(with = "hex")]
    pub code_comments: Color32,
    /// Function and method names in code.
    #[serde(with = "hex")]
    pub functions: Color32,
    /// Attributes: struct fields and keys, HTML attributes.
    #[serde(with = "hex")]
    pub attributes: Color32,
    #[serde(with = "hex")]
    pub variables: Color32,
    #[serde(with = "hex")]
    pub strings: Color32,
    #[serde(with = "hex")]
    pub parameters: Color32,
    /// Numbers in YAML (yellow). Themes saved before it get the default.
    #[serde(with = "hex")]
    pub numbers: Color32,
    #[serde(with = "hex")]
    pub cyan: Color32,
    /// File and folder names in the Project panel. The default matches
    /// the dim text of the editor's start-up hints ("Search Everywhere").
    #[serde(with = "hex")]
    pub project_text: Color32,
    /// The window edge around the panels: title bar, breadcrumbs, the
    /// tool strips and the status bar. The built-in themes use their
    /// background, so the edge and the panels are one surface. Themes
    /// saved before it keep the shade they had, a quarter darker than
    /// `background`.
    #[serde(with = "hex")]
    pub window: Color32,
}

impl Palette {
    /// The window edge themes had before it was a colour of its own.
    pub fn derived_window(background: Color32) -> Color32 {
        crate::theme::mix(background, Color32::BLACK, 0.25)
    }

    /// Default's window edge before it matched the background.
    pub const OLD_DEFAULT_WINDOW: Color32 = Color32::from_rgb(0x22, 0x20, 0x23);

    /// The built-in Light theme: warm off-white panels, Default's dark
    /// grey for text, and the code colours deepened to read on white.
    pub fn light() -> Self {
        let background = Color32::from_rgb(0xFA, 0xF9, 0xF7);
        Self {
            text: Color32::from_rgb(0x2D, 0x2A, 0x2E),
            background,
            deleted: Color32::from_rgb(0xD1, 0x2F, 0x5E),
            comments: Color32::from_rgb(0x3E, 0x8E, 0x2A),
            code_comments: Color32::from_rgb(0x8C, 0x89, 0x8D),
            functions: Color32::from_rgb(0x4A, 0x84, 0x1C),
            attributes: Color32::from_rgb(0x6A, 0x5A, 0xC4),
            variables: Color32::from_rgb(0x78, 0x5A, 0xD4),
            strings: Color32::from_rgb(0xC0, 0x34, 0x9C),
            parameters: Color32::from_rgb(0xCC, 0x62, 0x28),
            numbers: Color32::from_rgb(0xA6, 0x78, 0x00),
            cyan: Color32::from_rgb(0x18, 0x8C, 0xA0),
            project_text: Color32::from_rgb(0x5E, 0x5B, 0x5F),
            window: background,
        }
    }

    /// A light background (text should be dark on it).
    pub fn is_light(&self) -> bool {
        let [r, g, b, _] = self.background.to_array();
        // Rec. 709 luma on sRGB values: good enough to tell light from dark.
        0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32 > 128.0
    }
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            text: Color32::from_rgb(0xFC, 0xFC, 0xFA),
            background: Color32::from_rgb(0x2D, 0x2A, 0x2E),
            deleted: Color32::from_rgb(0xFF, 0x61, 0x88),
            comments: Color32::from_rgb(0xA9, 0xDC, 0x76),
            code_comments: Color32::from_rgb(0x85, 0x83, 0x85),
            functions: Color32::from_rgb(0xBF, 0xDF, 0x90),
            attributes: Color32::from_rgb(0xB8, 0xB0, 0xF2),
            variables: Color32::from_rgb(0xAB, 0x9D, 0xF2),
            strings: Color32::from_rgb(0xFF, 0x66, 0xF0),
            parameters: Color32::from_rgb(0xFC, 0x98, 0x67),
            numbers: Color32::from_rgb(0xFF, 0xD8, 0x66),
            cyan: Color32::from_rgb(0x78, 0xDC, 0xE8),
            project_text: Color32::from_rgb(0x9F, 0x9E, 0x9E),
            // The same as the background: the edge and the panels are
            // one surface, parted by the panels' rounded corners.
            window: Color32::from_rgb(0x2D, 0x2A, 0x2E),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// The chosen theme's name.
    pub theme: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: DEFAULT_THEME.to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Editor {
    pub tab_width: u8,
    pub insert_spaces: bool,
    pub wrap_lines: bool,
    pub nesting_guides: bool,
    /// The open file's path under the title bar (breadcrumbs).
    pub breadcrumbs: bool,
    /// Row height as a multiple of the font's line height.
    pub line_height: f32,
    /// Open files as tabs above the editor, or as a list in the Project
    /// panel with no tabs.
    pub open_files: OpenFiles,
    /// In List mode, show the list (off: no tabs and no list; ⌘E switches).
    pub open_files_list: bool,
}

/// Where the open files are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenFiles {
    #[default]
    Tabs,
    List,
}

impl Editor {
    /// Whether the tab strip is drawn above the editor.
    pub fn tabs(&self) -> bool {
        self.open_files == OpenFiles::Tabs
    }

    /// Whether the open files are listed in the Project panel.
    pub fn list(&self) -> bool {
        self.open_files == OpenFiles::List && self.open_files_list
    }
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            tab_width: 4,
            insert_spaces: false, // gofmt uses tabs
            wrap_lines: false,
            nesting_guides: false,
            breadcrumbs: true,
            line_height: 1.1, // 10% more than the font's own spacing
            open_files: OpenFiles::Tabs,
            open_files_list: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Terminal {
    /// Empty means the login shell from `$SHELL`.
    pub shell: String,
    /// Load our shell integration into zsh, bash and fish, so the shell
    /// reports its folder (new tabs open there) and prompt marks.
    pub shell_integration: bool,
    /// Programs may post desktop notifications (OSC 9 / OSC 777) while
    /// the window is in the background.
    pub notifications: bool,
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            shell: String::new(),
            shell_integration: true,
            notifications: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Languages {
    pub use_gopls: bool,
    /// Empty means find `gopls` on the PATH.
    pub gopls_path: String,
    /// Empty means find `dlv` on the PATH or in ~/go/bin (#30).
    pub dlv_path: String,
    pub htmx_completions: bool,
    pub index_css_classes: bool,
    /// Ask the Go module proxy for newer versions of go.mod's modules (#94).
    pub check_module_updates: bool,
}

impl Default for Languages {
    fn default() -> Self {
        Self {
            use_gopls: true,
            gopls_path: String::new(),
            dlv_path: String::new(),
            htmx_completions: true,
            index_css_classes: true,
            check_module_updates: true,
        }
    }
}

/// Before Ollama and LM Studio became presets of OpenAI-compatible:
/// `provider = "local-server"` with `[suggestions.server]` (kind, address,
/// model) becomes its endpoint (the address, or the server's usual one,
/// plus /v1) and model. The old section is dropped either way.
fn move_local_server(s: &mut toml::Table) {
    let old = s.remove("server");
    if s.get("provider").and_then(toml::Value::as_str) != Some("local-server") {
        return;
    }
    let server: Server = old.and_then(|v| v.try_into().ok()).unwrap_or_default();
    s.insert("provider".into(), "chat".into());
    s.insert("endpoint".into(), format!("{}/v1", server.address()).into());
    s.insert("model".into(), server.model.into());
}

impl Settings {
    /// When `file` last changed, to notice edits made elsewhere.
    pub fn modified(file: &Path) -> Option<std::time::SystemTime> {
        fs::metadata(file).and_then(|m| m.modified()).ok()
    }

    /// Load `file`. A missing or unreadable file gives the defaults.
    pub fn load_from(file: &Path) -> Self {
        let Ok(text) = fs::read_to_string(file) else {
            return Self::default();
        };
        match Self::from_toml(&text) {
            // Problems are said in Activity when a window opens.
            Ok(settings) => {
                keep_pre_profiles_copy(file, &text, &settings);
                settings
            }
            Err(err) => {
                crate::activity::error(
                    crate::activity::Kind::Info,
                    format!(
                        "Ignored {}: it isn't valid TOML (at byte {:?})",
                        file.display(),
                        err.span().map(|s| s.start)
                    ),
                );
                Self::default()
            }
        }
    }

    /// Read a settings file. Themes are forgiving: a bad value in one is
    /// reported in `problems` and replaced by the default, so it never
    /// loses the rest of the file. Files from before themes (#11) keep
    /// their colours and font sizes: they become the Default theme.
    pub fn from_toml(text: &str) -> Result<Self, toml::de::Error> {
        let mut table: toml::Table = toml::from_str(text)?;
        let mut problems = Vec::new();
        let raw_themes = table.remove("themes");
        // Before #11: [appearance.palette], appearance.ui_font_size,
        // editor.font_size and terminal.font_size.
        let mut take = |section: &str, key: &str| {
            table
                .get_mut(section)
                .and_then(|v| v.as_table_mut())
                .and_then(|t| t.remove(key))
        };
        let old_palette = take("appearance", "palette");
        let old_sizes = [
            take("appearance", "ui_font_size"),
            take("editor", "font_size"),
            take("terminal", "font_size"),
        ];

        // Your AI prompts (#29), one at a time: a mistake in one leaves it
        // out, never the whole file.
        let raw_ai = table.remove("ai");
        // Profiles one at a time too: a mistake in one, typed by hand,
        // leaves out that profile, not every key in the file.
        let raw_profiles = table.remove("ai_profiles");
        let had_profiles = raw_profiles.is_some();
        if let Some(toml::Value::Table(s)) = table.get_mut("suggestions") {
            move_local_server(s);
        }

        let mut settings: Self = toml::Value::Table(table).try_into()?;
        if let Some(raw) = raw_ai {
            settings.ai = crate::ai_prompts::Ai::from_toml(raw, &mut problems);
        }
        match raw_profiles {
            Some(toml::Value::Array(list)) => {
                for (n, value) in list.into_iter().enumerate() {
                    match value.try_into::<crate::ai_profiles::Profile>() {
                        Ok(p) => settings.ai_profiles.push(p),
                        Err(e) => problems.push(format!("ai_profiles[{n}] left out: {e}")),
                    }
                }
            }
            Some(_) => problems.push("ai_profiles should be a list of profiles".to_owned()),
            None => {}
        }
        if !had_profiles {
            settings.ai_profiles =
                crate::ai_profiles::migrate(&mut settings.suggestions, &mut settings.ai);
        }
        // Each prompt picks its own profile: a default from before goes onto
        // the prompts that didn't.
        let default = std::mem::take(&mut settings.ai.profile);
        if !default.is_empty() {
            for p in settings
                .ai
                .prompts
                .iter_mut()
                .filter(|p| p.profile.is_empty())
            {
                p.profile = default.clone();
            }
        }
        settings.themes.clear();
        match raw_themes {
            Some(toml::Value::Table(themes)) => {
                for (name, value) in themes {
                    let theme = theme_from(value, &format!("themes.{name}"), &mut problems);
                    settings.themes.insert(name, theme);
                }
            }
            Some(_) => problems.push("themes should be a table of themes".to_owned()),
            None => {
                let mut theme = Theme::default();
                if let Some(palette) = old_palette {
                    theme.palette = lenient(palette, "appearance.palette", &mut problems);
                }
                let [ui, editor, terminal] = old_sizes.map(|v| v.and_then(|v| size(&v)));
                theme.ui_font_size = ui.unwrap_or(theme.ui_font_size);
                theme.editor_font_size = editor.unwrap_or(theme.editor_font_size);
                theme.terminal_font_size = terminal.unwrap_or(theme.terminal_font_size);
                settings.themes.insert(DEFAULT_THEME.to_owned(), theme);
            }
        }
        for (name, theme) in built_in_themes() {
            settings.themes.entry(name).or_insert(theme);
        }
        // Default's edge was darker than its panels; it's their colour
        // now. A Default saved with the old shade moves to the new one.
        if let Some(default) = settings.themes.get_mut(DEFAULT_THEME) {
            let p = &mut default.palette;
            if p.window == Palette::OLD_DEFAULT_WINDOW
                && p.background == Palette::default().background
            {
                p.window = p.background;
            }
        }
        if !settings.themes.contains_key(&settings.appearance.theme) {
            problems.push(format!(
                "no theme called “{}”; using {DEFAULT_THEME}",
                settings.appearance.theme
            ));
            settings.appearance.theme = DEFAULT_THEME.to_owned();
        }
        settings.problems = problems;
        Ok(settings)
    }

    /// The chosen theme.
    pub fn theme(&self) -> &Theme {
        self.themes
            .get(&self.appearance.theme)
            .or_else(|| self.themes.get(DEFAULT_THEME))
            .unwrap_or_else(|| default_theme())
    }

    /// The chosen theme, to change it. Creates it if it's missing.
    pub fn theme_mut(&mut self) -> &mut Theme {
        self.themes
            .entry(self.appearance.theme.clone())
            .or_default()
    }

    /// Copy the chosen theme under a new, unused name and choose the copy.
    pub fn duplicate_theme(&mut self) -> String {
        let base = format!("{} copy", self.appearance.theme);
        let mut name = base.clone();
        let mut n = 2;
        while self.themes.contains_key(&name) {
            name = format!("{base} {n}");
            n += 1;
        }
        let copy = self.theme().clone();
        self.themes.insert(name.clone(), copy);
        self.appearance.theme = name.clone();
        name
    }

    /// Rename the chosen theme. The built-in themes keep their names.
    pub fn rename_theme(&mut self, to: &str) -> Result<(), String> {
        let to = to.trim();
        let from = self.appearance.theme.clone();
        if is_built_in(&from) {
            return Err(format!("{from} can't be renamed; duplicate it"));
        }
        if to.is_empty() {
            return Err("A theme needs a name".to_owned());
        }
        if to == from {
            return Ok(());
        }
        if self.themes.contains_key(to) {
            return Err(format!("There's already a theme called “{to}”"));
        }
        if let Some(theme) = self.themes.remove(&from) {
            self.themes.insert(to.to_owned(), theme);
        }
        self.appearance.theme = to.to_owned();
        Ok(())
    }

    /// Delete the chosen theme (not a built-in one) and go back to Default.
    pub fn delete_theme(&mut self) {
        if !is_built_in(&self.appearance.theme) {
            self.themes.remove(&self.appearance.theme);
            self.appearance.theme = DEFAULT_THEME.to_owned();
        }
    }

    pub fn save_to(&self, file: &Path) {
        if let Some(dir) = file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        match toml::to_string_pretty(self) {
            Ok(text) => {
                if let Err(err) = write_private(file, &text) {
                    crate::activity::error(
                        crate::activity::Kind::Info,
                        format!("Couldn't save {}: {err}", file.display()),
                    );
                }
            }
            Err(err) => crate::activity::error(
                crate::activity::Kind::Info,
                format!("Couldn't save the settings: {err}"),
            ),
        }
    }
}

/// The file holds keys and tokens, so only its owner may read it (even one
/// an earlier version left readable by others). Replaced whole, so a crash
/// part-way can't lose every setting.
/// The first time settings become AI profiles, a copy of the file as it
/// was, beside it: an older ackyDevelop drops profiles when it saves, and
/// the keys would go with them. Private, as it holds keys.
fn keep_pre_profiles_copy(file: &Path, text: &str, settings: &Settings) {
    let had = toml::from_str::<toml::Table>(text).is_ok_and(|t| t.contains_key("ai_profiles"));
    if had || settings.ai_profiles.is_empty() {
        return;
    }
    let copy = file.with_file_name("settings.pre-profiles.toml");
    if !copy.exists() {
        let _ = write_private(&copy, text);
    }
}

fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    crate::safe_write::replace(file, text.as_bytes(), crate::safe_write::Access::Private)
}

fn default_theme() -> &'static Theme {
    static DEFAULT: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
    DEFAULT.get_or_init(Theme::default)
}

/// An old font size: a number, whole or not.
fn size(v: &toml::Value) -> Option<f32> {
    v.as_float()
        .map(|f| f as f32)
        .or_else(|| v.as_integer().map(|i| i as f32))
}

/// One theme from the file, dropping (and reporting) any bad values.
fn theme_from(value: toml::Value, path: &str, problems: &mut Vec<String>) -> Theme {
    let toml::Value::Table(mut table) = value else {
        problems.push(format!("{path} should be a table; using the defaults"));
        return Theme::default();
    };
    let palette = table.remove("palette");
    let had_panel_font = table.contains_key("panel_font");
    let mut theme: Theme = lenient(toml::Value::Table(table), path, problems);
    // Older themes drew panels with the interface font. Start them off
    // with the same family so installing an update doesn't surprise anyone.
    if !had_panel_font {
        theme.panel_font = theme.ui_font.clone();
    }
    if !(10.0..=20.0).contains(&theme.panel_font_size) {
        problems.push(format!(
            "{path}.panel_font_size must be between 10 and 20; using the default"
        ));
        theme.panel_font_size = Theme::default().panel_font_size;
    }
    if let Some(palette) = palette {
        let had_window = palette.get("window").is_some();
        theme.palette = lenient(palette, &format!("{path}.palette"), problems);
        if !had_window {
            theme.palette.window = Palette::derived_window(theme.palette.background);
        }
    }
    theme
}

/// Read `value` as a `T`, keeping every key that reads and reporting the
/// rest, which keep their defaults.
fn lenient<T>(value: toml::Value, path: &str, problems: &mut Vec<String>) -> T
where
    T: serde::de::DeserializeOwned + Default,
{
    if let Ok(t) = value.clone().try_into() {
        return t;
    }
    let toml::Value::Table(table) = value else {
        problems.push(format!("{path} should be a table; using the defaults"));
        return T::default();
    };
    let mut good = toml::Table::new();
    for (key, v) in table {
        let one = toml::Table::from_iter([(key.clone(), v)]);
        match toml::Value::Table(one.clone()).try_into::<T>() {
            Ok(_) => good.extend(one),
            Err(e) => problems.push(format!(
                "{path}.{key}: {}; using the default",
                e.message().trim()
            )),
        }
    }
    toml::Value::Table(good).try_into().unwrap_or_default()
}

/// Colours as `"#RRGGBB"` strings in the file.
pub(crate) use hex::parse as parse_colour;

mod hex {
    use egui::Color32;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(c: &Color32, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b()))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Color32, D::Error> {
        let text = String::deserialize(d)?;
        parse(&text).ok_or_else(|| D::Error::custom(format!("not a #RRGGBB colour: {text}")))
    }

    pub fn parse(text: &str) -> Option<Color32> {
        let digits = text.trim().trim_start_matches('#');
        if digits.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(digits, 16).ok()?;
        Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
}

#[cfg(test)]
mod tests {

    /// #39: settings are replaced whole (a crash part-way can't lose every
    /// key), stay owner-only, and a settings.toml kept in a dotfiles repo
    /// and linked in stays a link.
    #[test]
    fn saving_settings_replaces_the_file_whole_and_keeps_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("dotfiles-settings.toml");
        let link = dir.path().join("settings.toml");
        fs::write(&real, "# old\n").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mut reader = fs::File::open(&real).unwrap();

        let mut settings = Settings::default();
        settings.editor.tab_width = 7;
        settings.save_to(&link);

        let mut seen = String::new();
        std::io::Read::read_to_string(&mut reader, &mut seen).unwrap();
        assert_eq!(seen, "# old\n");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(Settings::load_from(&link).editor.tab_width, 7);
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn a_broken_settings_file_is_said_in_activity() {
        let dir = std::env::temp_dir().join(format!("acky-broken-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings-broken-zq.toml");
        fs::write(&file, "[editor\ntab_width = 4\n").unwrap();
        assert_eq!(Settings::load_from(&file), Settings::default());
        assert!(crate::activity::newest_first().iter().any(|e| {
            e.tone == crate::activity::Tone::Error
                && e.text.contains("settings-broken-zq.toml")
                && e.text.contains("isn't valid TOML")
        }));
        let _ = fs::remove_dir_all(&dir);
    }

    use super::*;

    #[test]
    fn what_each_provider_still_needs() {
        let mut s = Suggestions {
            enabled: true,
            ..Default::default()
        };
        s.choose(ProviderKind::Local);
        let gguf = tempfile::NamedTempFile::new().unwrap();
        s.local.model = "custom".into();
        s.local.custom_path = gguf.path().display().to_string();
        assert_eq!(s.missing(), None, "a file of your own");
        s.local.custom_path = "/nowhere/model.gguf".into();
        assert_eq!(
            s.missing().as_deref(),
            Some("Choose a GGUF file in Settings › AI Profiles")
        );
        let configure =
            Some("Configure an endpoint and model in Settings › AI Profiles".to_owned());
        s.choose(ProviderKind::Chat);
        assert_eq!(s.missing(), configure);
        s.choose(ProviderKind::Fim);
        assert_eq!(s.missing(), configure);
        s.choose(ProviderKind::Anthropic);
        assert_eq!(
            s.missing().as_deref(),
            Some("Add your Anthropic API key in Settings › AI Profiles")
        );
        s.anthropic.api_key = "k".into();
        assert_eq!(s.missing(), None, "a default model");
        s.choose(ProviderKind::Google);
        s.google.api_key = "k".into();
        assert_eq!(
            s.missing().as_deref(),
            Some("Choose a Google model in Settings › AI Profiles")
        );
        s.choose(ProviderKind::Chat);
        s.endpoint = "http://localhost:11434/v1".into();
        assert_eq!(s.missing(), configure, "a server on this Mac, no model yet");
        s.model = "qwen2.5-coder:1.5b".into();
        assert_eq!(s.missing(), None, "on this Mac: nothing to agree to");
        s.endpoint = "https://api.x.ai/v1".into();
        s.cloud_ok = false;
        assert_eq!(
            s.missing().as_deref(),
            Some("Allow your code to go to api.x.ai in Settings › AI Profiles")
        );
        s.cloud_ok = true;
        assert_eq!(s.missing(), None);
        s.choose(ProviderKind::Apple);
        let fix = "Run `fm license` in Terminal to agree to Apple's terms";
        crate::suggestions::apple::pretend(Some(Some(fix.into())));
        assert_eq!(s.missing().as_deref(), Some(fix));
        crate::suggestions::apple::pretend(Some(None));
        assert_eq!(s.missing(), None);
        crate::suggestions::apple::pretend(None);
    }

    #[test]
    fn github_defaults() {
        let g = GitHub::default();
        assert!(g.enabled && g.welcome_badges && g.panel);
        assert_eq!(g.refresh_minutes, 2);
        assert_eq!(g.merge_method, MergeMethod::Squash);
        assert!(g.badges_on() && g.panel_on());
        let s: Settings = toml::from_str("[github]\nenabled = false\n").unwrap();
        assert!(!s.github.badges_on());
        assert!(!s.github.panel_on());
        assert!(s.github.welcome_badges, "kept for when it's back on");
    }

    #[test]
    fn git_settings_default_to_updating_on_rejection() {
        assert!(Git::default().update_on_rejected_push);
        let s: Settings = toml::from_str("[git]\nrebase_on_update = true\n").unwrap();
        assert!(s.git.rebase_on_update);
        assert!(s.git.update_on_rejected_push);
    }

    #[test]
    fn old_settings_with_an_endpoint_stay_on_chat() {
        // Before providers: only an endpoint. It becomes a profile, still
        // allowed to have code sent to it, and stays so once saved.
        let s = Settings::from_toml(
            "[suggestions]\nenabled = true\nendpoint = \"https://api.x.ai/v1\"\nmodel = \"grok\"\n",
        )
        .unwrap();
        assert_eq!(s.suggestions_config().provider(), Some(ProviderKind::Chat));
        assert_eq!(s.suggestions_config().missing(), None);
        let back = Settings::from_toml(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.suggestions_config().endpoint, "https://api.x.ai/v1");
        assert_eq!(
            back.suggestions_config().provider(),
            Some(ProviderKind::Chat)
        );
        assert_eq!(back.suggestions_config().missing(), None);
    }

    #[test]
    fn new_settings_choose_nothing() {
        // Off, no provider and no model: you set it all up yourself.
        let s = Suggestions::default();
        assert!(!s.enabled);
        assert_eq!(s.provider(), None);
        assert_eq!(s.local.model, "");
        assert_eq!(
            s.missing().as_deref(),
            Some("Choose a profile in Settings › Code Suggestions")
        );
        let s: Settings = toml::from_str("[suggestions]\nenabled = true\n").unwrap();
        assert_eq!(s.suggestions.provider(), None);
        // On this Mac, chosen, still needs a model chosen.
        let mut s = Suggestions::default();
        s.choose(ProviderKind::Local);
        assert_eq!(
            s.missing().as_deref(),
            Some("Choose a model in Settings › AI Profiles")
        );
    }

    #[test]
    fn the_first_provider_chosen_brings_its_delay() {
        let mut s = Suggestions::default();
        s.choose(ProviderKind::Anthropic);
        assert_eq!(s.delay_ms, ProviderKind::Anthropic.default_delay());
        // A delay you set before choosing is kept.
        let mut s = Suggestions {
            delay_ms: 900,
            ..Default::default()
        };
        s.choose(ProviderKind::Local);
        assert_eq!(s.delay_ms, 900);
    }

    #[test]
    fn choosing_a_provider_moves_a_default_delay_only() {
        // As settings from before providers were saved.
        let mut s = Suggestions {
            endpoint: "https://api.x.ai/v1".into(),
            delay_ms: 650,
            ..Default::default()
        };
        s.choose(ProviderKind::Local);
        assert_eq!((s.provider(), s.delay_ms), (Some(ProviderKind::Local), 200));
        s.choose(ProviderKind::Anthropic);
        assert_eq!(s.delay_ms, 650);
        s.delay_ms = 900;
        s.choose(ProviderKind::Local);
        assert_eq!(s.delay_ms, 900);
    }

    #[test]
    fn provider_names_on_disk() {
        for (name, kind) in [
            ("local", ProviderKind::Local),
            ("apple", ProviderKind::Apple),
            ("local-server", ProviderKind::Chat),
            ("chat", ProviderKind::Chat),
            ("fim", ProviderKind::Fim),
            ("anthropic", ProviderKind::Anthropic),
            ("google", ProviderKind::Google),
        ] {
            let s =
                Settings::from_toml(&format!("[suggestions]\nprovider = \"{name}\"\n")).unwrap();
            assert_eq!(s.suggestions.provider(), Some(kind), "{name}");
        }
        let s: Settings = toml::from_str("[suggestions.anthropic]\napi_key = \"k\"\n").unwrap();
        assert_eq!(s.suggestions.anthropic.api_key, "k");
    }

    #[test]
    fn ollama_and_lm_studio_settings_become_openai_compatible() {
        let load = |text: &str| Settings::from_toml(text).unwrap().suggestions;
        let s = load(
            "[suggestions]\nprovider = \"local-server\"\n\
             [suggestions.server]\nkind = \"lm-studio\"\nmodel = \"qwen\"\n",
        );
        assert_eq!(s.provider(), Some(ProviderKind::Chat));
        assert_eq!(
            (s.endpoint.as_str(), s.model.as_str()),
            ("http://localhost:1234/v1", "qwen")
        );
        // Ollama, its usual address, or one of your own.
        let s = load(
            "[suggestions]\nprovider = \"local-server\"\n[suggestions.server]\nmodel = \"m\"\n",
        );
        assert_eq!(s.endpoint, "http://localhost:11434/v1");
        let s = load(
            "[suggestions]\nprovider = \"local-server\"\n\
             [suggestions.server]\naddress = \"http://127.0.0.1:9999/\"\n",
        );
        assert_eq!(s.endpoint, "http://127.0.0.1:9999/v1");
        // A chat setup of your own is left alone, and the old section isn't written.
        let s = load(
            "[suggestions]\nprovider = \"chat\"\nendpoint = \"https://api.x.ai/v1\"\nmodel = \"grok\"\n\
             [suggestions.server]\nmodel = \"m\"\n",
        );
        assert_eq!(
            (s.endpoint.as_str(), s.model.as_str()),
            ("https://api.x.ai/v1", "grok")
        );
        let saved = toml::to_string(&Settings {
            suggestions: s,
            ..Default::default()
        })
        .unwrap();
        assert!(!saved.contains("suggestions.server"), "{saved}");
    }

    #[test]
    fn an_endpoint_on_this_mac_sends_code_nowhere() {
        let on_mac = |endpoint: &str| {
            Suggestions {
                endpoint: endpoint.into(),
                ..Default::default()
            }
            .endpoint_on_this_mac()
        };
        for here in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:1234/v1",
            "http://[::1]:8080/v1",
        ] {
            assert!(on_mac(here), "{here}");
        }
        for away in [
            "https://api.x.ai/v1",
            "http://192.168.1.5:11434/v1",
            "http://localhost.example.com/v1",
            "",
        ] {
            assert!(!on_mac(away), "{away}");
        }
        let mut s = Suggestions::default();
        s.choose(ProviderKind::Chat);
        s.endpoint = "http://localhost:1234/v1".into();
        assert_eq!(s.sends_to(), None);
        s.endpoint = "https://api.x.ai/v1".into();
        assert_eq!(s.sends_to().as_deref(), Some("api.x.ai"));
    }

    #[test]
    fn debug_never_shows_keys() {
        let mut s = Suggestions {
            api_key: "key-chat".into(),
            ..Default::default()
        };
        s.fim.api_key = "key-fim".into();
        s.anthropic.api_key = "key-anthropic".into();
        s.google.api_key = "key-google".into();
        let shown = format!("{s:?}");
        assert!(!shown.contains("key-"), "{shown}");
    }

    #[test]
    fn old_settings_become_profiles() {
        let s = Settings::from_toml(
            "[suggestions]\nenabled = true\nprovider = \"local\"\nendpoint = \"https://api.x.ai/v1\"\napi_key = \"k\"\nmodel = \"grok-4.7\"\ncloud_ok = true\n[suggestions.local]\nmodel = \"qwen2.5-coder-0.5b\"\n",
        )
        .unwrap();
        let ids: Vec<_> = s.ai_profiles.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["qwen2-5-coder-0-5b", "grok"]);
        let grok = &s.ai_profiles[1];
        assert_eq!(grok.name, "Grok");
        assert_eq!(grok.kind, ProviderKind::Chat);
        assert_eq!(grok.api_key, "k");
        assert_eq!(grok.model, "grok-4.7");
        assert!(grok.cloud_ok);
        assert_eq!(s.ai_profiles[0].name, "Qwen2.5-Coder 0.5B");
        assert!(
            !s.ai_profiles[0].cloud_ok,
            "consent was for the cloud, not this Mac"
        );
        assert_eq!(s.suggestions.profile, "qwen2-5-coder-0-5b");
        assert!(
            s.ai.prompts.iter().all(|p| p.profile == "grok"),
            "prompts run on the chat provider"
        );
        let config = s.suggestions_config();
        assert_eq!(config.provider(), Some(ProviderKind::Local));
        assert!(config.enabled);
    }

    #[test]
    fn a_profile_with_a_mistake_leaves_the_rest_of_the_file() {
        let s = Settings::from_toml(
            "[[ai_profiles]]\nid = \"bad\"\nkind = \"ollama\"\n[[ai_profiles]]\nid = \"good\"\nname = \"Good\"\nkind = \"apple\"\n[editor]\ntab_width = 8\n",
        )
        .unwrap();
        let ids: Vec<_> = s.ai_profiles.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["good"]);
        assert_eq!(s.editor.tab_width, 8, "the rest is kept");
        assert!(
            s.problems.iter().any(|p| p.contains("ai_profiles")),
            "{:?}",
            s.problems
        );
    }

    #[test]
    fn migrating_keeps_a_copy_of_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.toml");
        let old = "[suggestions]\nendpoint = \"https://api.x.ai/v1\"\napi_key = \"k\"\n";
        std::fs::write(&file, old).unwrap();
        let s = Settings::load_from(&file);
        assert_eq!(s.ai_profiles.len(), 1);
        let copy = dir.path().join("settings.pre-profiles.toml");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), old);
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "only you can read it: it holds keys");
        // Already migrated: no new copy.
        std::fs::remove_file(&copy).unwrap();
        std::fs::write(&file, "ai_profiles = []\n").unwrap();
        Settings::load_from(&file);
        assert!(!copy.exists());
    }

    #[test]
    fn a_default_profile_moves_onto_the_prompts() {
        let s = Settings::from_toml(
            "ai_profiles = []\n[ai]\nprofile = \"grok\"\n[[ai.prompts]]\ntitle = \"Mine\"\nprompt = \"x\"\nprofile = \"claude\"\n[[ai.prompts]]\ntitle = \"Plain\"\nprompt = \"y\"\n",
        )
        .unwrap();
        let picked: Vec<_> =
            s.ai.prompts
                .iter()
                .map(|p| (p.title.as_str(), p.profile.as_str()))
                .collect();
        assert_eq!(picked, [("Mine", "claude"), ("Plain", "grok")]);
        assert_eq!(s.ai.profile, "", "no default any more");
    }

    #[test]
    fn migrates_only_once() {
        let s = Settings::from_toml(
            "[[ai_profiles]]\nid = \"mine\"\nname = \"Mine\"\nkind = \"apple\"\n[suggestions]\nendpoint = \"https://api.x.ai/v1\"\n",
        )
        .unwrap();
        assert_eq!(s.ai_profiles.len(), 1);
        assert_eq!(s.ai_profiles[0].id, "mine");
        let none = Settings::from_toml(
            "ai_profiles = []\n[suggestions]\nendpoint = \"https://api.x.ai/v1\"\n",
        )
        .unwrap();
        assert!(none.ai_profiles.is_empty());
    }

    #[test]
    fn saved_settings_have_no_old_fields() {
        let s = Settings::from_toml(
            "[suggestions]\nprovider = \"anthropic\"\ncloud_ok = true\n[suggestions.anthropic]\napi_key = \"secret\"\n",
        )
        .unwrap();
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(text.contains("[[ai_profiles]]"), "{text}");
        assert_eq!(text.matches("secret").count(), 1, "{text}");
        assert!(!text.contains("[suggestions.anthropic]"), "{text}");
        assert!(!text.contains("cloud_ok = true\n[suggestions"), "{text}");
        let again = Settings::from_toml(&text).unwrap();
        assert_eq!(again.ai_profiles, s.ai_profiles);
        assert_eq!(again.suggestions.profile, "anthropic");
        assert!(
            again.ai.prompts.iter().all(|p| p.profile == "anthropic"),
            "the prompts kept it"
        );
    }

    #[test]
    fn nothing_set_up_makes_no_profiles() {
        let s = Settings::from_toml("").unwrap();
        assert!(s.ai_profiles.is_empty());
        assert!(s.suggestions.profile.is_empty());
        assert!(s.ai.profile.is_empty());
    }

    #[test]
    fn a_server_on_this_mac_is_named_for_it() {
        let s = Settings::from_toml(
            "[suggestions]\nprovider = \"chat\"\nendpoint = \"http://localhost:11434/v1\"\nmodel = \"qwen\"\n",
        )
        .unwrap();
        assert_eq!(s.ai_profiles[0].name, "Ollama");
        assert_eq!(s.suggestions.profile, "ollama");
    }

    #[test]
    fn round_trips_through_toml() {
        let mut s = Settings::default();
        s.theme_mut().palette.strings = Color32::from_rgb(0xFF, 0xD8, 0x66);
        s.editor.tab_width = 2;
        s.duplicate_theme();
        s.theme_mut().editor_font = "Menlo".into();
        s.theme_mut().panel_font_size = 16.0;
        s.theme_mut().panel_font = "Menlo".into();
        s.theme_mut().item_spacing = [8.0, 6.0];
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(text.contains("strings = \"#FFD866\""), "{text}");
        assert!(text.contains("[themes.\"Default copy\"]"), "{text}");
        assert_eq!(Settings::from_toml(&text).unwrap(), s);
    }

    #[test]
    fn the_window_edge_is_its_own_colour_and_old_themes_keep_theirs() {
        // The built-in themes' edge is their background.
        let p = Palette::default();
        assert_eq!(p.window, p.background);
        assert_eq!(Palette::light().window, Palette::light().background);
        // An old theme with its own background keeps its darker edge.
        let old = Settings::from_toml(
            "[appearance]\ntheme = \"Night\"\n[themes.Night.palette]\nbackground = \"#1E2A38\"\n",
        )
        .unwrap();
        let night = old.theme().palette;
        assert_eq!(night.window, Palette::derived_window(night.background));
        // A saved edge is kept.
        let mine = Settings::from_toml(
            "[appearance]\ntheme = \"Night\"\n[themes.Night.palette]\nbackground = \"#1E2A38\"\nwindow = \"#101010\"\n",
        )
        .unwrap();
        assert_eq!(
            mine.theme().palette.window,
            Color32::from_rgb(0x10, 0x10, 0x10)
        );
    }

    #[test]
    fn a_default_saved_with_the_old_edge_moves_to_the_new_one() {
        let old = Settings::from_toml(
            "[themes.Default.palette]\nbackground = \"#2D2A2E\"\nwindow = \"#222023\"\n",
        )
        .unwrap();
        assert_eq!(
            old.themes[DEFAULT_THEME].palette.window,
            Palette::default().background
        );
        // Another theme with the old shade chose it, so it stays.
        let copy = Settings::from_toml(
            "[themes.Mine.palette]\nbackground = \"#2D2A2E\"\nwindow = \"#222023\"\n",
        )
        .unwrap();
        assert_eq!(
            copy.themes["Mine"].palette.window,
            Palette::OLD_DEFAULT_WINDOW
        );
    }

    #[test]
    fn light_is_built_in_and_kept() {
        let mut s = Settings::default();
        assert_eq!(s.themes[LIGHT_THEME], Theme::light());
        assert!(Palette::light().is_light());
        assert!(!Palette::default().is_light());
        // A file from before Light gains it, but doesn't choose it.
        let old = Settings::from_toml("[themes.Default]\nui_font_size = 14.0\n").unwrap();
        assert!(old.themes.contains_key(LIGHT_THEME));
        assert_eq!(old.appearance.theme, DEFAULT_THEME);
        // It can't be renamed or deleted.
        s.appearance.theme = LIGHT_THEME.into();
        assert!(s.rename_theme("Day").is_err());
        s.delete_theme();
        assert!(s.themes.contains_key(LIGHT_THEME));
        assert_eq!(Theme::built_in_palette(LIGHT_THEME), Palette::light());
        assert_eq!(Theme::built_in_palette("Mine"), Palette::default());
    }

    #[test]
    fn panel_font_size_defaults_for_old_themes_and_validates_edited_values() {
        let old = Settings::from_toml(
            "[themes.Default]\nui_font = \"Menlo\"\nui_font_size = 18.0\neditor_font_size = 22.0\n",
        )
        .unwrap();
        assert_eq!(old.theme().panel_font_size, 13.0);
        assert_eq!(old.theme().panel_font, "Menlo");
        let invalid = Settings::from_toml("[themes.Default]\npanel_font_size = 100.0\n").unwrap();
        assert_eq!(invalid.theme().panel_font_size, 13.0);
        assert!(
            invalid
                .problems
                .iter()
                .any(|p| p.contains("panel_font_size"))
        );
    }

    #[test]
    fn old_files_with_removed_settings_still_load() {
        // `editor.new_editor` existed until the custom editor became the
        // only editor (#2 phase 6); existing settings files still have it.
        let s = Settings::from_toml("[editor]\nfont_size = 16.0\nnew_editor = true\n").unwrap();
        assert_eq!(s.theme().editor_font_size, 16.0);
    }

    #[test]
    fn settings_from_before_themes_become_the_default_theme() {
        let s = Settings::from_toml(
            "[appearance]\nui_font_size = 15\n\n[appearance.palette]\nbackground = \"#102030\"\n\n\
             [editor]\nfont_size = 14.0\ntab_width = 2\n\n[terminal]\nfont_size = 12.0\n",
        )
        .unwrap();
        assert!(s.problems.is_empty(), "{:?}", s.problems);
        assert_eq!(s.appearance.theme, DEFAULT_THEME);
        let t = s.theme();
        assert_eq!(t.palette.background, Color32::from_rgb(0x10, 0x20, 0x30));
        assert_eq!(t.palette.text, Palette::default().text);
        assert_eq!(
            (t.ui_font_size, t.editor_font_size, t.terminal_font_size),
            (15.0, 14.0, 12.0)
        );
        assert_eq!(s.editor.tab_width, 2);
        // Saved again, the old keys are gone and it reads back the same.
        let text = toml::to_string_pretty(&s).unwrap();
        assert!(!text.contains("[appearance.palette]"), "{text}");
        assert_eq!(Settings::from_toml(&text).unwrap(), s);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let s = Settings::from_toml("[editor]\ntab_width = 8\n").unwrap();
        assert_eq!(s.editor.tab_width, 8);
        assert_eq!(
            s,
            Settings {
                editor: Editor {
                    tab_width: 8,
                    ..Editor::default()
                },
                ..Settings::default()
            }
        );
        // A theme with only a name and one colour gets every other default.
        let s = Settings::from_toml(
            "[appearance]\ntheme = \"Mine\"\n[themes.Mine.palette]\ncyan = \"#00FFFF\"\n",
        )
        .unwrap();
        assert_eq!(s.theme().palette.cyan, Color32::from_rgb(0, 255, 255));
        assert_eq!(s.theme().editor_font_size, 13.0);
        assert!(s.themes.contains_key(DEFAULT_THEME));
    }

    #[test]
    fn a_bad_theme_falls_back_and_keeps_the_other_settings() {
        let s = Settings::from_toml(
            "[appearance]\ntheme = \"Mine\"\n[editor]\ntab_width = 2\n\
             [themes.Mine]\nui_font_size = \"big\"\neditor_font_size = 15.0\n\
             [themes.Mine.palette]\ntext = \"red\"\ncyan = \"#00FFFF\"\n",
        )
        .unwrap();
        assert_eq!(s.editor.tab_width, 2);
        assert_eq!(s.appearance.theme, "Mine");
        let t = s.theme();
        assert_eq!(
            t.palette.text,
            Palette::default().text,
            "bad colour → default"
        );
        assert_eq!(t.palette.cyan, Color32::from_rgb(0, 255, 255));
        assert_eq!((t.ui_font_size, t.editor_font_size), (13.0, 15.0));
        assert_eq!(s.problems.len(), 2, "{:?}", s.problems);
        assert!(
            s.problems
                .iter()
                .any(|p| p.contains("themes.Mine.palette.text"))
        );
        assert!(
            s.problems
                .iter()
                .any(|p| p.contains("themes.Mine.ui_font_size"))
        );

        // A missing theme falls back to Default.
        let s = Settings::from_toml("[appearance]\ntheme = \"Gone\"\n").unwrap();
        assert_eq!(s.appearance.theme, DEFAULT_THEME);
        assert_eq!(s.problems.len(), 1);
        assert_eq!(
            hex::parse("#78dce8"),
            Some(Color32::from_rgb(0x78, 0xDC, 0xE8))
        );
    }

    #[test]
    fn the_documented_theme_example_loads_cleanly() {
        let doc = include_str!("../docs/themes.md");
        let start = doc.find("```toml\n").expect("a TOML example") + 8;
        let end = start + doc[start..].find("```").unwrap();
        let s = Settings::from_toml(&doc[start..end]).unwrap();
        assert!(s.problems.is_empty(), "{:?}", s.problems);
        assert_eq!(s.appearance.theme, "Night");
        let t = s.theme();
        assert_eq!(t.editor_font, "Menlo");
        assert_eq!(t.palette.background, Color32::from_rgb(0x1E, 0x2A, 0x38));
        assert_eq!(t.palette.cyan, Palette::default().cyan);
    }

    #[test]
    fn duplicating_renaming_and_deleting_themes() {
        let mut s = Settings::default();
        assert_eq!(s.duplicate_theme(), "Default copy");
        s.theme_mut().palette.background = Color32::from_rgb(1, 2, 3);
        assert_eq!(
            s.themes[DEFAULT_THEME],
            Theme::default(),
            "original unchanged"
        );
        s.appearance.theme = DEFAULT_THEME.into();
        assert_eq!(s.duplicate_theme(), "Default copy 2");
        assert!(s.rename_theme("Default copy").is_err(), "name taken");
        s.rename_theme("Night").unwrap();
        assert!(s.themes.contains_key("Night") && !s.themes.contains_key("Default copy 2"));
        s.delete_theme();
        assert_eq!(s.appearance.theme, DEFAULT_THEME);
        assert!(!s.themes.contains_key("Night"));
        assert!(s.rename_theme("X").is_err(), "Default keeps its name");
        s.delete_theme();
        assert!(
            s.themes.contains_key(DEFAULT_THEME),
            "Default can't be deleted"
        );
    }

    #[test]
    fn acceptance_adds_up_rounds_and_resets() {
        let mut all = SuggestionAcceptance::default();
        let one = |shown, accepted, dismissed| Acceptance {
            shown,
            accepted,
            dismissed,
        };
        all.add([("A · m".to_owned(), one(3, 1, 2))].into());
        all.add(
            [
                ("A · m".to_owned(), one(3, 1, 1)),
                ("B".to_owned(), one(1, 0, 0)),
            ]
            .into(),
        );
        assert_eq!(all.models["A · m"], one(6, 2, 3));
        assert_eq!(all.models["A · m"].rate(), Some(33));
        assert_eq!(one(3, 2, 0).rate(), Some(67), "rounded");
        assert_eq!(Acceptance::default().rate(), None);

        let settings = Settings {
            suggestion_acceptance: all.clone(),
            ..Settings::default()
        };
        let back = Settings::from_toml(&toml::to_string_pretty(&settings).unwrap()).unwrap();
        assert_eq!(back.suggestion_acceptance, all, "kept in settings.toml");

        all.reset();
        assert!(all.models.is_empty() && all.since > 0);
    }

    #[test]
    fn model_labels_name_the_provider_and_model() {
        let mut s = Suggestions::default();
        assert_eq!(s.model_label(), None, "nothing chosen");
        s.provider = Some(ProviderKind::Anthropic);
        assert_eq!(
            s.model_label().as_deref(),
            Some("Anthropic · claude-haiku-5-5"),
            "Anthropic's default model when none is set"
        );
        s.provider = Some(ProviderKind::Chat);
        s.model = " qwen ".into();
        assert_eq!(s.model_label().as_deref(), Some("OpenAI-compatible · qwen"));
        s.provider = Some(ProviderKind::Apple);
        assert_eq!(s.model_label().as_deref(), Some("Apple Intelligence"));
        s.provider = Some(ProviderKind::Local);
        s.local.model = "custom".into();
        s.local.custom_path = "/models/mine.gguf".into();
        assert_eq!(s.model_label().as_deref(), Some("On this Mac · mine.gguf"));
    }
}
