//! Moving the window by our own title bar and the Settings header (#6).
//!
//! On macOS our title bar is drawn under the system's own, which is
//! transparent but still drags the window from the top 32 points. Below that
//! we have to ask. egui's `StartDrag` asks at the end of the frame, and by
//! then a quick flick may be over: macOS ignores the move and logs "Window
//! move completed without beginning". So we ask at once, and only if the
//! button is still down.

/// Move the window if `area` is being dragged. It must sense drags.
pub fn drag_window(ui: &egui::Ui, area: &egui::Response) {
    if area.drag_started() {
        #[cfg(target_os = "macos")]
        macos(ui);
        #[cfg(not(target_os = "macos"))]
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

#[cfg(target_os = "macos")]
fn macos(ui: &egui::Ui) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent};

    // Tests draw away from the main thread and have no window to move.
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let Some(event) = NSApplication::sharedApplication(main).currentEvent() else {
        return;
    };
    let Some(window) = event.window(main) else {
        return;
    };
    let pressed_at = ui.input(|i| i.pointer.press_origin().unwrap_or_default().y);
    let strip = window.frame().size.height - window.contentLayoutRect().size.height;
    // egui's points are the system's, scaled by its zoom.
    let pressed_at = pressed_at * ui.ctx().zoom_factor();
    let held = NSEvent::pressedMouseButtons() & 1 == 1;
    if should_ask(pressed_at, strip as f32, held) {
        window.performWindowDragWithEvent(&event);
    }
}

/// Whether to ask macOS for a move: not in the `strip` at the top that it
/// drags itself, and not once the button is up.
#[cfg(target_os = "macos")]
fn should_ask(pressed_at: f32, strip: f32, held: bool) -> bool {
    held && pressed_at >= strip
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn only_asks_below_the_strip_macos_drags_itself_while_the_button_is_down() {
        // The title bar is 40 points tall; macOS moves the window from the
        // top 32 without being asked.
        assert!(!should_ask(9.0, 32.0, true));
        assert!(!should_ask(31.9, 32.0, true));
        assert!(should_ask(32.0, 32.0, true));
        assert!(should_ask(38.0, 32.0, true));
        // A quick flick is over before the app hears about it. Asking then
        // is what logs "Window move completed without beginning".
        assert!(!should_ask(38.0, 32.0, false));
        // No native title bar, such as in full screen.
        assert!(should_ask(0.0, 0.0, true));
    }
}
