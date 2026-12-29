//! Settings › Code Suggestions: one provider at a time (#20). The picker
//! splits Local from Cloud; each provider has its own group; the first
//! switch to a cloud provider asks once.
use super::{
    Control, Group, ModelPicker, Pane, Row, acceptance_text, check, row, text_field, usage_text,
};
use crate::settings::{
    Acceptance, ProviderKind, Remote, Server, ServerKind, SuggestionAcceptance, SuggestionUsage,
    Suggestions,
};
use crate::suggestions::apple;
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
    pub(super) picked: Option<ProviderKind>,
    /// A cloud provider waiting for an answer to "Send your code to …?".
    pub(super) confirm: Option<ProviderKind>,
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
    acceptance: &'a mut SuggestionAcceptance,
    st: &'a mut State,
) -> Vec<Group<'a>> {
    let kind = s.provider();
    let label = s.model_label();
    let sends = s.sends_to();
    let chat_query = query(s, ProviderKind::Chat);
    let fim_query = query(s, ProviderKind::Fim);
    let anthropic_query = query(s, ProviderKind::Anthropic);
    let google_query = query(s, ProviderKind::Google);
    // What On this Mac still needs, or None when it can run.
    let local_status = s
        .missing()
        .map(|m| m.trim_end_matches(" in Settings › AI Profiles").to_owned());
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
        local,
        ..
    } = s;
    let State { models, picked, .. } = st;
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
        None => None,
        Some(ProviderKind::Chat) => {
            banner(&mut rows);
            rows.push(row(
                "Endpoint",
                ENDPOINT_HELP,
                text_field(endpoint, "https://api.x.ai/v1"),
            ));
            rows.push(key_row(api_key));
            rows.push(model_row(models, chat_query, model, "Choose a model"));
            rows.push(tokens_row(usage));
            Some("OpenAI-compatible")
        }
        Some(ProviderKind::Fim) => {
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
            Some("FIM endpoint")
        }
        Some(ProviderKind::Anthropic) => {
            banner(&mut rows);
            rows.push(key_row(&mut anthropic.api_key));
            rows.push(model_row(
                models,
                anthropic_query,
                &mut anthropic.model,
                crate::suggestions::anthropic::DEFAULT_MODEL,
            ));
            rows.push(tokens_row(usage));
            Some("Anthropic")
        }
        Some(ProviderKind::Google) => {
            banner(&mut rows);
            rows.push(key_row(&mut google.api_key));
            rows.push(model_row(
                models,
                google_query,
                &mut google.model,
                "Choose a model",
            ));
            rows.push(tokens_row(usage));
            Some("Google")
        }
        Some(ProviderKind::Local) => {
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
            Some("Model on this Mac")
        }
        Some(ProviderKind::Apple) => {
            rows.push(row("Status", APPLE_HELP, |ui: &mut Ui| apple_status(ui)));
            Some("Apple Intelligence")
        }
    };
    if let Some(label) = label {
        rows.push(acceptance_row(acceptance, label));
    }
    if let Some(title) = title {
        out.push(Group {
            pane: Pane::Suggestions,
            title: Some(title),
            rows,
        });
    }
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

/// The model in use's acceptance, for search (#35).
fn acceptance_row(acceptance: &mut SuggestionAcceptance, model: String) -> Row<'_> {
    row(
        "Suggestions accepted",
        "Taken with Tab, out of those shown, counted on this Mac. No code is kept",
        move |ui: &mut Ui| {
            let counts = acceptance.models.get(&model).copied().unwrap_or_default();
            ui.label(widgets::dim(acceptance_text(&counts)))
                .on_hover_text(&model);
            widgets::plain(ui);
            if ui
                .small_button("Reset")
                .on_hover_text("Start counting again from zero, for every model")
                .clicked()
            {
                acceptance.reset();
            }
        },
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
    let lines = |ui: &mut Ui, lines: &mut u32| {
        let mut v = (*lines).min(1_000) as f32;
        widgets::stepper(ui, &mut v, 0.0..=1_000.0, 10.0, |v| format!("{v:.0} lines"));
        *lines = v as u32;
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
            "Lines before / after the caret",
            "Code sent around the caret. The file's package and imports always go too",
            move |ui: &mut Ui| {
                lines(ui, before);
                lines(ui, after);
            },
        ),
    ]
}

