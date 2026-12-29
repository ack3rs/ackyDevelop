//! Google's Gemini API (#16).
use super::{count, provider::send_json};
use crate::settings::Remote;
use serde_json::{Value, json};

const BASE: &str = "https://generativelanguage.googleapis.com";

/// The endpoint, checked like every other provider's: plain HTTP only to
/// this Mac, so the key and code never cross a network unencrypted.
fn base(remote: &Remote) -> Result<String, String> {
    if remote.endpoint.trim().is_empty() {
        return Ok(BASE.to_owned());
    }
    let url = super::chat::checked(&remote.endpoint)?;
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// One answer from a system instruction and a user message.
pub async fn chat(
    client: &reqwest::Client,
    remote: &Remote,
    system: &str,
    user: &Value,
    max_tokens: u32,
    limit: usize,
) -> Result<String, String> {
    let model = remote.model.trim();
    if model.is_empty() {
        return Err("Choose a Google model in Settings › Code Suggestions".into());
    }
    // It goes into the URL's path: nothing that could change the URL.
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    if !model.chars().all(plain) {
        return Err("Enter a model name like gemini-flash".into());
    }
    let body = json!({
        "systemInstruction": {"parts": [{"text": system}]},
        "contents": [{"role": "user", "parts": [{"text": serde_json::to_string(user).unwrap()}]}],
        "generationConfig": {"maxOutputTokens": max_tokens},
    });
    let request = client
        .post(format!(
            "{}/v1beta/models/{model}:generateContent",
            base(remote)?
        ))
        .header("x-goog-api-key", &remote.api_key)
        .json(&body);
    let value = send_json(request, limit).await?;
    let n = |key: &str| value.pointer(key).and_then(Value::as_u64).unwrap_or(0);
    count(
        n("/usageMetadata/promptTokenCount"),
        n("/usageMetadata/candidatesTokenCount"),
    );
    let text: String = value
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p["text"].as_str())
        .collect();
    if text.is_empty() {
        return Err("Google returned no text".into());
    }
    Ok(text)
}

/// The models that write text.
pub async fn models(client: &reqwest::Client, remote: &Remote) -> Result<Vec<String>, String> {
    let request = client
        .get(format!("{}/v1beta/models?pageSize=200", base(remote)?))
        .header("x-goog-api-key", &remote.api_key);
    let value = send_json(request, 1024 * 1024).await?;
    Ok(value["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| {
            m["supportedGenerationMethods"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x == "generateContent"))
        })
        .filter_map(|m| m["name"].as_str())
        .map(|n| n.trim_start_matches("models/").to_owned())
        .collect())
}

#[cfg(test)]
mod tests {
    use crate::settings::{ProviderKind, Remote, Suggestions};
    use crate::suggestions::tests::{fixture, request, suggest};
    use serde_json::json;

    fn config(base: &str) -> Suggestions {
        Suggestions {
            enabled: true,
            provider: Some(ProviderKind::Google),
            google: Remote {
                endpoint: base.into(),
                api_key: "fixture-key".into(),
                model: "gemini-flash".into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn google_wire_format() {
        let (base, seen) = fixture(json!({
            "candidates":[{"content":{"parts":[{"text":"1"}]}}],
            "usageMetadata":{"promptTokenCount":200,"candidatesTokenCount":3}
        }));
        let text = suggest(&config(&base), request("a.go", "x := ", ""));
        assert_eq!(text.unwrap(), "1");
        let seen = seen.recv().unwrap();
        assert!(
            seen.line
                .starts_with("POST /v1beta/models/gemini-flash:generateContent "),
            "{}",
            seen.line
        );
        assert_eq!(seen.header("x-goog-api-key"), Some("fixture-key"));
        let b = &seen.body;
        assert!(b["systemInstruction"]["parts"][0]["text"].is_string());
        assert_eq!(b["contents"][0]["role"], "user");
        assert!(
            b["contents"][0]["parts"][0]["text"]
                .as_str()
                .unwrap()
                .contains("before_caret")
        );
        assert!(b["generationConfig"]["maxOutputTokens"].is_number());
    }

    #[test]
    fn google_lists_its_text_models() {
        let (base, _seen) = fixture(json!({"models":[
            {"name":"models/gemini-pro","supportedGenerationMethods":["generateContent"]},
            {"name":"models/embedding-001","supportedGenerationMethods":["embedContent"]},
            {"name":"models/gemini-flash","supportedGenerationMethods":["generateContent","countTokens"]}
        ]}));
        let models = crate::suggestions::models(config(&base), egui::Context::default())
            .recv()
            .unwrap()
            .unwrap();
        assert_eq!(models, ["gemini-flash", "gemini-pro"]);
    }

    #[test]
    fn google_and_anthropic_answer_ai_prompts() {
        let (base, seen) =
            fixture(json!({"candidates":[{"content":{"parts":[{"text":"It adds."}]}}]}));
        let answer = crate::suggestions::ask(
            config(&base),
            "Explain".into(),
            "a.go".into(),
            json!({"code":"x+y"}),
            egui::Context::default(),
        );
        assert_eq!(answer.recv().unwrap().unwrap(), "It adds.");
        assert_eq!(
            seen.recv().unwrap().body["systemInstruction"]["parts"][0]["text"],
            "Explain"
        );
    }

    #[test]
    fn google_refuses_plain_http_to_another_computer() {
        let err = suggest(&config("http://example.com"), request("a.go", "x := ", "")).unwrap_err();
        assert!(err.contains("https://"), "{err}");
    }

    #[test]
    fn google_refuses_a_model_that_would_change_the_url() {
        let (base, _seen) = fixture(json!({}));
        for model in ["gemini/../x", "gemini?x=1", "gemini#x", "gemini flash"] {
            let mut c = config(&base);
            c.google.model = model.into();
            let err = suggest(&c, request("a.go", "x := ", "")).unwrap_err();
            assert!(err.contains("model name"), "{model}: {err}");
        }
    }
}
