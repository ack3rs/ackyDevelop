//! Small shared widgets: icon buttons, pill tabs, project badges.

use crate::{design, theme};
use egui::{Align2, Color32, CornerRadius, FontId, Response, Sense, Stroke, StrokeKind, Ui, vec2};

/// A square icon button. `active` draws the filled square behind it.
pub fn icon_button(ui: &mut Ui, icon: &str, active: bool, tip: &str) -> Response {
    icon_button_coloured(ui, icon, active, tip, None)
}

/// Lines down a tree's row, under the arrow of each folder it's in. `left`
/// is the middle of the outermost arrow and `step` the indent. Rows touch,
/// so together they make one line per open folder.
pub fn tree_guides(painter: &egui::Painter, rect: egui::Rect, left: f32, step: f32, depth: usize) {
    let stroke = egui::Stroke::new(1.0, theme::c().text_dim.gamma_multiply(0.35));
    for level in 0..depth {
        let x = left + level as f32 * step;
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            stroke,
        );
    }
}

/// A horizontal line across the whole of a frame, margins included, like
/// the panel borders (#11). `margin` is the frame's inner margin.
pub fn flush_separator(ui: &mut Ui, margin: egui::Margin) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    let inner = ui.max_rect();
    ui.painter()
        .with_clip_rect(inner.expand2(vec2(margin.leftf().max(margin.rightf()), 0.0)))
        .line_segment(flush_line(inner, rect.center().y, margin), stroke);
}

/// The ends of a line at `y` across `inner` and its left and right margins.
fn flush_line(inner: egui::Rect, y: f32, margin: egui::Margin) -> [egui::Pos2; 2] {
    [
        egui::pos2(inner.left() - margin.leftf(), y),
        egui::pos2(inner.right() + margin.rightf(), y),
    ]
}

/// A small solid triangle for something that opens and closes: ▸ when
/// closed, ▾ when open (#6).
pub fn disclosure(painter: &egui::Painter, center: egui::Pos2, open: bool, colour: Color32) {
    painter.add(egui::Shape::convex_polygon(
        disclosure_points(center, open).to_vec(),
        colour,
        Stroke::NONE,
    ));
}

/// The triangle's corners, inside a 7×7 box around `center`.
fn disclosure_points(center: egui::Pos2, open: bool) -> [egui::Pos2; 3] {
    let (half, depth) = (3.5, 3.0);
    let c = center;
    if open {
        [
            egui::pos2(c.x - half, c.y - depth / 2.0),
            egui::pos2(c.x + half, c.y - depth / 2.0),
            egui::pos2(c.x, c.y + depth / 2.0),
        ]
    } else {
        [
            egui::pos2(c.x - depth / 2.0, c.y - half),
            egui::pos2(c.x + depth / 2.0, c.y),
            egui::pos2(c.x - depth / 2.0, c.y + half),
        ]
    }
}

/// Like [`icon_button`], with an optional fixed icon colour (Run is green).
pub fn icon_button_coloured(
    ui: &mut Ui,
    icon: &str,
    active: bool,
    tip: &str,
    colour: Option<Color32>,
) -> Response {
    icon_button_sized(ui, icon, active, tip, colour, 28.0)
}

/// An icon button `height` tall, to sit level with shorter things beside
/// it (the bottom tabs' +, #10).
pub fn icon_button_sized(
    ui: &mut Ui,
    icon: &str,
    active: bool,
    tip: &str,
    colour: Option<Color32>,
    height: f32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, height), Sense::click());
    let enabled = ui.is_enabled();
    let hovered = enabled && response.hovered();
    if active || hovered {
        let fill = if active {
            theme::c().pressed_bg
        } else {
            theme::c().hover_bg
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    }
    let fg = colour.unwrap_or(if active || hovered {
        theme::c().text
    } else {
        theme::c().text_dim
    });
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(theme::ICON_SIZE),
        fg,
    );
    // VoiceOver (and tests) know it by its tooltip.
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, tip));
    response.on_hover_text(tip)
}

/// A small rounded tab. The selected one has a tinted fill.
pub fn pill(ui: &mut Ui, label: &str, selected: bool) -> Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let size = galley.size() + vec2(16.0, 8.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, CornerRadius::same(4), theme::c().accent_fill);
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(4), theme::c().hover_bg);
    }
    let colour = if selected {
        theme::c().text
    } else {
        theme::c().label
    };
    painter.galley(rect.center() - galley.size() / 2.0, galley, colour);
    // Screen readers (and the UI tests) see it as a button with its label.
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    response
}

