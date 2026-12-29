//! Settings › AI Profiles: each profile a model and how to reach it, set
//! up once and chosen by name by Code Suggestions, AI Prompts and each
//! prompt. A profile's own fields are Code Suggestions' provider groups,
//! drawn on a copy of the settings the profile fills in and taken back.

use super::suggestions::{
    self, HELP_SIZE, LABEL_SIZE, Rows, button, caption, caption_job, card, help_rich, text_font,
};
use super::*;
use crate::ai_profiles::{Profile, unique_id};
use crate::settings::{ProviderKind, Suggestions};
use egui::{Color32, CornerRadius, Stroke};

/// The list's card, as wide as AI Prompts'.
const LIST_WIDTH: f32 = 300.0;
const ROW_HEIGHT: f32 = 48.0;
const FIELD_WIDTH: f32 = 320.0;

/// A change to the list, made once it's drawn.
enum ListOp {
    New,
    Duplicate(usize),
    Delete(usize),
}

/// Apply `op`; the profile to show after it.
fn apply(list: &mut Vec<Profile>, op: ListOp) -> usize {
    match op {
        ListOp::New => {
            let name = new_name("New Profile", list);
            let id = unique_id(&name, list);
            log(format!("Added AI profile {name}"));
            list.push(Profile {
                id,
                name,
                ..Profile::default()
            });
            list.len() - 1
        }
        ListOp::Duplicate(i) => {
            let mut copy = list[i].clone();
            copy.name = new_name(&format!("{} copy", copy.name), list);
            copy.id = unique_id(&copy.name, list);
            log(format!(
                "Added AI profile {}, a copy of {}",
                copy.name, list[i].name
            ));
            list.insert(i + 1, copy);
            i + 1
        }
        ListOp::Delete(i) => {
            let gone = list.remove(i);
            log(format!("Deleted AI profile {}", gone.name));
            i.min(list.len().saturating_sub(1))
        }
    }
}

/// A line in Activity about AI profiles.
fn log(text: String) {
    crate::activity::note(crate::activity::Kind::Ai, text);
}

/// Log what changed in a profile that's worth a line: what it runs on, its
/// model on this Mac, and leave to send code to a cloud host. Typing in a
/// field isn't: that would be a line a key.
fn log_changes(before: &Profile, after: &Profile) {
    let name = &after.name;
    if after.kind != before.kind {
        log(format!("{name} now runs on {}", after.kind.title()));
    } else if after.kind == ProviderKind::Local && after.local.model != before.local.model {
        let model = match crate::suggestions::catalog::find(&after.local.model) {
            Some(m) => m.title.to_owned(),
            None => "a GGUF file of your own".to_owned(),
        };
        log(format!("{name} now uses {model}"));
    }
    if after.cloud_ok && !before.cloud_ok {
        let host = after.config(&Suggestions::default()).sends_to();
        let host = host.unwrap_or_else(|| after.kind.title().to_owned());
        log(format!("{name} may send your code to {host}"));
    }
}

/// `base`, or "base 2", "base 3"… when a profile has the name.
fn new_name(base: &str, list: &[Profile]) -> String {
    let free = |n: &str| !list.iter().any(|p| p.name == n);
    if free(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|n| free(n))
        .unwrap_or_default()
}

/// Local ones keep code on this Mac; the rest send it.
fn colour(p: &Profile) -> Color32 {
    let c = theme::c();
    if p.on_this_mac() { c.green } else { c.orange }
}

fn glyph(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Local => icon::CPU,
        ProviderKind::Apple => icon::APPLE_LOGO,
        ProviderKind::Chat => icon::PLUGS_CONNECTED,
        ProviderKind::Fim => icon::CODE,
        ProviderKind::Anthropic | ProviderKind::Google => icon::CLOUD,
    }
}

/// Under a profile's name: where it runs.
fn where_it_runs(p: &Profile) -> String {
    let side = if p.on_this_mac() { "Local" } else { "Cloud" };
    format!("{side} · {}", p.kind.title())
}

