//! Settings › AI Prompts (#29): the prompts in Right-click › AI, in order,
//! and the chosen one's title, prompt, what it's sent and what happens to
//! its answer.

use super::suggestions::{
    HELP_SIZE, LABEL_SIZE, Rows, button, caption, caption_job, card, field_style, help_rich,
    text_font,
};
use super::*;
use crate::ai_profiles::Profile;
use crate::ai_prompts::{Prompt, Reply, WorksOn, ai_comments};
use crate::editor::buffer::Buffer;
use egui::text::LayoutJob;
use egui::{Color32, CornerRadius, Frame, Stroke, TextFormat};

/// The file in front of you, for the "what would be sent" line.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// From the project's folder.
    pub path: String,
    pub text: String,
    pub lang: crate::highlight::Lang,
    /// The selection, in chars, when there is one.
    pub selection: Option<std::ops::Range<usize>>,
    /// The function the caret is in, in chars.
    pub function: Option<std::ops::Range<usize>>,
    /// Changes with each new state of the file, caret or selection.
    pub stamp: u64,
}

/// The tab, its text's revision, and its caret and selection: while these
/// stay the same, so does its preview.
pub type PreviewKey = (u64, u64, usize, usize);

/// `sent_for`, worked out again only for a new prompt or file state.
pub fn cached_sent_for(
    cache: &mut Option<(u64, Prompt, String)>,
    p: &Prompt,
    preview: Option<&Preview>,
) -> String {
    let stamp = preview.map_or(0, |f| f.stamp);
    if let Some((s, q, line)) = cache
        && *s == stamp
        && q == p
    {
        return line.clone();
    }
    let line = sent_for(p, preview);
    *cache = Some((stamp, p.clone(), line.clone()));
    line
}

/// What `p` would send for the file in `preview`, in a line.
pub fn sent_for(p: &Prompt, preview: Option<&Preview>) -> String {
    let Some(f) = preview else {
        return "Open a file to see what would be sent".into();
    };
    let buf = Buffer::from_str(&f.text);
    let target = match p.works_on {
        WorksOn::Function => f.function.clone(),
        WorksOn::Selection => f.selection.clone(),
        WorksOn::File => Some(0..buf.len_chars()),
    };
    let Some(target) = target else {
        return match p.works_on {
            WorksOn::Selection => "Select some code to see what would be sent",
            _ => "Put the caret in a function to see what would be sent",
        }
        .into();
    };
    match crate::ai_prompts::gather(p, &buf, f.lang, &f.path, target) {
        Ok(sent) => sent.summary,
        Err(why) => why,
    }
}

/// A change to the list of prompts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListOp {
    New,
    Duplicate(usize),
    Delete(usize),
    /// Move the prompt at the first place to the second.
    Move(usize, usize),
    /// Put AI Comments back as it was: in its place, or at the top.
    Reset,
}

/// Make the change; the index of the prompt to show after it.
pub fn apply(list: &mut Vec<Prompt>, op: ListOp) -> usize {
    match op {
        ListOp::New => {
            list.push(Prompt::default());
            list.len() - 1
        }
        ListOp::Duplicate(i) => {
            let Some(p) = list.get(i) else { return 0 };
            // A copy of AI Comments is an ordinary prompt: it can't keep
            // the comments-only rule.
            let answer = match p.answer {
                Reply::Comments => Reply::Panel,
                r => r,
            };
            let copy = Prompt {
                title: format!("{} copy", p.title),
                builtin: false,
                answer,
                ..p.clone()
            };
            list.insert(i + 1, copy);
            i + 1
        }
        ListOp::Delete(i) => {
            if i < list.len() {
                list.remove(i);
            }
            i.min(list.len().saturating_sub(1))
        }
        ListOp::Move(from, to) => {
            if from >= list.len() {
                return 0;
            }
            let p = list.remove(from);
            let to = to.min(list.len());
            list.insert(to, p);
            to
        }
        ListOp::Reset => {
            if let Some(i) = list.iter().position(|p| p.builtin) {
                list[i] = ai_comments();
                i
            } else {
                list.insert(0, ai_comments());
                0
            }
        }
    }
}

/// Settings search finds these, though they aren't rows of a group.
pub(super) const ENTRIES: [Entry; 4] = [
    Entry {
        pane: Pane::AiPrompts,
        label: "AI Prompts",
        help: "Your prompts in the editor's right-click AI menu",
    },
    Entry {
        pane: Pane::AiPrompts,
        label: "Prompt",
        help: "What the model is asked",
    },
    Entry {
        pane: Pane::AiPrompts,
        label: "Works on",
        help: "The function at the click, the selection or the whole file",
    },
    Entry {
        pane: Pane::AiPrompts,
        label: "The answer",
        help: "Shown in the AI panel, replacing the code, inserted below or copied",
    },
];

/// The list's card, as wide as in the design.
const LIST_WIDTH: f32 = 300.0;
/// A prompt's row in the list.
const ROW_HEIGHT: f32 = 48.0;
/// The Title and Description fields.
const FIELD_WIDTH: f32 = 320.0;