/// An on/off switch with its label after it (#12): a pill whose knob
/// slides right, filled with `colour` when on. Returns the response,
/// clicked when it changed.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str, colour: Color32) -> Response {
    let c = theme::c();
    let enabled = ui.is_enabled();
    let font = theme::interface_font(0.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let track = vec2(30.0, 18.0);
    let gap = if label.is_empty() { 0.0 } else { 9.0 };
    let size = vec2(
        track.x + gap + galley.size().x,
        track.y.max(galley.size().y),
    );
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool(response.id, *on);
    let track_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left(), rect.center().y - track.y / 2.0),
        track,
    );
    let painter = ui.painter();
    let off_fill = c.pressed_bg;
    let fill = if enabled {
        off_fill.lerp_to_gamma(colour, t)
    } else {
        off_fill
    };
    painter.rect_filled(track_rect, CornerRadius::same(9), fill);
    let knob_x = egui::lerp(track_rect.left() + 9.0..=track_rect.right() - 9.0, t);
    let knob = if enabled && *on {
        c.island_bg
    } else {
        c.text_dim
    };
    painter.circle_filled(egui::pos2(knob_x, track_rect.center().y), 6.0, knob);
    let text = if enabled { c.label } else { c.text_dim };
    painter.galley(
        egui::pos2(
            track_rect.right() + gap,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        text,
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, label));
    response
}

/// A coloured square with a project's initials.
pub fn badge(ui: &mut Ui, initials: &str, colour: Color32, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same((size / 5.0) as u8), colour);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials,
        FontId::new(size * 0.42, theme::display_semibold()),
        theme::c().window_bg,
    );
    response
}

/// The frame of a popup list, as the Code Suggestions provider list:
/// raised, outlined, rounded, with a soft shadow.
pub fn popup_frame() -> egui::Frame {
    let c = theme::c();
    egui::Frame::new()
        .fill(theme::mix(c.group_bg, c.text, 0.03))
        .stroke(Stroke::new(1.0, c.control_edge))
        .corner_radius(10)
        .inner_margin(egui::Margin::same(8))
        .shadow(egui::Shadow {
            offset: [0, 12],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(110),
        })
}

/// A popup's group name: small spaced capitals ("LOCAL · STAYS ON THIS MAC").
pub fn popup_caption(ui: &mut Ui, text: &str, colour: Color32) -> Response {
    let mut job = egui::text::LayoutJob::default();
    let mut format = egui::TextFormat::simple(theme::interface_font(-2.0), colour);
    format.extra_letter_spacing = 1.0;
    job.append(&text.to_uppercase(), 0.0, format);
    ui.add_space(4.0);
    let response = ui
        .horizontal(|ui| {
            ui.add_space(12.0);
            ui.add(egui::Label::new(job).selectable(false))
        })
        .inner;
    ui.add_space(2.0);
    response
}

/// The height [`popup_caption`] takes.
pub const POPUP_CAPTION_HEIGHT: f32 = 22.0;

/// A line between a popup's groups.
pub fn popup_divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), POPUP_DIVIDER_HEIGHT),
        Sense::hover(),
    );
    let x = rect.x_range().shrink(4.0);
    ui.painter().hline(
        x,
        rect.center().y,
        Stroke::new(1.0, theme::c().control_edge),
    );
}

/// The height [`popup_divider`] takes, with its space.
pub const POPUP_DIVIDER_HEIGHT: f32 = 13.0;

/// Dim text in the small size.
pub fn dim(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into()).color(theme::c().text_dim)
}

/// A tick box with its label, which can be clicked too.
pub fn check(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let c = theme::c();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let gap = 7.0;
    let width = ui.available_width() - design::CHECK_SIZE - gap;
    let galley = ui
        .painter()
        .layout(label.to_owned(), font, c.label, width.max(60.0));
    let height = galley.size().y.max(design::CHECK_SIZE);
    let size = vec2(design::CHECK_SIZE + gap + galley.size().x, height);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let first_line = galley.rows.first().map_or(height, |r| r.height());
    let middle = rect.top() + first_line.max(design::CHECK_SIZE) / 2.0;
    let square = egui::Rect::from_center_size(
        egui::pos2(rect.left() + design::CHECK_SIZE / 2.0, middle),
        egui::Vec2::splat(design::CHECK_SIZE),
    );
    let painter = ui.painter();
    let edge = if response.hovered() || response.has_focus() {
        c.accent
    } else {
        c.control_edge
    };
    painter.rect(
        square,
        CornerRadius::same(design::CHECK_RADIUS as u8),
        c.control,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    if *on {
        let at = |x: f32, y: f32| square.min + square.size() * vec2(x, y);
        painter.add(egui::Shape::line(
            vec![at(0.24, 0.52), at(0.43, 0.72), at(0.77, 0.28)],
            Stroke::new(2.0, c.accent),
        ));
    }
    let text = egui::pos2(square.right() + gap, rect.top());
    painter.galley(text, galley, c.label);
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, label));
    response
}

