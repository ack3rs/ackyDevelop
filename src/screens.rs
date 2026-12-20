//! The screens connected now, in points with the top-left of the main screen
//! at 0,0 (as window positions are), the main screen first. Used to keep a
//! window that's put back where it was from landing on a screen that's gone.

/// Empty when they can't be read (not on the main thread, as in tests), so
/// the window goes where it was.
#[cfg(target_os = "macos")]
pub fn list() -> Vec<egui::Rect> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSScreen;
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let frames: Vec<_> = NSScreen::screens(mtm).iter().map(|s| s.frame()).collect();
    // AppKit counts up from the bottom of the main screen; windows down from its top.
    let Some(top) = frames.first().map(|f| f.origin.y + f.size.height) else {
        return Vec::new();
    };
    frames
        .iter()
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
