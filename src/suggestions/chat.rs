//! Any OpenAI-compatible chat endpoint (#35).
use super::provider::send_json;
use crate::settings::Remote;
use serde_json::{Value, json};

pub fn endpoint(value: &str) -> Result<reqwest::Url, String> {
    let mut url = checked(value)?;
    let base = url.path().trim_end_matches('/');
    let path = if base.ends_with("/chat/completions") {
        base.to_owned()
    } else {
        format!("{base}/chat/completions")
    };
    url.set_path(&path);
    Ok(url)
}

/// An endpoint the key and code may go to: HTTPS, or plain HTTP only to a
/// server on this Mac (#42), and no credentials or fragment in the URL.
/// Shared by chat and FIM endpoints.
pub fn checked(value: &str) -> Result<reqwest::Url, String> {
    let url =
        reqwest::Url::parse(value.trim()).map_err(|_| "Enter a valid endpoint URL".to_owned())?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "Use an HTTP or HTTPS endpoint without embedded credentials or a fragment".into(),
        );
    }
    if url.scheme() == "http" && !crate::settings::on_this_mac(&url) {
        return Err("Use https:// for a server on another computer: \
             http sends your API key and code unencrypted"
            .into());
    }
    Ok(url)
}

/// POST one chat request and return the answer's text.
pub async fn chat(
    client: &reqwest::Client,
    remote: &Remote,
    system: &str,
    user: &Value,
    limit: usize,
) -> Result<String, String> {
    chat_text(
        client,
        remote,
        system,
        &serde_json::to_string(user).unwrap(),
        limit,
    )
    .await
}

/// `chat`, with the user's message as plain text.
pub async fn chat_text(
    client: &reqwest::Client,
    remote: &Remote,
    system: &str,
    user: &str,
    limit: usize,
) -> Result<String, String> {
    let url = endpoint(&remote.endpoint)?;
    let body = json!({"model":remote.model.trim(),"stream":false,"messages":[
        {"role":"system","content":system},
        {"role":"user","content":user}
    ]});
    let mut request = client.post(url).json(&body);
    if !remote.api_key.is_empty() {
        request = request.bearer_auth(&remote.api_key);
    }
    let value = send_json(request, limit).await?;
    count_usage(&value);
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .ok_or("Suggestion endpoint returned no text")?;
    Ok(content.to_owned())
}

/// Count a reply's `usage` (OpenAI's shape). Counted even when the answer
/// arrives too late to show: it was still paid for.
pub fn count_usage(value: &Value) {
    let n = |key: &str| value.pointer(key).and_then(Value::as_u64).unwrap_or(0);
    super::count(n("/usage/prompt_tokens"), n("/usage/completion_tokens"));
}

/// The model IDs an OpenAI-style endpoint lists at /models.
pub async fn models(client: &reqwest::Client, remote: &Remote) -> Result<Vec<String>, String> {
    let mut url = endpoint(&remote.endpoint)?;
    let base = url.path().trim_end_matches("/chat/completions").to_owned();
    url.set_path(&format!("{base}/models"));
    let mut request = client.get(url);
    if !remote.api_key.is_empty() {
        request = request.bearer_auth(&remote.api_key);
    }
    let value = send_json(request, 1024 * 1024).await?;
    let items = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or("Endpoint returned no model list")?;
    Ok(items
        .iter()
        .filter_map(|m| m.get("id")?.as_str())
        .map(str::to_owned)
        .collect())
}
