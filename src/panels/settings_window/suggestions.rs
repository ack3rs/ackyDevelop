//! Settings › Code Suggestions: one provider at a time (#20). The picker
//! splits Local from Cloud; each provider has its own group; the first
//! switch to a cloud provider asks once.
use super::{Control, Group, ModelPicker, Pane, Row, check, row, text_field, usage_text};
use crate::settings::{ProviderKind, Remote, Server, ServerKind, SuggestionUsage, Suggestions};
use crate::suggestions::server::Found;
use crate::{theme, widgets};
use egui::{RichText, Ui, vec2};
use egui_phosphor::regular as icon;
use std::sync::mpsc::Receiver;

/// What the page remembers between frames.
#[derive(Default)]
pub(in crate::panels) struct State {
    pub(super) models: ModelPicker,
    /// A provider clicked in the picker, applied once the page is drawn.
    picked: Option<ProviderKind>,
    /// A cloud provider waiting for an answer to "Send your code to …?".
    confirm: Option<ProviderKind>,
    server: ServerState,
}

/// What Ollama or LM Studio said, for the server it was asked of.
#[derive(Default)]
struct ServerState {
    asked: Option<Server>,
    pending: Option<Receiver<Result<Found, String>>>,
    found: Option<Result<Found, String>>,
}

