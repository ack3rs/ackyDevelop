//! One way in for every place suggestions come from (#14). `refuse` has
//! already run by the time a request gets here.
use super::{Request, SYSTEM_PROMPT, anthropic, chat, clean, fim, google, server, user_json};
use crate::settings::{Local, ProviderKind, Remote, Server, Suggestions};
use serde_json::Value;

const NO_PROVIDER: &str = "Choose a profile in Settings › Code Suggestions";

/// The chosen provider, with its own settings.
pub enum Provider {
    Chat(Remote),
    Fim(Remote),
    Anthropic(Remote),
    Google(Remote),
    Server(Server),
    Local(Local),
    Apple,
    /// No provider chosen yet: every request says so.
    Unset,
    /// OpenAI-compatible at an endpoint off this Mac you haven't allowed
    /// code to go to: every request says how to allow it.
    NotAllowed(String),
}

impl Provider {
    pub fn from_settings(s: &Suggestions) -> Self {
        let Some(kind) = s.provider() else {
            return Self::Unset;
        };
        match kind {
            ProviderKind::Chat if s.endpoint_on_this_mac() => {
                Self::Server(Server::on_this_mac(&s.endpoint, &s.model, &s.api_key))
            }
            ProviderKind::Chat if !s.cloud_agreed() => Self::NotAllowed(format!(
                "Allow your code to go to {} in Settings › AI Profiles",
                s.sends_to().unwrap_or_else(|| "your endpoint".into())
            )),
            ProviderKind::Chat => Self::Chat(Remote {
                endpoint: s.endpoint.clone(),
                api_key: s.api_key.clone(),
                model: s.model.clone(),
                template: String::new(),
            }),
            ProviderKind::Fim => Self::Fim(s.fim.clone()),
            ProviderKind::Anthropic => Self::Anthropic(s.anthropic.clone()),
            ProviderKind::Google => Self::Google(s.google.clone()),
            ProviderKind::Local => Self::Local(s.local.clone()),
            ProviderKind::Apple => Self::Apple,
        }
    }

    /// Code sent to it stays on this Mac, so nothing needs hiding (#37).
    pub fn on_this_mac(&self) -> bool {
        matches!(self, Self::Local(_) | Self::Apple | Self::Server(_))
    }

    pub fn kind(&self) -> Option<ProviderKind> {
        Some(match self {
            Self::Chat(_) => ProviderKind::Chat,
            Self::Fim(_) => ProviderKind::Fim,
            Self::Anthropic(_) => ProviderKind::Anthropic,
            Self::Google(_) => ProviderKind::Google,
            Self::Server(_) | Self::NotAllowed(_) => ProviderKind::Chat,
            Self::Local(_) => ProviderKind::Local,
            Self::Apple => ProviderKind::Apple,
            Self::Unset => return None,
        })
    }

    fn not_ready(&self) -> String {
        if let Self::NotAllowed(why) = self {
            return why.clone();
        }
        match self.kind() {
            Some(kind) => format!("{} isn't available yet", kind.title()),
            None => NO_PROVIDER.to_owned(),
        }
    }

    /// One suggestion: the text to insert at the caret, on one line.
    pub async fn complete(&self, client: &reqwest::Client, r: &Request) -> Result<String, String> {
        let text = match self {
            Self::Chat(remote) => {
                chat::chat(client, remote, SYSTEM_PROMPT, &user_json(r), 64 * 1024).await?
            }
            Self::Server(s) => server::complete(client, s, r).await?,
            Self::Fim(remote) => {
                fim::complete(
                    client,
                    fim::endpoint(&remote.endpoint)?,
                    &remote.api_key,
                    &remote.model,
                    fim::template(remote),
                    r,
                )
                .await?
            }
            Self::Anthropic(remote) => {
                anthropic::chat(client, remote, SYSTEM_PROMPT, &user_json(r), 256, 64 * 1024)
                    .await?
            }
            Self::Google(remote) => {
                google::chat(client, remote, SYSTEM_PROMPT, &user_json(r), 256, 64 * 1024).await?
            }
            Self::Local(local) => super::local::engine()
                .complete(local_job(local, r)?)
                .await
                .map_err(|_| "The local model stopped".to_owned())??,
            Self::Apple => super::apple::complete(client, r).await?,
            Self::Unset | Self::NotAllowed(_) => return Err(self.not_ready()),
        };
        Ok(clean(&text))
    }

