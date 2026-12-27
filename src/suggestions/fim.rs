//! Fill-in-the-middle endpoints (#15): code models fill the gap between
//! the code before and after the caret.
use super::{Request, chat::count_usage, provider::send_json};
use crate::settings::Remote;
use serde_json::{Value, json};

/// How a model wants the code around the gap laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    Qwen,
    StarCoder,
    CodeGemma,
    DeepSeek,
    Mellum,
    Codestral,
    /// The endpoint takes `prompt` and `suffix` itself.
    Native,
}

/// Tokens that end a fill. Anything from one on is dropped.
const ENDS: [&str; 12] = [
    "<|endoftext|>",
    "<|fim_pad|>",
    "<|file_sep|>",
    "<|im_end|>",
    "<|fim_middle|>",
    "<file_sep>",
    "<fim_middle>",
    "<|file_separator|>",
    "<end_of_turn>",
    "<｜end▁of▁sentence｜>",
    "<｜fim▁end｜>",
    "</s>",
];

impl Template {
    pub const ALL: [Self; 7] = [
        Self::Qwen,
        Self::StarCoder,
        Self::CodeGemma,
        Self::DeepSeek,
        Self::Mellum,
        Self::Codestral,
        Self::Native,
    ];

    /// Its name in settings.toml.
    pub fn name(self) -> &'static str {
        match self {
            Self::Qwen => "qwen",
            Self::StarCoder => "starcoder",
            Self::CodeGemma => "codegemma",
            Self::DeepSeek => "deepseek",
            Self::Mellum => "mellum",
            Self::Codestral => "codestral",
            Self::Native => "native",
        }
    }

    /// The template a setting names; empty or unknown: None.
    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|t| t.name() == name)
    }

    /// The template a model's name points to. Native when it's none we know.
    pub fn for_model(model: &str) -> Self {
        let m = model.to_ascii_lowercase();
        if m.contains("qwen") && m.contains("coder") {
            Self::Qwen
        } else if m.contains("starcoder") || m.contains("santacoder") {
            Self::StarCoder
        } else if m.contains("codegemma") {
            Self::CodeGemma
        } else if m.contains("deepseek") && m.contains("coder") {
            Self::DeepSeek
        } else if m.contains("mellum") {
            Self::Mellum
        } else if m.contains("codestral") {
            Self::Codestral
        } else {
            Self::Native
        }
    }

    /// The prompt, and the `suffix` parameter when the endpoint takes it.
    pub fn prompt(self, path: &str, prefix: &str, suffix: &str) -> (String, Option<String>) {
        let p = match self {
            Self::Qwen => {
                let file = if path.is_empty() {
                    String::new()
                } else {
                    format!("<|file_sep|>{path}\n")
                };
                format!("{file}<|fim_prefix|>{prefix}<|fim_suffix|>{suffix}<|fim_middle|>")
            }
            Self::StarCoder => format!("<fim_prefix>{prefix}<fim_suffix>{suffix}<fim_middle>"),
            Self::CodeGemma => {
                format!("<|fim_prefix|>{prefix}<|fim_suffix|>{suffix}<|fim_middle|>")
            }
            Self::DeepSeek => format!("<｜fim▁begin｜>{prefix}<｜fim▁hole｜>{suffix}<｜fim▁end｜>"),
            Self::Mellum => {
                format!("<filename>{path}\n<fim_suffix>{suffix}<fim_prefix>{prefix}<fim_middle>")
            }
            Self::Codestral => format!("[SUFFIX]{suffix}[PREFIX]{prefix}"),
            Self::Native => return (prefix.to_owned(), Some(suffix.to_owned())),
        };
        (p, None)
    }

    /// Stop sequences sent with the request: the model's own end. At most
    /// four, as OpenAI-style endpoints allow. Not the end of the line:
    /// suggestions can be several lines (#24).
    pub fn stops(self) -> Vec<&'static str> {
        let own: &[&str] = match self {
            Self::Qwen => &["<|endoftext|>", "<|fim_pad|>", "<|file_sep|>"],
            Self::StarCoder | Self::Mellum => &["<|endoftext|>", "<file_sep>"],
            Self::CodeGemma => &["<|file_separator|>", "<end_of_turn>"],
            Self::DeepSeek => &["<｜end▁of▁sentence｜>"],
            Self::Codestral | Self::Native => &[],
        };
        own.to_vec()
    }
}

