//! A model server on this Mac (#17): Ollama, LM Studio or another that
//! speaks OpenAI's /v1, reached through the OpenAI-compatible provider
//! when its endpoint is here. Models that fill in the middle do.
use super::{Request, SYSTEM_PROMPT, chat, count, fim, provider::send_json, user_json};
use crate::settings::{Remote, Server, ServerKind};
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver};

/// A running server and what it has.
#[derive(Clone, Debug)]
pub struct Found {
    pub version: Option<String>,
    pub models: Vec<ServerModel>,
}

#[derive(Clone, Debug)]
pub struct ServerModel {
    pub name: String,
    /// Bytes on disk, when the server says.
    pub size: Option<u64>,
    /// Fills in the middle, so suggests better.
    pub fim: bool,
}

fn not_running(server: &Server) -> String {
    let start = match server.kind {
        ServerKind::Ollama => "Start Ollama",
        ServerKind::LmStudio => "Start the server in LM Studio",
        ServerKind::Other => "Start your server",
    };
    format!(
        "Nothing is answering at {}. {start}, then Refresh",
        server.address()
    )
}

/// Ask the server what it is and which models it has, off the UI thread.
pub fn detect(server: Server, ctx: egui::Context) -> Receiver<Result<Found, String>> {
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Could not look for the server".to_owned())
            .and_then(|runtime| runtime.block_on(found(&server)));
        let _ = send.send(result);
        ctx.request_repaint();
    });
    recv
}

