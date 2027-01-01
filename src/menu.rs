//! The native macOS menu bar (#8), built from the command registry.
//!
//! macOS hands ⌘ shortcuts to the menu before the window sees them (winit's
//! view doesn't claim key equivalents), so an enabled item's shortcut runs
//! the command once, through the menu; a disabled item's key falls through
//! to the app as before. Cut, Copy, Paste, Undo, Redo and Select All are
//! our own items (the system ones send Cocoa messages winit ignores); the
//! app forwards them to whatever has keyboard focus. Quit is ours too, so it
//! keeps the unsaved-changes prompt.
//!
//! Other platforms get no menu bar yet; the app's own shortcuts still work.

use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;

use crate::commands::{Cmd, State};

/// Something the user picked in the menu bar.
#[cfg(target_os = "macos")]
#[derive(Debug, PartialEq, Eq)]
pub enum MenuAction {
    Cmd(Cmd),
    OpenRecent(PathBuf),
}

thread_local! {
    /// The Dock icon was clicked with no window on screen (#145): a new
    /// window is due. Main thread only, as AppKit and the frames are.
    pub(crate) static REOPENED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the Dock icon was clicked with no window on screen since the
/// last frame (#145). Asking clears it.
pub fn reopened() -> bool {
    REOPENED.take()
}

/// What a menu item's id asks for: a command, the Dock's Open… (#145), or
/// a recent project, by its place in `recent`.
#[cfg(target_os = "macos")]
fn picked(id: &str, recent: &[PathBuf]) -> Option<MenuAction> {
    if id == "dock.open" {
        return Some(MenuAction::Cmd(Cmd::Open));
    }
    if let Some(c) = crate::commands::by_id(id) {
        return Some(MenuAction::Cmd(c.cmd));
    }
    let i = id
        .strip_prefix("file.recent.")
        .or_else(|| id.strip_prefix("dock.recent."))?
        .parse::<usize>()
        .ok()?;
    recent.get(i).cloned().map(MenuAction::OpenRecent)
}

/// Ticks shown on View items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checks {
    pub project: bool,
    pub bookmarks: bool,
    pub structure: bool,
    pub terminal: bool,
    pub problems: bool,
    pub git: bool,
    pub wrap: bool,
    pub breadcrumbs: bool,
}

/// No window is on screen (#28): a menu pick has to bring the hidden root
/// window back for the app to run a frame and see it.
pub fn wakes(root_open: bool, others: usize) -> bool {
    !root_open && others == 0
}

/// The app can run on with no window open only where a menu bar can bring
/// one back (macOS). Elsewhere closing the last window quits.
pub fn runs_without_windows() -> bool {
    cfg!(target_os = "macos")
}

/// Titles for the Dock menu's Recent Projects: the first ten, by folder name;
/// names that clash, case aside, get their parent folder (`api — work`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn dock_titles(paths: &[&Path]) -> Vec<String> {
    let paths = &paths[..paths.len().min(10)];
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    paths
        .iter()
        .map(|p| match name(p) {
            None => p.display().to_string(),
            Some(n) => {
                let clashes = paths
                    .iter()
                    .filter(|q| name(q).is_some_and(|m| m.to_lowercase() == n.to_lowercase()))
                    .count()
                    > 1;
                match p.parent().and_then(name) {
                    Some(parent) if clashes => format!("{n} — {parent}"),
                    _ => n,
                }
            }
        })
        .collect()
}