/// The provider field: a dot (green local, orange cloud) and its name;
/// clicked, the list grouped Local then Cloud.
fn picker(ui: &mut Ui, kind: Option<ProviderKind>, picked: &mut Option<ProviderKind>) {
    let c = theme::c();
    let dot = |k: Option<ProviderKind>| match k {
        Some(k) if k.is_cloud() => c.orange,
        Some(_) => c.green,
        None => c.text_dim,
    };
    let title = kind.map_or(NO_PROVIDER, ProviderKind::title);
    let text = egui::text::LayoutJob::default();
    let mut job = text;
    let font = egui::TextStyle::Body.resolve(ui.style());
    job.append("● ", 0.0, egui::TextFormat::simple(font.clone(), dot(kind)));
    job.append(title, 0.0, egui::TextFormat::simple(font.clone(), c.text));
    job.append(
        &format!("   {}", icon::CARET_DOWN),
        0.0,
        egui::TextFormat::simple(font, c.text_dim),
    );
    let button = ui.add(egui::Button::new(job).min_size(vec2(260.0, 0.0)));
    button.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Button, true, "Provider");
        info.current_text_value = Some(title.to_owned());
        info
    });
    egui::Popup::menu(&button).show(|ui| {
        ui.set_min_width(320.0);
        let heading = |ui: &mut Ui, text: &str, colour| {
            ui.label(RichText::new(text).small().color(colour));
        };
        heading(ui, "LOCAL · STAYS ON THIS MAC", c.green);
        for k in [ProviderKind::Local, ProviderKind::Apple] {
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

fn option(
    ui: &mut Ui,
    k: ProviderKind,
    current: Option<ProviderKind>,
    picked: &mut Option<ProviderKind>,
) {
    let about = match k {
        ProviderKind::Local => "A small coding model, downloaded once",
        ProviderKind::Apple => &apple_about(),
        ProviderKind::Chat => CHAT_ABOUT,
        ProviderKind::Fim => "Fill-in-the-middle: Codestral, DeepSeek, llama-server",
        ProviderKind::Anthropic => "Claude models",
        ProviderKind::Google => "Gemini models",
    };
    let enabled = k != ProviderKind::Apple || apple::status().is_none();
    let response = ui
        .add_enabled(
            enabled,
            egui::Button::selectable(Some(k) == current, k.title()),
        )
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

// ---- The page, as designed (docs: the Code Suggestions boards, #20) ----

use super::{Highlight, SettingsUi};
use egui::text::LayoutJob;
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, Sense, Stroke, TextFormat,
};

/// A row's name and its help, in points from the interface font size.
pub(super) const LABEL_SIZE: f32 = 1.0;
pub(super) const HELP_SIZE: f32 = -1.0;
/// The space between a row's words and its control.
const ROW_GAP: f32 = 24.0;

// The Settings card style, signed off 2026-12-27 and locked by
// `card_style_is_locked`: every Settings page draws its rows with these.
// See docs/design.md, "Settings cards".
/// A card's corners.
pub(super) const CARD_RADIUS: u8 = 10;
/// Inside a card of rows: across, down.
pub(super) const CARD_MARGIN: (i8, i8) = (18, 6);
/// Above and below each row's words.
pub(super) const ROW_PAD: f32 = 12.0;
/// The on/off switch.
pub(super) const SWITCH: egui::Vec2 = vec2(40.0, 22.0);
/// Between the letters of a caption.
pub(super) const CAPTION_SPACING: f32 = 1.0;

/// The page's text: the interface font, `delta` points from its size.
pub(super) fn text_font(delta: f32) -> FontId {
    theme::interface_font(delta)
}

pub(super) fn job(parts: &[(&str, f32, Color32)]) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (text, size, colour) in parts {
        job.append(text, 0.0, TextFormat::simple(text_font(*size), *colour));
    }
    job
}

/// Help under a row's name, wrapped.
pub(super) fn help_text(ui: &mut Ui, text: impl Into<egui::WidgetText>) {
    ui.add(egui::Label::new(text).wrap().selectable(false));
}

pub(super) fn help_rich(text: &str) -> RichText {
    RichText::new(text)
        .font(text_font(HELP_SIZE))
        .color(theme::c().text_dim)
}

/// "MODEL ON THIS MAC": small, spaced capitals above a card.
pub(super) fn caption_job(text: &str, colour: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut format = TextFormat::simple(text_font(HELP_SIZE), colour);
    format.extra_letter_spacing = CAPTION_SPACING;
    job.append(text, 0.0, format);
    job
}

pub(super) fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(22.0);
    ui.add(egui::Label::new(caption_job(text, theme::c().text_dim)).selectable(false));
    ui.add_space(8.0);
}

/// A rounded card holding rows (or a list, with `list` padding).
pub(super) fn card<R>(ui: &mut Ui, list: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let margin = if list {
        Margin::same(8)
    } else {
        Margin::symmetric(CARD_MARGIN.0, CARD_MARGIN.1)
    };
    Frame::new()
        .fill(theme::c().group_bg)
        .corner_radius(CARD_RADIUS)
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        })
        .inner
}

/// The rows of one card: a hairline between them, and the reveal flash.
pub(super) struct Rows<'h> {
    first: bool,
    highlight: &'h mut Option<Highlight>,
    /// How far the words of the rows that follow are set in.
    indent: f32,
}

impl<'h> Rows<'h> {
    pub(super) fn new(highlight: &'h mut Option<Highlight>) -> Self {
        Self {
            first: true,
            highlight,
            indent: 0.0,
        }
    }

    /// Set the rows that follow in by `by`, as settings under a switch.
    pub(super) fn indent(&mut self, by: f32) {
        self.indent = by;
    }

    /// A row across the whole card, with no name column: a notice, a list.
    pub(super) fn block(&mut self, ui: &mut Ui, label: &str, draw: impl FnOnce(&mut Ui)) {
        self.hairline(ui);
        super::flash_row(ui, label, self.highlight, |ui| {
            ui.add_space(ROW_PAD);
            draw(ui);
            ui.add_space(ROW_PAD);
        });
    }

    fn hairline(&mut self, ui: &mut Ui) {
        if !self.first {
            let x = ui.max_rect().x_range();
            let y = ui.cursor().top();
            ui.painter()
                .hline(x, y, Stroke::new(1.0, theme::c().hairline));
        }
        self.first = false;
    }

    /// One setting: its name and help on the left, the control (in a
    /// `width`-wide column) on the right, centred on the words.
    pub(super) fn row(
        &mut self,
        ui: &mut Ui,
        label: &'static str,
        help: impl Into<egui::WidgetText>,
        width: f32,
        control: impl FnOnce(&mut Ui),
    ) {
        self.hairline(ui);
        let help = help.into();
        super::flash_row(ui, label, self.highlight, |ui| {
            ui.add_space(ROW_PAD);
            let indent = self.indent;
            let full = ui.available_width() - indent;
            let words = (full - width - ROW_GAP).max(140.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(indent);
                let left = ui
                    .allocate_ui_with_layout(vec2(words, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(words);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new(label)
                                    .font(text_font(LABEL_SIZE))
                                    .color(theme::c().text),
                            )
                            .selectable(false),
                        );
                        if !help.is_empty() {
                            help_text(ui, help);
                        }
                    })
                    .response
                    .rect;
                ui.add_space(ROW_GAP);
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), left.height()),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.set_min_height(left.height());
                        ui.spacing_mut().item_spacing.x = 8.0;
                        field_style(ui);
                        control(ui);
                    },
                );
            });
            ui.add_space(ROW_PAD);
        });
    }
}

/// The width last measured for the control keyed `id`, for its row's
/// control column; `fallback` before it has been drawn.
pub(super) fn measured(ui: &Ui, id: egui::Id, fallback: f32) -> f32 {
    ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(fallback)
}

