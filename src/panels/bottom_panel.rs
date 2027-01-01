//! The bottom panel's terminal body (#12). The tabs for its sessions are
//! in the shared bottom strip (`bottom_tabs`, #49).

use egui::Ui;
use egui_phosphor::regular as icon;

use super::find_bar::FindBar;
use crate::settings::Settings;
use crate::terminal::{self, BodyAction, TerminalPanel};
use crate::widgets;

/// One terminal in a window of its own (#57), with its own find bar.
pub fn show_floating(
    ui: &mut Ui,
    term: &mut TerminalPanel,
    id: u64,
    find: &mut FindBar,
    settings: &Settings,
) {
    let Some(tab) = term.tabs.iter_mut().find(|t| t.id == id) else {
        return;
    };
    if find.open
        && let Some(session) = &mut tab.session
        && super::find_bar::show_terminal(ui, find, session)
    {
        ui.memory_mut(|m| m.request_focus(tab.widget_id()));
    }
    match terminal::show_body(ui, tab, &settings.terminal) {
        Some(BodyAction::Restart(id)) => term.restart(id, ui.ctx(), &settings.terminal),
        Some(BodyAction::Open(target)) => term.opened = Some(target),
        None => {}
    }
}

/// The strip's active terminal.
pub fn show(ui: &mut Ui, term: &mut TerminalPanel, settings: &Settings) {
    let ctx = ui.ctx().clone();
    let ts = &settings.terminal;
    // Don't start a shell for every project the user merely opens; idle shells
    // are still processes.
    term.ensure_started(&ctx, ts);

    // Session tabs and + are in the bottom strip (#49).
    let mut new_tab = false;

    // ⌘F: the find bar over the active tab's scrollback (#37).
    let mut find_closed = false;
    if term.find.open && term.current().is_some() {
        let bar = &mut term.find;
        if let Some(session) = term.tabs[term.active].session.as_mut() {
            find_closed = super::find_bar::show_terminal(ui, bar, session);
        }
    }
    if find_closed {
        term.end_find(&ctx);
    }
    let action = match term.active_tab() {
        Some(tab) => terminal::show_body(ui, tab, ts),
        None => {
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                ui.label(widgets::dim("No terminals open."));
                if ui.button(format!("{} New terminal", icon::PLUS)).clicked() {
                    new_tab = true;
                }
            });
            None
        }
    };
    if new_tab {
        term.new_tab(&ctx, ts);
    }
    match action {
        Some(BodyAction::Restart(id)) => term.restart(id, &ctx, ts),
        Some(BodyAction::Open(target)) => term.opened = Some(target),
        None => {}
    }
}