/// egui's tick box, looking like [`check`]. For rows in lists.
pub fn checkbox(ui: &mut Ui, tick: egui::Checkbox) -> Response {
    ui.scope(|ui| {
        let c = theme::c();
        let widgets = &mut ui.visuals_mut().widgets;
        for w in [&mut widgets.inactive, &mut widgets.hovered] {
            w.fg_stroke = Stroke::new(2.0, c.accent);
        }
        widgets.inactive.bg_stroke = Stroke::new(1.0, c.control_edge);
        widgets.hovered.bg_stroke = Stroke::new(1.0, c.accent);
        ui.add(tick)
    })
    .inner
}

/// Dropdowns and fields from here on have a visible edge.
pub fn outlined(ui: &mut Ui) {
    let edge = Stroke::new(1.0, theme::c().control_edge);
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_stroke = edge;
    widgets.hovered.bg_stroke = edge;
    widgets.open.bg_stroke = edge;
}

/// Buttons from here on have none: undoes [`outlined`].
pub fn plain(ui: &mut Ui) {
    let widgets = ui.ctx().global_style().visuals.widgets.clone();
    ui.visuals_mut().widgets = widgets;
}

/// A section's name with a rule to the edge of the page.
pub fn section(ui: &mut Ui, name: &str) {
    let right = ui.max_rect().right();
    let drawn = ui.label(dim(name)).rect;
    let y = drawn.center().y;
    if right > drawn.right() + 8.0 {
        ui.painter().hline(
            drawn.right() + 8.0..=right,
            y,
            Stroke::new(1.0, theme::c().hairline),
        );
    }
}

/// A sidebar row with a coloured icon square, as in macOS System Settings.
pub fn nav_row(ui: &mut Ui, glyph: &str, colour: Color32, label: &str, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), design::NAV_ROW_HEIGHT),
        Sense::click(),
    );
    let c = theme::c();
    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), c.accent_fill);
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), c.hover_bg);
    }
    let icon_rect =
        egui::Rect::from_center_size(rect.left_center() + vec2(8.0 + 11.0, 0.0), vec2(22.0, 22.0));
    ui.painter()
        .rect_filled(icon_rect, CornerRadius::same(5), colour);
    ui.painter().text(
        icon_rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        theme::interface_icons(1.0),
        c.window_bg,
    );
    ui.painter().text(
        icon_rect.right_center() + vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::interface_font(0.0),
        if selected { c.text } else { c.label },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

/// A rounded search field, as in the Settings sidebar.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    egui::Frame::new()
        .fill(theme::c().hover_bg)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.label(dim(egui_phosphor::regular::MAGNIFYING_GLASS));
                ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text(hint)
                        .margin(egui::Margin::ZERO)
                        .align(Align2::LEFT_CENTER)
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY),
                )
            })
            .inner
        })
        .inner
}

/// A − value + stepper for numbers you'd rather not type: font sizes, line
/// height. The buttons stop at the ends of `range`; `label` formats the
/// value. Returns true if the value changed.
pub fn stepper(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    label: impl Fn(f32) -> String,
) -> bool {
    let (min, max) = (*range.start(), *range.end());
    // Snap to the step grid so repeated steps don't drift (13.0 → 14.0).
    let snap = |v: f32| ((v / step).round() * step).clamp(min, max);
    let before = *value;
    ui.spacing_mut().item_spacing.x = 2.0;
    let text = label(*value);
    plain(ui);
    let mut button = |ui: &mut Ui, by: f32| {
        let (sign, tip, more) = if by > 0.0 {
            ("+", "Bigger", *value < max - step / 2.0)
        } else {
            ("−", "Smaller", *value > min + step / 2.0)
        };
        let size = vec2(24.0, design::CONTROL_HEIGHT);
        let button = egui::Button::new(sign).min_size(size);
        if ui.add_enabled(more, button).on_hover_text(tip).clicked() {
            *value = snap(*value + by);
        }
    };
    // Right-to-left layouts add the rightmost first.
    let rightwards = !ui.layout().prefer_right_to_left();
    button(ui, if rightwards { -step } else { step });
    let (rect, _) = ui.allocate_exact_size(vec2(64.0, design::CONTROL_HEIGHT), Sense::hover());
    let radius = CornerRadius::same(design::CONTROL_RADIUS as u8);
    ui.painter().rect_filled(rect, radius, theme::c().window_bg);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        &text,
        theme::interface_font(-1.0),
        theme::c().label,
    );
    button(ui, if rightwards { step } else { -step });
    *value != before
}