/// Menu layout: commands per menu, `None` is a separator.
pub const LAYOUT: &[(&str, &[Option<Cmd>])] = {
    use Cmd as C;
    &[
        (
            "File",
            &[
                Some(C::NewWindow),
                None,
                Some(C::NewFile),
                Some(C::NewTerminal),
                Some(C::Open),
                None,
                Some(C::CloseTab),
                Some(C::CloseWindow),
                Some(C::CloseProject),
                None,
                Some(C::Save),
                Some(C::SaveAs),
                Some(C::SaveAll),
                None,
                Some(C::RevealInFinder),
                Some(C::ToggleReadOnly),
                None,
                Some(C::Quit),
            ],
        ),
        (
            "Edit",
            &[
                Some(C::Undo),
                Some(C::Redo),
                None,
                Some(C::Cut),
                Some(C::Copy),
                Some(C::Paste),
                Some(C::SelectAll),
                None,
                Some(C::Find),
                Some(C::FindNext),
                Some(C::FindPrevious),
                Some(C::Replace),
                Some(C::FindInFiles),
                None,
                Some(C::CommentLine),
                Some(C::Indent),
                Some(C::Outdent),
                Some(C::DuplicateLine),
                None,
                Some(C::FixProblem),
            ],
        ),
        (
            "View",
            &[
                Some(C::ToggleProject),
                Some(C::ToggleCommit),
                Some(C::ToggleStructure),
                Some(C::ToggleBookmarks),
                Some(C::TogglePullRequests),
                Some(C::ToggleTerminal),
                Some(C::ToggleProblems),
                Some(C::ToggleDebug),
                Some(C::ToggleGit),
                None,
                Some(C::WrapLines),
                Some(C::Breadcrumbs),
                None,
                Some(C::Fold),
                Some(C::Unfold),
                Some(C::FoldAll),
                Some(C::UnfoldAll),
                None,
                Some(C::ZoomIn),
                Some(C::ZoomOut),
                Some(C::ActualSize),
            ],
        ),
        (
            "Go",
            &[
                Some(C::Back),
                Some(C::Forward),
                None,
                Some(C::CommandPalette),
                Some(C::SearchEverywhere),
                Some(C::GoToFile),
                Some(C::RecentFiles),
                Some(C::GoToLine),
                Some(C::GoToDefinition),
                None,
                Some(C::NextTab),
                Some(C::PreviousTab),
            ],
        ),
        (
            "Run",
            &[
                Some(C::Run),
                Some(C::Debug),
                None,
                Some(C::Build),
                Some(C::Stop),
                None,
                Some(C::OpenMakefile),
                None,
                Some(C::UpdateModule),
                Some(C::UpdateAllModules),
                Some(C::CheckModuleUpdates),
                Some(C::PluginEditor),
            ],
        ),
        (
            "Git",
            &[
                Some(C::Commit),
                Some(C::Push),
                Some(C::UpdateProject),
                Some(C::Sync),
                None,
                Some(C::Branches),
                Some(C::NewBranch),
                Some(C::NewWorktree),
                Some(C::CheckoutRevision),
                None,
                Some(C::Fetch),
                Some(C::ShowDiff),
                Some(C::Annotate),
            ],
        ),
    ]
};

/// View commands shown with a tick.
#[cfg(target_os = "macos")]
fn is_check(cmd: Cmd) -> bool {
    matches!(
        cmd,
        Cmd::ToggleProject
            | Cmd::ToggleBookmarks
            | Cmd::ToggleStructure
            | Cmd::ToggleTerminal
            | Cmd::ToggleProblems
            | Cmd::ToggleGit
            | Cmd::WrapLines
            | Cmd::Breadcrumbs
    )
}

