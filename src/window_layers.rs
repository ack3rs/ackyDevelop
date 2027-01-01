//! Old frames aren't stretched while a window is resized (#147).
//!
//! wgpu draws each window into a Metal layer that takes the window's new
//! size at once. Until a frame of that size is drawn, Core Animation shows
//! the last one, and by default stretches it to fit, so text goes squashed
//! or wide. The first window draws in step with a resize (eframe's jitter
//! fix), but every other window is an egui immediate viewport, drawn only as
//! part of the first window's frame, a moment later. Anchored to the top
//! left instead, an old frame shows as it was, cut off or beside a strip of
//! background, until the new one replaces it.

/// Anchor every window's Metal layer to its top-left corner. Cheap enough
/// to run each frame, so new windows are covered from their first.
#[cfg(target_os = "macos")]
pub fn anchor_contents() {
    use objc2_quartz_core::{CALayer, CAMetalLayer, kCAGravityBottomLeft, kCAGravityTopLeft};
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    for window in app.windows() {
        let Some(root) = window.contentView().and_then(|v| v.layer()) else {
            continue;
        };
        // wgpu's layer is a sublayer of the view's, unless the view's own is one.
        // SAFETY: reading a main-thread layer's sublayers, on the main thread.
        let sublayers = unsafe { root.sublayers() };
        let layers = std::iter::once(root.clone()).chain(sublayers.into_iter().flatten());
        for layer in layers {
            let Some(metal) = layer.downcast_ref::<CAMetalLayer>() else {
                continue;
            };
            let layer: &CALayer = metal;
            // "Top" is the top in the layer's own geometry: in a flipped
            // one, the bottom edge on screen.
            // SAFETY: the statics are QuartzCore's constant strings.
            let gravity = unsafe {
                if layer.contentsAreFlipped() {
                    kCAGravityBottomLeft
                } else {
                    kCAGravityTopLeft
                }
            };
            if *layer.contentsGravity() != *gravity {
                layer.setContentsGravity(gravity);
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn anchor_contents() {}
