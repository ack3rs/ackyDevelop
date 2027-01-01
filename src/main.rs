//! ackyDevelop: a small Rust code editor with an IDE-style islands layout.

mod acknowledgements;
mod activity;
mod ai_profiles;
mod ai_prompts;
mod app;
mod bookmarks;
mod commands;
mod dap;
mod design;
mod editor;
mod file_icons;
mod file_ops;
mod find;
mod fonts;
mod fuzzy;
mod git;
mod github;
mod godoc;
mod gomod;
mod gotmpl;
#[cfg(debug_assertions)]
mod headless;
mod highlight;
mod history;
mod icon;
mod index;
mod lsp;
mod makefile;
mod mcp;
mod menu;
mod new_project;
mod notify;
mod outline;
mod panels;
mod plugins;
mod project_dir;
mod project_files;
mod project_stats;
mod projects;
mod recent_files;
mod safe_write;
mod screens;
mod search;
mod session;
mod settings;
mod suggestions;
mod terminal;
mod theme;
mod widgets;
mod window_drag;
mod window_layers;
mod yaml_check;

fn main() -> eframe::Result {
    // `ackydevelop <folder or file>` opens it instead of the welcome screen.
    // `ackydevelop --mcp` is the other end of the MCP server (#34): no window.
    if std::env::args_os().nth(1).is_some_and(|a| a == "--mcp") {
        mcp::bridge::run();
        return Ok(());
    }
    // The whole app without a window, for tests/. Not in release builds.
    #[cfg(debug_assertions)]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "--headless")
    {
        headless::run(std::env::args_os().nth(2).map(Into::into));
        return Ok(());
    }
    let folder = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    #[cfg(target_os = "macos")]
    repeat_held_keys();
    // `open -a ackyDevelop .` and the like (#152).
    #[cfg(target_os = "macos")]
    menu::accept_opened_paths();
    let options = eframe::NativeOptions {
        viewport: app::window_builder(),
        ..Default::default()
    };
    let result = eframe::run_native(
        "ackyDevelop",
        options,
        Box::new(|cc| {
            #[cfg(target_os = "macos")]
            menu::remember_root(cc);
            Ok(Box::new(app::AckyDevelop::new(&cc.egui_ctx, folder)))
        }),
    );
    suggestions::local::shutdown();
    suggestions::apple::shutdown();
    result
}

/// Holding a key repeats it, as in other editors and terminals. With input
/// methods on, macOS may offer accents instead, which makes holding `j` in vim
/// useless. This is only a default: someone who has chosen keeps their choice.
#[cfg(target_os = "macos")]
fn repeat_held_keys() {
    use objc2_foundation::{NSDictionary, NSNumber, NSString, NSUserDefaults};
    let key = NSString::from_str("ApplePressAndHoldEnabled");
    let off = NSNumber::new_bool(false);
    let defaults = NSDictionary::from_slices::<NSString>(&[&*key], &[off.as_ref()]);
    // SAFETY: the dictionary holds only property-list values.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn holding_a_key_repeats_it() {
    use objc2_foundation::{NSString, NSUserDefaults};
    repeat_held_keys();
    let key = NSString::from_str("ApplePressAndHoldEnabled");
    let defaults = NSUserDefaults::standardUserDefaults();
    // Unless whoever runs this has chosen otherwise.
    let chosen = std::process::Command::new("defaults")
        .args(["read", "-g", "ApplePressAndHoldEnabled"])
        .output()
        .is_ok_and(|o| o.stdout.starts_with(b"1"));
    assert_eq!(defaults.boolForKey(&key), chosen);
}