#[cfg(target_os = "macos")]
fn checked(cmd: Cmd, c: &Checks) -> bool {
    match cmd {
        Cmd::ToggleProject => c.project,
        Cmd::ToggleBookmarks => c.bookmarks,
        Cmd::ToggleStructure => c.structure,
        Cmd::ToggleTerminal => c.terminal,
        Cmd::ToggleProblems => c.problems,
        Cmd::ToggleGit => c.git,
        Cmd::WrapLines => c.wrap,
        Cmd::Breadcrumbs => c.breadcrumbs,
        _ => false,
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::collections::HashMap;

    use muda::accelerator::Accelerator;
    use muda::{
        AboutMetadata, CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
    };

    use super::*;
    use crate::commands::{available, get};

    enum Item {
        Normal(MenuItem),
        Check(CheckMenuItem),
    }

    pub struct MenuBar {
        _menu: Menu,
        events: std::sync::mpsc::Receiver<MenuEvent>,
        items: HashMap<Cmd, Item>,
        recent: Submenu,
        recent_items: Vec<MenuItem>,
        /// The Dock menu, holding Recent Projects (`dock`).
        dock: Submenu,
        dock_recent: Submenu,
        dock_items: Vec<MenuItem>,
        recent_paths: Vec<PathBuf>,
        last: Option<(State, Checks)>,
        /// No window is on screen: a pick wakes the hidden root window.
        nothing_shown: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    thread_local! {
        /// The root window, the one eframe can't close (main thread).
        static ROOT: std::cell::RefCell<Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>> =
            const { std::cell::RefCell::new(None) };
    }

    fn with_root(f: impl FnOnce(&objc2_app_kit::NSWindow)) {
        if objc2::MainThreadMarker::new().is_none() {
            return;
        }
        ROOT.with_borrow(|root| {
            if let Some(window) = root {
                f(window);
            }
        });
    }

    /// Bring the hidden root window on screen, invisible, so the app runs a
    /// frame for the pick; out of the Window menu until it holds a window.
    fn wake_root() {
        with_root(|w| {
            w.setAlphaValue(0.0);
            w.setExcludedFromWindowsMenu(true);
            w.makeKeyAndOrderFront(None);
        });
    }

    /// The root window, from the handle eframe made it with (#28): not just
    /// whichever window AppKit lists first.
    pub fn remember_root(handle: &impl raw_window_handle::HasWindowHandle) {
        use raw_window_handle::RawWindowHandle;
        if objc2::MainThreadMarker::new().is_none() {
            return;
        }
        let Ok(handle) = handle.window_handle() else {
            return;
        };
        if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
            let view = appkit.ns_view.as_ptr().cast::<objc2_app_kit::NSView>();
            // SAFETY: on the main thread, eframe's view for the root window,
            // alive while the app is.
            if let Some(view) = unsafe { view.as_ref() } {
                ROOT.set(view.window());
            }
        }
    }

    /// The root window holds a window again: seen, and in the Window menu.
    pub fn root_shown() {
        with_root(|w| {
            w.setAlphaValue(1.0);
            w.setExcludedFromWindowsMenu(false);
        });
    }

    fn accel(cmd: Cmd) -> Option<Accelerator> {
        get(cmd).shortcut.and_then(|s| s.parse().ok())
    }

    fn make(cmd: Cmd) -> Item {
        let c = get(cmd);
        if is_check(cmd) {
            Item::Check(CheckMenuItem::with_id(
                c.id,
                c.title,
                true,
                false,
                accel(cmd),
            ))
        } else {
            Item::Normal(MenuItem::with_id(c.id, c.title, true, accel(cmd)))
        }
    }

    impl MenuBar {
        /// Build the menu bar and install it as the app's main menu.
        pub fn install(ctx: &egui::Context) -> Self {
            // Picks arrive between frames; wake the app for each.
            let (tx, events) = std::sync::mpsc::channel();
            let wake = ctx.clone();
            // Known from eframe's handle (`remember_root`); if not, it's the
            // only window there is yet.
            if let Some(mtm) = objc2::MainThreadMarker::new()
                && ROOT.with_borrow(Option::is_none)
            {
                let windows = objc2_app_kit::NSApplication::sharedApplication(mtm).windows();
                ROOT.set(windows.firstObject());
            }
            let nothing_shown = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let hidden = nothing_shown.clone();
            OPEN_WAKE.set(Some((ctx.clone(), nothing_shown.clone())));
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event| {
                let _ = tx.send(event);
                // Muda calls this on the main thread, from the menu.
                if hidden.load(std::sync::atomic::Ordering::Relaxed) {
                    wake_root();
                }
                wake.request_repaint();
            })));
            let menu = Menu::new();
            let mut items = HashMap::new();

            // ackyDevelop menu.
            let app = Submenu::new("ackyDevelop", true);
            // Without an icon the About box shows a generic one when the
            // app isn't running from its bundle.
            let logo = crate::icon::window_icon();
            let about = AboutMetadata {
                name: Some("ackyDevelop".into()),
                version: Some(env!("CARGO_PKG_VERSION").into()),
                icon: muda::Icon::from_rgba(logo.rgba, logo.width, logo.height).ok(),
                ..Default::default()
            };
            let settings = make(Cmd::Settings);
            let quit = make(Cmd::Quit);
            let _ = app.append(&PredefinedMenuItem::about(
                Some("About ackyDevelop"),
                Some(about),
            ));
            let _ = app.append(&PredefinedMenuItem::separator());
            if let Item::Normal(i) = &settings {
                let _ = app.append(i);
            }
            let _ = app.append(&PredefinedMenuItem::separator());
            let _ = app.append(&PredefinedMenuItem::services(None));
            let _ = app.append(&PredefinedMenuItem::separator());
            let _ = app.append(&PredefinedMenuItem::hide(None));
            let _ = app.append(&PredefinedMenuItem::hide_others(None));
            let _ = app.append(&PredefinedMenuItem::show_all(None));
            let _ = app.append(&PredefinedMenuItem::separator());
            if let Item::Normal(i) = &quit {
                let _ = app.append(i);
            }
            items.insert(Cmd::Settings, settings);
            items.insert(Cmd::Quit, quit);
            let _ = menu.append(&app);

            let recent = Submenu::new("Open Recent", true);
            for (title, cmds) in LAYOUT {
                let sub = Submenu::new(*title, true);
                for (i, cmd) in cmds.iter().enumerate() {
                    match cmd {
                        None => {
                            let _ = sub.append(&PredefinedMenuItem::separator());
                        }
                        Some(cmd) => {
                            let item = make(*cmd);
                            match &item {
                                Item::Normal(m) => {
                                    let _ = sub.append(m);
                                }
                                Item::Check(m) => {
                                    let _ = sub.append(m);
                                }
                            }
                            items.insert(*cmd, item);
                            // Open Recent sits right after Open….
                            if *cmd == Cmd::Open && i + 1 < cmds.len() {
                                let _ = sub.append(&recent);
                            }
                        }
                    }
                }
                if *title == "View" {
                    let _ = sub.append(&PredefinedMenuItem::separator());
                    let _ = sub.append(&PredefinedMenuItem::fullscreen(Some("Enter Full Screen")));
                }
                let _ = menu.append(&sub);
            }

            let window = Submenu::new("Window", true);
            let _ = window.append(&PredefinedMenuItem::minimize(None));
            let _ = window.append(&PredefinedMenuItem::maximize(Some("Zoom")));
            let _ = window.append(&PredefinedMenuItem::separator());
            let _ = window.append(&PredefinedMenuItem::bring_all_to_front(None));
            let _ = menu.append(&window);

            let help = Submenu::new("Help", true);
            for cmd in [Cmd::Help, Cmd::ReportIssue] {
                let item = make(cmd);
                if let Item::Normal(m) = &item {
                    let _ = help.append(m);
                }
                items.insert(cmd, item);
            }
            let _ = menu.append(&help);

            menu.init_for_nsapp();
            let dock = Submenu::new("Dock", true);
            // Open… first, then the recent projects (#145).
            let open = MenuItem::with_id("dock.open", "Open…", true, None);
            let _ = dock.append(&open);
            let dock_recent = Submenu::new("Recent Projects", true);
            let _ = dock.append(&dock_recent);
            install_dock_menu();
            window.set_as_windows_menu_for_nsapp();
            help.set_as_help_menu_for_nsapp();

            Self {
                _menu: menu,
                events,
                items,
                recent,
                recent_items: Vec::new(),
                dock,
                dock_recent,
                dock_items: Vec::new(),
                recent_paths: vec![PathBuf::from("\0")], // force first rebuild
                last: None,
                nothing_shown,
            }
        }

        /// Whether any window is on screen, for the next pick.
        pub fn set_nothing_shown(&self, nothing: bool) {
            self.nothing_shown
                .store(nothing, std::sync::atomic::Ordering::Relaxed);
            NOTHING_SHOWN.set(nothing);
        }

        /// Menu picks since last frame.
        pub fn poll(&self) -> Vec<MenuAction> {
            let mut out = Vec::new();
            while let Ok(event) = self.events.try_recv() {
                out.extend(super::picked(event.id().0.as_str(), &self.recent_paths));
            }
            out
        }

        /// Enable, disable and tick items for the current state; rebuild
        /// Open Recent when the project list changed.
        pub fn sync(&mut self, state: &State, checks: &Checks, recent: &[&Path]) {
            if self.last != Some((*state, *checks)) {
                for (cmd, item) in &self.items {
                    let enabled = available(*cmd, state).is_ok();
                    match item {
                        Item::Normal(m) => m.set_enabled(enabled),
                        Item::Check(m) => {
                            m.set_enabled(enabled);
                            m.set_checked(checked(*cmd, checks));
                        }
                    }
                }
                self.last = Some((*state, *checks));
            }
            if self
                .recent_paths
                .iter()
                .map(PathBuf::as_path)
                .ne(recent.iter().copied())
            {
                for item in self.recent_items.drain(..) {
                    let _ = self.recent.remove(&item);
                }
                let clear = self.items.get(&Cmd::ClearRecent);
                if let Some(Item::Normal(m)) = clear {
                    let _ = self.recent.remove(m);
                }
                for (i, path) in recent.iter().enumerate().take(15) {
                    let title = crate::projects::tilde(path);
                    let item = MenuItem::with_id(format!("file.recent.{i}"), title, true, None);
                    let _ = self.recent.append(&item);
                    self.recent_items.push(item);
                }
                let clear = MenuItem::with_id(
                    get(Cmd::ClearRecent).id,
                    get(Cmd::ClearRecent).title,
                    !recent.is_empty(),
                    None,
                );
                let _ = self.recent.append(&PredefinedMenuItem::separator());
                let _ = self.recent.append(&clear);
                self.items.insert(Cmd::ClearRecent, Item::Normal(clear));
                self.recent_paths = recent.iter().map(|p| p.to_path_buf()).collect();
                self.sync_dock(recent);
            }
        }
    }

    impl MenuBar {
        /// Rebuild the Dock menu's Recent Projects, greyed out when there
        /// are none. Open… is there either way (#145).
        fn sync_dock(&mut self, recent: &[&Path]) {
            for item in self.dock_items.drain(..) {
                let _ = self.dock_recent.remove(&item);
            }
            for (i, title) in super::dock_titles(recent).into_iter().enumerate() {
                let item = MenuItem::with_id(format!("dock.recent.{i}"), title, true, None);
                let _ = self.dock_recent.append(&item);
                self.dock_items.push(item);
            }
            self.dock_recent.set_enabled(!self.dock_items.is_empty());
            let menu = {
                use muda::ContextMenu;
                let ptr = self.dock.ns_menu().cast::<objc2::runtime::AnyObject>();
                // SAFETY: muda's NSMenu for `dock`, alive while we are.
                unsafe { objc2::rc::Retained::retain(ptr) }
            };
            DOCK.set(menu);
        }
    }

    thread_local! {
        /// What the Dock menu shows below the window list (main thread).
        static DOCK: std::cell::RefCell<Option<objc2::rc::Retained<objc2::runtime::AnyObject>>> =
            const { std::cell::RefCell::new(None) };
    }

    thread_local! {
        /// No window is on screen, as the last frame saw it (main thread).
        static NOTHING_SHOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// `-applicationShouldHandleReopen:hasVisibleWindows:` on the app
    /// delegate: the Dock icon was clicked (#145). With no window open
    /// the app asks for a new one, woken to see it; AppKit's own flag
    /// can't say, as the hidden root may be on screen invisibly. With
    /// windows, minimised or not, AppKit does what it always does.
    extern "C-unwind" fn reopen(
        _this: *mut objc2::runtime::AnyObject,
        _cmd: objc2::runtime::Sel,
        _app: *mut objc2::runtime::AnyObject,
        _visible: objc2::runtime::Bool,
    ) -> objc2::runtime::Bool {
        if !NOTHING_SHOWN.get() {
            return objc2::runtime::Bool::YES;
        }
        super::REOPENED.set(true);
        wake_root();
        objc2::runtime::Bool::NO
    }

    /// `-applicationDockMenu:` on the app delegate.
    extern "C-unwind" fn dock_menu(
        _this: *mut objc2::runtime::AnyObject,
        _cmd: objc2::runtime::Sel,
        _app: *mut objc2::runtime::AnyObject,
    ) -> *mut objc2::runtime::AnyObject {
        DOCK.with_borrow(|menu| {
            menu.as_ref().map_or(std::ptr::null_mut(), |m| {
                objc2::rc::Retained::as_ptr(m).cast_mut()
            })
        })
    }

    /// AppKit asks the app delegate for a Dock menu and what a click on the
    /// Dock icon does, and winit owns the delegate: add the two methods to
    /// its class.
    fn install_dock_menu() {
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return;
        };
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        let Some(delegate) = app.delegate() else {
            return;
        };
        let object = objc2::rc::Retained::as_ptr(&delegate).cast::<objc2::runtime::AnyObject>();
        // SAFETY: a live Objective-C object, held by `delegate`.
        let class: *const objc2::runtime::AnyClass = unsafe { &*object }.class();
        // SAFETY: the signature matches the "@@:@" type encoding, and the
        // method only reads a main-thread value. If the class already has
        // the method, nothing is added.
        unsafe {
            let imp: objc2::runtime::Imp = std::mem::transmute(
                dock_menu
                    as extern "C-unwind" fn(
                        *mut objc2::runtime::AnyObject,
                        objc2::runtime::Sel,
                        *mut objc2::runtime::AnyObject,
                    ) -> *mut objc2::runtime::AnyObject,
            );
            objc2::ffi::class_addMethod(
                class.cast_mut(),
                objc2::sel!(applicationDockMenu:),
                imp,
                c"@@:@".as_ptr(),
            );
        }
        // BOOL is `c` on Intel and `B` on Apple silicon.
        let flag = <objc2::runtime::Bool as objc2::Encode>::ENCODING.to_string();
        let types = std::ffi::CString::new(format!("{flag}@:@{flag}")).unwrap_or_default();
        // SAFETY: the signature matches the type encoding built above, and
        // the method only uses main-thread values. As above, an existing
        // method is kept.
        unsafe {
            let imp: objc2::runtime::Imp = std::mem::transmute(
                reopen
                    as extern "C-unwind" fn(
                        *mut objc2::runtime::AnyObject,
                        objc2::runtime::Sel,
                        *mut objc2::runtime::AnyObject,
                        objc2::runtime::Bool,
                    ) -> objc2::runtime::Bool,
            );
            objc2::ffi::class_addMethod(
                class.cast_mut(),
                objc2::sel!(applicationShouldHandleReopen:hasVisibleWindows:),
                imp,
                types.as_ptr(),
            );
        }
        // AppKit may note what the delegate answers when it's set.
        app.setDelegate(Some(&delegate));
    }

    thread_local! {
        /// Folders and files macOS asked the app to open (#152), until the
        /// next frame takes them (main thread).
        pub(crate) static OPENED: std::cell::RefCell<Vec<PathBuf>> =
            const { std::cell::RefCell::new(Vec::new()) };
        /// What wakes the app for them: set once the menu bar is in.
        static OPEN_WAKE: std::cell::RefCell<
            Option<(egui::Context, std::sync::Arc<std::sync::atomic::AtomicBool>)>,
        > = const { std::cell::RefCell::new(None) };
    }

    /// What macOS asked the app to open since the last frame (#152).
    pub fn take_opened() -> Vec<PathBuf> {
        OPENED.with_borrow_mut(std::mem::take)
    }

    /// `-application:openURLs:` on the app delegate: `open -a ackyDevelop
    /// <path>`, a drop on the Dock icon, or Finder's Open With (#152).
    extern "C-unwind" fn open_urls(
        _this: *mut objc2::runtime::AnyObject,
        _cmd: objc2::runtime::Sel,
        _app: *mut objc2::runtime::AnyObject,
        urls: *mut objc2_foundation::NSArray<objc2_foundation::NSURL>,
    ) {
        // SAFETY: AppKit passes an array of URLs, alive for the call.
        let Some(urls) = (unsafe { urls.as_ref() }) else {
            return;
        };
        OPENED.with_borrow_mut(|opened| {
            opened.extend(urls.iter().filter_map(|url| url.to_file_path()));
        });
        // On a cold start there's no app yet: its first frame takes them.
        OPEN_WAKE.with_borrow(|wake| {
            if let Some((ctx, hidden)) = wake {
                if hidden.load(std::sync::atomic::Ordering::Relaxed) {
                    wake_root();
                }
                ctx.request_repaint();
            }
        });
    }

    /// Let macOS hand the app folders and files (#152). On a cold start it
    /// sends them before launching finishes, long before the menu bar is in,
    /// so `-application:openURLs:` goes on winit's delegate as launching
    /// starts: by then the delegate is set. Call before eframe runs.
    pub fn accept_opened_paths() {
        let block =
            block2::RcBlock::new(|_: std::ptr::NonNull<objc2_foundation::NSNotification>| {
                let Some(mtm) = objc2::MainThreadMarker::new() else {
                    return;
                };
                let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
                let Some(delegate) = app.delegate() else {
                    return;
                };
                let object =
                    objc2::rc::Retained::as_ptr(&delegate).cast::<objc2::runtime::AnyObject>();
                // SAFETY: a live Objective-C object, held by `delegate`.
                let class: *const objc2::runtime::AnyClass = unsafe { &*object }.class();
                // SAFETY: the signature matches the "v@:@@" type encoding, and
                // the method only uses main-thread values. If the class already
                // has the method, nothing is added.
                unsafe {
                    let imp: objc2::runtime::Imp = std::mem::transmute(
                        open_urls
                            as extern "C-unwind" fn(
                                *mut objc2::runtime::AnyObject,
                                objc2::runtime::Sel,
                                *mut objc2::runtime::AnyObject,
                                *mut objc2_foundation::NSArray<objc2_foundation::NSURL>,
                            ),
                    );
                    objc2::ffi::class_addMethod(
                        class.cast_mut(),
                        objc2::sel!(application:openURLs:),
                        imp,
                        c"v@:@@".as_ptr(),
                    );
                }
                // AppKit may note what the delegate answers when it's set.
                app.setDelegate(Some(&delegate));
            });
        let center = objc2_foundation::NSNotificationCenter::defaultCenter();
        // SAFETY: a name AppKit posts on the main thread; no object or queue,
        // so the block runs there, where it posts it.
        let observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(objc2_app_kit::NSApplicationWillFinishLaunchingNotification),
                None,
                None,
                &block,
            )
        };
        // Launching happens once: the observer can stay for good.
        std::mem::forget(observer);
    }
}