/// "+ New Profile", at the right of the page's title.
pub(super) fn new_profile(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings) {
    use crate::panels::plugin_editor::Labelled;
    let c = theme::c();
    let mut job = egui::text::LayoutJob::default();
    job.append(
        icon::PLUS,
        0.0,
        egui::TextFormat::simple(theme::interface_icons(0.0), c.accent),
    );
    job.append(
        "  New Profile",
        0.0,
        egui::TextFormat::simple(text_font(0.0), c.text),
    );
    let clicked = ui
        .add(
            egui::Button::new(job)
                .fill(c.control)
                .corner_radius(crate::design::CONTROL_RADIUS as u8)
                .min_size(vec2(0.0, 28.0)),
        )
        .labelled("New Profile")
        .clicked();
    if clicked {
        state.profile_selected = apply(&mut settings.ai_profiles, ListOp::New);
    }
}

fn profile_row(ui: &mut Ui, sense: Sense, selected: bool, p: &Profile) -> egui::Response {
    let c = theme::c();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), sense);
    let painter = ui.painter();
    let fill = if selected {
        c.accent_fill
    } else if response.hovered() {
        c.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, CornerRadius::same(7), fill);
    let tile = egui::Rect::from_min_size(rect.left_center() + vec2(12.0, -15.0), vec2(30.0, 30.0));
    crate::panels::plugin_editor::filled_tile(painter, tile, colour(p), glyph(p.kind));
    let x = tile.right() + 12.0;
    let width = (rect.right() - x - 12.0).max(10.0);
    let name = if p.name.trim().is_empty() {
        "Untitled"
    } else {
        p.name.as_str()
    };
    let line = |text: &str, size: f32, colour: Color32| {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text.to_owned(), text_font(size), colour);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        painter.layout_job(job)
    };
    let title = line(name, LABEL_SIZE, c.text);
    // A model on this Mac that only completes code says so: AI Prompts
    // can't use it.
    let summary = if p.on_this_mac() && !p.can_chat() {
        format!("Suggestions only · {}", p.summary())
    } else {
        p.summary()
    };
    let what = line(&summary, HELP_SIZE, c.text_dim);
    let top = rect.center().y - (title.size().y + what.size().y + 3.0) / 2.0;
    let height = title.size().y;
    painter.galley(egui::pos2(x, top), title, c.text);
    painter.galley(egui::pos2(x, top + height + 3.0), what, c.text_dim);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::selected(egui::Role::Button, true, selected, name);
        info.current_text_value = Some(summary.clone());
        info
    });
    response
}

fn group_caption(ui: &mut Ui, name: &str, colour: Color32) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.add(egui::Label::new(caption_job(name, colour)).selectable(false));
    });
    ui.add_space(4.0);
}

/// The list: local profiles, then cloud ones.
fn profile_list(ui: &mut Ui, state: &mut SettingsUi, list: &[Profile]) {
    let c = theme::c();
    for (local, name, colour) in [
        (true, "LOCAL · STAYS ON THIS MAC", c.green),
        (false, "CLOUD · SENDS YOUR CODE", c.orange),
    ] {
        if !list.iter().any(|p| p.on_this_mac() == local) {
            continue;
        }
        group_caption(ui, name, colour);
        for (i, p) in list.iter().enumerate() {
            if p.on_this_mac() != local {
                continue;
            }
            let row = profile_row(ui, Sense::click(), state.profile_selected == i, p);
            if row.clicked() {
                state.profile_selected = i;
            }
        }
    }
    ui.add_space(10.0);
    if list.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.add(
                egui::Label::new(help_rich("None yet: New Profile adds one"))
                    .wrap()
                    .selectable(false),
            );
        });
        ui.add_space(10.0);
    }
}

/// A Test of one profile: what it was when tested, so an answer goes once
/// the profile changes, and the answer.
#[derive(Default)]
pub(super) struct ProfileTest {
    tested: Option<Profile>,
    pending: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    answer: Option<Result<String, String>>,
}

impl ProfileTest {
    /// Ask now; logged to Activity when the answer comes.
    fn start(&mut self, p: &Profile, config: Suggestions, ctx: &egui::Context) {
        *self = Self {
            tested: Some(p.clone()),
            pending: Some(crate::suggestions::test(config, p.can_chat(), ctx.clone())),
            answer: None,
        };
    }