/// Whether `p` shows for the search `query`.
fn matches(p: &Prompt, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || p.title.to_lowercase().contains(&query)
        || p.description.to_lowercase().contains(&query)
}

/// A prompt's grey line in the list: what it works on and does.
fn meta(p: &Prompt) -> String {
    let on = match p.works_on {
        WorksOn::Function => "Function",
        WorksOn::Selection => "Selection",
        WorksOn::File => "Whole file",
    };
    let does = match p.reply() {
        Reply::Panel => "in the AI panel",
        Reply::Replace => "replaces it",
        Reply::Insert => "inserts below",
        Reply::Copy => "copies it",
        Reply::Comments => "adds comments",
    };
    let built_in = if p.builtin { " · built in" } else { "" };
    format!("{on} · {does}{built_in}")
}

/// "1st", "2nd", "11th".
fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// Under the chosen prompt's name: whose it is and where it sits in the
/// menu. `i` is its place in the list.
fn about(p: &Prompt, i: usize) -> String {
    let place = format!("{} in the AI menu", ordinal(i + 1));
    if !p.builtin {
        format!("Yours · {place}")
    } else if *p != ai_comments() {
        format!("{place} · changed from the original")
    } else {
        place
    }
}

/// A prompt's colour: green for the built-in one, else one from its title,
/// as plugins' are.
fn colour(p: &Prompt) -> Color32 {
    let c = theme::c();
    if p.builtin {
        c.green
    } else {
        let badges = c.badges();
        badges[p.title.bytes().map(usize::from).sum::<usize>() % badges.len()]
    }
}

/// A prompt's tile: its colour, and an icon for what it works on.
fn prompt_tile(painter: &egui::Painter, rect: egui::Rect, p: &Prompt) {
    let glyph = match p.works_on {
        WorksOn::Function => icon::FUNCTION,
        WorksOn::Selection => icon::SELECTION,
        WorksOn::File => icon::FILE_TEXT,
    };
    crate::panels::plugin_editor::filled_tile(painter, rect, colour(p), glyph);
}

/// `text` on one line in the page's face, cut with "…" to fit `width`.
fn one_line(
    painter: &egui::Painter,
    text: &str,
    size: f32,
    colour: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), text_font(size), colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    painter.layout_job(job)
}

/// An icon then words, for a button or hint.
fn icon_job(glyph: &str, glyph_colour: Color32, text: &str, colour: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(
        glyph,
        0.0,
        TextFormat::simple(theme::interface_icons(0.0), glyph_colour),
    );
    job.append(text, 0.0, TextFormat::simple(text_font(0.0), colour));
    job
}

/// "+ New Prompt", at the right of the page's title.
pub(super) fn new_prompt(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings) {
    use crate::panels::plugin_editor::Labelled;
    let c = theme::c();
    let clicked = ui
        .add(
            egui::Button::new(icon_job(icon::PLUS, c.accent, "  New Prompt", c.text))
                .fill(c.control)
                .corner_radius(crate::design::CONTROL_RADIUS as u8)
                .min_size(vec2(0.0, 28.0)),
        )
        .labelled("New Prompt")
        .clicked();
    if clicked {
        state.ai_selected = apply(&mut settings.ai.prompts, ListOp::New);
        state.ai_query.clear();
    }
}

/// A prompt in the list: its tile, title and what it does, and a handle
/// on yours to show they can be dragged.
/// The name of the profile prompt `p` runs on: its own or the default.
fn profile_name(p: &Prompt, profiles: &[Profile], default: &str) -> String {
    let id = if p.profile.is_empty() {
        default
    } else {
        p.profile.as_str()
    };
    profiles
        .iter()
        .find(|x| !id.is_empty() && x.id == id)
        .map_or_else(|| "No profile".to_owned(), |x| x.name.clone())
}

fn prompt_row(
    ui: &mut Ui,
    sense: Sense,
    selected: bool,
    p: &Prompt,
    profile: &str,
) -> egui::Response {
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
    prompt_tile(painter, tile, p);
    let handle = !p.builtin;
    if handle {
        painter.text(
            rect.right_center() - vec2(12.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            icon::DOTS_SIX_VERTICAL,
            theme::interface_icons(1.0),
            c.text_dim,
        );
    }
    let x = tile.right() + 12.0;
    let width = rect.right() - x - if handle { 34.0 } else { 12.0 };
    let title = if p.title.trim().is_empty() {
        "Untitled"
    } else {
        p.title.as_str()
    };
    let name = one_line(painter, title, LABEL_SIZE, c.text, width);
    let sub = format!("{} · {profile}", meta_short(p));
    let what = one_line(painter, &sub, HELP_SIZE, c.text_dim, width);
    let top = rect.center().y - (name.size().y + what.size().y + 3.0) / 2.0;
    let name_height = name.size().y;
    painter.galley(egui::pos2(x, top), name, c.text);
    painter.galley(egui::pos2(x, top + name_height + 3.0), what, c.text_dim);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::selected(egui::Role::Button, true, selected, title);
        info.current_text_value = Some(sub.clone());
        info
    });
    response
}

