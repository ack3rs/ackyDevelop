//! The app icon (assets/icon.svg is the source; the PNGs are made from it),
//! used for the window and Dock, and the Welcome screen's logo
//! (assets/welcome-logo.png, the flat acky logo with a thin white edge),
//! which reads better on the dark background than the Liquid Glass icon.

use egui::{ColorImage, TextureHandle, TextureOptions};

const PNG: &[u8] = include_bytes!("../assets/icon-256.png");
const WELCOME_LOGO: &[u8] = include_bytes!("../assets/welcome-logo.png");
/// Drawn for the Welcome sidebar's 44 pt corner, at that size.
const SIDEBAR_ICON: &[u8] = include_bytes!("../assets/welcome-icon-44.png");

/// Window and Dock icon. Empty (the default icon) if decoding ever fails.
pub fn window_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(PNG).unwrap_or_default()
}

/// The icon for a window's builder. Run from the Mac app bundle, it is
/// empty, which tells eframe to leave the Dock alone: the bundle's icon
/// already has macOS's own margins, and our PNG set at runtime would draw
/// a little larger than it (#130). An empty icon is not the same as none:
/// with none, eframe sets egui's own icon. Elsewhere (Linux, or a Mac
/// `cargo run` with no bundle icon to fall back on) it is our PNG.
pub fn builder_icon() -> egui::IconData {
    if in_mac_bundle() {
        egui::IconData::default()
    } else {
        window_icon()
    }
}

/// Whether this process runs from inside a Mac `.app` bundle.
fn in_mac_bundle() -> bool {
    cfg!(target_os = "macos")
        && std::env::current_exe()
            .is_ok_and(|exe| exe.to_string_lossy().contains(".app/Contents/MacOS/"))
}

/// The app icon, for Settings › About.
pub fn app_texture(ctx: &egui::Context) -> TextureHandle {
    let icon = window_icon();
    let size = [icon.width as usize, icon.height as usize];
    let image = ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    let options = TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    ctx.load_texture("app-icon", image, options)
}

/// The small logo in the Welcome sidebar's top-left corner.
pub fn sidebar_texture(ctx: &egui::Context) -> TextureHandle {
    let icon = eframe::icon_data::from_png_bytes(SIDEBAR_ICON).unwrap_or_else(|_| window_icon());
    let size = [icon.width as usize, icon.height as usize];
    let image = ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    ctx.load_texture("welcome-sidebar-icon", image, TextureOptions::LINEAR)
}

/// The Welcome screen's logo as a texture.
pub fn texture(ctx: &egui::Context) -> TextureHandle {
    let icon = eframe::icon_data::from_png_bytes(WELCOME_LOGO).unwrap_or_else(|_| window_icon());
    let size = [icon.width as usize, icon.height as usize];
    let image = ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
    // Mipmaps keep the edge smooth when the 512 px logo is drawn small
    // (the sidebar's is 44 pt).
    let options = TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    ctx.load_texture("welcome-logo", image, options)
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_decodes() {
        let icon = super::window_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        let logo = eframe::icon_data::from_png_bytes(super::WELCOME_LOGO).unwrap();
        assert_eq!((logo.width, logo.height), (512, 512));
        let small = eframe::icon_data::from_png_bytes(super::SIDEBAR_ICON).unwrap();
        assert_eq!((small.width, small.height), (44, 44));
    }
}
