//! The Plugin Editor's own window (#12): one per project window, showing
//! your plugins and that project's, and one from the Welcome window with
//! yours alone. It closes with the window it belongs to.

use egui::{Event, Ui, ViewportBuilder, ViewportCommand, ViewportId};

use super::plugin_editor::PluginEditor;
use crate::commands::Cmd;
use crate::theme;

pub const SIZE: [f32; 2] = [1040.0, 720.0];
pub const MIN_SIZE: [f32; 2] = [720.0, 440.0];

#[derive(Default)]
pub struct PluginWindow {
    pub page: PluginEditor,
    /// It has the keyboard: menu commands are for it.
    pub focused: bool,
    /// Events for its next frame: what the menu bar took (copy, undo…).
    pub inject: Vec<Event>,
    /// Bring it in front on its next frame.
    pub raise: bool,
    frames: u8,
}

impl PluginWindow {
    /// Opened, or asked for again: comes to the front.
    pub fn raise(&mut self) {
        self.raise = true;
    }
}

/// Its viewport, one per window that owns it.
pub fn viewport_id(owner: ViewportId) -> ViewportId {
    ViewportId::from_hash_of(("plugin_editor", owner))
}

/// What happened in it this frame.
#[derive(Default)]
pub struct Outcome {
    /// Closed: its red button, or ⌘W while it had the keyboard.
    pub closed: bool,
    /// App shortcuts pressed in it, to run as the owning window's.
    pub typed: Vec<Cmd>,
}

/// Draw the window. `keys` reads the app's shortcuts from its input;
/// `page` draws the Plugin Editor in it.
pub fn show(
    ctx: &egui::Context,
    owner: ViewportId,
    title: &str,
    window: &mut PluginWindow,
    mut keys: impl FnMut(&egui::Context) -> Vec<Cmd>,
    mut page: impl FnMut(&mut Ui, &mut PluginEditor),
) -> Outcome {
    let id = viewport_id(owner);
    // Drawn as part of its owner's frame, which only runs on input: keep it
    // running until the new window has painted, then bring it forward.
    if window.frames < 3 {
        window.frames += 1;
        ctx.request_repaint();
        if window.frames == 2 {
            window.raise = true;
        }
    }
    if std::mem::take(&mut window.raise) && window.frames >= 2 {
        ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
    }
    let builder = ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(SIZE)
        .with_min_inner_size(MIN_SIZE)
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
        .with_icon(crate::icon::window_icon());
    let mut inject = std::mem::take(&mut window.inject);
    ctx.show_viewport_immediate(id, builder, |ui, _class| {
        let ctx = ui.ctx().clone();
        let (focused, close) = ctx.input_mut(|i| {
            i.events.append(&mut inject);
            let viewport = i.viewport();
            (
                viewport.focused.unwrap_or(false),
                viewport.close_requested(),
            )
        });
        window.focused = focused;
        let mut outcome = Outcome {
            closed: close,
            typed: Vec::new(),
        };
        // While a shortcut is being recorded, the keys are the shortcut.
        if focused && !crate::widgets::recording_shortcut(&ctx) {
            outcome.typed = keys(&ctx);
        }
        if outcome.typed.contains(&Cmd::CloseTab) {
            outcome.typed.retain(|c| *c != Cmd::CloseTab);
            outcome.closed = true;
        }
        egui::Panel::top("plugin_window_title")
            .exact_size(theme::TITLE_BAR_HEIGHT)
            .frame(theme::chrome())
            .show_separator_line(false)
            .show(ui, |ui| super::title_bar::show_window(ui, title));
        egui::CentralPanel::default()
            .frame(theme::content())
            .show(ui, |ui| page(ui, &mut window.page));
        outcome
    })
}