/// Draws `add` left to right, its right edge on the row's right edge.
/// Its width is measured on the first frame (drawn unseen) and kept under
/// `id`, so controls of any width line up on the right as the switches do.
pub(super) fn flush_right(ui: &mut Ui, id: egui::Id, add: impl FnOnce(&mut Ui)) {
    let known = ui.data(|d| d.get_temp::<f32>(id));
    let area = ui.available_rect_before_wrap();
    let width = known.unwrap_or(area.width()).min(area.width());
    let rect = egui::Rect::from_min_max(egui::pos2(area.right() - width, area.top()), area.max);
    let mut builder = egui::UiBuilder::new()
        .max_rect(rect)
        .layout(Layout::left_to_right(Align::Center));
    if known.is_none() {
        builder = builder.sizing_pass().invisible();
    }
    let used = ui.scope_builder(builder, add).response.rect.width();
    if known.is_none_or(|w| (w - used).abs() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
}

/// Fields as in the design: dark, outlined, rounded.
pub(super) fn field_style(ui: &mut Ui) {
    let c = theme::c();
    let edge = Stroke::new(1.0, c.control_edge);
    let v = ui.visuals_mut();
    v.extreme_bg_color = c.window_bg;
    v.text_edit_bg_color = Some(c.window_bg);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.bg_stroke = edge;
        w.corner_radius = CornerRadius::same(crate::design::CONTROL_RADIUS as u8);
    }
    v.widgets.inactive.weak_bg_fill = c.window_bg;
    v.widgets.inactive.bg_fill = c.window_bg;
    ui.spacing_mut().button_padding = vec2(10.0, 5.0);
}

/// A grey rounded button, as the design's Remove, Refresh and Download.
pub(super) fn button(ui: &mut Ui, text: &str) -> egui::Response {
    let c = theme::c();
    ui.add(
        egui::Button::new(RichText::new(text).font(text_font(0.0)).color(c.text))
            .fill(c.control)
            .corner_radius(crate::design::CONTROL_RADIUS as u8)
            .min_size(vec2(0.0, 28.0)),
    )
}

/// The design's on/off switch: 40×22, the knob sliding right.
pub(super) fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> egui::Response {
    let c = theme::c();
    let (rect, mut response) = ui.allocate_exact_size(SWITCH, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool(response.id, *on);
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same((SWITCH.y / 2.0) as u8),
        c.control.lerp_to_gamma(c.accent, t),
    );
    let r = SWITCH.y / 2.0;
    let x = egui::lerp(rect.left() + r..=rect.right() - r, t);
    painter.circle_filled(egui::pos2(x, rect.center().y), r - 2.0, c.text);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, label));
    response
}

fn dot(ui: &Ui, center: egui::Pos2, colour: Color32) {
    ui.painter().circle_filled(center, 4.0, colour);
}

fn dot_colour(kind: ProviderKind) -> Color32 {
    if kind.is_cloud() {
        theme::c().orange
    } else {
        theme::c().green
    }
}

/// OpenAI-compatible in the provider list: Ollama and LM Studio are in it.
const CHAT_ABOUT: &str = "OpenAI, xAI, Groq… or Ollama, LM Studio here";
const ENDPOINT_HELP: &str = "API base URL including /v1, or the full /chat/completions URL. \
     Ollama and LM Studio fill in theirs on this Mac";

/// The dot for the provider in use: OpenAI-compatible is green when its
/// endpoint is on this Mac.
fn dot_for(s: &Suggestions, kind: ProviderKind) -> Color32 {
    if kind == ProviderKind::Chat && s.endpoint_on_this_mac() {
        theme::c().green
    } else {
        dot_colour(kind)
    }
}

/// What the provider field shows before one is chosen.
const NO_PROVIDER: &str = "Choose a provider";

/// What the provider field shows: On this Mac names its model.
fn provider_text(s: &Suggestions) -> String {
    match s.provider() {
        None => NO_PROVIDER.to_owned(),
        Some(ProviderKind::Local) => {
            let model = match crate::suggestions::catalog::find(&s.local.model) {
                Some(p) => p.title,
                None if s.local.model == "custom" => "your GGUF file",
                None => "Choose a model",
            };
            format!("On this Mac · {model}")
        }
        Some(kind) => kind.title().to_owned(),
    }
}

/// The line under "Provider", for the one chosen.
fn provider_help(kind: Option<ProviderKind>) -> &'static str {
    let Some(kind) = kind else {
        return "None yet: suggestions stay off until you choose one and set it up";
    };
    match kind {
        ProviderKind::Local => {
            "Local: suggestions run here on the GPU, with no account and no network"
        }
        ProviderKind::Apple => "Local: Apple's on-device model, through macOS's fm tool",
        ProviderKind::Chat => {
            "Any OpenAI-compatible endpoint: in the cloud with your own API key, \
             or Ollama and LM Studio on this Mac"
        }
        ProviderKind::Fim => "Cloud: a fill-in-the-middle endpoint, with your own API key",
        ProviderKind::Anthropic => "Cloud: Anthropic's models, with your own API key",
        ProviderKind::Google => "Cloud: Google's Gemini models, with your own API key",
    }
}

fn provider_about(k: ProviderKind) -> String {
    let about = match k {
        ProviderKind::Local => "A small coding model, downloaded once",
        ProviderKind::Apple => return apple_about(),
        ProviderKind::Chat => CHAT_ABOUT,
        ProviderKind::Fim => "Fill-in-the-middle: Codestral, DeepSeek",
        ProviderKind::Anthropic => "Claude models",
        ProviderKind::Google => "Gemini models",
    };
    about.into()
}