    /// Take an answer that came, and forget one for another profile or
    /// for this one before a change.
    fn update(&mut self, p: &Profile) {
        if self.tested.as_ref() != Some(p) {
            *self = Self::default();
            return;
        }
        let Some(rx) = &self.pending else { return };
        let answer = match rx.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("The test stopped".into()),
        };
        let kind = crate::activity::Kind::Ai;
        match &answer {
            Ok(said) => crate::activity::note(kind, format!("Tested {}: {said}", p.name)),
            Err(why) => crate::activity::error(kind, format!("Tested {}: {why}", p.name)),
        }
        self.pending = None;
        self.answer = Some(answer);
    }
}

pub(super) fn page(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings) {
    let c = theme::c();
    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
    ui.add(
        egui::Label::new(
            RichText::new(
                "A profile is one model and how to reach it. Set up as many as you like, then choose one for Code Suggestions and one for each of your AI Prompts. Shared by all your projects; kept only in your own settings.toml.",
            )
            .font(text_font(0.0))
            .color(c.text_dim),
        )
        .wrap()
        .selectable(false),
    );
    ui.add_space(16.0);
    let mut op = None;
    let total = ui.available_width();
    if state.profile_selected >= settings.ai_profiles.len() {
        state.profile_selected = 0;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        ui.vertical(|ui| {
            ui.set_width(LIST_WIDTH);
            card(ui, true, |ui| {
                profile_list(ui, state, &settings.ai_profiles);
            });
        });
        if state.profile_selected < settings.ai_profiles.len() {
            ui.vertical(|ui| {
                ui.set_width((total - LIST_WIDTH - 20.0 - 16.0).max(360.0));
                editor(ui, state, settings, &mut op);
            });
        }
    });
    if let Some(op) = op {
        state.profile_selected = apply(&mut settings.ai_profiles, op);
    }
    ui.add_space(24.0);
}