async fn found(server: &Server) -> Result<Found, String> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(2))
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|_| "Could not look for the server".to_owned())?;
    let base = server.address();
    let get = |path: &str| {
        let mut request = client.get(format!("{base}{path}"));
        if !server.api_key.is_empty() {
            request = request.bearer_auth(&server.api_key);
        }
        send_json(request, 1024 * 1024)
    };
    let reached = |e: String| {
        if e.starts_with("Could not reach") || e.ends_with("timed out") {
            not_running(server)
        } else {
            e
        }
    };
    let (version, listed) = match server.kind {
        ServerKind::Ollama => {
            let version = get("/api/version").await.map_err(reached)?;
            let tags = get("/api/tags").await.map_err(reached)?;
            let models = tags["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| Some((m["name"].as_str()?.to_owned(), m["size"].as_u64())))
                .collect::<Vec<_>>();
            (version["version"].as_str().map(str::to_owned), models)
        }
        ServerKind::LmStudio | ServerKind::Other => {
            let list = get("/v1/models").await.map_err(reached)?;
            let models = list["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| Some((m["id"].as_str()?.to_owned(), None)))
                .collect();
            (None, models)
        }
    };
    let mut models: Vec<ServerModel> = listed
        .into_iter()
        .filter(|(name, _)| !name.to_ascii_lowercase().contains("embed"))
        .map(|(name, size)| ServerModel {
            fim: fim::Template::for_model(&name) != fim::Template::Native,
            name,
            size,
        })
        .collect();
    models.sort_by(|a, b| b.fim.cmp(&a.fim).then_with(|| a.name.cmp(&b.name)));
    Ok(Found { version, models })
}

/// One suggestion: fill in the middle when the model can, else chat.
pub async fn complete(
    client: &reqwest::Client,
    server: &Server,
    r: &Request,
) -> Result<String, String> {
    let model = server.model.trim();
    if model.is_empty() {
        return Err("Choose a model in Settings › Code Suggestions".into());
    }
    let template = fim::Template::for_model(model);
    let base = server.address();
    let result = if template == fim::Template::Native {
        chat::chat(
            client,
            &chat_remote(server),
            SYSTEM_PROMPT,
            &user_json(r),
            64 * 1024,
        )
        .await
    } else {
        match server.kind {
            ServerKind::Ollama => generate(client, &base, model, r).await,
            ServerKind::LmStudio | ServerKind::Other => {
                let url = fim::endpoint(&format!("{base}/v1"))?;
                fim::complete(client, url, &server.api_key, model, template, r).await
            }
        }
    };
    result.map_err(|e| match server.kind {
        ServerKind::Ollama if e.ends_with("HTTP 404") => {
            format!("Run `ollama pull {model}`, then try again")
        }
        _ if e.starts_with("Could not reach") => not_running(server),
        _ => e,
    })
}

/// Ollama's own API fills in the middle with the model's template.
async fn generate(
    client: &reqwest::Client,
    base: &str,
    model: &str,
    r: &Request,
) -> Result<String, String> {
    let body = json!({
        "model": model,
        "prompt": fim::prefix(r),
        "suffix": r.after,
        "stream": false,
        "options": {"num_predict": fim::MAX_TOKENS, "temperature": 0.1},
    });
    let value = send_json(
        client.post(format!("{base}/api/generate")).json(&body),
        64 * 1024,
    )
    .await?;
    let n = |key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
    count(n("prompt_eval_count"), n("eval_count"));
    let text = value["response"]
        .as_str()
        .ok_or("Ollama returned no text")?;
    Ok(fim::strip(text))
}

/// Both servers answer OpenAI-style chat under /v1.
pub fn chat_remote(server: &Server) -> Remote {
    Remote {
        endpoint: format!("{}/v1", server.address()),
        model: server.model.clone(),
        api_key: server.api_key.clone(),
        ..Remote::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{ProviderKind, Server, ServerKind, Suggestions};
    use crate::suggestions::provider::Provider;
    use crate::suggestions::tests::{request, serve};
    use serde_json::json;

    fn server(kind: ServerKind, address: &str, model: &str) -> Server {
        Server {
            kind,
            address: address.into(),
            model: model.into(),
            api_key: String::new(),
        }
    }
    fn config(s: Server) -> Provider {
        Provider::Server(s)
    }
    fn suggest(p: &Provider, r: crate::suggestions::Request) -> Result<String, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(crate::suggestions::complete(&reqwest::Client::new(), p, &r))
    }

    #[test]
    fn an_openai_compatible_endpoint_on_this_mac_is_its_server() {
        let provider = |endpoint: &str| {
            let s = Suggestions {
                enabled: true,
                provider: Some(ProviderKind::Chat),
                endpoint: endpoint.into(),
                model: "qwen2.5-coder:1.5b".into(),
                cloud_ok: true,
                ..Default::default()
            };
            Provider::from_settings(&s)
        };
        let Provider::Server(s) = provider("http://localhost:11434/v1") else {
            panic!("Ollama on this Mac fills in the middle");
        };
        assert_eq!(
            (s.kind, s.address()),
            (ServerKind::Ollama, "http://localhost:11434".into())
        );
        assert_eq!(s.model, "qwen2.5-coder:1.5b");
        let Provider::Server(s) = provider("http://127.0.0.1:1234/v1/") else {
            panic!()
        };
        assert_eq!(s.kind, ServerKind::LmStudio);
        let Provider::Server(s) = provider("http://localhost:8080/v1/chat/completions") else {
            panic!()
        };
        assert_eq!(
            (s.kind, s.address()),
            (ServerKind::Other, "http://localhost:8080".into())
        );
        assert!(matches!(provider("https://api.x.ai/v1"), Provider::Chat(_)));
        let not_yet = Provider::from_settings(&Suggestions {
            enabled: true,
            provider: Some(ProviderKind::Chat),
            endpoint: "https://api.x.ai/v1".into(),
            model: "grok".into(),
            ..Default::default()
        });
        assert_eq!(
            suggest(&not_yet, request("a.go", "x", "")).unwrap_err(),
            "Allow your code to go to api.x.ai in Settings › Code Suggestions"
        );
        assert_eq!(
            provider("http://localhost:11434/v1").kind(),
            Some(ProviderKind::Chat)
        );
    }

    #[test]
    fn another_server_on_this_mac_fills_in_the_middle_through_v1() {
        let (base, seen) = serve(|_| (200, json!({"choices":[{"text":"1"}]}).to_string()));
        let keyed = Server {
            api_key: "k".into(),
            ..server(ServerKind::Other, &base, "qwen2.5-coder-1.5b")
        };
        suggest(&config(keyed), request("a.go", "x := ", "")).unwrap();
        let seen = seen.recv().unwrap();
        assert!(
            seen.line.starts_with("POST /v1/completions "),
            "{}",
            seen.line
        );
        assert_eq!(
            seen.header("authorization"),
            Some("Bearer k"),
            "a key you set goes"
        );
    }
    fn found(s: Server) -> Result<Found, String> {
        detect(s, egui::Context::default()).recv().unwrap()
    }

    #[test]
    fn ollama_is_detected_with_its_models_fim_first() {
        let (base, _seen) = serve(|s| match s.line.split(' ').nth(1).unwrap() {
            "/api/version" => (200, json!({"version":"0.6.2"}).to_string()),
            "/api/tags" => (
                200,
                json!({"models":[
                    {"name":"llama3.2:3b","size":2_019_393_189u64},
                    {"name":"qwen2.5-coder:7b","size":4_683_087_332u64},
                    {"name":"qwen2.5-coder:1.5b","size":986_062_089u64}
                ]})
                .to_string(),
            ),
            _ => (404, "{}".into()),
        });
        let f = found(server(ServerKind::Ollama, &base, "")).unwrap();
        assert_eq!(f.version.as_deref(), Some("0.6.2"));
        let names: Vec<_> = f.models.iter().map(|m| (m.name.as_str(), m.fim)).collect();
        assert_eq!(
            names,
            [
                ("qwen2.5-coder:1.5b", true),
                ("qwen2.5-coder:7b", true),
                ("llama3.2:3b", false)
            ]
        );
        assert_eq!(f.models[0].size, Some(986_062_089));
    }

    #[test]
    fn lm_studio_is_detected() {
        let (base, _seen) = serve(|s| {
            assert!(s.line.starts_with("GET /v1/models "), "{}", s.line);
            (
                200,
                json!({"data":[{"id":"qwen2.5-coder-1.5b-instruct"},{"id":"text-embedding-nomic-embed-text-v1.5"}]})
                    .to_string(),
            )
        });
        let f = found(server(ServerKind::LmStudio, &base, "")).unwrap();
        assert_eq!(f.models.len(), 1);
        assert!(f.models[0].fim);
        assert_eq!(f.models[0].size, None);
    }

    #[test]
    fn a_server_that_is_not_running_says_how_to_start_it() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        assert_eq!(
            found(server(ServerKind::Ollama, &address, "")).unwrap_err(),
            format!("Nothing is answering at {address}. Start Ollama, then Refresh")
        );
        assert_eq!(
            found(server(ServerKind::LmStudio, &address, "")).unwrap_err(),
            format!(
                "Nothing is answering at {address}. Start the server in LM Studio, then Refresh"
            )
        );
    }

    #[test]
    fn ollama_fim_uses_generate_with_suffix() {
        let (base, seen) = serve(|_| {
            (
                200,
                json!({"response":"1\nmore","prompt_eval_count":40,"eval_count":2}).to_string(),
            )
        });
        let text = suggest(
            &config(server(ServerKind::Ollama, &base, "qwen2.5-coder:1.5b")),
            request("a.go", "x := ", "\n}"),
        );
        assert_eq!(text.unwrap(), "1\nmore");
        let seen = seen.recv().unwrap();
        assert!(
            seen.line.starts_with("POST /api/generate "),
            "{}",
            seen.line
        );
        assert_eq!(seen.body["model"], "qwen2.5-coder:1.5b");
        assert_eq!(seen.body["prompt"], "x := ");
        assert_eq!(seen.body["suffix"], "\n}");
        assert_eq!(seen.body["stream"], false);
        assert_eq!(seen.body["options"]["num_predict"], 128);
        assert!(
            seen.body["options"].get("stop").is_none(),
            "several lines (#24)"
        );
    }

    #[test]
    fn lm_studio_fim_uses_completions_with_the_template() {
        let (base, seen) = serve(|_| (200, json!({"choices":[{"text":"1"}]}).to_string()));
        suggest(
            &config(server(
                ServerKind::LmStudio,
                &base,
                "qwen2.5-coder-1.5b-instruct",
            )),
            request("a.go", "x := ", ""),
        )
        .unwrap();
        let seen = seen.recv().unwrap();
        assert!(
            seen.line.starts_with("POST /v1/completions "),
            "{}",
            seen.line
        );
        assert!(
            seen.body["prompt"]
                .as_str()
                .unwrap()
                .contains("<|fim_prefix|>x := ")
        );
        assert!(seen.header("authorization").is_none());
    }

    #[test]
    fn a_chat_only_model_uses_chat() {
        let (base, seen) = serve(|_| {
            (
                200,
                json!({"choices":[{"message":{"content":"1"}}]}).to_string(),
            )
        });
        suggest(
            &config(server(ServerKind::Ollama, &base, "llama3.2:3b")),
            request("a.go", "x := ", ""),
        )
        .unwrap();
        let seen = seen.recv().unwrap();
        assert!(
            seen.line.starts_with("POST /v1/chat/completions "),
            "{}",
            seen.line
        );
        assert!(seen.header("authorization").is_none());
    }

    #[test]
    fn a_model_that_is_not_pulled_says_how_to_get_it() {
        let (base, _seen) = serve(|_| {
            (
                404,
                json!({"error":"model \"qwen2.5-coder:1.5b\" not found"}).to_string(),
            )
        });
        let error = suggest(
            &config(server(ServerKind::Ollama, &base, "qwen2.5-coder:1.5b")),
            request("a.go", "x := ", ""),
        )
        .unwrap_err();
        assert_eq!(
            error,
            "Run `ollama pull qwen2.5-coder:1.5b`, then try again"
        );
    }

    #[test]
    fn no_model_chosen_says_so() {
        let error = suggest(
            &config(server(ServerKind::Ollama, "http://127.0.0.1:9", "")),
            request("a.go", "x", ""),
        )
        .unwrap_err();
        assert_eq!(error, "Choose a model in Settings › Code Suggestions");
    }
}
