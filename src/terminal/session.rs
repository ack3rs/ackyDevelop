//! One terminal session: a login shell (or a command) in a pseudoterminal,
//! with Ghostty (`libghostty-vt`) keeping the screen.
//!
//! Ghostty handles are `!Send`, so the `Terminal` lives on the UI thread
//! with this struct. A reader thread only moves bytes from the PTY into a
//! channel; [`Session::pump`] feeds them to Ghostty each frame, sends its
//! replies (`Event::PtyWrite`) back to the shell, and drains the last
//! output before reporting that the process exited.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use ghostty_vt::render::{CellIterator, RowIterator};
use ghostty_vt::screen::CellWide;
use ghostty_vt::style::{Palette, RgbColor};
use ghostty_vt::terminal::{Event, Mode, ScrollViewport};
use ghostty_vt::{RenderState, Terminal, TerminalOptions};

use super::links::Link;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

/// What to start.
#[derive(Clone, Debug)]
pub struct Spawn {
    /// Tab name ("Local", or a Makefile target).
    pub name: String,
    pub cwd: PathBuf,
    /// Shell from Settings; empty means `$SHELL`, then `/bin/zsh`.
    pub shell: String,
    /// Run this with `shell -l -c` instead of an interactive shell.
    pub command: Option<String>,
    /// Load our shell integration into interactive zsh, bash and fish.
    pub integration: bool,
    /// Extra environment variables (Delve's path, tests).
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
}

/// Something the UI should act on.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    /// The program asked to copy this to the clipboard (OSC 52).
    Copy(String),
    Bell,
    /// The program asked for a desktop notification (OSC 9 / OSC 777).
    Notify {
        title: String,
        body: String,
    },
    /// A link was ⌘-clicked (#148).
    Open(super::links::Target),
}

/// A find match on screen, in viewport cells: row, first and last column
/// (inclusive), and whether it is the selected match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FindMark {
    pub row: u16,
    pub start: u16,
    pub end: u16,
    pub selected: bool,
}

pub struct Session {
    /// Title set by the shell or program (OSC 0/2), if any.
    pub title: Option<String>,
    pub(super) term: Terminal,
    pub(super) render: RenderState,
    pub(super) rows: RowIterator,
    pub(super) cells: CellIterator,
    pub(super) keys: ghostty_vt::key::Encoder,
    pub(super) mouse: ghostty_vt::mouse::Encoder,
    /// Find over the scrollback (#37), while the find bar has a query.
    find: Option<ghostty_vt::search::Search>,
    /// The shell's process id, to find its folder when it doesn't report it.
    pid: Option<u32>,
    /// Bytes for the shell, written on their own thread: a program that
    /// isn't reading must never freeze the window (#103).
    writer: mpsc::Sender<Vec<u8>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    output: Receiver<Vec<u8>>,
    eof: bool,
    /// Set once the process has exited and its output is drained.
    pub exit: Option<String>,
    /// Typing to send once the shell is ready (see [`Session::type_when_ready`]).
    pending: Option<Vec<u8>>,
    /// When output last arrived, and whether any has.
    last_output: Option<std::time::Instant>,
    /// When something was last typed for the user.
    typed: Option<std::time::Instant>,
    /// An interactive shell, not a single command.
    interactive: bool,
    /// The output line being printed, to spot Delve's address.
    line: Vec<u8>,
    /// Where Delve is waiting for the debugger (#60), until it's collected.
    /// Not an [`Effect`]: the view reads output too, and only the panel
    /// can pass this on.
    pub(super) delve: Option<std::net::SocketAddr>,
    size: (u16, u16),
}

/// How long a starting shell must be quiet after its first output before
/// typing is sent to it.
const READY_QUIET: std::time::Duration = std::time::Duration::from_millis(250);

/// How long a shell gets to start what was typed before it counts as idle.
const START_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// Longer output lines aren't Delve's address.
const LINE_MAX: usize = 512;

/// The shell to run: the setting, then `$SHELL`, then `/bin/zsh`.
pub fn resolve_shell(setting: &str) -> String {
    let setting = setting.trim();
    if !setting.is_empty() {
        return setting.to_owned();
    }
    std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/bin/zsh".to_owned())
}