/// The list's grey line: the group already says which is built in.
fn meta_short(p: &Prompt) -> String {
    meta(p).trim_end_matches(" · built in").to_owned()
}

/// "BUILT IN", "YOURS settings.toml": a group's caption in the list.
fn group_caption(ui: &mut Ui, name: &str, file: &str) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add(egui::Label::new(caption_job(name, theme::c().text_dim)).selectable(false));
        if !file.is_empty() {
            ui.add(egui::Label::new(help_rich(file).font(text_font(-2.0))).selectable(false));
        }
    });
    ui.add_space(4.0);
}

/// The search field, dark and outlined, a magnifier in its hint.
fn search(ui: &mut Ui, query: &mut String) {
    let c = theme::c();
    ui.scope(|ui| {
        field_style(ui);
        ui.add(
            egui::TextEdit::singleline(query)
                .hint_text(icon_job(
                    icon::MAGNIFYING_GLASS,
                    c.text_dim,
                    "  Search prompts",
                    c.text_dim,
                ))
                .font(text_font(0.0))
                .margin(vec2(10.0, 7.0))
                .desired_width(ui.available_width()),
        );
    });
}

/// The list: search, then the built-in prompt and yours as rows. Drag a
/// row to change the menu's order.
fn prompt_list(
    ui: &mut Ui,
    state: &mut SettingsUi,
    list: &[Prompt],
    names: &[String],
    op: &mut Option<ListOp>,
) {
    use crate::panels::plugin_editor::Labelled;
    let c = theme::c();
    search(ui, &mut state.ai_query);
    let searching = !state.ai_query.trim().is_empty();
    let mut shown = 0;
    let has_builtin = list.iter().any(|p| p.builtin);
    if has_builtin || !searching {
        group_caption(ui, "BUILT IN", "");
    }
    rows(ui, state, list, names, true, &mut shown, op);
    if !has_builtin && !searching {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            if ui
                .link(RichText::new("Bring back AI Comments").font(text_font(HELP_SIZE)))
                .labelled("Bring back AI Comments")
                .clicked()
            {
                *op = Some(ListOp::Reset);
            }
        });
        ui.add_space(4.0);
    }
    group_caption(ui, "YOURS", "settings.toml");
    let before = shown;
    rows(ui, state, list, names, false, &mut shown, op);
    let note = |ui: &mut Ui, text: &str| {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.add(egui::Label::new(help_rich(text)).wrap().selectable(false));
        });
        ui.add_space(6.0);
    };
    if searching && shown == 0 {
        note(ui, "No prompts match your search");
    } else if !searching && shown == before {
        note(ui, "None yet: New Prompt adds one");
    }
    ui.add_space(10.0);
    let y = ui.cursor().top();
    ui.painter()
        .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, c.hairline));
    ui.add_space(10.0);
    let link = |ui: &mut Ui, text: &str| {
        ui.link(
            RichText::new(text)
                .font(text_font(HELP_SIZE))
                .color(c.accent),
        )
        .clicked()
    };
    // The links at the right; under the note when a large font leaves no
    // room beside it.
    let note_width = ui
        .painter()
        .layout_no_wrap("Drag to reorder".into(), text_font(HELP_SIZE), c.text_dim)
        .size()
        .x;
    let links_width = ui
        .painter()
        .layout_no_wrap("Open file   Reload".into(), text_font(HELP_SIZE), c.accent)
        .size()
        .x;
    let side_by_side = note_width + links_width + 60.0 <= ui.available_width();
    let links = |ui: &mut Ui, state: &mut SettingsUi| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.x = 12.0;
            if link(ui, "Reload") {
                state.requests.push(Request::Reload);
            }
            if link(ui, "Open file") {
                state.requests.push(Request::EditFile);
            }
        });
    };
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.add(egui::Label::new(help_rich("Drag to reorder")).selectable(false));
        if side_by_side {
            links(ui, state);
        }
    });
    if !side_by_side {
        ui.horizontal(|ui| links(ui, state));
    }
    ui.add_space(4.0);
}

/// The rows of one group: the built-in prompt or yours.
fn rows(
    ui: &mut Ui,
    state: &mut SettingsUi,
    list: &[Prompt],
    names: &[String],
    builtin: bool,
    shown: &mut usize,
    op: &mut Option<ListOp>,
) {
    let searching = !state.ai_query.trim().is_empty();
    // Drag to reorder, but not while searching: the rows in between are
    // hidden. The row takes clicks and drags itself.
    let sense = if searching {
        Sense::click()
    } else {
        Sense::click_and_drag()
    };
    for (i, p) in list.iter().enumerate() {
        if p.builtin != builtin || !matches(p, &state.ai_query) {
            continue;
        }
        *shown += 1;
        let name = names.get(i).map_or("", String::as_str);
        let row = prompt_row(ui, sense, state.ai_selected == i, p, name);
        if !searching {
            row.dnd_set_drag_payload(i);
            if let Some(from) = row.dnd_release_payload::<usize>()
                && *from != i
            {
                *op = Some(ListOp::Move(*from, i));
            }
        }
        if row.clicked() {
            state.ai_selected = i;
        }
    }
}