/// The groups on the page, for the provider in use.
pub(super) fn groups<'a>(
    s: &'a mut Suggestions,
    usage: &'a mut SuggestionUsage,
    st: &'a mut State,
) -> Vec<Group<'a>> {
    let kind = s.provider();
    let sends = s.sends_to();
    let chat_query = query(s, ProviderKind::Chat);
    let fim_query = query(s, ProviderKind::Fim);
    let anthropic_query = query(s, ProviderKind::Anthropic);
    let google_query = query(s, ProviderKind::Google);
    let server_now = s.server.clone();
    // What On this Mac still needs, or None when it can run.
    let local_status = s.missing().map(|m| {
        m.trim_end_matches(" in Settings › Code Suggestions")
            .to_owned()
    });
    let Suggestions {
        enabled,
        automatic,
        endpoint,
        api_key,
        model,
        delay_ms,
        trigger_shortcut,
        lines_before,
        lines_after,
        fim,
        anthropic,
        google,
        server,
        local,
        ..
    } = s;
    let State {
        models,
        picked,
        server: found,
        ..
    } = st;
    let mut out = vec![Group {
        pane: Pane::Suggestions,
        title: Some("Inline code suggestions"),
        rows: vec![
            check("Enable suggestions", "Tab accepts; Esc dismisses", enabled),
            row(
                "Provider",
                "Local providers keep your code on this Mac; cloud ones send it as you type",
                move |ui: &mut Ui| picker(ui, kind, picked),
            ),
        ],
    }];
    let banner = |rows: &mut Vec<Row<'a>>| {
        if let Some(host) = &sends {
            rows.push(Row {
                label: "Sends code to",
                help: "",
                control: Control::Banner(format!("Code you edit is sent to {host}")),
            });
        }
    };
    let mut rows = Vec::new();
    let title = match kind {
        ProviderKind::Chat => {
            banner(&mut rows);
            rows.push(row(
                "Endpoint",
                "API base URL including /v1, or the full /chat/completions URL",
                text_field(endpoint, "https://api.x.ai/v1"),
            ));
            rows.push(key_row(api_key));
            rows.push(model_row(models, chat_query, model, "Choose a model"));
            rows.push(tokens_row(usage));
            "OpenAI-compatible (chat)"
        }
        ProviderKind::Fim => {
            banner(&mut rows);
            let Remote {
                endpoint,
                api_key,
                model,
                template,
            } = fim;
            rows.push(row(
                "Endpoint",
                "Base URL including /v1, or the full …/completions URL (Codestral: …/v1/fim/completions)",
                text_field(endpoint, "https://codestral.mistral.ai/v1/fim/completions"),
            ));
            rows.push(key_row(api_key));
            rows.push(model_row(models, fim_query, model, "Choose a model"));
            rows.push(row(
                "Template",
                "How the code around the caret is laid out for the model",
                move |ui: &mut Ui| template_picker(ui, template),
            ));
            rows.push(tokens_row(usage));
            "FIM endpoint"
        }
        ProviderKind::Anthropic => {
            banner(&mut rows);
            rows.push(key_row(&mut anthropic.api_key));
            rows.push(model_row(
                models,
                anthropic_query,
                &mut anthropic.model,
                crate::suggestions::anthropic::DEFAULT_MODEL,
            ));
            rows.push(tokens_row(usage));
            "Anthropic"
        }
        ProviderKind::Google => {
            banner(&mut rows);
            rows.push(key_row(&mut google.api_key));
            rows.push(model_row(
                models,
                google_query,
                &mut google.model,
                "Choose a model",
            ));
            rows.push(tokens_row(usage));
            "Google"
        }
        ProviderKind::LocalServer => {
            let Server {
                kind: server_kind,
                address,
                model,
            } = server;
            rows.push(row(
                "Server",
                "No API key: it only listens on this Mac",
                move |ui: &mut Ui| {
                    for k in [ServerKind::Ollama, ServerKind::LmStudio] {
                        if widgets::pill(ui, k.title(), *server_kind == k).clicked() {
                            *server_kind = k;
                        }
                    }
                },
            ));
            let hint = server_now.kind.default_address();
            rows.push(row("Address", "Empty uses the server's usual address", {
                move |ui: &mut Ui| {
                    ui.add(
                        egui::TextEdit::singleline(address)
                            .hint_text(hint)
                            .desired_width(220.),
                    );
                }
            }));
            rows.push(row(
                "Model",
                "Models that fill in the middle (FIM) suggest better, so they come first",
                move |ui: &mut Ui| server_models(ui, found, &server_now, model),
            ));
            rows.push(tokens_row(usage));
            "Local server"
        }
        ProviderKind::Local => {
            rows.push(row(
                "Model",
                "Runs here on the GPU, with no account and no network. Downloaded from \
                 Hugging Face only when you click, and checked against its SHA-256",
                move |ui: &mut Ui| local_models(ui, local),
            ));
            rows.push(row(
                "Status",
                "Loads when a suggestion is first asked for, and unloads after five idle minutes",
                move |ui: &mut Ui| {
                    let c = theme::c();
                    match &local_status {
                        None => ui.label(RichText::new("● Ready · runs on Metal").color(c.green)),
                        Some(need) => ui.label(RichText::new(format!("● {need}")).color(c.orange)),
                    };
                },
            ));
            rows.push(row("Storage", "", |ui: &mut Ui| storage(ui)));
            "Model on this Mac"
        }
        ProviderKind::Apple => {
            rows.push(row(
                "Status",
                "Apple's on-device model, on Macs with Apple Intelligence",
                |ui: &mut Ui| {
                    ui.label(widgets::dim("Not available yet"));
                },
            ));
            "Apple Intelligence"
        }
    };
    out.push(Group {
        pane: Pane::Suggestions,
        title: Some(title),
        rows,
    });
    out.push(Group {
        pane: Pane::Suggestions,
        title: Some("When to ask"),
        rows: when_to_ask(
            automatic,
            delay_ms,
            trigger_shortcut,
            lines_before,
            lines_after,
        ),
    });
    out
}

/// Settings holding just one provider's part, to list its models.
fn query(s: &Suggestions, kind: ProviderKind) -> Suggestions {
    Suggestions {
        provider: Some(kind),
        endpoint: s.endpoint.clone(),
        api_key: s.api_key.clone(),
        fim: s.fim.clone(),
        anthropic: s.anthropic.clone(),
        google: s.google.clone(),
        ..Default::default()
    }
}

fn key_row(key: &mut String) -> Row<'_> {
    row(
        "API key",
        "Kept only in your own settings.toml, never in the project",
        move |ui: &mut Ui| {
            ui.add(
                egui::TextEdit::singleline(key)
                    .password(true)
                    .desired_width(220.),
            );
        },
    )
}

fn model_row<'a>(
    models: &'a mut ModelPicker,
    query: Suggestions,
    model: &'a mut String,
    empty: &'static str,
) -> Row<'a> {
    row(
        "Model",
        "Best option favours code and fast text models",
        move |ui: &mut Ui| models.show(ui, query, model, empty),
    )
}