/// The provider field (320 wide, a dot, the name, a chevron) and its list.
pub(super) fn provider_field(
    ui: &mut Ui,
    s: &Suggestions,
    picked: &mut Option<ProviderKind>,
    label: &str,
) {
    let c = theme::c();
    let kind = s.provider();
    let text = provider_text(s);
    let (rect, response) = ui.allocate_exact_size(vec2(320.0, 34.0), Sense::click());
    let fill = if response.hovered() {
        c.hover_bg
    } else {
        c.window_bg
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        fill,
        Stroke::new(1.0, c.control_edge),
        egui::StrokeKind::Inside,
    );
    dot(
        ui,
        egui::pos2(rect.left() + 14.0, rect.center().y),
        kind.map_or(c.text_dim, |k| dot_for(s, k)),
    );
    // Cut with "…" before the caret: a model's name can be long.
    let mut words = LayoutJob::simple_singleline(text.clone(), text_font(0.0), c.text);
    words.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 26.0 - 34.0);
    let words = ui.painter().layout_job(words);
    let at = egui::pos2(rect.left() + 26.0, rect.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, c.text);
    ui.painter().text(
        egui::pos2(rect.right() - 14.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        icon::CARET_DOWN,
        theme::interface_icons(1.0),
        c.text_dim,
    );
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Button, true, label);
        info.current_text_value = Some(text.clone());
        info
    });
    let frame = widgets::popup_frame();
    egui::Popup::menu(&response)
        .frame(frame)
        .width(380.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            widgets::popup_caption(ui, "Local · stays on this Mac", c.green);
            for k in [ProviderKind::Local, ProviderKind::Apple] {
                choice(ui, k, kind, picked);
            }
            widgets::popup_divider(ui);
            widgets::popup_caption(ui, "Cloud · sends your code", c.orange);
            for k in [
                ProviderKind::Chat,
                ProviderKind::Fim,
                ProviderKind::Anthropic,
                ProviderKind::Google,
            ] {
                choice(ui, k, kind, picked);
            }
        });
}

/// One provider in the list: a dot, its name, a line about it.
fn choice(
    ui: &mut Ui,
    k: ProviderKind,
    current: Option<ProviderKind>,
    picked: &mut Option<ProviderKind>,
) {
    let current = current == Some(k);
    let c = theme::c();
    let enabled = k != ProviderKind::Apple || apple::status().is_none();
    let about = provider_about(k);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), sense);
    let fill = if current {
        c.accent_fill
    } else if enabled && response.hovered() {
        c.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    let fade = |colour: Color32| {
        if enabled {
            colour
        } else {
            colour.gamma_multiply(0.55)
        }
    };
    dot(
        ui,
        egui::pos2(rect.left() + 16.0, rect.center().y),
        fade(dot_colour(k)),
    );
    let x = rect.left() + 32.0;
    ui.painter().text(
        egui::pos2(x, rect.top() + 9.0),
        egui::Align2::LEFT_TOP,
        k.title(),
        text_font(LABEL_SIZE),
        fade(c.text),
    );
    ui.painter().text(
        egui::pos2(x, rect.top() + 29.0),
        egui::Align2::LEFT_TOP,
        &about,
        text_font(HELP_SIZE),
        fade(c.text_dim),
    );
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::selected(egui::Role::Button, enabled, current, k.title());
        info.current_text_value = Some(about.clone());
        info
    });
    if response.clicked() {
        *picked = Some(k);
        ui.close();
    }
}

/// "Code you edit is sent to api.anthropic.com".
/// Where code goes. Until you agree, it says where it would go, with
/// Allow: true when that was clicked.
pub(super) fn banner(ui: &mut Ui, host: &str, agreed: bool) -> bool {
    let c = theme::c();
    let mut allow = false;
    ui.add_space(12.0);
    Frame::new()
        .fill(theme::mix(c.island_bg, c.orange, 0.12))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(
                    RichText::new(icon::CLOUD)
                        .font(theme::interface_icons(5.0))
                        .color(c.orange),
                );
                let text = if agreed {
                    format!("Code you edit is sent to {host}")
                } else {
                    format!("Code you edit would go to {host}. Nothing is sent until you allow it")
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(text_font(0.0))
                            .color(theme::mix(c.orange, c.text, 0.5)),
                    )
                    .wrap()
                    .selectable(false),
                );
                if !agreed {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        allow = button(ui, "Allow").clicked();
                    });
                }
            });
        });
    allow
}