/// A note with a × at its right: true when it's clicked.
/// A tinted note with an × that returns true when clicked; `label` and
/// `hover` name the ×.
fn closable_note(
    ui: &mut Ui,
    glyph: &str,
    colour: Color32,
    text: &str,
    label: &str,
    hover: &str,
) -> bool {
    use crate::panels::plugin_editor::Labelled;
    let c = theme::c();
    let mut closed = false;
    Frame::new()
        .fill(theme::mix(c.island_bg, colour, 0.12))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(
                    RichText::new(glyph)
                        .font(theme::interface_icons(3.0))
                        .color(colour),
                );
                // The × first from the right, so the words wrap before it.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close = egui::Button::new(
                        RichText::new(icon::X)
                            .font(theme::interface_icons(1.0))
                            .color(c.text_dim),
                    )
                    .frame(false);
                    if ui.add(close).labelled(label).on_hover_text(hover).clicked() {
                        closed = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(text)
                                    .font(text_font(0.0))
                                    .color(theme::mix(colour, c.text, 0.5)),
                            )
                            .wrap()
                            .selectable(false),
                        );
                    });
                });
            });
        });
    closed
}

/// A note in a tinted box, as the design's green ones.
fn note(ui: &mut Ui, glyph: &str, colour: Color32, text: &str) {
    let c = theme::c();
    Frame::new()
        .fill(theme::mix(c.island_bg, colour, 0.12))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(
                    RichText::new(glyph)
                        .font(theme::interface_icons(3.0))
                        .color(colour),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(text_font(0.0))
                            .color(theme::mix(colour, c.text, 0.5)),
                    )
                    .wrap()
                    .selectable(false),
                );
            });
        });
}

pub(super) fn page(ui: &mut Ui, state: &mut SettingsUi, settings: &mut Settings) {
    let c = theme::c();
    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let words = |text: &str, colour| RichText::new(text).font(text_font(0.0)).color(colour);
        ui.label(words(
            "Each prompt is an item in the editor's right-click ",
            c.text_dim,
        ));
        ui.label(words("AI", c.text));
        ui.label(words(
            " menu, in this order. Each runs on the AI profile you choose for it.",
            c.text_dim,
        ));
    });
    const NEVER_SENT: &str = "ai-prompts-never-sent";
    if !settings.dismissed.iter().any(|d| d == NEVER_SENT) {
        ui.add_space(8.0);
        if closable_note(
            ui,
            icon::SHIELD_CHECK,
            c.green,
            "Never sent, whatever a prompt asks for: .env and other secret files. Lines that look like secrets are hidden from a cloud provider.",
            "Close note",
            "Close: you won't see it again",
        ) {
            settings.dismissed.push(NEVER_SENT.to_owned());
        }
    }
    let profiles = &settings.ai_profiles;
    let dismissed = &mut settings.dismissed;
    let ai = &mut settings.ai;
    let mut set_up = false;
    ui.add_space(16.0);
    let default = ai.profile.clone();
    let list = &mut ai.prompts;
    let names: Vec<String> = list
        .iter()
        .map(|p| profile_name(p, profiles, &default))
        .collect();
    let mut op = None;
    let total = ui.available_width();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        ui.vertical(|ui| {
            ui.set_width(LIST_WIDTH);
            card(ui, true, |ui| prompt_list(ui, state, list, &names, &mut op));
        });
        if let Some(i) = Some(state.ai_selected).filter(|i| *i < list.len()) {
            ui.vertical(|ui| {
                // Less the list, the gap and the scroll bar.
                ui.set_width((total - LIST_WIDTH - 20.0 - 16.0).max(360.0));
                set_up |= editor(ui, list, i, state, profiles, dismissed, &mut op);
            });
        }
    });
    if let Some(op) = op {
        state.ai_selected = apply(list, op);
    }
    if set_up {
        state.show_pane(Pane::AiProfiles);
    }
    ui.add_space(24.0);
}

/// A caption with something on its right, as PROMPT's character count.
fn caption_with(ui: &mut Ui, text: &str, right: &str) {
    ui.add_space(22.0);
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(caption_job(text, theme::c().text_dim)).selectable(false));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Label::new(help_rich(right)).selectable(false));
        });
    });
    ui.add_space(8.0);
}

