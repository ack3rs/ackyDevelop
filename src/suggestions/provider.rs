//! One way in for every place suggestions come from (#14). `refuse` has
//! already run by the time a request gets here.
use super::{Request, SYSTEM_PROMPT, anthropic, chat, clean, fim, google, user_json};
use crate::settings::{Local, ProviderKind, Remote, Server, Suggestions};
use serde_json::Value;

/// The chosen provider, with its own settings.
pub enum Provider {
    Chat(Remote),
    Fim(Remote),
    Anthropic(Remote),
    Google(Remote),
    Server(Server),
    Local(Local),
    Apple,
}

impl Provider {
    pub fn from_settings(s: &Suggestions) -> Self {
        match s.provider() {
            ProviderKind::Chat => Self::Chat(Remote {
                endpoint: s.endpoint.clone(),
                api_key: s.api_key.clone(),
                model: s.model.clone(),
                template: String::new(),
            }),
            ProviderKind::Fim => Self::Fim(s.fim.clone()),
            ProviderKind::Anthropic => Self::Anthropic(s.anthropic.clone()),
            ProviderKind::Google => Self::Google(s.google.clone()),
            ProviderKind::LocalServer => Self::Server(s.server.clone()),
            ProviderKind::Local => Self::Local(s.local.clone()),
            ProviderKind::Apple => Self::Apple,
        }
    }

    pub fn kind(&self) -> ProviderKind {
        match self {
            Self::Chat(_) => ProviderKind::Chat,
            Self::Fim(_) => ProviderKind::Fim,
            Self::Anthropic(_) => ProviderKind::Anthropic,
            Self::Google(_) => ProviderKind::Google,
            Self::Server(_) => ProviderKind::LocalServer,
            Self::Local(_) => ProviderKind::Local,
            Self::Apple => ProviderKind::Apple,
        }
    }

    fn not_ready(&self) -> String {
        format!("{} isn't available yet", self.kind().title())
    }

    /// One suggestion: the text to insert at the caret, on one line.
    pub async fn complete(&self, client: &reqwest::Client, r: &Request) -> Result<String, String> {
        let text = match self {
            Self::Chat(remote) => {
                chat::chat(client, remote, SYSTEM_PROMPT, &user_json(r), 64 * 1024).await?
            }
            Self::Server(server) => {
                chat::chat(
                    client,
                    &server_chat(server),
                    SYSTEM_PROMPT,
                    &user_json(r),
                    64 * 1024,
                )
                .await?
            }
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
            _ => return Err(self.not_ready()),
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
        if !self.kind().can_chat() {
            return Err(format!(
                "AI Prompts need a chat provider: Code Suggestions is set to {}",
                self.kind().title()
            ));
        }
        match self {
            Self::Chat(remote) => chat::chat(client, remote, system, user, limit).await,
            Self::Server(server) => chat::chat(client, &server_chat(server), system, user, limit).await,
            Self::Anthropic(remote) => anthropic::chat(client, remote, system, user, 8192, limit).await,
            Self::Google(remote) => google::chat(client, remote, system, user, 8192, limit).await,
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
        models.sort_by(|a, b| super::model_score(b).cmp(&super::model_score(a)).then(a.cmp(b)));
        models.dedup();
        if models.is_empty() {
            return Err("No text models were listed; enter a model ID".into());
        }
        Ok(models)
    }
}

/// Ollama and LM Studio both answer OpenAI-style chat under /v1, with no key.
fn server_chat(server: &Server) -> Remote {
    Remote {
        endpoint: format!("{}/v1", server.address()),
        model: server.model.clone(),
        ..Remote::default()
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
        return Err(format!(
            "Suggestion endpoint returned HTTP {}",
            response.status().as_u16()
        ));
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