/// Tokens a fill-in-the-middle answer can have: a few lines (#24).
pub const MAX_TOKENS: u32 = 128;

/// The fill up to the first token that ends it.
pub fn strip(text: &str) -> String {
    let end = ENDS
        .iter()
        .filter_map(|t| text.find(t))
        .min()
        .unwrap_or(text.len());
    text[..end].to_owned()
}

/// The endpoint's URL: a base including /v1, or a full .../completions URL.
pub fn endpoint(value: &str) -> Result<reqwest::Url, String> {
    let mut url = super::chat::checked(value)?;
    let base = url.path().trim_end_matches('/');
    let path = if base.ends_with("completions") {
        base.to_owned()
    } else {
        format!("{base}/completions")
    };
    url.set_path(&path);
    Ok(url)
}

/// The code before the gap: the file's header first when `before` doesn't
/// already start with it.
pub fn prefix(r: &Request) -> String {
    if r.header.is_empty() || r.before.contains(r.header.trim()) {
        r.before.clone()
    } else {
        format!("{}\n\n{}", r.header.trim_end(), r.before)
    }
}

/// The template a FIM setting uses: chosen by hand, or from the model.
pub fn template(remote: &Remote) -> Template {
    Template::named(&remote.template).unwrap_or_else(|| Template::for_model(&remote.model))
}