/// The chosen prompt: its name and buttons, then what it is, says, sends
/// and does, and which profile answers it. True when "Set up profiles…"
/// is clicked.
fn editor(
    ui: &mut Ui,
    list: &mut [Prompt],
    i: usize,
    state: &mut SettingsUi,
    profiles: &[Profile],
    dismissed: &mut Vec<String>,
    op: &mut Option<ListOp>,
) -> bool {
    let c = theme::c();
    let p = &mut list[i];
    // The heading: tile, name, whose it is and where it sits; its buttons
    // beside it, or under it where the column is narrow.
    let changed = p.builtin && *p != ai_comments();
    let inline = ui.available_width() >= 600.0;
    let mut buttons = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let delete = ui.add(
            egui::Button::new(RichText::new("Delete").font(text_font(0.0)).color(c.red))
                .fill(c.control)
                .corner_radius(crate::design::CONTROL_RADIUS as u8)
                .min_size(vec2(0.0, 28.0)),
        );
        if delete.clicked() {
            *op = Some(ListOp::Delete(i));
        }
        if changed && button(ui, "Restore Original").clicked() {
            *op = Some(ListOp::Reset);
        }
        if button(ui, "Duplicate").clicked() {
            *op = Some(ListOp::Duplicate(i));
            state.ai_query.clear();
        }
    };
    let heading = |ui: &mut Ui, p: &Prompt| {
        ui.spacing_mut().item_spacing.x = 14.0;
        let (tile, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
        prompt_tile(ui.painter(), tile, p);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                if p.builtin {
                    // Drawn first from the right, so a long name gives way.
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 9.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new(&p.title).font(text_font(3.0)).color(c.text),
                            )
                            .truncate()
                            .selectable(false),
                        );
                        Frame::new()
                            .fill(theme::mix(c.group_bg, c.green, 0.18))
                            .corner_radius(5)
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(caption_job("BUILT IN", c.green))
                                        .selectable(false),
                                );
                            });
                    });
                } else {
                    let title = if p.title.trim().is_empty() {
                        "Untitled"
                    } else {
                        p.title.as_str()
                    };
                    ui.add(
                        egui::Label::new(RichText::new(title).font(text_font(3.0)).color(c.text))
                            .truncate()
                            .selectable(false),
                    );
                }
            });
            ui.add(
                egui::Label::new(help_rich(&about(p, i)))
                    .truncate()
                    .selectable(false),
            );
        });
    };
    if inline {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                buttons(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| heading(ui, p));
            });
        });
    } else {
        ui.horizontal(|ui| heading(ui, p));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(54.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                // Left to right here: Duplicate first.
                ui.spacing_mut().item_spacing.x = 8.0;
                if button(ui, "Duplicate").clicked() {
                    *op = Some(ListOp::Duplicate(i));
                    state.ai_query.clear();
                }
                if changed && button(ui, "Restore Original").clicked() {
                    *op = Some(ListOp::Reset);
                }
                let delete = ui.add(
                    egui::Button::new(RichText::new("Delete").font(text_font(0.0)).color(c.red))
                        .fill(c.control)
                        .corner_radius(crate::design::CONTROL_RADIUS as u8)
                        .min_size(vec2(0.0, 28.0)),
                );
                if delete.clicked() {
                    *op = Some(ListOp::Delete(i));
                }
            });
        });
    }

    caption(ui, "MENU ITEM");
    card(ui, false, |ui| {
        let mut rows = Rows::new(&mut state.highlight);
        let field = |ui: &mut Ui, text: &mut String, hint: &str| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .font(text_font(0.0))
                    .margin(vec2(10.0, 7.0))
                    .desired_width(FIELD_WIDTH),
            );
        };
        rows.row(
            ui,
            "Title",
            help_rich("What the menu shows"),
            FIELD_WIDTH,
            |ui| field(ui, &mut p.title, ""),
        );
        rows.row(
            ui,
            "Description",
            help_rich("Shown when you rest the pointer on it"),
            FIELD_WIDTH,
            |ui| field(ui, &mut p.description, "What it does, in a line"),
        );
    });

    caption(ui, "MODEL");
    let mut set_up = false;
    card(ui, false, |ui| {
        Rows::new(&mut state.highlight).row(
            ui,
            "Profile",
            help_rich("Which of your AI Profiles answers this prompt"),
            320.0,
            |ui| {
                set_up = super::ai_profiles::profile_field(
                    ui,
                    "Profile",
                    profiles,
                    &mut p.profile,
                    true,
                );
            },
        );
    });
    let id = p.profile.as_str();
    if let Some(host) = profiles
        .iter()
        .find(|x| !id.is_empty() && x.id == id)
        .and_then(|x| x.config(&Default::default()).sends_to())
        .filter(|host| !dismissed.contains(&format!("sent-to:{host}")))
    {
        // Closed per host, the same as Code Suggestions' warning.
        ui.add_space(12.0);
        if closable_note(
            ui,
            icon::CLOUD_ARROW_UP,
            c.orange,
            &format!("Code this prompt sends goes to {host}"),
            "Close warning",
            &format!("Close: you won't see this again for {host}"),
        ) {
            dismissed.push(format!("sent-to:{host}"));
        }
    }

    let count = p.prompt.chars().count();
    let noun = if count == 1 {
        "character"
    } else {
        "characters"
    };
    caption_with(ui, "PROMPT", &format!("{count} {noun}"));
    card(ui, false, |ui| {
        ui.add_space(12.0);
        ui.scope(|ui| {
            field_style(ui);
            ui.add(
                egui::TextEdit::multiline(&mut p.prompt)
                    .font(text_font(0.0))
                    .margin(vec2(12.0, 10.0))
                    .desired_rows(7)
                    .desired_width(ui.available_width()),
            );
        });
        ui.add_space(8.0);
        ui.add(
            egui::Label::new(help_rich(
                "The code it works on goes with it as JSON: the language, the file's path and the code.",
            ))
            .wrap()
            .selectable(false),
        );
        ui.add_space(12.0);
    });

    if p.reply() == Reply::Comments {
        caption(ui, "WHAT IT SENDS AND DOES");
        card(ui, false, |ui| {
            let mut rows = Rows::new(&mut state.highlight);
            let fixed = |text: &'static str| {
                move |ui: &mut Ui| {
                    ui.add(
                        egui::Label::new(RichText::new(text).font(text_font(0.0)).color(c.label))
                            .selectable(false),
                    );
                }
            };
            rows.row(
                ui,
                "Works on",
                help_rich(works_on_help(p.works_on)),
                200.0,
                fixed(p.works_on.label()),
            );
            rows.row(
                ui,
                "The answer",
                help_rich("Replaces the function, then ⌘Z undoes it"),
                200.0,
                fixed("Replace"),
            );
        });
        ui.add_space(12.0);
        note(
            ui,
            icon::LOCK,
            c.green,
            "Checked before it lands: if the answer changes any line of code rather than only adding comments, nothing is replaced.",
        );
    } else {
        caption(ui, "WHAT IT SENDS");
        card(ui, false, |ui| sends(ui, p));
        caption(ui, "WHAT HAPPENS TO THE ANSWER");
        answers(ui, &mut p.answer);
        ui.add_space(8.0);
        ui.add(
            egui::Label::new(help_rich("Replace and Insert can be undone with ⌘Z."))
                .selectable(false),
        );
    }

    caption(ui, "WHAT WOULD BE SENT");
    let line = cached_sent_for(&mut state.ai_sent, p, state.ai_preview.as_ref());
    let shown = Frame::new()
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(
                    RichText::new(icon::INFO)
                        .font(theme::interface_icons(3.0))
                        .color(c.accent),
                );
                ui.add(
                    egui::Label::new(RichText::new(line).font(text_font(0.0)).color(c.text_dim))
                        .wrap(),
                );
            });
        });
    dashed_outline(ui, shown.response.rect, c.control_edge);
    set_up
}