impl Session {
    /// Start a session. `wake` is called from the reader thread when output
    /// arrives, so the UI can repaint.
    pub fn spawn(spec: &Spawn, wake: impl Fn() + Send + 'static) -> Result<Self, String> {
        let shell = resolve_shell(&spec.shell);
        if !Path::new(&shell).is_file() {
            return Err(format!(
                "Shell not found: {shell}. Set one in Settings › Terminal."
            ));
        }
        let cols = spec.cols.max(2);
        let rows = spec.rows.max(1);
        // macOS's openpty fails now and then if two threads are in it (tests).
        static OPENING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Couldn't open a terminal: {e}"))?;
        drop(opening);

        let mut cmd = CommandBuilder::new(&shell);
        cmd.arg("-l");
        if let Some(command) = &spec.command {
            cmd.arg("-c");
            cmd.arg(command);
        }
        cmd.cwd(&spec.cwd);
        cmd.env("TERM", "xterm-ghostty");
        if let Ok(dir) = ghostty_vt::terminfo::dir() {
            cmd.env("TERMINFO", dir);
        }
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "ackyDevelop");
        cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        if std::env::var_os("LANG").is_none() {
            cmd.env("LANG", "en_US.UTF-8");
        }
        // Tests never run the user's shell startup files or write to their
        // shell history: every test shell gets an empty home.
        #[cfg(test)]
        {
            let home = std::env::temp_dir().join(format!("acky-test-home-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&home);
            cmd.env("HOME", &home);
            cmd.env_remove("ZDOTDIR");
            cmd.env("HISTFILE", home.join(".history"));
        }
        if spec.integration && spec.command.is_none() {
            super::shell::integrate(&mut cmd, &shell);
        }
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Couldn't start {shell}: {e}"))?;
        drop(pair.slave);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Couldn't read the terminal: {e}"))?;
        let mut pty_writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("Couldn't write to the terminal: {e}"))?;
        let (writer, to_write) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            // Ends when the session is dropped or the shell has gone.
            for bytes in to_write {
                if pty_writer
                    .write_all(&bytes)
                    .and_then(|()| pty_writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });

        let (tx, output) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                        wake();
                    }
                }
            }
            drop(tx); // end of output
            wake();
        });

        let term = Terminal::new(TerminalOptions {
            cols,
            rows,
            ..Default::default()
        })
        .map_err(|e| format!("Couldn't create the terminal: {e:?}"))?;
        let ghost = |e| format!("Terminal error: {e:?}");
        let pid = child.process_id();
        Ok(Self {
            title: None,
            term,
            render: RenderState::new().map_err(ghost)?,
            rows: RowIterator::new().map_err(ghost)?,
            cells: CellIterator::new().map_err(ghost)?,
            keys: ghostty_vt::key::Encoder::new().map_err(ghost)?,
            mouse: ghostty_vt::mouse::Encoder::new().map_err(ghost)?,
            find: None,
            pid,
            writer,
            master: pair.master,
            child,
            output,
            eof: false,
            exit: None,
            pending: None,
            last_output: None,
            typed: None,
            interactive: spec.command.is_none(),
            line: Vec::new(),
            delve: None,
            size: (cols, rows),
        })
    }

    /// Feed pending output to Ghostty, answer its queries, and notice the
    /// process exiting. Call every frame. Returns effects for the UI.
    pub fn pump(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        loop {
            match self.output.try_recv() {
                Ok(bytes) => {
                    self.last_output = Some(std::time::Instant::now());
                    self.term.vt_write(&bytes);
                    self.watch_for_delve(&bytes);
                    self.handle_events(&mut effects);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.eof = true;
                    break;
                }
            }
        }
        self.find_catch_up();
        // The shell has drawn its prompt and gone quiet: type for the user.
        if self.pending.is_some() && self.last_output.is_some_and(|t| t.elapsed() >= READY_QUIET) {
            let bytes = self.pending.take().unwrap_or_default();
            self.write(&bytes);
            self.typed = Some(std::time::Instant::now());
        }
        if self.eof && self.exit.is_none() {
            // Output is drained; now reap the child.
            let status = self.child.wait().ok();
            let code = status.map_or(-1, |s| s.exit_code() as i32);
            self.exit = Some(format!("Process exited with code {code}"));
        }
        effects
    }

    /// Spot the line Delve prints when it's ready, wherever the output is
    /// cut into pieces.
    fn watch_for_delve(&mut self, bytes: &[u8]) {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            let room = LINE_MAX.saturating_sub(self.line.len());
            self.line.extend_from_slice(&part[..part.len().min(room)]);
            if part.ends_with(b"\n") {
                let line = String::from_utf8_lossy(&self.line);
                self.delve = crate::dap::address(&line).or(self.delve);
                self.line.clear();
            }
        }
    }

    fn handle_events(&mut self, effects: &mut Vec<Effect>) {
        let events: Vec<Event> = self.term.events().collect();
        for event in events {
            match event {
                Event::PtyWrite(bytes) => self.write(&bytes),
                Event::TitleChanged(title) => self.title = Some(title),
                Event::Bell => effects.push(Effect::Bell),
                Event::DesktopNotification { title, body } => {
                    effects.push(Effect::Notify { title, body })
                }
                Event::ClipboardWrite(write) => {
                    let text = write
                        .contents
                        .iter()
                        .find(|c| c.mime.starts_with("text/plain"))
                        .map(|c| String::from_utf8_lossy(&c.data).into_owned());
                    if let Some(text) = text {
                        effects.push(Effect::Copy(text));
                    }
                }
                _ => {}
            }
        }
    }

    /// Type `bytes` as if the user did, once the shell is ready: it has
    /// printed something (its prompt) and then been quiet for a moment.
    /// Shells drop typing that arrives before their prompt (zsh flushes it),
    /// so commands can't be written straight after starting.
    pub fn type_when_ready(&mut self, bytes: &[u8]) {
        self.pending = Some(bytes.to_vec());
    }

    /// Typing is still waiting for the shell.
    pub fn is_waiting(&self) -> bool {
        self.pending.is_some()
    }

    /// Ctrl-C: SIGINT to the program in the foreground (Stop, #30).
    pub fn interrupt(&mut self) {
        self.write(&[3]);
    }

    /// End what's running now (Stop's fallback after the interrupt): the
    /// command, or the program in a shell's foreground but not the shell.
    pub fn kill(&mut self) {
        if self.exit.is_some() {
            return;
        }
        if self.interactive {
            #[cfg(unix)]
            if let Some(group) = self
                .foreground()
                .filter(|g| Some(*g as u32) != self.pid)
                .and_then(rustix::process::Pid::from_raw)
            {
                let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
            }
        } else {
            let _ = self.child.kill();
        }
    }

    /// The process group in the foreground.
    #[cfg(unix)]
    fn foreground(&self) -> Option<i32> {
        self.master.process_group_leader()
    }

    #[cfg(not(unix))]
    fn foreground(&self) -> Option<i32> {
        None
    }

    /// Something is running: a single command until it exits, an
    /// interactive shell while it isn't at its prompt.
    pub fn busy(&self) -> bool {
        self.exit.is_none()
            && (!self.interactive
                || self.pending.is_some()
                || self.typed.is_some_and(|t| t.elapsed() < START_GRACE)
                || self
                    .foreground()
                    .is_some_and(|g| Some(g as u32) != self.pid))
    }

    /// Send bytes to the shell (keys, paste). Ignored after exit.
    pub fn write(&mut self, bytes: &[u8]) {
        if self.exit.is_none() && !bytes.is_empty() {
            let _ = self.writer.send(bytes.to_vec());
        }
    }

    /// Paste text the way the running program expects (bracketed paste if
    /// it asked for it; unsafe control bytes are neutralised by Ghostty).
    pub fn paste(&mut self, text: &str) {
        let bracketed = self.term.mode(Mode::BRACKETED_PASTE).unwrap_or(false);
        let mut data = text.as_bytes().to_vec();
        let mut out = vec![0u8; data.len() * 2 + 16];
        let mut encoded = ghostty_vt::paste::encode(&mut data.clone(), bracketed, &mut out);
        if let Err(ghostty_vt::Error::OutOfSpace { required }) = encoded {
            out = vec![0u8; required];
            encoded = ghostty_vt::paste::encode(&mut data, bracketed, &mut out);
        }
        match encoded {
            Ok(n) => {
                out.truncate(n);
                self.write(&out);
            }
            Err(e) => crate::activity::warn(
                crate::activity::Kind::Info,
                format!("Couldn't paste into the terminal: {e}"),
            ),
        }
        self.scroll(ScrollViewport::Bottom);
    }

    /// Resize the grid and the PTY together (cells, and pixels per cell).
    pub fn resize(&mut self, cols: u16, rows: u16, cell_w: u32, cell_h: u32) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        if (cols, rows) == self.size {
            return;
        }
        self.size = (cols, rows);
        let _ = self.term.resize(cols, rows, cell_w, cell_h);
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: (cols as u32 * cell_w).min(u16::MAX as u32) as u16,
            pixel_height: (rows as u32 * cell_h).min(u16::MAX as u32) as u16,
        });
    }

    #[cfg(test)]
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn scroll(&mut self, scroll: ScrollViewport) {
        self.term.scroll_viewport(scroll);
    }

    /// The program asked for mouse events (vim `mouse=a`, htop…).
    pub fn mouse_tracking(&self) -> bool {
        self.term.is_mouse_tracking().unwrap_or(false)
    }

    /// A full-screen program is showing (vim, less, htop): no scrollback.
    pub fn alt_screen(&self) -> bool {
        matches!(
            self.term.active_screen(),
            Ok(ghostty_vt::screen::Screen::Alternate)
        )
    }

    /// The view shows the live screen, not history.
    pub fn at_bottom(&self) -> bool {
        self.term.is_viewport_active().unwrap_or(true)
    }

    /// (rows in scrollback and screen, first visible row, visible rows).
    pub fn scrollbar(&self) -> Option<(u64, u64, u64)> {
        let s = self.term.scrollbar().ok()?;
        Some((s.total, s.offset, s.len))
    }

    /// The shell's working folder: what it reported (OSC 7, from shell
    /// integration), else the shell process's own folder.
    pub fn cwd(&self) -> Option<PathBuf> {
        if let Some(path) = self.term.pwd().ok().and_then(path_from_osc7) {
            return Some(path);
        }
        process_cwd(self.pid?)
    }

    /// Search the scrollback and screen for `needle` (plain text; ASCII
    /// letters ignore case). Empty stops searching. The same needle again
    /// keeps the results and the selected match.
    pub fn find(&mut self, needle: &str) {
        if needle.is_empty() {
            self.find = None;
            return;
        }
        if self.find.is_none() {
            self.find = ghostty_vt::search::Search::new(&self.term).ok();
        }
        if let Some(search) = &mut self.find {
            let _ = search.set_needle(&self.term, Some(needle));
        }
        self.find_catch_up();
    }

    /// Bring the search up to date with new output, in bounded steps so a
    /// huge scrollback can't stall a frame. True when it has caught up.
    fn find_catch_up(&mut self) -> bool {
        use ghostty_vt::search::Status;
        let Some(search) = &mut self.find else {
            return true;
        };
        for _ in 0..64 {
            match search.status() {
                Ok(Status::Running) => {
                    let _ = search.tick();
                }
                Ok(Status::FeedRequired) => {
                    let _ = search.feed(&self.term);
                }
                _ => {
                    // Complete as of the last feed; feed again to see new
                    // output, then stop if nothing changed.
                    let _ = search.feed(&self.term);
                    if matches!(search.status(), Ok(Status::Complete) | Err(_)) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The search is still working through the scrollback.
    pub fn find_busy(&self) -> bool {
        self.find
            .as_ref()
            .is_some_and(|s| !matches!(s.status(), Ok(ghostty_vt::search::Status::Complete)))
    }

    /// (matches, selected index): index 0 is the newest (lowest) match.
    pub fn find_count(&self) -> (usize, Option<usize>) {
        let Some(search) = &self.find else {
            return (0, None);
        };
        (
            search.total_matches().unwrap_or(0),
            search.selected_index().ok().flatten(),
        )
    }

    /// Select the next match: `older` moves up into the scrollback, else
    /// down toward the prompt; wraps around. The view scrolls to it.
    pub fn find_go(&mut self, older: bool) {
        let Some(search) = &mut self.find else { return };
        let _ = if older {
            search.select_next(&self.term)
        } else {
            search.select_prev(&self.term)
        };
    }

    /// Matches in the viewport, for highlighting.
    pub fn find_marks(&self) -> Vec<FindMark> {
        use ghostty_vt::terminal::PointSpace;
        let Some(search) = &self.find else {
            return Vec::new();
        };
        let term = &self.term;
        let at = |r: &ghostty_vt::screen::GridRef<'_>| {
            term.point_from_grid_ref(r, PointSpace::Viewport)
                .ok()
                .flatten()
        };
        let span =
            |sel: &ghostty_vt::selection::Selection<'_>| Some((at(&sel.start())?, at(&sel.end())?));
        let selected = search
            .selected_match(term)
            .ok()
            .flatten()
            .and_then(|s| span(&s));
        let cols = self.size.0.saturating_sub(1);
        let mut out = Vec::new();
        for sel in search.viewport_matches(term).unwrap_or_default() {
            let Some((a, b)) = span(&sel) else { continue };
            let is_selected = selected == Some((a, b));
            // A match can wrap onto the next row.
            for row in a.y..=b.y {
                out.push(FindMark {
                    row: row as u16,
                    start: if row == a.y { a.x } else { 0 },
                    end: if row == b.y { b.x } else { cols },
                    selected: is_selected,
                });
            }
        }
        out
    }

    /// Colours from the app palette: default text/background/cursor and the
    /// 16 ANSI colours (the rest of the 256 stay standard).
    pub fn set_colours(&mut self, c: &crate::theme::Colours) {
        let rgb = |c: egui::Color32| RgbColor {
            r: c.r(),
            g: c.g(),
            b: c.b(),
        };
        let _ = self.term.set_default_fg_color(Some(rgb(c.text)));
        let _ = self.term.set_default_bg_color(Some(rgb(c.island_bg)));
        let _ = self.term.set_default_cursor_color(Some(rgb(c.accent)));
        if let Ok(Palette(mut palette)) = self.term.default_color_palette() {
            for (i, colour) in ansi_colours(c).into_iter().enumerate() {
                palette[i] = rgb(colour);
            }
            let _ = self.term.set_default_color_palette(Some(Palette(palette)));
        }
    }

    /// Everything in the terminal as text, scrollback first, with lines
    /// that were wrapped to fit put back together (MCP, #34).
    pub fn all_text(&self) -> String {
        use ghostty_vt::fmt::{Formatter, FormatterOptions};
        let options = FormatterOptions::new().with_unwrap(true).with_trim(true);
        Formatter::new(&self.term, options)
            .and_then(|mut f| f.format_alloc())
            .map(|text| String::from_utf8_lossy(&text).into_owned())
            .unwrap_or_default()
    }

    /// The shell is showing its prompt (shell integration's mark).
    #[cfg(test)]
    pub fn at_prompt(&self) -> bool {
        self.term.is_cursor_at_prompt().unwrap_or(false)
    }

    /// The visible screen as text, one string per row (for copy and tests).
    #[cfg(test)]
    pub fn screen_lines(&mut self) -> Vec<String> {
        let line = |cells: Vec<String>| cells.concat().trim_end().to_owned();
        self.screen_cells().into_iter().map(line).collect()
    }

    /// The link at a cell on screen (#148): an OSC 8 hyperlink the program
    /// printed, else a path that names a file in one of `folders`, or a web
    /// address.
    pub fn link_at(&mut self, col: u16, row: u16, folders: &[PathBuf]) -> Option<Link> {
        use super::links::{self, Found, Target};
        if let Some(uri) = self.hyperlink(col, row) {
            // The cells either side with the same link.
            let cols = self.size.0;
            let same = |s: &Self, c: u16| s.hyperlink(c, row).as_deref() == Some(uri.as_str());
            let start = (0..col)
                .rev()
                .take_while(|&c| same(self, c))
                .last()
                .unwrap_or(col);
            let end = (col..cols)
                .take_while(|&c| same(self, c))
                .last()
                .unwrap_or(col)
                + 1;
            let target = links::target_of_uri(&uri)?;
            return Some(Link {
                row,
                cols: start..end,
                target,
            });
        }
        let cells = self.screen_cells().into_iter().nth(row as usize)?;
        let (cols, found) = links::at(&cells, col)?;
        let target = match found {
            Found::Url(url) => Target::Url(url),
            Found::Path { path, line, column } => {
                let home = std::env::var_os("HOME").map(PathBuf::from);
                let path = links::resolve(&path, folders, home.as_deref())?;
                Target::File { path, line, column }
            }
        };
        Some(Link { row, cols, target })
    }

    /// The OSC 8 hyperlink on a cell on screen, if it has one.
    fn hyperlink(&self, col: u16, row: u16) -> Option<String> {
        use ghostty_vt::terminal::{Point, PointCoordinate};
        let cell = self
            .term
            .grid_ref(Point::Viewport(PointCoordinate {
                x: col,
                y: row as u32,
            }))
            .ok()?;
        let mut buf = vec![0u8; 1024];
        let len = match cell.hyperlink_uri(&mut buf) {
            Ok(len) => len,
            Err(ghostty_vt::Error::OutOfSpace { required }) => {
                buf.resize(required, 0);
                cell.hyperlink_uri(&mut buf).ok()?
            }
            Err(_) => return None,
        };
        (len > 0).then(|| String::from_utf8_lossy(&buf[..len]).into_owned())
    }

    /// The text in each cell on screen. A wide character's second cell is
    /// empty; a blank one is a space.
    pub fn screen_cells(&mut self) -> Vec<Vec<String>> {
        let mut lines = Vec::new();
        let Ok(snapshot) = self.render.update(&self.term) else {
            return lines;
        };
        let Ok(mut rows) = self.rows.update(&snapshot) else {
            return lines;
        };
        while let Some(row) = rows.next() {
            let mut line = Vec::new();
            if let Ok(mut cells) = self.cells.update(row) {
                while let Some(cell) = cells.next() {
                    let g = cell.graphemes().unwrap_or_default();
                    let wide = cell.raw_cell().and_then(|r| r.wide());
                    line.push(match wide {
                        Ok(CellWide::SpacerTail | CellWide::SpacerHead) => String::new(),
                        _ if g.is_empty() => " ".to_owned(),
                        _ => g.into_iter().collect(),
                    });
                }
            }
            lines.push(line);
        }
        lines
    }
}

/// The folder in an OSC 7 report: `kitty-shell-cwd://host/path` (raw) or
/// `file://host/path` (percent-encoded), or a bare path.
pub fn path_from_osc7(url: &str) -> Option<PathBuf> {
    let (raw, encoded) = if let Some(rest) = url.strip_prefix("kitty-shell-cwd://") {
        (rest, false)
    } else if let Some(rest) = url.strip_prefix("file://") {
        (rest, true)
    } else {
        (url, false)
    };
    let path = &raw[raw.find('/')?..];
    let path = if encoded {
        percent_decode(path)
    } else {
        path.to_owned()
    };
    let path = PathBuf::from(path);
    path.is_absolute().then_some(path)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(b) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A process's working folder: /proc on Linux, the kernel's process info on
/// macOS (instant; `lsof` took ~100 ms on the UI thread).
fn process_cwd(pid: u32) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    return std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut info = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
        // SAFETY: the buffer is a proc_vnodepathinfo of the size given.
        let got = unsafe {
            libc::proc_pidinfo(
                pid as libc::c_int,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if got != size {
            return None;
        }
        // SAFETY: proc_pidinfo filled all of it.
        let info = unsafe { info.assume_init() };
        let path = info.pvi_cdir.vip_path;
        let bytes: Vec<u8> = path
            .iter()
            .flatten()
            .take_while(|c| **c != 0)
            .map(|c| *c as u8)
            .collect();
        (!bytes.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&bytes)))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// The 16 ANSI colours, from the palette. Monokai-style: no separate
/// yellow or blue in the palette, so yellow uses Parameters (orange) and
/// blue uses Variables (purple).
pub fn ansi_colours(c: &crate::theme::Colours) -> [egui::Color32; 16] {
    [
        c.window_bg, // black
        c.red,
        c.green,
        c.orange, // yellow
        c.purple, // blue
        c.pink,   // magenta
        c.cyan,
        c.text,     // white
        c.text_dim, // bright black
        c.red,
        c.green,
        c.orange,
        c.purple,
        c.pink,
        c.cyan,
        c.text,
    ]
}

impl Drop for Session {
    fn drop(&mut self) {
        // Closing a tab or the project ends its process.
        if self.exit.is_none() {
            let _ = self.child.kill();
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    pub fn spec(command: Option<&str>) -> Spawn {
        Spawn {
            name: "test".into(),
            cwd: std::env::temp_dir(),
            shell: "/bin/sh".into(),
            command: command.map(str::to_owned),
            integration: false,
            env: Vec::new(),
            cols: 40,
            rows: 8,
        }
    }

    /// #148: links the program marked with OSC 8, and paths and addresses
    /// in its text.
    #[test]
    fn links_on_screen() {
        use crate::terminal::links::Target;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.go"), "").unwrap();
        let cmd = "printf '\\033]8;;https://x.dev/p\\033\\\\here\\033]8;;\\033\\\\ a.go:2 b.go:1 http://y.dev\\n'; sleep 5";
        let mut s = Session::spawn(&spec(Some(cmd)), || {}).unwrap();
        pump_until(&mut s, |s| s.screen_lines().join("").contains("y.dev"));
        let folders = [dir.path().to_path_buf()];
        let link = s.link_at(2, 0, &folders).unwrap();
        assert_eq!(link.target, Target::Url("https://x.dev/p".into()));
        assert_eq!(link.cols, 0..4, "the cells it marks");
        let link = s.link_at(6, 0, &folders).unwrap();
        assert_eq!(
            link.target,
            Target::File {
                path: dir.path().join("a.go"),
                line: Some(2),
                column: None
            }
        );
        assert_eq!(link.cols, 5..11);
        assert_eq!(s.link_at(13, 0, &folders), None, "no such file");
        let url = s.link_at(20, 0, &folders).unwrap();
        assert_eq!(url.target, Target::Url("http://y.dev".into()));
        assert_eq!(s.link_at(4, 0, &folders), None, "a space");
    }

    #[test]
    fn a_big_write_to_a_busy_program_never_blocks() {
        // sleep never reads: a write that waited for it would hang.
        let mut s = Session::spawn(&spec(Some("stty raw -echo; sleep 5")), || {}).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        s.write(&vec![b'a'; 1 << 20]);
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn a_closed_shell_is_reaped() {
        let s = Session::spawn(&spec(None), || {}).unwrap();
        let pid = s.pid.unwrap().to_string();
        drop(s);
        let start = Instant::now();
        loop {
            let out = std::process::Command::new("ps")
                .args(["-o", "stat=", "-p", &pid])
                .output()
                .unwrap();
            if String::from_utf8_lossy(&out.stdout).trim().is_empty() {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "still there: {out:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_process_folder_is_found_without_running_anything() {
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        let start = Instant::now();
        let found = process_cwd(std::process::id()).unwrap();
        let took = start.elapsed();
        assert_eq!(found.canonicalize().unwrap(), here);
        assert!(took < Duration::from_millis(10), "{took:?}");
    }

    #[test]
    fn typing_waits_for_the_prompt() {
        let mut s = Session::spawn(&spec(None), || {}).unwrap();
        s.type_when_ready(b"echo typed-$((40+2))\r");
        pump_until(&mut s, |s| s.screen_lines().iter().any(|l| l == "typed-42"));
        assert!(!s.is_waiting());
    }

    #[test]
    fn osc7_reports_become_paths() {
        assert_eq!(
            path_from_osc7("kitty-shell-cwd://mac/Users/me/My Project"),
            Some(PathBuf::from("/Users/me/My Project"))
        );
        assert_eq!(
            path_from_osc7("file://mac/Users/me/My%20Project"),
            Some(PathBuf::from("/Users/me/My Project"))
        );
        assert_eq!(path_from_osc7(""), None);
    }

    #[test]
    fn the_shell_folder_follows_cd() {
        // With integration zsh reports it (OSC 7); otherwise the process
        // folder is read. Both must follow `cd`.
        for integration in [true, false] {
            if !Path::new("/bin/zsh").is_file() {
                return;
            }
            let dir =
                std::env::temp_dir().join(format!("acky-cwd-{}-{integration}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let dir = dir.canonicalize().unwrap();
            let mut s = Session::spawn(
                &Spawn {
                    shell: "/bin/zsh".into(),
                    integration,
                    ..spec(None)
                },
                || {},
            )
            .unwrap();
            // zsh drops typing that arrives before its prompt, and startup
            // time varies under load, so retype `cd` each second.
            let start = Instant::now();
            let mut typed = Instant::now() - Duration::from_secs(5);
            // Each source on its own: the OSC 7 report with integration,
            // the process folder without.
            let found = |s: &Session| {
                let got = if integration {
                    s.term.pwd().ok().and_then(path_from_osc7)
                } else {
                    process_cwd(s.pid.unwrap())
                };
                got.as_deref() == Some(dir.as_path())
            };
            // cwd() settles once the next prompt's report (if any) arrives.
            while !(found(&s) && s.cwd().as_deref() == Some(dir.as_path())) {
                assert!(
                    start.elapsed() < Duration::from_secs(15),
                    "{:?}",
                    s.screen_lines()
                );
                if typed.elapsed() >= Duration::from_secs(1) {
                    s.write(format!("cd '{}'\r", dir.display()).as_bytes());
                    typed = Instant::now();
                }
                s.pump();
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Pump until `done` holds or 5 s pass.
    pub fn pump_until(s: &mut Session, mut done: impl FnMut(&mut Session) -> bool) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            s.pump();
            if done(s) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out; screen: {:?}", s.screen_lines());
    }

    #[test]
    fn find_searches_the_scrollback_and_marks_visible_matches() {
        // 60 lines in an 8-row terminal: most of them are scrollback.
        let cmd = "i=1; while [ $i -le 60 ]; do echo line$i; i=$((i+1)); done; echo Needle here";
        let mut s = Session::spawn(&spec(Some(cmd)), || {}).unwrap();
        pump_until(&mut s, |s| s.exit.is_some());
        s.find("line1");
        // line1, line10..line19 (ASCII letters ignore case: "LINE1" too).
        assert_eq!(s.find_count(), (11, None));
        s.find("needle");
        assert_eq!(s.find_count().0, 1, "case-insensitive");
        s.find_go(true);
        assert_eq!(s.find_count(), (1, Some(0)));
        let marks = s.find_marks();
        assert_eq!(marks.len(), 1, "{marks:?}");
        assert_eq!((marks[0].start, marks[0].end), (0, 5));
        assert!(marks[0].selected);
        let row = s.screen_lines()[marks[0].row as usize].clone();
        assert_eq!(row, "Needle here");

        // Going up into history scrolls the view to the match.
        s.find("line3");
        s.find_go(true); // newest: line39
        s.find_go(true); // line38 …
        for _ in 0..9 {
            s.find_go(true);
        }
        assert_eq!(s.find_count(), (11, Some(10)), "oldest is line3");
        assert!(!s.at_bottom(), "scrolled back to show it");
        let marks = s.find_marks();
        let sel = marks
            .iter()
            .find(|m| m.selected)
            .expect("selected match on screen");
        assert_eq!(s.screen_lines()[sel.row as usize], "line3");
        // Wraps past the oldest back to the newest.
        s.find_go(true);
        assert_eq!(s.find_count().1, Some(0));

        s.find("");
        assert_eq!(s.find_count(), (0, None));
        assert!(s.find_marks().is_empty());
    }

    #[test]
    fn find_keeps_up_with_new_output() {
        let mut s = Session::spawn(&spec(None), || {}).unwrap();
        s.find("acky-new");
        assert_eq!(s.find_count().0, 0);
        s.write(b"echo acky-$((1))-new; echo acky-new-$((2))\r");
        pump_until(&mut s, |s| s.find_count().0 >= 2);
    }

    #[test]
    fn osc_9_and_777_become_notifications() {
        let cmd =
            r"printf '\033]9;Tests passed\007'; printf '\033]777;notify;Build;Done in 3s\007'";
        let mut s = Session::spawn(&spec(Some(cmd)), || {}).unwrap();
        let mut seen = Vec::new();
        let start = Instant::now();
        while s.exit.is_none() && start.elapsed() < Duration::from_secs(5) {
            seen.extend(s.pump());
            std::thread::sleep(Duration::from_millis(10));
        }
        let notes: Vec<_> = seen
            .into_iter()
            .filter(|e| matches!(e, Effect::Notify { .. }))
            .collect();
        assert_eq!(
            notes,
            [
                Effect::Notify {
                    title: String::new(),
                    body: "Tests passed".into()
                },
                Effect::Notify {
                    title: "Build".into(),
                    body: "Done in 3s".into()
                },
            ]
        );
    }

    #[test]
    fn runs_a_command_and_shows_its_output() {
        let mut s = Session::spawn(&spec(Some("printf 'hello\\nworld'")), || {}).unwrap();
        pump_until(&mut s, |s| s.exit.is_some());
        let lines = s.screen_lines();
        assert!(lines.iter().any(|l| l == "hello"), "{lines:?}");
        assert!(lines.iter().any(|l| l == "world"), "{lines:?}");
        assert_eq!(s.exit.as_deref(), Some("Process exited with code 0"));
    }

    #[test]
    fn reports_the_exit_code() {
        let mut s = Session::spawn(&spec(Some("exit 3")), || {}).unwrap();
        pump_until(&mut s, |s| s.exit.is_some());
        assert_eq!(s.exit.as_deref(), Some("Process exited with code 3"));
    }

    #[test]
    fn starts_in_the_given_folder() {
        let dir = std::env::temp_dir().join(format!("acky-term-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut sp = spec(Some("pwd"));
        sp.cwd = dir.clone();
        let mut s = Session::spawn(&sp, || {}).unwrap();
        pump_until(&mut s, |s| s.exit.is_some());
        let real = dir.canonicalize().unwrap();
        let name = real.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            s.screen_lines().iter().any(|l| l.ends_with(&name)),
            "{:?}",
            s.screen_lines()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn interactive_shell_echoes_input_and_exits() {
        let mut s = Session::spawn(&spec(None), || {}).unwrap();
        s.write(b"echo acky$((40+2))\r");
        pump_until(&mut s, |s| {
            s.screen_lines().iter().any(|l| l.contains("acky42"))
        });
        s.write(b"exit\r");
        pump_until(&mut s, |s| s.exit.is_some());
    }

    #[test]
    fn resize_reaches_the_program() {
        let mut s = Session::spawn(&spec(None), || {}).unwrap();
        s.resize(57, 13, 8, 16);
        assert_eq!(s.size(), (57, 13));
        s.write(b"stty size\r");
        pump_until(&mut s, |s| {
            s.screen_lines().iter().any(|l| l.contains("13 57"))
        });
    }

    #[test]
    fn missing_shell_is_a_clear_error() {
        let mut sp = spec(None);
        sp.shell = "/no/such/shell".into();
        let err = Session::spawn(&sp, || {}).err().unwrap();
        assert!(err.contains("/no/such/shell"), "{err}");
    }

    #[test]
    fn shell_setting_then_env_then_zsh() {
        assert_eq!(resolve_shell(" /bin/bash "), "/bin/bash");
        assert!(!resolve_shell("").is_empty());
    }
}