    /// A longer answer for AI Prompts, which need a model that chats.
    pub async fn chat(
        &self,
        client: &reqwest::Client,
        system: &str,
        user: &Value,
        limit: usize,
    ) -> Result<String, String> {
        match self.kind() {
            None => return Err(self.not_ready()),
            Some(ProviderKind::Local) => {
                if let Self::Local(local) = self
                    && !crate::ai_profiles::local_can_chat(local)
                {
                    return Err(
                        "This model only completes code: choose one that follows prompts".into(),
                    );
                }
            }
            Some(kind) if !kind.can_chat() => {
                return Err(format!(
                    "{} only completes code: choose a profile that follows prompts",
                    kind.title()
                ));
            }
            Some(_) => {}
        }
        match self {
            Self::Chat(remote) => chat::chat(client, remote, system, user, limit).await,
            Self::Server(s) => {
                chat::chat(client, &server::chat_remote(s), system, user, limit).await
            }
            Self::Anthropic(remote) => {
                anthropic::chat(client, remote, system, user, 8192, limit).await
            }
            Self::Google(remote) => google::chat(client, remote, system, user, 8192, limit).await,
            Self::Apple => chat::chat(client, &super::apple::remote()?, system, user, limit).await,
            Self::Local(local) => super::local::chat_engine()
                .chat(super::local::ChatJob {
                    model: local_model(local)?,
                    system: system.to_owned(),
                    user: user.to_string(),
                })
                .await
                .map_err(|_| "The local model stopped".to_owned())?,
            _ => Err(self.not_ready()),
        }
    }

    /// The models this provider offers, best for suggestions first.
    pub async fn models(&self, client: &reqwest::Client) -> Result<Vec<String>, String> {
        let mut models = match self {
            Self::Chat(remote) => chat::models(client, remote).await?,
            Self::Anthropic(remote) => anthropic::models(client, remote).await?,
            Self::Google(remote) => google::models(client, remote).await?,
            Self::Fim(remote) => {
                let mut r = remote.clone();
                r.endpoint = fim::endpoint(&remote.endpoint)?
                    .as_str()
                    .trim_end_matches("/completions")
                    .trim_end_matches("/fim")
                    .to_owned();
                chat::models(client, &r).await?
            }
            _ => return Err(self.not_ready()),
        };
        models.retain(|id| {
            let lower = id.to_ascii_lowercase();
            !["image", "video", "embed", "tts", "whisper", "audio"]
                .iter()
                .any(|word| lower.contains(word))
        });
        models.sort_by(|a, b| {
            super::model_score(b)
                .cmp(&super::model_score(a))
                .then(a.cmp(b))
        });
        models.dedup();
        if models.is_empty() {
            return Err("No text models were listed; enter a model ID".into());
        }
        Ok(models)
    }
}