/// A dashed edge round `rect`.
fn dashed_outline(ui: &Ui, rect: egui::Rect, colour: Color32) {
    let r = rect.shrink(0.5);
    let corners = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    ui.painter().extend(egui::Shape::dashed_line(
        &corners,
        Stroke::new(1.0, colour),
        4.0,
        3.0,
    ));
}

fn works_on_help(w: WorksOn) -> &'static str {
    match w {
        WorksOn::Function => "The function the caret is in",
        WorksOn::Selection => "The text you have selected",
        WorksOn::File => "Everything in the file",
    }
}

/// What it works on, as the sentence says it.
fn works_on_words(w: WorksOn) -> &'static str {
    match w {
        WorksOn::Function => "the function at the click",
        WorksOn::Selection => "the selection",
        WorksOn::File => "the whole file",
    }
}

/// A rounded chip in the sentence: outlined and tinted when on. Read out
/// as `name`, pressed or not.
fn chip(
    ui: &mut Ui,
    text: &str,
    on: bool,
    enabled: bool,
    sense: Sense,
    name: &str,
) -> egui::Response {
    let c = theme::c();
    let ink = if !enabled {
        c.text_dim.gamma_multiply(0.6)
    } else if on {
        c.text
    } else {
        c.label
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), text_font(0.0), ink);
    let size = vec2(galley.size().x + 22.0, 26.0);
    let sense = if enabled { sense } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let fill = if on && enabled {
        c.accent_fill
    } else if enabled && response.hovered() {
        c.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    let edge = if on && enabled {
        c.accent
    } else {
        c.control_edge
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(13),
        fill,
        Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, ink);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name));
    response
}

/// A word of the sentence.
fn word(ui: &mut Ui, text: &str, size: f32) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(text_font(size))
                .color(theme::c().label),
        )
        .selectable(false),
    );
}

/// "Send [the function at the click ▾] with [lines before] [lines after]
/// [its imports]", and "Or [the whole file] instead".
fn sends(ui: &mut Ui, p: &mut Prompt) {
    ui.add_space(12.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(7.0, 8.0);
        word(ui, "Send", LABEL_SIZE);
        works_on_chip(ui, p);
        if p.works_on == WorksOn::File {
            return;
        }
        word(ui, "with", LABEL_SIZE);
        let around = !p.whole_file;
        lines_chip(ui, &mut p.before, 20, "lines before", around);
        lines_chip(ui, &mut p.after, 10, "lines after", around);
        let imports = chip(
            ui,
            "its imports",
            p.imports,
            around,
            Sense::click(),
            "its imports",
        )
        .on_hover_text("So the answer uses what the file already has");
        if imports.clicked() {
            p.imports = !p.imports;
        }
    });
    ui.add_space(8.0);
    if p.works_on == WorksOn::File {
        ui.add(
            egui::Label::new(help_rich("The whole file has all the context it needs."))
                .selectable(false),
        );
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(7.0, 8.0);
            word(ui, "Or send", HELP_SIZE);
            let whole = chip(
                ui,
                "the whole file",
                p.whole_file,
                true,
                Sense::click(),
                "the whole file",
            )
            .on_hover_text("In place of the lines before and after it, and its imports");
            if whole.clicked() {
                p.whole_file = !p.whole_file;
            }
            word(ui, "instead.", HELP_SIZE);
        });
    }
    ui.add_space(12.0);
}