/// A clickable row in a list card: selected ones are tinted. Returns the
/// row's response and the inner rect to draw in.
fn list_row(ui: &mut Ui, height: f32, selected: bool, label: &str) -> (egui::Response, egui::Rect) {
    let c = theme::c();
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let fill = if selected {
        c.accent_fill
    } else if response.hovered() {
        c.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    // The ring of a radio button.
    let centre = egui::pos2(rect.left() + 22.0, rect.top() + 21.0);
    let ring = if selected { c.accent } else { c.text_dim };
    ui.painter()
        .circle_stroke(centre, 7.0, Stroke::new(2.0, ring));
    if selected {
        ui.painter().circle_filled(centre, 3.0, c.accent);
    }
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
    (response, rect.shrink2(vec2(14.0, 12.0)))
}

/// The page when not searching.
pub(super) fn page(ui: &mut Ui, state: &mut SettingsUi, settings: &mut crate::settings::Settings) {
    let c = theme::c();
    let s = &mut settings.suggestions;
    let usage = &mut settings.suggestion_usage;
    let acceptance = &mut settings.suggestion_acceptance;
    let st = &mut state.suggest;
    let highlight = &mut state.highlight;
    let kind = s.provider();

    ui.set_max_width(ui.available_width().min(900.0));
    ui.add(
        egui::Label::new(job(&[
            ("Choose one provider. ", 0.0, c.text_dim),
            ("Local", 0.0, c.green),
            (" ones keep your code on this Mac; ", 0.0, c.text_dim),
            ("cloud", 0.0, c.orange),
            (" ones send it to them as you type.", 0.0, c.text_dim),
        ]))
        .wrap()
        .selectable(false),
    );
    ui.add_space(6.0);
    ui.add(
        egui::Label::new(
            RichText::new(
                "Never sent to any provider: .env files, keys or credentials. Lines that look like secrets are hidden from a cloud provider.",
            )
            .font(text_font(0.0))
            .color(c.text_dim),
        )
        .wrap()
        .selectable(false),
    );
    ui.add_space(18.0);

    card(ui, false, |ui| {
        let mut rows = Rows::new(highlight);
        rows.row(
            ui,
            "Enable suggestions",
            help_rich("Tab accepts; Esc dismisses"),
            40.0,
            |ui| {
                toggle(ui, &mut s.enabled, "Enable suggestions");
            },
        );
        let shown = s.clone();
        rows.row(
            ui,
            "Provider",
            help_rich(provider_help(kind)),
            320.0,
            |ui| {
                provider_field(ui, &shown, &mut st.picked, "Provider");
            },
        );
    });
    if let Some(host) = s.sends_to()
        && banner(ui, &host, s.cloud_agreed())
        && let Some(k) = kind
    {
        st.confirm = Some(k);
    }

    match kind {
        None => {}
        Some(ProviderKind::Local) => local_section(ui, s, highlight),
        Some(ProviderKind::Apple) => {
            caption(ui, "APPLE INTELLIGENCE");
            card(ui, false, |ui| {
                Rows::new(highlight).row(ui, "Status", help_rich(APPLE_HELP), 200.0, apple_status);
            });
        }
        Some(cloud) => cloud_section(ui, cloud, s, usage, st, highlight),
    }
    let label = s.model_label();
    if label.is_some() || !acceptance.models.is_empty() {
        acceptance_section(ui, acceptance, label.as_deref(), highlight);
    }

    caption(ui, "WHEN TO ASK");
    let delay_help = match kind {
        Some(ProviderKind::Chat) if s.endpoint_on_this_mac() => {
            "Pause after typing before asking. 200 ms suits a model on this Mac"
        }
        Some(k) if k.is_cloud() => {
            "Pause after typing before asking. Cloud answers take longer, so 650 ms"
        }
        _ => "Pause after typing before asking. Local models answer fast, so 200 ms suits them",
    };
    card(ui, false, |ui| {
        let mut rows = Rows::new(highlight);
        rows.row(
            ui,
            "Automatic suggestions",
            help_rich("Ask after a pause in typing. Off: only the trigger shortcut asks"),
            40.0,
            |ui| {
                toggle(ui, &mut s.automatic, "Automatic suggestions");
            },
        );
        rows.row(ui, "Suggestion delay", help_rich(delay_help), 110.0, |ui| {
            ui.add_sized(
                vec2(110.0, 30.0),
                egui::DragValue::new(&mut s.delay_ms)
                    .range(0..=10_000)
                    .speed(10)
                    .suffix(" ms"),
            );
        });
        rows.row(
            ui,
            "Trigger shortcut",
            help_rich("Asks for a suggestion straight away"),
            140.0,
            |ui| {
                widgets::shortcut_recorder(ui, &mut s.trigger_shortcut, "suggestion_trigger");
            },
        );
        rows.row(
            ui,
            "Lines before / after the caret",
            help_rich("Code sent around the caret. The file's package and imports always go too"),
            140.0,
            |ui| {
                // Right to left: after, then before.
                for (lines, name) in [
                    (&mut s.lines_after, "Lines after the caret"),
                    (&mut s.lines_before, "Lines before the caret"),
                ] {
                    ui.add_sized(
                        vec2(56.0, 30.0),
                        egui::DragValue::new(lines).range(0..=1_000).speed(1),
                    )
                    .on_hover_text(name);
                }
            },
        );
    });
    ui.add_space(24.0);
}

/// How often each model's suggestions are taken (#35): the one in use
/// first, then the rest, most shown first.
fn acceptance_section(
    ui: &mut Ui,
    acceptance: &mut SuggestionAcceptance,
    current: Option<&str>,
    highlight: &mut Option<Highlight>,
) {
    let c = theme::c();
    let mut models: Vec<(String, Acceptance)> = acceptance
        .models
        .iter()
        .map(|(m, a)| (m.clone(), *a))
        .collect();
    models.sort_by_key(|(m, a)| (Some(m.as_str()) != current, std::cmp::Reverse(a.shown)));
    if let Some(current) = current
        && !models.iter().any(|(m, _)| m == current)
    {
        models.insert(0, (current.to_owned(), Acceptance::default()));
    }
    let since = if acceptance.since > 0 {
        format!(" Since {}.", super::date(acceptance.since))
    } else {
        String::new()
    };
    caption(ui, "HOW OFTEN THEY'RE TAKEN");
    card(ui, false, |ui| {
        let mut rows = Rows::new(highlight);
        rows.row(
            ui,
            "Suggestions accepted",
            help_rich(&format!(
                "Taken with Tab, out of those shown. Esc or typing on counts as \
                 dismissed. Counted on this Mac; no code is kept.{since}"
            )),
            120.0,
            |ui| {
                if button(ui, "Reset")
                    .on_hover_text("Start counting again from zero, for every model")
                    .clicked()
                {
                    acceptance.reset();
                }
            },
        );
        ui.add_space(4.0);
        for (model, counts) in &models {
            let in_use = Some(model.as_str()) == current;
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                let name = RichText::new(model).font(text_font(-0.5));
                ui.label(if in_use {
                    name.color(c.text)
                } else {
                    name.color(c.text_dim)
                });
                if in_use {
                    ui.label(widgets::dim("in use").small());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(12.0);
                    let rate = counts
                        .rate()
                        .map_or_else(|| "–".to_owned(), |r| format!("{r}%"));
                    ui.label(RichText::new(rate).font(text_font(0.0)).color(c.text));
                    ui.label(
                        widgets::dim(format!(
                            "{} of {} · {} dismissed",
                            counts.accepted, counts.shown, counts.dismissed
                        ))
                        .small(),
                    );
                });
            });
            ui.add_space(6.0);
        }
    });
}