fn tokens_row(usage: &mut SuggestionUsage) -> Row<'_> {
    row(
        "Tokens used",
        "As your provider reported them, including answers that came too late to show",
        move |ui: &mut Ui| {
            ui.label(widgets::dim(usage_text(usage)));
            widgets::plain(ui);
            if ui
                .small_button("Reset")
                .on_hover_text("Start counting again from zero")
                .clicked()
            {
                usage.reset();
            }
        },
    )
}

fn when_to_ask<'a>(
    automatic: &'a mut bool,
    delay_ms: &'a mut u32,
    trigger: &'a mut String,
    before: &'a mut u32,
    after: &'a mut u32,
) -> Vec<Row<'a>> {
    let lines = |lines: &'a mut u32| {
        move |ui: &mut Ui| {
            let mut v = (*lines).min(1_000) as f32;
            widgets::stepper(ui, &mut v, 0.0..=1_000.0, 10.0, |v| format!("{v:.0} lines"));
            *lines = v as u32;
        }
    };
    vec![
        check(
            "Automatic suggestions",
            "Ask after a pause in typing. Off: only the trigger shortcut asks",
            automatic,
        ),
        row(
            "Suggestion delay",
            "Pause after typing before asking, when automatic (0–10000 ms). \
             Local models answer fast, so 200 ms suits them; cloud ones 650 ms",
            move |ui: &mut Ui| {
                let mut delay = (*delay_ms).min(10_000) as f32;
                widgets::stepper(ui, &mut delay, 0.0..=10_000.0, 50.0, |value| {
                    format!("{value:.0} ms")
                });
                *delay_ms = delay as u32;
            },
        ),
        row(
            "Trigger shortcut",
            "Asks for a suggestion straight away. Click, then press the keys (with Cmd, Ctrl or Alt); \
             Delete clears. With automatic suggestions off, this is the only way to ask",
            move |ui: &mut Ui| {
                widgets::shortcut_recorder(ui, trigger, "suggestion_trigger");
            },
        ),
        row(
            "Lines before the caret",
            "Code sent from above the caret. The file's package and imports are always sent too",
            lines(before),
        ),
        row(
            "Lines after the caret",
            "Code sent from below the caret; mostly helps close brackets",
            lines(after),
        ),
    ]
}

/// The provider field: a dot (green local, orange cloud) and its name;
/// clicked, the list grouped Local then Cloud.
fn picker(ui: &mut Ui, kind: ProviderKind, picked: &mut Option<ProviderKind>) {
    let c = theme::c();
    let dot = |k: ProviderKind| if k.is_cloud() { c.orange } else { c.green };
    let text = egui::text::LayoutJob::default();
    let mut job = text;
    let font = egui::TextStyle::Body.resolve(ui.style());
    job.append("● ", 0.0, egui::TextFormat::simple(font.clone(), dot(kind)));
    job.append(
        kind.title(),
        0.0,
        egui::TextFormat::simple(font.clone(), c.text),
    );
    job.append(
        &format!("   {}", icon::CARET_DOWN),
        0.0,
        egui::TextFormat::simple(font, c.text_dim),
    );
    let button = ui.add(egui::Button::new(job).min_size(vec2(260.0, 0.0)));
    button.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Button, true, "Provider");
        info.current_text_value = Some(kind.title().to_owned());
        info
    });
    egui::Popup::menu(&button).show(|ui| {
        ui.set_min_width(320.0);
        let heading = |ui: &mut Ui, text: &str, colour| {
            ui.label(RichText::new(text).small().color(colour));
        };
        heading(ui, "LOCAL · STAYS ON THIS MAC", c.green);
        for k in [
            ProviderKind::Local,
            ProviderKind::Apple,
            ProviderKind::LocalServer,
        ] {
            option(ui, k, kind, picked);
        }
        ui.separator();
        heading(ui, "CLOUD · SENDS YOUR CODE", c.orange);
        for k in [
            ProviderKind::Chat,
            ProviderKind::Fim,
            ProviderKind::Anthropic,
            ProviderKind::Google,
        ] {
            option(ui, k, kind, picked);
        }
    });
}