/// A shortcut recorder: shows the shortcut (⌘?); click it, then press
/// the keys. While recording it shows the modifiers held so far (⌘⇧…).
/// Esc cancels, Delete or Backspace clears, a click elsewhere stops. Only
/// combinations with Cmd, Ctrl or Alt are taken, so typing can't trigger
/// them. The response is marked changed when `value` changed.
pub fn shortcut_recorder(ui: &mut Ui, value: &mut String, id_salt: &str) -> Response {
    let id = ui.make_persistent_id(("shortcut_recorder", id_salt));
    let mut recording = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let mut changed = false;
    if recording {
        let mut done = false;
        ui.input_mut(|i| {
            let mut keep = Vec::with_capacity(i.events.len());
            for event in std::mem::take(&mut i.events) {
                match &event {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if !done => {
                        let plain = !(modifiers.command || modifiers.ctrl || modifiers.alt);
                        match key {
                            egui::Key::Escape if plain => done = true,
                            egui::Key::Backspace | egui::Key::Delete if plain => {
                                value.clear();
                                changed = true;
                                done = true;
                            }
                            _ if plain => {}
                            _ => {
                                *value = crate::commands::shortcut_text(*modifiers, *key);
                                changed = true;
                                done = true;
                            }
                        }
                    }
                    // Swallow the keys and text while recording.
                    egui::Event::Key { .. } | egui::Event::Text(_) => {}
                    _ => keep.push(event),
                }
            }
            i.events = keep;
        });
        if done {
            recording = false;
        }
    }
    let label = if recording {
        let m = ui.input(|i| i.modifiers);
        let mut held = String::new();
        for (on, symbol) in [
            (m.ctrl && !(m.command && !cfg!(target_os = "macos")), '⌃'),
            (m.alt, '⌥'),
            (m.shift, '⇧'),
            (m.mac_cmd || (m.command && cfg!(target_os = "macos")), '⌘'),
        ] {
            if on {
                held.push(symbol);
            }
        }
        if held.is_empty() {
            "Press a shortcut…".to_owned()
        } else {
            format!("{held}…")
        }
    } else if value.trim().is_empty() {
        "None".to_owned()
    } else {
        match crate::commands::egui_shortcut(value) {
            // ⌘⇧/ or ⌘?: the modifiers in Apple's order, then the key's
            // symbol (not egui's name for it, "Questionmark").
            Some(s) => {
                let mods = crate::commands::shortcut_label(&crate::commands::shortcut_text(
                    s.modifiers,
                    egui::Key::A,
                ));
                format!(
                    "{}{}",
                    mods.trim_end_matches('A'),
                    s.logical_key.symbol_or_name()
                )
            }
            None => value.clone(),
        }
    };
    let text = if recording {
        egui::RichText::new(label).color(theme::c().accent)
    } else {
        egui::RichText::new(label)
    };
    let mut response = ui
        .add(
            egui::Button::new(text)
                .selected(recording)
                .min_size(egui::vec2(150.0, 0.0)),
        )
        .on_hover_text(if recording {
            "Press the keys, with Cmd, Ctrl or Alt. Esc cancels; Delete clears"
        } else {
            "Click, then press the shortcut"
        });
    if response.clicked() {
        recording = !recording;
    } else if recording && ui.input(|i| i.pointer.any_pressed()) && !response.hovered() {
        recording = false;
    }
    if recording {
        // Show modifiers as they're pressed.
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| {
        d.insert_temp(id, recording);
        d.insert_temp(recording_id(), recording);
    });
    if changed {
        response.mark_changed();
    }
    response
}

fn recording_id() -> egui::Id {
    egui::Id::unique("shortcut_recorder_active")
}