/// Send a request and read its JSON reply, at most `limit` bytes.
pub(crate) async fn send_json(
    request: reqwest::RequestBuilder,
    limit: usize,
) -> Result<Value, String> {
    let mut response = request.send().await.map_err(|e| {
        if e.is_timeout() {
            "Suggestion request timed out"
        } else {
            "Could not reach the suggestion endpoint"
        }
        .to_owned()
    })?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let mut body = Vec::new();
        while let Ok(Some(chunk)) = response.chunk().await {
            body.extend_from_slice(&chunk);
            if body.len() > 16 * 1024 {
                break;
            }
        }
        return Err(error_text(status, &body));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Could not read the suggestion response")?
    {
        if bytes.len() + chunk.len() > limit {
            return Err(format!("The response exceeds {} KB", limit / 1024));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Suggestion endpoint returned invalid JSON".into())
}

/// An error reply as one short line: the status and, when it gave one,
/// the provider's own reason, which is usually what says what to fix (a
/// model it doesn't know, a bad key). A reason that looks like it holds a
/// key is left out, since errors go to Activity.
fn error_text(status: u16, body: &[u8]) -> String {
    let head = format!("Suggestion endpoint returned HTTP {status}");
    let text = String::from_utf8_lossy(body);
    let reason = match serde_json::from_str::<Value>(&text) {
        Ok(v) => [
            "/error/message",
            "/error",
            "/message",
            "/detail",
            "/error/0/message",
        ]
        .iter()
        .find_map(|at| v.pointer(at).and_then(Value::as_str).map(str::to_owned)),
        Err(_) => Some(text.into_owned()),
    };
    let reason = reason
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if reason.is_empty() {
        return head;
    }
    if crate::mcp::secrets::holds_one(&reason) {
        return format!("{head} (its reason looked like it held a key, so it isn't shown)");
    }
    let mut reason = reason;
    if reason.chars().count() > 200 {
        reason = reason.chars().take(199).collect::<String>() + "…";
    }
    format!("{head}: {reason}")
}

/// What On this Mac's engine is asked for one suggestion.
pub(crate) fn local_job(local: &Local, r: &Request) -> Result<super::local::Job, String> {
    Ok(super::local::Job {
        model: local_model(local)?,
        template: if local.model.starts_with("mellum") {
            fim::Template::Mellum
        } else {
            fim::Template::Qwen
        },
        path: r.path.clone(),
        prefix: fim::prefix(r),
        suffix: r.after.clone(),
    })
}

/// The GGUF file On this Mac runs: a downloaded model, or your own.
fn local_model(local: &Local) -> Result<std::path::PathBuf, String> {
    const WHERE: &str = "in Settings › AI Profiles";
    if local.model == "custom" {
        let path = std::path::PathBuf::from(local.custom_path.trim());
        return if path.is_file() {
            Ok(path)
        } else {
            Err(format!("Choose a GGUF file {WHERE}"))
        };
    }
    let catalog =
        super::catalog::find(&local.model).ok_or_else(|| format!("Choose a model {WHERE}"))?;
    match super::catalog::path(catalog) {
        Some(path) if super::catalog::is_installed(catalog) => Ok(path),
        _ => Err(format!("Download the model {WHERE}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suggestions::tests::serve;

    fn ask(status: u16, body: &str) -> Result<Value, String> {
        let body = body.to_owned();
        let (base, _seen) = serve(move |_| (status, body.clone()));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(send_json(reqwest::Client::new().get(base), 1024))
    }

    #[test]
    fn an_error_says_what_the_provider_said() {
        // xAI's shape: the reason is a string under "error".
        let e = ask(
            400,
            r#"{"code":"Client specified an invalid argument","error":"Model not found: grok-4.7"}"#,
        )
        .unwrap_err();
        assert_eq!(
            e,
            "Suggestion endpoint returned HTTP 400: Model not found: grok-4.7"
        );
        // OpenAI's and Anthropic's: under "error.message".
        let e = ask(
            401,
            r#"{"error":{"message":"Invalid API key","type":"auth"}}"#,
        )
        .unwrap_err();
        assert_eq!(e, "Suggestion endpoint returned HTTP 401: Invalid API key");
    }

    #[test]
    fn an_error_with_no_reason_gives_the_status() {
        let e = ask(500, "").unwrap_err();
        assert_eq!(e, "Suggestion endpoint returned HTTP 500");
    }

    #[test]
    fn an_error_is_one_short_line() {
        let long = format!(r#"{{"error":"bad\nrequest {}"}}"#, "x".repeat(400));
        let e = ask(400, &long).unwrap_err();
        assert!(!e.contains('\n'), "{e}");
        assert!(e.chars().count() <= 240, "{} chars", e.chars().count());
        assert!(e.ends_with('…'), "{e}");
    }

    #[test]
    fn an_error_that_echoes_a_key_hides_it() {
        let e = ask(
            401,
            r#"{"error":"Incorrect API key provided: xai-abcdefghijklmnopqrstuvwxyz123456"}"#,
        )
        .unwrap_err();
        assert!(!e.contains("xai-abc"), "{e}");
        assert_eq!(
            e,
            "Suggestion endpoint returned HTTP 401 (its reason looked like it held a key, so it isn't shown)"
        );
    }
}