/// One fill from an OpenAI-style /completions endpoint.
pub async fn complete(
    client: &reqwest::Client,
    url: reqwest::Url,
    api_key: &str,
    model: &str,
    template: Template,
    r: &Request,
) -> Result<String, String> {
    let (prompt, suffix) = template.prompt(&r.path, &prefix(r), &r.after);
    let mut body = json!({
        "model": model.trim(),
        "prompt": prompt,
        "max_tokens": MAX_TOKENS,
        "temperature": 0.1,
        "stop": template.stops(),
        "stream": false,
    });
    if let Some(suffix) = suffix {
        body["suffix"] = json!(suffix);
    }
    let mut request = client.post(url).json(&body);
    if !api_key.is_empty() {
        request = request.bearer_auth(api_key);
    }
    let value = send_json(request, 64 * 1024).await?;
    count_usage(&value);
    let text = value
        .pointer("/choices/0/text")
        .and_then(Value::as_str)
        .ok_or("Suggestion endpoint returned no text")?;
    Ok(strip(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{ProviderKind, Remote, Suggestions};
    use crate::suggestions::tests::{fixture, request, suggest};
    use serde_json::json;

    #[test]
    fn each_template_builds_its_exact_prompt() {
        let p = |t: Template| t.prompt("a.go", "x := ", "\n}");
        assert_eq!(
            p(Template::Qwen),
            (
                "<|file_sep|>a.go\n<|fim_prefix|>x := <|fim_suffix|>\n}<|fim_middle|>".into(),
                None
            )
        );
        assert_eq!(
            Template::Qwen.prompt("", "x := ", "\n}").0,
            "<|fim_prefix|>x := <|fim_suffix|>\n}<|fim_middle|>"
        );
        assert_eq!(
            p(Template::StarCoder).0,
            "<fim_prefix>x := <fim_suffix>\n}<fim_middle>"
        );
        assert_eq!(
            p(Template::CodeGemma).0,
            "<|fim_prefix|>x := <|fim_suffix|>\n}<|fim_middle|>"
        );
        assert_eq!(
            p(Template::DeepSeek).0,
            "<｜fim▁begin｜>x := <｜fim▁hole｜>\n}<｜fim▁end｜>"
        );
        assert_eq!(
            p(Template::Mellum).0,
            "<filename>a.go\n<fim_suffix>\n}<fim_prefix>x := <fim_middle>"
        );
        assert_eq!(p(Template::Codestral).0, "[SUFFIX]\n}[PREFIX]x := ");
        assert_eq!(p(Template::Native), ("x := ".into(), Some("\n}".into())));
    }

    #[test]
    fn templates_come_from_the_model_name() {
        for (model, t) in [
            ("qwen2.5-coder:1.5b", Template::Qwen),
            ("Qwen/Qwen2.5-Coder-7B", Template::Qwen),
            ("starcoder2:3b", Template::StarCoder),
            ("codegemma:2b", Template::CodeGemma),
            ("deepseek-coder:1.3b-base", Template::DeepSeek),
            ("JetBrains/Mellum-4b-base", Template::Mellum),
            ("codestral-latest", Template::Codestral),
            ("llama3.2:3b", Template::Native),
        ] {
            assert_eq!(Template::for_model(model), t, "{model}");
        }
        assert_eq!(Template::named("starcoder"), Some(Template::StarCoder));
        assert_eq!(Template::named(""), None);
    }

    fn config(base: &str, model: &str, template: &str) -> Suggestions {
        Suggestions {
            enabled: true,
            provider: Some(ProviderKind::Fim),
            fim: Remote {
                endpoint: format!("{base}/v1"),
                api_key: "fixture-key".into(),
                model: model.into(),
                template: template.into(),
            },
            ..Default::default()
        }
    }

    #[test]
    fn a_fim_request_goes_to_completions_with_the_template() {
        let (base, seen) = fixture(json!({"choices":[{"text":"1"}],
            "usage":{"prompt_tokens":30,"completion_tokens":2}}));
        let text = suggest(
            &config(&base, "qwen2.5-coder-1.5b", ""),
            request("a.go", "x := ", "\n}"),
        );
        assert_eq!(text.unwrap(), "1");
        let seen = seen.recv().unwrap();
        assert!(
            seen.line.starts_with("POST /v1/completions "),
            "{}",
            seen.line
        );
        assert_eq!(seen.header("authorization"), Some("Bearer fixture-key"));
        assert_eq!(seen.body["model"], "qwen2.5-coder-1.5b");
        assert_eq!(
            seen.body["prompt"],
            "<|file_sep|>a.go\n<|fim_prefix|>x := <|fim_suffix|>\n}<|fim_middle|>"
        );
        assert_eq!(seen.body["max_tokens"], 128);
        assert!(seen.body.get("suffix").is_none());
        let stops = seen.body["stop"].as_array().unwrap();
        assert!(
            stops.len() <= 4 && !stops.contains(&json!("\n")),
            "several lines (#24): {stops:?}"
        );
    }

    #[test]
    fn a_fim_reply_keeps_one_clean_line() {
        let (base, _seen) = fixture(json!({"choices":[{"text":"1<|endoftext|>\nmore"}]}));
        let text = suggest(
            &config(&base, "qwen2.5-coder", ""),
            request("a.go", "x := ", ""),
        );
        assert_eq!(text.unwrap(), "1");
        assert_eq!(strip("a()<|fim_pad|>b"), "a()");
        assert_eq!(strip("a()<｜end▁of▁sentence｜>"), "a()");
    }

    #[test]
    fn native_fim_sends_suffix() {
        let (base, seen) = fixture(json!({"choices":[{"text":"1"}]}));
        suggest(
            &config(&base, "some-model", "native"),
            request("a.go", "x := ", "\n}"),
        )
        .unwrap();
        let seen = seen.recv().unwrap();
        assert_eq!(seen.body["prompt"], "x := ");
        assert_eq!(seen.body["suffix"], "\n}");
    }

    #[test]
    fn fim_endpoints() {
        assert_eq!(endpoint("https://h/v1").unwrap().path(), "/v1/completions");
        assert_eq!(
            endpoint("https://codestral.mistral.ai/v1/fim/completions")
                .unwrap()
                .path(),
            "/v1/fim/completions"
        );
        assert!(endpoint("ftp://h").is_err());
    }

    /// #42, as for chat endpoints.
    #[test]
    fn a_fim_endpoint_on_another_computer_needs_https() {
        assert!(endpoint("http://localhost:8080/v1").is_ok());
        assert!(endpoint("http://127.0.0.1:8080/v1").is_ok());
        let err = endpoint("http://10.0.0.2:8080/v1").unwrap_err();
        assert!(err.contains("https://"), "{err}");
        assert!(endpoint("https://10.0.0.2:8080/v1").is_ok());
    }

    #[test]
    fn the_header_goes_before_the_code() {
        let (base, seen) = fixture(json!({"choices":[{"text":"1"}]}));
        let mut r = request("a.go", "x := ", "");
        r.header = "package main".into();
        suggest(&config(&base, "starcoder2", ""), r).unwrap();
        assert_eq!(
            seen.recv().unwrap().body["prompt"],
            "<fim_prefix>package main\n\nx := <fim_suffix><fim_middle>"
        );
    }
}
