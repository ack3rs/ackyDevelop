//! The screens connected now, in points with the top-left of the main screen
//! at 0,0 (as window positions are), the main screen first. Used to keep a
//! window that's put back where it was from landing on a screen that's gone.

/// Empty when they can't be read (not on the main thread, as in tests), so
/// the window goes where it was.
#[cfg(target_os = "macos")]
pub fn list() -> Vec<egui::Rect> {
    read(false)
}

/// Each screen less its menu bar and Dock: the area a zoomed window fills.
#[cfg(target_os = "macos")]
pub fn usable() -> Vec<egui::Rect> {
    read(true)
}

#[cfg(target_os = "macos")]
fn read(usable: bool) -> Vec<egui::Rect> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSScreen;
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let screens = NSScreen::screens(mtm);
    // AppKit counts up from the bottom of the main screen; windows down from its top.
    let Some(top) = screens.iter().next().map(|s| {
        let f = s.frame();
        f.origin.y + f.size.height
    }) else {
        return Vec::new();
    };
    screens
        .iter()
        .map(|s| if usable { s.visibleFrame() } else { s.frame() })
        .map(|f| {
            egui::Rect::from_min_size(
                egui::pos2(f.origin.x as f32, (top - f.origin.y - f.size.height) as f32),
                egui::vec2(f.size.width as f32, f.size.height as f32),
            )
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
pub fn list() -> Vec<egui::Rect> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
pub fn usable() -> Vec<egui::Rect> {
    Vec::new()
}