/// Tests hand paths over as AppKit would.
#[cfg(all(test, target_os = "macos"))]
pub(crate) use mac::OPENED;
#[cfg(target_os = "macos")]
pub use mac::{MenuBar, accept_opened_paths, remember_root, root_shown, take_opened};

#[cfg(not(target_os = "macos"))]
pub fn root_shown() {}

/// No native menu bar off macOS yet.
#[cfg(not(target_os = "macos"))]
pub struct MenuBar;

#[cfg(not(target_os = "macos"))]
impl MenuBar {
    pub fn install(_ctx: &egui::Context) -> Self {
        Self
    }
    pub fn sync(&mut self, _state: &State, _checks: &Checks, _recent: &[&Path]) {}
    pub fn set_nothing_shown(&self, _nothing: bool) {}
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::commands::COMMANDS;

    #[test]
    fn dock_titles_use_names_and_tell_clashes_apart() {
        let paths = [
            Path::new("/a/work/api"),
            Path::new("/a/home/api"),
            Path::new("/a/web"),
            Path::new("/"),
            Path::new("/a/ops/Infra"),
            Path::new("/b/dev/infra"),
        ];
        assert_eq!(
            dock_titles(&paths),
            [
                "api — work",
                "api — home",
                "web",
                "/",
                "Infra — ops",
                "infra — dev"
            ]
        );
        let many: Vec<PathBuf> = (0..12).map(|i| PathBuf::from(format!("/p/{i}"))).collect();
        let many: Vec<&Path> = many.iter().map(PathBuf::as_path).collect();
        assert_eq!(dock_titles(&many).len(), 10);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn menu_ids_become_picks() {
        let recent = [PathBuf::from("/a/api"), PathBuf::from("/a/web")];
        assert_eq!(
            picked("dock.open", &recent),
            Some(MenuAction::Cmd(Cmd::Open))
        );
        assert_eq!(
            picked("file.open", &recent),
            Some(MenuAction::Cmd(Cmd::Open))
        );
        let web = Some(MenuAction::OpenRecent(recent[1].clone()));
        assert_eq!(picked("dock.recent.1", &recent), web);
        assert_eq!(picked("file.recent.1", &recent), web);
        assert_eq!(picked("dock.recent.2", &recent), None, "gone");
        assert_eq!(picked("dock.recent.x", &recent), None);
        assert_eq!(picked("nonsense", &recent), None);
    }

    #[test]
    fn every_menu_command_is_laid_out_once() {
        let mut seen = std::collections::HashSet::new();
        for (_, cmds) in LAYOUT {
            for cmd in cmds.iter().flatten() {
                assert!(seen.insert(*cmd), "{cmd:?} twice");
            }
        }
        // App-menu, Help and Open Recent commands are added separately.
        for c in COMMANDS {
            let separate = matches!(
                c.cmd,
                Cmd::Settings | Cmd::Quit | Cmd::Help | Cmd::ReportIssue | Cmd::ClearRecent
            );
            assert!(seen.contains(&c.cmd) || separate, "{:?} has no menu", c.cmd);
        }
    }
}