/// The chosen profile: name and buttons, what it runs on and that kind's
/// own fields, and what uses it.
fn editor(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings, op: &mut Option<ListOp>) {
    let c = theme::c();
    let i = state.profile_selected;
    let used_by = settings.used_by(&settings.ai_profiles[i].id);
    // Timing from Code Suggestions, but no provider's fields: those left in
    // memory from before profiles must never land in a new kind.
    let base = Suggestions {
        endpoint: String::new(),
        api_key: String::new(),
        model: String::new(),
        fim: Default::default(),
        anthropic: Default::default(),
        google: Default::default(),
        local: Default::default(),
        ..settings.suggestions.clone()
    };
    state.profile_test.update(&settings.ai_profiles[i]);
    let p = &settings.ai_profiles[i];
    ui.horizontal(|ui| {
        let (tile, _) = ui.allocate_exact_size(vec2(46.0, 46.0), Sense::hover());
        crate::panels::plugin_editor::filled_tile(ui.painter(), tile, colour(p), glyph(p.kind));
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let name = if p.name.trim().is_empty() {
                "Untitled"
            } else {
                p.name.as_str()
            };
            ui.add(
                egui::Label::new(RichText::new(name).font(text_font(3.0)).color(c.text))
                    .selectable(false),
            );
            ui.add(egui::Label::new(help_rich(&where_it_runs(p))).selectable(false));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut delete = ui.add_enabled(
                used_by.is_empty(),
                egui::Button::new(RichText::new("Delete").font(text_font(0.0)).color(c.red))
                    .fill(c.control)
                    .corner_radius(crate::design::CONTROL_RADIUS as u8)
                    .min_size(vec2(0.0, 28.0)),
            );
            if !used_by.is_empty() {
                delete = delete.on_disabled_hover_text(format!("In use by {}", used_by.join(", ")));
            }
            if delete.clicked() {
                *op = Some(ListOp::Delete(i));
            }
            if button(ui, "Duplicate").clicked() {
                *op = Some(ListOp::Duplicate(i));
            }
            let testing = state.profile_test.pending.is_some();
            let test = ui
                .add_enabled_ui(!testing, |ui| button(ui, "Test"))
                .inner
                .on_hover_text("Send a one-line request, never your code, to check it answers");
            if test.clicked() {
                state.profile_test.start(p, p.config(&base), ui.ctx());
            }
            if testing {
                ui.spinner();
            }
        });
    });
    if let Some(answer) = &state.profile_test.answer {
        let (glyph, colour, text) = match answer {
            Ok(said) => (icon::CHECK, c.green, said.as_str()),
            Err(why) => (icon::WARNING, c.red, why.as_str()),
        };
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new(glyph)
                    .font(theme::interface_icons(1.0))
                    .color(colour),
            );
            ui.add(
                egui::Label::new(RichText::new(text).font(text_font(0.0)).color(colour))
                    .wrap()
                    .selectable(true),
            );
        });
    }

    caption(ui, "PROFILE");
    let before = settings.ai_profiles[i].clone();
    let mut s = settings.ai_profiles[i].config(&base);
    card(ui, false, |ui| {
        let mut rows = Rows::new(&mut state.highlight);
        let name = &mut settings.ai_profiles[i].name;
        rows.row(
            ui,
            "Name",
            help_rich("What Code Suggestions and AI Prompts show"),
            FIELD_WIDTH,
            |ui| {
                ui.add(
                    egui::TextEdit::singleline(name)
                        .font(text_font(0.0))
                        .margin(vec2(10.0, 7.0))
                        .desired_width(FIELD_WIDTH),
                );
            },
        );
        let shown = s.clone();
        let shown_kind = settings.ai_profiles[i].kind;
        let picked = &mut state.profile_suggest.picked;
        rows.row(
            ui,
            "Runs on",
            help_rich(suggestions::provider_help(Some(shown_kind))),
            320.0,
            |ui| suggestions::provider_field(ui, &shown, picked, "Runs on"),
        );
    });
    let kind = settings.ai_profiles[i].kind;
    if let Some(host) = s.sends_to()
        && suggestions::banner(ui, &host, s.cloud_agreed(), &mut settings.dismissed)
    {
        state.profile_suggest.confirm = Some(kind);
    }
    match kind {
        ProviderKind::Local => suggestions::local_section(ui, &mut s, &mut state.highlight),
        ProviderKind::Apple => suggestions::apple_section(ui, &mut state.highlight),
        cloud => suggestions::cloud_section(
            ui,
            cloud,
            &mut s,
            &mut settings.suggestion_usage,
            &mut state.profile_suggest,
            &mut state.highlight,
        ),
    }
    suggestions::after(ui.ctx(), &mut state.profile_suggest, &mut s);
    let p = &mut settings.ai_profiles[i];
    p.take(&s);
    let was = before.clone();
    if p.kind != before.kind {
        let id = p.id.clone();
        if let Some(back) = state.profile_stash.remove(&(id.clone(), p.kind.title())) {
            p.endpoint = back.endpoint;
            p.api_key = back.api_key;
            p.model = back.model;
            p.template = back.template;
            p.local = back.local;
        }
        state
            .profile_stash
            .insert((id, before.kind.title()), before);
    }
    log_changes(&was, &settings.ai_profiles[i]);

    caption(ui, "USED BY");
    card(ui, false, |ui| {
        ui.add_space(12.0);
        let text = if used_by.is_empty() {
            "Not used yet".to_owned()
        } else {
            used_by.join(" · ")
        };
        ui.add(egui::Label::new(RichText::new(text).font(text_font(0.0)).color(c.text)).wrap());
        ui.add(
            egui::Label::new(help_rich(
                "Choose it in Code Suggestions, AI Prompts or on a prompt. A profile in use can't be deleted.",
            ))
            .wrap()
            .selectable(false),
        );
        ui.add_space(12.0);
    });
}

/// For the command palette: the settings each profile holds.
pub(super) const ENTRIES: [Entry; 7] = [
    Entry {
        pane: Pane::AiProfiles,
        label: "AI Profiles",
        help: "Models and how to reach them, for Code Suggestions and AI Prompts",
    },
    Entry {
        pane: Pane::AiProfiles,
        label: "Runs on",
        help: "On this Mac, Apple Intelligence or a cloud provider",
    },
    Entry {
        pane: Pane::AiProfiles,
        label: "Endpoint",
        help: "The address of an OpenAI-compatible or FIM server",
    },
    Entry {
        pane: Pane::AiProfiles,
        label: "API key",
        help: "Kept only in your own settings.toml, never in the project",
    },
    Entry {
        pane: Pane::AiProfiles,
        label: "Model",
        help: "The model a profile asks",
    },
    Entry {
        pane: Pane::AiProfiles,
        label: "Tokens used",
        help: "As your provider reported them",
    },
    Entry {
        pane: Pane::AiProfiles,
        label: "Storage",
        help: "Where models on this Mac are kept",
    },
];