pub(super) fn local_section(ui: &mut Ui, s: &mut Suggestions, highlight: &mut Option<Highlight>) {
    use crate::suggestions::catalog;
    let c = theme::c();
    let status = s
        .missing()
        .map(|m| m.trim_end_matches(" in Settings › AI Profiles").to_owned());
    let local = &mut s.local;
    caption(ui, "MODEL ON THIS MAC");
    card(ui, true, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for p in &catalog::CATALOG {
            let selected = local.model == p.id;
            let going = catalog::progress(p.id).filter(|d| !d.finished);
            let installed = catalog::is_installed(p);
            let error = catalog::progress(p.id).and_then(|d| d.error);
            let title = format!("{} · {}", p.tier, p.title);
            let (response, inner) = list_row(ui, 66.0, selected, &title);
            let mut ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner.with_min_x(inner.left() + 30.0))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            // The buttons on the right first, so the words get what's left.
            let right = ui
                .with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if installed {
                        if button(ui, "Remove").clicked() {
                            let _ = catalog::remove(p);
                            catalog::forget(p.id);
                        }
                        // The tick from the icon font: monospace has no such glyph.
                        let mut done = LayoutJob::default();
                        done.append(
                            icon::CHECK,
                            0.0,
                            TextFormat::simple(theme::interface_icons(HELP_SIZE), c.green),
                        );
                        done.append(
                            " Downloaded",
                            0.0,
                            TextFormat::simple(text_font(HELP_SIZE), c.green),
                        );
                        ui.add(egui::Label::new(done).selectable(false));
                    } else if going.is_some() {
                        if button(ui, "Cancel").clicked() {
                            catalog::cancel(p.id);
                        }
                    } else if button(ui, "Download").clicked() {
                        local.model = p.id.to_owned();
                        catalog::start(p, ui.ctx().clone());
                    }
                })
                .response
                .rect;
            let words = egui::Rect::from_min_max(
                inner.left_top() + vec2(30.0, 0.0),
                egui::pos2(right.left() - 14.0, inner.bottom()),
            );
            let mut w = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(words)
                    .layout(Layout::top_down(Align::Min)),
            );
            w.spacing_mut().item_spacing.y = 6.0;
            let (tag, tag_colour) = if p.follows_prompts {
                ("   FOLLOWS PROMPTS", c.accent)
            } else {
                ("   COMPLETES CODE", c.green)
            };
            w.add(
                egui::Label::new(job(&[
                    (p.tier, LABEL_SIZE, c.text),
                    (&format!(" · {}", p.title), LABEL_SIZE, c.text_dim),
                    (tag, HELP_SIZE - 1.0, tag_colour),
                ]))
                .selectable(false)
                .truncate(),
            );
            let about = if let Some(d) = &going {
                let share = d.done as f32 / d.total.max(1) as f32;
                let (bar, _) =
                    w.allocate_exact_size(vec2(w.available_width(), 6.0), Sense::hover());
                w.painter()
                    .rect_filled(bar, CornerRadius::same(3), c.control);
                let mut done = bar;
                done.set_width(bar.width() * share);
                w.painter()
                    .rect_filled(done, CornerRadius::same(3), c.accent);
                help_rich(&format!(
                    "Downloading from Hugging Face · {} of {} · checked with SHA-256 when done",
                    gigabytes(d.done),
                    gigabytes(d.total)
                ))
            } else if let Some(error) = error {
                RichText::new(error)
                    .font(text_font(HELP_SIZE))
                    .color(c.orange)
            } else {
                help_rich(&format!(
                    "{} · {} on disk · about {} memory · Apache 2.0",
                    p.about,
                    gigabytes(p.size),
                    gigabytes(p.memory)
                ))
            };
            w.add(egui::Label::new(about).selectable(false).truncate());
            if response.clicked() {
                local.model = p.id.to_owned();
            }
        }
        // Your own file.
        let selected = local.model == "custom";
        let (response, inner) = list_row(ui, 66.0, selected, "Custom · a GGUF file on disk");
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner.with_min_x(inner.left() + 30.0))
                .layout(Layout::right_to_left(Align::Center)),
        );
        if button(&mut row, "Choose File…").clicked()
            && let Some(file) = rfd::FileDialog::new()
                .add_filter("GGUF model", &["gguf"])
                .pick_file()
        {
            local.custom_path = file.display().to_string();
            local.model = "custom".into();
        }
        let right = row.min_rect().left();
        let mut w = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    inner.left_top() + vec2(30.0, 0.0),
                    egui::pos2(right - 14.0, inner.bottom()),
                ))
                .layout(Layout::top_down(Align::Min)),
        );
        w.spacing_mut().item_spacing.y = 6.0;
        w.add(
            egui::Label::new(job(&[
                ("Custom", LABEL_SIZE, c.text),
                (" · a GGUF file on disk", LABEL_SIZE, c.text_dim),
            ]))
            .selectable(false),
        );
        let custom = if local.custom_path.is_empty() {
            "Not checked against a known hash: use one you trust".to_owned()
        } else {
            format!("{} · not checked against a known hash", local.custom_path)
        };
        w.add(
            egui::Label::new(help_rich(&custom))
                .selectable(false)
                .truncate(),
        );
        if response.clicked() {
            local.model = "custom".into();
        }
    });
    // Storage and status: two quiet lines under the card.
    ui.add_space(10.0);
    super::flash_row(ui, "Storage", highlight, |ui| {
        let Some(dir) = catalog::dir() else { return };
        let shown = match std::env::var_os("HOME") {
            Some(home) => dir
                .strip_prefix(&home)
                .map_or(dir.display().to_string(), |rest| {
                    format!("~/{}", rest.display())
                }),
            None => dir.display().to_string(),
        };
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(help_rich(&format!(
                    "Models use {} in {shown}",
                    gigabytes(catalog::used_bytes())
                )))
                .selectable(false),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let link = egui::Button::new(
                    RichText::new("Show in Finder")
                        .font(text_font(HELP_SIZE))
                        .color(c.accent),
                )
                .frame(false);
                if ui.add(link).clicked() {
                    let _ = std::fs::create_dir_all(&dir);
                    crate::app::reveal(&dir);
                }
            });
        });
    });
    ui.add_space(8.0);
    super::flash_row(ui, "Status", highlight, |ui| {
        let (colour, text) = match &status {
            None => (c.green, "Ready · runs on Metal".to_owned()),
            Some(need) => (c.orange, need.clone()),
        };
        let text_colour = if status.is_none() {
            c.text_dim
        } else {
            c.orange
        };
        ui.add(
            egui::Label::new(job(&[
                ("● ", HELP_SIZE, colour),
                (&text, HELP_SIZE, text_colour),
            ]))
            .selectable(false),
        );
    });
}