/// The first chip: what it works on, chosen from a menu.
fn works_on_chip(ui: &mut Ui, p: &mut Prompt) {
    let c = theme::c();
    let text = format!("{}  {}", works_on_words(p.works_on), " ");
    let response = chip(ui, &text, true, true, Sense::click(), "Works on");
    // The caret, drawn in the icon face over the space left for it.
    ui.painter().text(
        response.rect.right_center() - vec2(12.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        icon::CARET_DOWN,
        theme::interface_icons(-2.0),
        c.text,
    );
    let response = response.on_hover_text(works_on_help(p.works_on));
    egui::Popup::menu(&response)
        .frame(widgets::popup_frame())
        .width(260.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for w in WorksOn::ALL {
                if option(ui, works_on_words(w), works_on_help(w), p.works_on == w).clicked() {
                    p.works_on = w;
                    ui.close();
                }
            }
        });
}

/// A choice in the Works on menu: the words and a grey line.
fn option(ui: &mut Ui, text: &str, help: &str, selected: bool) -> egui::Response {
    let c = theme::c();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let fill = if selected {
        c.accent_fill
    } else if response.hovered() {
        c.hover_bg
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    painter.text(
        rect.left_top() + vec2(12.0, 7.0),
        egui::Align2::LEFT_TOP,
        text,
        text_font(0.0),
        c.text,
    );
    painter.text(
        rect.left_top() + vec2(12.0, 25.0),
        egui::Align2::LEFT_TOP,
        help,
        text_font(HELP_SIZE),
        c.text_dim,
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, text));
    response
}

/// "20 lines before": click to send them or not; drag sideways for more
/// or fewer.
fn lines_chip(ui: &mut Ui, value: &mut Option<u32>, default: u32, name: &str, enabled: bool) {
    let text = match value {
        Some(n) => format!("{n} {name}"),
        None => name.to_owned(),
    };
    let response = chip(
        ui,
        &text,
        value.is_some(),
        enabled,
        Sense::click_and_drag(),
        name,
    );
    if let Some(n) = value
        && response.dragged()
    {
        // Six points a line, kept across frames so slow drags count.
        let steps = ui.data_mut(|d| {
            let moved = d.get_temp_mut_or_default::<f32>(response.id);
            *moved += response.drag_delta().x;
            let steps = (*moved / 6.0).trunc();
            *moved -= steps * 6.0;
            steps
        });
        *n = (*n as f32 + steps).clamp(1.0, 500.0) as u32;
    }
    let hover = if value.is_some() {
        "Drag sideways for more or fewer lines; click to leave them out"
    } else if name == "lines before" {
        "The code just above it, for context"
    } else {
        "The code just below it"
    };
    if response.on_hover_text(hover).clicked() {
        *value = match value {
            Some(_) => None,
            None => Some(default),
        };
    }
}