/// Pause after typing that suits a profile: short on this Mac, longer in
/// the cloud.
pub(super) fn delay_for(p: Option<&Profile>) -> u32 {
    match p {
        None => crate::settings::Suggestions::default().delay_ms,
        Some(p) if p.on_this_mac() => ProviderKind::Local.default_delay(),
        Some(p) => p.kind.default_delay(),
    }
}

fn dot(ui: &Ui, center: egui::Pos2, colour: Color32) {
    ui.painter().circle_filled(center, 4.0, colour);
}

/// The profile field (320 wide: a dot, the name, a chevron) and its list,
/// Local then Cloud. With `only_chat`, profiles that only complete code
/// are left out, and a group with none left isn't shown. True when "Set up
/// profiles…" is clicked.
pub(super) fn profile_field(
    ui: &mut Ui,
    label: &str,
    profiles: &[Profile],
    chosen: &mut String,
    only_chat: bool,
) -> bool {
    let c = theme::c();
    let find = |id: &str| profiles.iter().find(|p| !id.is_empty() && p.id == id);
    let (text, shown) = match find(chosen) {
        Some(p) => (p.name.clone(), colour(p)),
        None => ("Choose a profile".to_owned(), c.text_dim),
    };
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
    dot(ui, egui::pos2(rect.left() + 14.0, rect.center().y), shown);
    let mut words = egui::text::LayoutJob::simple_singleline(text.clone(), text_font(0.0), c.text);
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
    let mut set_up = false;
    egui::Popup::menu(&response)
        .frame(crate::widgets::popup_frame())
        .width(380.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            // For a prompt, only profiles that follow instructions: one that
            // only completes code would carry on the code, not do as asked.
            let offered: Vec<&Profile> = profiles
                .iter()
                .filter(|p| !only_chat || p.can_chat())
                .collect();
            for (local, name, group) in [
                (true, "Local · stays on this Mac", c.green),
                (false, "Cloud · sends your code", c.orange),
            ] {
                if !offered.iter().any(|p| p.on_this_mac() == local) {
                    continue;
                }
                crate::widgets::popup_caption(ui, name, group);
                for p in offered.iter().filter(|p| p.on_this_mac() == local) {
                    if choice(ui, &p.name, &p.summary(), colour(p), true, *chosen == p.id) {
                        *chosen = p.id.clone();
                    }
                }
                crate::widgets::popup_divider(ui);
            }
            if offered.is_empty() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.add(egui::Label::new(help_rich("No profiles yet")).selectable(false));
                });
                ui.add_space(6.0);
            }
            let row = ui.add(
                egui::Button::new(
                    RichText::new("Set up profiles…")
                        .font(text_font(0.0))
                        .color(c.accent),
                )
                .frame(false)
                .min_size(vec2(ui.available_width(), 32.0)),
            );
            if row.clicked() {
                set_up = true;
                ui.close();
            }
        });
    set_up
}

/// One row in the profile list: a dot, the name, a line about it. True
/// when it's picked.
fn choice(
    ui: &mut Ui,
    name: &str,
    about: &str,
    dot_colour: Color32,
    enabled: bool,
    current: bool,
) -> bool {
    let c = theme::c();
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
        fade(dot_colour),
    );
    let x = rect.left() + 32.0;
    let width = rect.right() - x - 10.0;
    for (text, top, size, colour) in [
        (name, 9.0, LABEL_SIZE, c.text),
        (about, 29.0, HELP_SIZE, c.text_dim),
    ] {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            text_font(size),
            fade(colour),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        let galley = ui.painter().layout_job(job);
        ui.painter()
            .galley(egui::pos2(x, rect.top() + top), galley, fade(colour));
    }
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::selected(egui::Role::Button, enabled, current, name);
        info.current_text_value = Some(about.to_owned());
        info
    });
    if response.clicked() {
        ui.close();
        return true;
    }
    false
}