/// The models of the server an endpoint on this Mac stands for (Ollama,
/// LM Studio or another), asked again when it changes or on Refresh.
fn server_models(ui: &mut Ui, s: &mut Suggestions, st: &mut State) {
    let c = theme::c();
    let found = &mut st.server;
    let wanted = crate::settings::Server::on_this_mac(&s.endpoint, "", &s.api_key);
    if let Some(rx) = &found.pending
        && let Ok(result) = rx.try_recv()
    {
        found.found = Some(result);
        found.pending = None;
    }
    let title = wanted.kind.title();
    let status: egui::WidgetText = match &found.found {
        Some(Ok(f)) => {
            let n = f.models.len();
            let models = if n == 1 {
                "1 model".to_owned()
            } else {
                format!("{n} models")
            };
            job(&[
                ("● ", HELP_SIZE, c.green),
                (
                    &match &f.version {
                        Some(v) => format!("{title} {v} is running on this Mac · {models}"),
                        None => format!("{title} is running on this Mac · {models}"),
                    },
                    HELP_SIZE,
                    c.green,
                ),
            ])
            .into()
        }
        Some(Err(e)) => job(&[("● ", HELP_SIZE, c.orange), (e, HELP_SIZE, c.orange)]).into(),
        None => help_rich(&format!("Looking for {title}…")).into(),
    };
    // MODEL, with Refresh at the end of the caption.
    ui.add_space(22.0);
    let refresh = ui
        .horizontal(|ui| {
            ui.add(egui::Label::new(caption_job("MODEL", c.text_dim)).selectable(false));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                button(ui, "Refresh").clicked()
            })
            .inner
        })
        .inner;
    ui.add(egui::Label::new(status).wrap().selectable(false));
    ui.add_space(8.0);
    let model = &mut s.model;
    card(ui, true, |ui| match &found.found {
        Some(Ok(f)) if !f.models.is_empty() => {
            ui.spacing_mut().item_spacing.y = 2.0;
            for m in &f.models {
                let selected = *model == m.name;
                let (response, inner) = list_row(ui, 42.0, selected, &m.name);
                let mut row = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(
                            inner
                                .with_min_x(inner.left() + 30.0)
                                .expand2(vec2(0.0, 4.0)),
                        )
                        .layout(Layout::right_to_left(Align::Center)),
                );
                row.spacing_mut().item_spacing.x = 14.0;
                let size = m.size.map(gigabytes).unwrap_or_default();
                row.add_sized(
                    vec2(70.0, 18.0),
                    egui::Label::new(help_rich(&size)).selectable(false),
                );
                let (tag, fill, text) = if m.fim {
                    ("FIM", theme::mix(c.group_bg, c.green, 0.15), c.green)
                } else {
                    ("chat only", c.control, c.label)
                };
                Frame::new()
                    .fill(fill)
                    .corner_radius(5)
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(&mut row, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(tag).font(text_font(HELP_SIZE)).color(text),
                            )
                            .selectable(false),
                        );
                    });
                row.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&m.name)
                                .font(text_font(LABEL_SIZE))
                                .color(c.text),
                        )
                        .selectable(false)
                        .truncate(),
                    );
                });
                if response.clicked() {
                    *model = m.name.clone();
                }
            }
        }
        Some(Ok(_)) => {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(help_rich("No models yet"));
            });
            ui.add_space(6.0);
        }
        _ => {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(help_rich("Models show here once the server answers"));
            });
            ui.add_space(6.0);
        }
    });
    let more = match wanted.kind {
        ServerKind::Ollama => job(&[
            (
                "Models that fill in the middle (FIM) suggest better and come first. Missing one? Run ",
                HELP_SIZE,
                c.text_dim,
            ),
            ("ollama pull qwen2.5-coder:1.5b", HELP_SIZE, c.text),
        ]),
        ServerKind::LmStudio => job(&[(
            "Models that fill in the middle (FIM) suggest better and come first. Missing one? Load it in LM Studio",
            HELP_SIZE,
            c.text_dim,
        )]),
        ServerKind::Other => job(&[(
            "Models that fill in the middle (FIM) suggest better and come first",
            HELP_SIZE,
            c.text_dim,
        )]),
    };
    ui.add_space(8.0);
    ui.add(egui::Label::new(more).wrap().selectable(false));
    if refresh || found.asked.as_ref() != Some(&wanted) {
        found.asked = Some(wanted.clone());
        found.found = None;
        found.pending = Some(crate::suggestions::server::detect(wanted, ui.ctx().clone()));
    }
}