/// A shortcut recorder is listening, so Esc and ⌘W belong to it rather
/// than closing the window.
pub fn recording_shortcut(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(recording_id()))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flush_line_spans_the_margins_too() {
        // #11: the line under the bottom tabs reaches the panel's edges.
        let inner = egui::Rect::from_min_max(egui::pos2(18.0, 40.0), egui::pos2(600.0, 300.0));
        let [a, b] = flush_line(inner, 50.0, egui::Margin::same(8));
        assert_eq!((a.x, b.x), (10.0, 608.0));
        assert_eq!((a.y, b.y), (50.0, 50.0));
    }

    #[test]
    fn disclosure_points_right_when_closed_and_down_when_open() {
        let c = egui::pos2(10.0, 10.0);
        let shut = disclosure_points(c, false);
        let tip = shut.iter().max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
        assert!(
            tip.x > c.x && (tip.y - c.y).abs() < 0.01,
            "points right: {shut:?}"
        );
        let open = disclosure_points(c, true);
        let tip = open.iter().max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
        assert!(
            tip.y > c.y && (tip.x - c.x).abs() < 0.01,
            "points down: {open:?}"
        );
        for p in shut.iter().chain(&open) {
            assert!(
                (p.x - c.x).abs() <= 3.5 && (p.y - c.y).abs() <= 3.5,
                "about 7px across: {p:?}"
            );
        }
    }

    /// One frame of a lone recorder; returns its response.
    fn recorder_frame(
        ctx: &egui::Context,
        value: &mut String,
        events: Vec<egui::Event>,
    ) -> Response {
        let mut out = None;
        ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(400., 100.),
                )),
                ..Default::default()
            },
            |ui| out = Some(shortcut_recorder(ui, value, "test")),
        )
        .drop_without_applying_deltas();
        out.unwrap()
    }

    fn press(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn click_recorder(ctx: &egui::Context, value: &mut String) {
        let at = recorder_frame(ctx, value, vec![]).rect.center();
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        recorder_frame(
            ctx,
            value,
            vec![egui::Event::PointerMoved(at), button(true)],
        );
        recorder_frame(ctx, value, vec![button(false)]);
    }

    #[test]
    fn shortcut_recorder_takes_the_pressed_keys() {
        use egui::{Key, Modifiers};
        let ctx = egui::Context::default();
        let mut value = String::new();
        click_recorder(&ctx, &mut value);
        assert!(recording_shortcut(&ctx), "listening after a click");
        // Plain keys are typing, not shortcuts: ignored.
        let r = recorder_frame(&ctx, &mut value, vec![press(Key::A, Modifiers::NONE)]);
        assert!(!r.changed() && value.is_empty());
        // ⌘⇧/ is taken and recording stops.
        let r = recorder_frame(
            &ctx,
            &mut value,
            vec![press(Key::Slash, Modifiers::COMMAND | Modifiers::SHIFT)],
        );
        assert!(r.changed());
        let s = crate::commands::egui_shortcut(&value).unwrap();
        assert_eq!(s.logical_key, Key::Slash);
        assert!(s.modifiers.command && s.modifiers.shift);
        assert!(!recording_shortcut(&ctx));
        // Esc cancels and keeps it; Delete clears it.
        click_recorder(&ctx, &mut value);
        recorder_frame(&ctx, &mut value, vec![press(Key::Escape, Modifiers::NONE)]);
        assert!(!recording_shortcut(&ctx));
        assert!(crate::commands::egui_shortcut(&value).is_some());
        click_recorder(&ctx, &mut value);
        recorder_frame(
            &ctx,
            &mut value,
            vec![press(Key::Backspace, Modifiers::NONE)],
        );
        assert!(value.is_empty());
    }
    use egui::{Event, RawInput, accesskit};

    /// Click the stepper's `+` or `−` through the accessibility tree.
    fn click(ctx: &egui::Context, value: &mut f32, label: &str, shown: &mut String) {
        let render =
            |ctx: &egui::Context, value: &mut f32, events: Vec<Event>, shown: &mut String| {
                let out = ctx.run_ui(
                    RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        stepper(ui, value, 1.0..=2.0, 0.05, |v| format!("{v:.2}"));
                        *shown = format!("{:.2}", *value);
                    },
                );
                let nodes = out
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .map(|u| u.nodes.clone())
                    .unwrap_or_default();
                out.drop_without_applying_deltas();
                nodes
            };
        let nodes = render(ctx, value, vec![], shown);
        let id = nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::Button && n.label() == Some(label))
            .map(|(id, _)| *id)
            .expect("button");
        render(
            ctx,
            value,
            vec![Event::AccessKitActionRequest(accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target_tree: accesskit::TreeId::ROOT,
                target_node: id,
                data: None,
            })],
            shown,
        );
    }

    #[test]
    fn line_height_stepper_moves_in_exact_0_05_steps() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut value = 1.1;
        let mut shown = String::new();
        for want in ["1.15", "1.20", "1.25"] {
            click(&ctx, &mut value, "+", &mut shown);
            assert_eq!(shown, want);
        }
        for want in ["1.20", "1.15", "1.10", "1.05", "1.00", "1.00"] {
            click(&ctx, &mut value, "−", &mut shown);
            assert_eq!(shown, want, "stops at 1.00");
        }
        assert_eq!(value, 1.0);
    }
}
