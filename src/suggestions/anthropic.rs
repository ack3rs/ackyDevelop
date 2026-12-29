//! Anthropic's Messages API (#16). Plain HTTP like the other providers.
use super::{count, provider::send_json};
use crate::settings::Remote;
use serde_json::{Value, json};

/// Fast and cheap: suggestions need speed more than depth.
pub const DEFAULT_MODEL: &str = "claude-haiku-5-5";
const BASE: &str = "https://api.anthropic.com";

/// The endpoint, checked like every other provider's: plain HTTP only to
/// this Mac, so the key and code never cross a network unencrypted.
fn base(remote: &Remote) -> Result<String, String> {
    if remote.endpoint.trim().is_empty() {
        return Ok(BASE.to_owned());
    }
    let url = super::chat::checked(&remote.endpoint)?;
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

pub(crate) fn model(remote: &Remote) -> &str {
    let m = remote.model.trim();
    if m.is_empty() { DEFAULT_MODEL } else { m }
}

/// One answer from a system prompt (cached) and a user message.
pub async fn chat(
    client: &reqwest::Client,
    remote: &Remote,
    system: &str,
    user: &Value,
    max_tokens: u32,
    limit: usize,
) -> Result<String, String> {
    let model = model(remote);
    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
        "messages": [{"role": "user", "content": serde_json::to_string(user).unwrap()}],
    });
    // A Haiku can answer without thinking; larger models can't turn it
    // off, so they're asked to keep it short.
    if model.contains("haiku") {
        body["thinking"] = json!({"type": "disabled"});
    } else {
        body["output_config"] = json!({"effort": "low"});
    }
    let request = client
        .post(format!("{}/v1/messages", base(remote)?))
        .header("x-api-key", &remote.api_key)
        .header("anthropic-version", "2023-06-01")
        .json(&body);
    let value = send_json(request, limit).await?;
    let n = |key: &str| value.pointer(key).and_then(Value::as_u64).unwrap_or(0);
    count(n("/usage/input_tokens"), n("/usage/output_tokens"));
    if value["stop_reason"] == "refusal" {
        return Err("Anthropic declined to answer".into());
    }
    let text: String = value["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    if text.is_empty() {
        return Err("Anthropic returned no text".into());
    }
    Ok(text)
}

/// The models your key can use.
pub async fn models(client: &reqwest::Client, remote: &Remote) -> Result<Vec<String>, String> {
    let request = client
        .get(format!("{}/v1/models?limit=100", base(remote)?))
        .header("x-api-key", &remote.api_key)
        .header("anthropic-version", "2023-06-01");
    let value = send_json(request, 1024 * 1024).await?;
    Ok(value["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str().map(str::to_owned))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{ProviderKind, Remote, Suggestions};
    use crate::suggestions::tests::{fixture, request, suggest};
    use serde_json::json;

    fn config(base: &str, model: &str) -> Suggestions {
        Suggestions {
            enabled: true,
            provider: Some(ProviderKind::Anthropic),
            anthropic: Remote {
                endpoint: base.into(),
                api_key: "fixture-key".into(),
                model: model.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn anthropic_wire_format() {
        let (base, seen) = fixture(json!({
            "content":[{"type":"text","text":"1\nmore"}],
            "stop_reason":"end_turn",
            "usage":{"input_tokens":300,"output_tokens":4}
        }));
        let text = suggest(&config(&base, ""), request("a.go", "x := ", ""));
        assert_eq!(text.unwrap(), "1\nmore", "several lines (#24)");
        let seen = seen.recv().unwrap();
        assert!(seen.line.starts_with("POST /v1/messages "), "{}", seen.line);
        assert_eq!(seen.header("x-api-key"), Some("fixture-key"));
        assert_eq!(seen.header("anthropic-version"), Some("2023-06-01"));
        assert!(seen.header("authorization").is_none());
        let b = &seen.body;
        assert_eq!(b["model"], DEFAULT_MODEL);
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(b["messages"][0]["role"], "user");
        assert!(
            b["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("before_caret")
        );
        // A Haiku answers straight away; no sampling settings, which it refuses.
        assert_eq!(b["thinking"]["type"], "disabled");
        assert!(b.get("temperature").is_none());
    }

    #[test]
    fn bigger_models_think_little_instead() {
        let (base, seen) = fixture(json!({"content":[{"type":"text","text":"1"}]}));
        suggest(
            &config(&base, "claude-sonnet-5-5"),
            request("a.go", "x", ""),
        )
        .unwrap();
        let b = seen.recv().unwrap().body;
        assert!(b.get("thinking").is_none());
        assert_eq!(b["output_config"]["effort"], "low");
    }

    #[test]
    fn a_refusal_says_so() {
        let (base, _seen) = fixture(json!({"content":[],"stop_reason":"refusal"}));
        let error = suggest(&config(&base, ""), request("a.go", "x", "")).unwrap_err();
        assert_eq!(error, "Anthropic declined to answer");
    }

    #[test]
    fn anthropic_lists_its_models() {
        let (base, seen) =
            fixture(json!({"data":[{"id":"claude-opus-5-5"},{"id":"claude-haiku-5-5"}]}));
        let models = crate::suggestions::models(config(&base, ""), egui::Context::default())
            .recv()
            .unwrap()
            .unwrap();
        assert_eq!(models[0], "claude-haiku-5-5", "fast models first");
        let seen = seen.recv().unwrap();
        assert!(seen.line.starts_with("GET /v1/models"), "{}", seen.line);
        assert_eq!(seen.header("x-api-key"), Some("fixture-key"));
    }

    #[test]
    fn anthropic_refuses_plain_http_to_another_computer() {
        let err = suggest(
            &config("http://example.com", ""),
            request("a.go", "x := ", ""),
        )
        .unwrap_err();
        assert!(err.contains("https://"), "{err}");
    }
}