fn option(ui: &mut Ui, k: ProviderKind, current: ProviderKind, picked: &mut Option<ProviderKind>) {
    let about = match k {
        ProviderKind::Local => "A small coding model, downloaded once",
        ProviderKind::Apple => "Apple's on-device model · not available yet",
        ProviderKind::LocalServer => "A model server you run",
        ProviderKind::Chat => "OpenAI, xAI, Groq and others",
        ProviderKind::Fim => "Fill-in-the-middle: Codestral, DeepSeek, llama-server",
        ProviderKind::Anthropic => "Claude models",
        ProviderKind::Google => "Gemini models",
    };
    let enabled = k != ProviderKind::Apple;
    let response = ui
        .add_enabled(enabled, egui::Button::selectable(k == current, k.title()))
        .on_hover_text(about);
    ui.label(theme::help(about));
    if response.clicked() {
        *picked = Some(k);
        ui.close();
    }
}

fn template_picker(ui: &mut Ui, template: &mut String) {
    use crate::suggestions::fim::Template;
    let shown = Template::named(template).map_or("From the model name", |t| t.name());
    egui::ComboBox::from_id_salt("fim_template")
        .selected_text(shown)
        .show_ui(ui, |ui| {
            ui.selectable_value(template, String::new(), "From the model name");
            for t in Template::ALL {
                ui.selectable_value(template, t.name().to_owned(), t.name());
            }
        });
}

/// What the local server has, asked again when it changes or on Refresh.
fn server_models(ui: &mut Ui, st: &mut ServerState, server: &Server, model: &mut String) {
    let mut wanted = Server {
        model: String::new(),
        ..server.clone()
    };
    wanted.address = wanted.address();
    let refresh = ui
        .horizontal(|ui| {
            match &st.found {
                Some(Ok(found)) => {
                    let what = match &found.version {
                        Some(v) => format!("{} {v} is running", server.kind.title()),
                        None => format!("{} is running", server.kind.title()),
                    };
                    ui.label(RichText::new(format!("● {what}")).color(theme::c().green));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(format!("● {e}")).color(theme::c().orange));
                }
                None => {
                    ui.spinner();
                }
            }
            widgets::plain(ui);
            ui.small_button("Refresh").clicked()
        })
        .inner;
    if let Some(Ok(found)) = &st.found {
        ui.vertical(|ui| {
            for m in &found.models {
                ui.horizontal(|ui| {
                    if ui.radio(*model == m.name, &m.name).clicked() {
                        *model = m.name.clone();
                    }
                    let tag = if m.fim { "FIM" } else { "chat only" };
                    ui.label(widgets::dim(tag).small());
                    if let Some(size) = m.size {
                        ui.label(widgets::dim(gigabytes(size)).small());
                    }
                });
            }
            if found.models.is_empty() {
                let pull = match server.kind {
                    ServerKind::Ollama => "No models yet. Run `ollama pull qwen2.5-coder:1.5b`",
                    ServerKind::LmStudio => "No models loaded. Load one in LM Studio",
                };
                ui.label(theme::help(pull));
            }
        });
    }
    if let Some(rx) = &st.pending
        && let Ok(result) = rx.try_recv()
    {
        st.found = Some(result);
        st.pending = None;
    }
    if refresh || st.asked.as_ref() != Some(&wanted) {
        st.asked = Some(wanted.clone());
        st.found = None;
        st.pending = Some(crate::suggestions::server::detect(wanted, ui.ctx().clone()));
    }
}