pub(super) fn cloud_section(
    ui: &mut Ui,
    kind: ProviderKind,
    s: &mut Suggestions,
    usage: &mut SuggestionUsage,
    st: &mut State,
    highlight: &mut Option<Highlight>,
) {
    let query = query(s, kind);
    let (name, who) = match kind {
        ProviderKind::Chat => ("OPENAI-COMPATIBLE", "your server"),
        ProviderKind::Fim => ("FIM ENDPOINT", "your provider"),
        ProviderKind::Anthropic => ("ANTHROPIC", "Anthropic"),
        _ => ("GOOGLE", "Google"),
    };
    let s_here = s.endpoint_on_this_mac();
    caption(ui, name);
    card(ui, false, |ui| {
        let mut rows = Rows::new(highlight);
        let delay = &mut s.delay_ms;
        let field = |ui: &mut Ui, text: &mut String, hint: &str, password: bool| {
            ui.add_sized(
                vec2(260.0, 30.0),
                egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .password(password)
                    .font(text_font(0.0))
                    .margin(Margin::symmetric(10, 7)),
            );
        };
        let (endpoint, key, model) = match kind {
            ProviderKind::Chat => (Some(&mut s.endpoint), &mut s.api_key, &mut s.model),
            ProviderKind::Fim => (
                Some(&mut s.fim.endpoint),
                &mut s.fim.api_key,
                &mut s.fim.model,
            ),
            ProviderKind::Anthropic => (None, &mut s.anthropic.api_key, &mut s.anthropic.model),
            _ => (None, &mut s.google.api_key, &mut s.google.model),
        };
        let here = kind == ProviderKind::Chat && s_here;
        if kind == ProviderKind::Chat
            && let Some(endpoint) = endpoint
        {
            let delay = &mut *delay;
            rows.row(ui, "Endpoint", help_rich(ENDPOINT_HELP), 260.0, |ui| {
                ui.vertical(|ui| {
                    field(ui, endpoint, "https://api.x.ai/v1", false);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for (name, address) in [
                            ("Ollama", "http://localhost:11434/v1"),
                            ("LM Studio", "http://localhost:1234/v1"),
                        ] {
                            if button(ui, name)
                                .on_hover_text(format!("{name} on this Mac: {address}"))
                                .clicked()
                            {
                                *endpoint = address.to_owned();
                                if *delay == ProviderKind::Chat.default_delay() {
                                    *delay = ProviderKind::Local.default_delay();
                                }
                            }
                        }
                    });
                });
            });
        } else if let Some(endpoint) = endpoint {
            let (help, hint) = if kind == ProviderKind::Fim {
                (
                    "Base URL including /v1, or the full …/completions URL",
                    "https://codestral.mistral.ai/v1/fim/completions",
                )
            } else {
                (
                    "API base URL including /v1, or the full /chat/completions URL",
                    "https://api.x.ai/v1",
                )
            };
            rows.row(ui, "Endpoint", help_rich(help), 260.0, |ui| {
                field(ui, endpoint, hint, false)
            });
        }
        let key_help = if here {
            "Not needed for a server on this Mac. Kept only in your own settings.toml"
        } else {
            "Kept only in your own settings.toml, never in the project"
        };
        rows.row(ui, "API key", help_rich(key_help), 260.0, |ui| {
            field(ui, key, "", true)
        });
        let empty = if kind == ProviderKind::Anthropic {
            crate::suggestions::anthropic::DEFAULT_MODEL
        } else {
            "Choose a model"
        };
        let models = &mut st.models;
        if !here {
            rows.row(
                ui,
                "Model",
                help_rich("Small, fast models suit suggestions; big ones are slower to answer"),
                320.0,
                |ui| {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        models.show(ui, query, model, empty);
                    });
                },
            );
        }
        if kind == ProviderKind::Fim {
            let template = &mut s.fim.template;
            rows.row(
                ui,
                "Template",
                help_rich("How the code around the caret is laid out for the model"),
                220.0,
                |ui| template_picker(ui, template),
            );
        }
        let total = usage.prompt_tokens + usage.completion_tokens;
        let full = usage_text(usage);
        rows.row(
            ui,
            "Tokens used",
            help_rich(&format!(
                "As {who} reported them, including answers that came too late to show"
            )),
            200.0,
            |ui| {
                if button(ui, "Reset")
                    .on_hover_text("Start counting again from zero")
                    .clicked()
                {
                    usage.reset();
                }
                ui.label(
                    RichText::new(super::thousands(total))
                        .font(text_font(0.0))
                        .color(theme::c().text),
                )
                .on_hover_text(full);
            },
        );
    });
    if kind == ProviderKind::Chat && s_here {
        server_models(ui, s, st);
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
        && Some(k) != s.provider()
    {
        // OpenAI-compatible has no address yet: it asks from its banner.
        if k.is_cloud() && k != ProviderKind::Chat && !s.cloud_agreed() {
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
    crate::panels::dialog::show(ctx, "send_code_to_cloud", 440.0, |ui| {
        use crate::panels::dialog::{self, Button, Tone};
        dialog::header(
            ui,
            egui_phosphor::regular::CLOUD_ARROW_UP,
            Tone::Caution,
            format!("Send your code to {}?", k.title()),
        );
        let now = match current {
            Some(was) if was == k => String::new(),
            Some(was) if was.is_cloud() => {
                format!("Until now suggestions came from {}. ", was.title())
            }
            Some(_) => "Until now suggestions ran on this Mac. ".to_owned(),
            None => String::new(),
        };
        dialog::text(
            ui,
            format!(
                "{now}With {}, code goes to {host}: the code around your caret as you type, and what your AI prompts send.",
                k.title()
            ),
        );
        dialog::note(
            ui,
            egui_phosphor::regular::SHIELD_CHECK,
            ".env files and keys are never sent, and lines that look like secrets are \
             hidden. You won't be asked again.",
        );
        dialog::footer(ui, |ui| {
            let label = format!("Use {}", k.title());
            if dialog::button(ui, &label, Button::Main, true).clicked() {
                answer = Some(true);
            }
            let keep = match current {
                Some(was) if was == k => "Not now".to_owned(),
                Some(was) => format!("Keep {}", was.title()),
                None => "Cancel".to_owned(),
            };
            if dialog::button(ui, &keep, Button::Plain, true).clicked() {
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

const APPLE_HELP: &str =
    "Apple's on-device model, through macOS's fm tool. Nothing leaves this Mac";

/// The line under Apple Intelligence in the list: what it is, or the fix.
fn apple_about() -> String {
    apple::status().unwrap_or_else(|| "Apple's on-device model".into())
}

/// Apple Intelligence's own group: whether it's ready.
pub(super) fn apple_section(ui: &mut Ui, highlight: &mut Option<Highlight>) {
    caption(ui, "APPLE INTELLIGENCE");
    card(ui, false, |ui| {
        Rows::new(highlight).row(ui, "Status", help_rich(APPLE_HELP), 200.0, apple_status);
    });
}

/// Ready, or what Apple Intelligence still needs.
fn apple_status(ui: &mut Ui) {
    let c = theme::c();
    match apple::status() {
        None => ui.label(RichText::new("● Ready · on this Mac").color(c.green)),
        Some(fix) => ui.label(RichText::new(format!("● {fix}")).color(c.orange)),
    };
}

#[cfg(test)]
mod card_style_tests {
    use super::*;

    /// Settings › GitHub's look, signed off on 2026-12-27 for every
    /// Settings page. Don't change these to make a page fit: change the
    /// page. See docs/design.md, "Settings cards".
    #[test]
    fn card_style_is_locked() {
        assert_eq!(CARD_RADIUS, 10);
        assert_eq!(CARD_MARGIN, (18, 6));
        assert_eq!(ROW_PAD, 12.0);
        assert_eq!(ROW_GAP, 24.0);
        assert_eq!(SWITCH, vec2(40.0, 22.0));
        assert_eq!(CAPTION_SPACING, 1.0);
        assert_eq!(LABEL_SIZE, 1.0);
        assert_eq!(HELP_SIZE, -1.0);
        assert_eq!(super::super::github::SUB_INDENT, 22.0);
    }
}