/// What happens to the answer: four tiles, one chosen; two by two when
/// there isn't room for four across.
fn answers(ui: &mut Ui, answer: &mut Reply) {
    let c = theme::c();
    let gap = 10.0;
    let across = if ui.available_width() >= 560.0 { 4 } else { 2 };
    let width = ((ui.available_width() - gap * (across - 1) as f32) / across as f32).floor();
    let about = |r: Reply| match r {
        Reply::Panel => ("AI panel", "Shown beside the code; nothing changes"),
        Reply::Replace => ("Replace", "Swaps the code it was sent"),
        Reply::Insert => ("Insert below", "Added under the code it was sent"),
        _ => ("Copy", "Put on the clipboard"),
    };
    let help_job = |text: &str| {
        LayoutJob::simple(
            text.to_owned(),
            text_font(HELP_SIZE),
            c.text_dim,
            width - 28.0,
        )
    };
    // Every tile as tall as the tallest.
    let tallest = Reply::CHOICES
        .iter()
        .map(|r| ui.painter().layout_job(help_job(about(*r).1)).size().y)
        .fold(0.0, f32::max);
    let height = 56.0 + tallest + 14.0;
    for row in Reply::CHOICES.chunks(across) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &r in row {
                let (title, help) = about(r);
                let on = *answer == r;
                let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
                let fill = if on {
                    c.accent_fill
                } else if response.hovered() {
                    c.hover_bg
                } else {
                    c.group_bg
                };
                let edge = if on { c.accent } else { c.control_edge };
                let painter = ui.painter();
                painter.rect(
                    rect,
                    CornerRadius::same(10),
                    fill,
                    Stroke::new(1.0, edge),
                    egui::StrokeKind::Inside,
                );
                let dot = rect.left_top() + vec2(19.0, 19.0);
                painter.circle_stroke(dot, 5.0, Stroke::new(2.0, edge));
                if on {
                    painter.circle_filled(dot, 2.5, c.accent);
                }
                painter.text(
                    rect.left_top() + vec2(14.0, 32.0),
                    egui::Align2::LEFT_TOP,
                    title,
                    text_font(LABEL_SIZE),
                    c.text,
                );
                let galley = painter.layout_job(help_job(help));
                painter.galley(rect.left_top() + vec2(14.0, 56.0), galley, c.text_dim);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, on, title)
                });
                if response.clicked() {
                    *answer = r;
                }
            }
        });
        ui.add_space(gap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_prompts::{Prompt, WorksOn, ai_comments};

    const GO: &str = "package main\n\nfunc Add(a, b int) int {\n\treturn a + b\n}\n";

    fn preview() -> Preview {
        Preview {
            path: "add.go".into(),
            text: GO.into(),
            lang: crate::highlight::Lang::Go,
            selection: None,
            function: Some(14..GO.len() - 1),
            stamp: 1,
        }
    }

    #[test]
    fn the_sent_for_line_is_worked_out_once_per_file_state() {
        let mut cache = None;
        let p = ai_comments();
        let first = cached_sent_for(&mut cache, &p, Some(&preview()));
        assert!(first.starts_with("add.go"));
        // Same file state and prompt: the cached line, not worked out again.
        cache.as_mut().unwrap().2 = "cached".into();
        assert_eq!(cached_sent_for(&mut cache, &p, Some(&preview())), "cached");
        // A new state of the file: worked out again.
        let newer = Preview {
            stamp: 2,
            ..preview()
        };
        assert_eq!(cached_sent_for(&mut cache, &p, Some(&newer)), first);
    }

    #[test]
    fn sent_for_line_without_a_file() {
        assert_eq!(
            sent_for(&ai_comments(), None),
            "Open a file to see what would be sent"
        );
    }

    #[test]
    fn sent_for_line_with_a_function() {
        let line = sent_for(&ai_comments(), Some(&preview()));
        assert!(line.starts_with("add.go › func Add"), "{line}");
        let selection = Prompt {
            works_on: WorksOn::Selection,
            ..Prompt::default()
        };
        assert_eq!(
            sent_for(&selection, Some(&preview())),
            "Select some code to see what would be sent"
        );
    }

    #[test]
    fn new_adds_and_selects_a_prompt() {
        let mut list = vec![ai_comments()];
        let selected = apply(&mut list, ListOp::New);
        assert_eq!(selected, 1);
        assert_eq!(list[1].title, "New Prompt");
        let selected = apply(&mut list, ListOp::Duplicate(0));
        assert_eq!(selected, 1);
        assert_eq!(list[1].title, "AI Comments copy");
        assert!(!list[1].builtin, "a copy isn't the built-in one");
        let selected = apply(&mut list, ListOp::Move(2, 0));
        assert_eq!(selected, 0);
        assert_eq!(list[0].title, "New Prompt");
    }

    #[test]
    fn delete_then_reset_brings_ai_comments_back() {
        let mut list = vec![ai_comments(), Prompt::default()];
        apply(&mut list, ListOp::Delete(0));
        assert_eq!(list.len(), 1);
        assert!(!list.contains(&ai_comments()));
        let selected = apply(&mut list, ListOp::Reset);
        assert_eq!(selected, 0);
        assert_eq!(list[0], ai_comments());
        assert_eq!(list.len(), 2);
        assert!(list.contains(&ai_comments()));
        // A changed AI Comments is put back as it was, in place.
        list[0].title = "Comments".into();
        assert!(!list.contains(&ai_comments()));
        apply(&mut list, ListOp::Reset);
        assert_eq!(list[0], ai_comments());
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn the_search_matches_titles_and_descriptions() {
        let p = Prompt {
            title: "Explain".into(),
            description: "Says what the code does".into(),
            ..Prompt::default()
        };
        assert!(matches(&p, ""));
        assert!(matches(&p, "expl"));
        assert!(matches(&p, "CODE DOES"));
        assert!(!matches(&p, "bugs"));
    }

    #[test]
    fn a_prompts_line_in_the_list_says_what_it_does() {
        assert_eq!(meta(&ai_comments()), "Function · adds comments · built in");
        let p = Prompt {
            works_on: WorksOn::Selection,
            answer: Reply::Replace,
            ..Prompt::default()
        };
        assert_eq!(meta(&p), "Selection · replaces it");
    }

    #[test]
    fn search_finds_ai_prompts() {
        let find = |label: &str| index().iter().find(|e| e.label == label).copied();
        assert_eq!(find("Works on").unwrap().pane, Pane::AiPrompts);
        assert_eq!(find("The answer").unwrap().pane, Pane::AiPrompts);
    }
}