/// The models On this Mac can run, each with its download.
fn local_models(ui: &mut Ui, local: &mut crate::settings::Local) {
    use crate::suggestions::catalog;
    let c = theme::c();
    ui.vertical(|ui| {
        for p in &catalog::CATALOG {
            ui.horizontal(|ui| {
                let label = format!("{} · {}", p.tier, p.title);
                if ui.radio(local.model == p.id, label).clicked() {
                    local.model = p.id.to_owned();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let going = catalog::progress(p.id);
                    if catalog::is_installed(p) {
                        if ui.small_button("Remove").clicked() {
                            let _ = catalog::remove(p);
                            catalog::forget(p.id);
                        }
                        ui.label(
                            RichText::new(format!("{} Downloaded", icon::CHECK)).color(c.green),
                        );
                    } else if let Some(d) = going.as_ref().filter(|d| !d.finished) {
                        if ui.small_button("Cancel").clicked() {
                            catalog::cancel(p.id);
                        }
                        let share = d.done as f32 / d.total.max(1) as f32;
                        ui.add(
                            egui::ProgressBar::new(share)
                                .desired_width(140.0)
                                .text(format!("{} of {}", gigabytes(d.done), gigabytes(d.total))),
                        );
                    } else if ui.small_button("Download").clicked() {
                        local.model = p.id.to_owned();
                        catalog::start(p, ui.ctx().clone());
                    }
                });
            });
            let mut about = format!(
                "{} · {} on disk · about {} memory · Apache 2.0",
                p.about,
                gigabytes(p.size),
                gigabytes(p.memory)
            );
            if let Some(error) = catalog::progress(p.id).and_then(|d| d.error) {
                about = error;
            }
            ui.label(theme::help(&about));
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            if ui
                .radio(local.model == "custom", "Custom · a GGUF file on disk")
                .clicked()
            {
                local.model = "custom".into();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Choose File…").clicked()
                    && let Some(file) = rfd::FileDialog::new()
                        .add_filter("GGUF model", &["gguf"])
                        .pick_file()
                {
                    local.custom_path = file.display().to_string();
                    local.model = "custom".into();
                }
            });
        });
        let custom = if local.custom_path.is_empty() {
            "Not checked against a known hash: use one you trust".to_owned()
        } else {
            format!(
                "{} · not checked against a known hash: use one you trust",
                local.custom_path
            )
        };
        ui.label(theme::help(&custom));
    });
}

/// Space the models take, and where.
fn storage(ui: &mut Ui) {
    use crate::suggestions::catalog;
    let Some(dir) = catalog::dir() else { return };
    let shown = match std::env::var_os("HOME") {
        Some(home) => dir
            .strip_prefix(&home)
            .map_or(dir.display().to_string(), |rest| {
                format!("~/{}", rest.display())
            }),
        None => dir.display().to_string(),
    };
    ui.label(widgets::dim(format!(
        "{} in {shown}",
        gigabytes(catalog::used_bytes())
    )));
    widgets::plain(ui);
    if ui.small_button("Show in Finder").clicked() {
        let _ = std::fs::create_dir_all(&dir);
        crate::app::reveal(&dir);
    }
}

/// "986 MB", "4.7 GB".
pub(super) fn gigabytes(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb < 1.0 {
        format!("{:.0} MB", bytes as f64 / 1e6)
    } else {
        format!("{gb:.1} GB")
    }
}

/// After the page is drawn: apply a pick, or ask before a first cloud one.
pub(super) fn after(ctx: &egui::Context, st: &mut State, s: &mut Suggestions) {
    if let Some(k) = st.picked.take()
        && k != s.provider()
    {
        if k.is_cloud() && !s.cloud_agreed() {
            st.confirm = Some(k);
        } else {
            s.choose(k);
        }
    }
    let Some(k) = st.confirm else { return };
    let current = s.provider();
    let mut answer = None;
    let mut trial = s.clone();
    trial.choose(k);
    let host = trial.sends_to().unwrap_or_else(|| k.title().to_owned());
    egui::Modal::new(egui::Id::unique("send_code_to_cloud")).show(ctx, |ui| {
        ui.set_max_width(440.0);
        ui.label(RichText::new(format!("Send your code to {}?", k.title())).heading());
        ui.add_space(8.0);
        let now = if current.is_cloud() {
            format!("Until now suggestions came from {}.", current.title())
        } else {
            "Until now suggestions ran on this Mac.".to_owned()
        };
        ui.label(format!(
            "{now} With {}, the code around your caret goes to {host} as you type.",
            k.title()
        ));
        ui.add_space(4.0);
        ui.label(theme::help(
            ".env files, keys and lines that set a secret are still never sent. \
             You won't be asked again.",
        ));
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(format!("Use {}", k.title())).clicked() {
                answer = Some(true);
            }
            if ui.button(format!("Keep {}", current.title())).clicked() {
                answer = Some(false);
            }
        });
    });
    match answer {
        Some(true) => {
            s.cloud_ok = true;
            s.choose(k);
            st.confirm = None;
        }
        Some(false) => st.confirm = None,
        None => {}
    }
}
