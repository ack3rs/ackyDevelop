//! The MCP server's place in the app (#34): keeps one server running for
//! the whole app while it's switched on (#28), and in each window hands the
//! calls for its project to `tools`, asking the user before anything
//! changes.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align, Layout, RichText};

use super::protocol::Answer;
use super::secrets;
use super::server::{Call, Server, random};
use super::tools::{self, Done, Kind, Question, Step};
use crate::app::Workspace;
use crate::commands::{Cmd, State};
use crate::settings::Settings;
use crate::{theme, widgets};

/// A question can't be answered until it has been up this long, so a click
/// meant for something else doesn't allow it.
const SETTLE: f64 = 0.6;
/// How often to try again for a port another window has.
const RETRY: Duration = Duration::from_secs(5);
/// Characters in a line of a question; longer ones are wrapped, so nothing
/// is out of sight to the right.
const WIDTH: usize = 84;

/// The app's one server (#28): runs while MCP is on, with or without
/// windows. Its calls go to the windows by project.
pub struct Host {
    tx: Sender<Call>,
    rx: Receiver<Call>,
    /// Where the sockets go. None in tests that don't connect.
    dir: Option<PathBuf>,
    server: Option<Server>,
    /// Why it isn't running, and what it was tried with.
    failed: Option<(u16, String, String)>,
    tried: Instant,
}

/// One window's calls: those for its project, the questions they ask, and
/// what the user allowed. None of it outlives the project.
#[derive(Default)]
pub struct WindowCalls {
    /// Routed here, not yet looked at.
    inbox: Vec<Call>,
    asks: Vec<Ask>,
    /// A new question wants the window in front: what to say if the app
    /// isn't.
    front: Option<String>,
    /// "Always for this session".
    always: HashSet<Kind>,
    jobs: Vec<Job>,
    /// Terminal tabs started for clients: the only ones they can read.
    started: HashSet<u64>,
}

struct Ask {
    call: Call,
    question: Question,
    /// egui time when it was first up.
    since: Option<f64>,
}

/// A command whose caller is waiting for it to end.
struct Job {
    call: Call,
    tab: u64,
    wait: Duration,
    until: Instant,
}

impl Default for Host {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx,
            dir: None,
            server: None,
            failed: None,
            tried: Instant::now(),
        }
    }
}

/// Every answer goes through here, whatever it's made of.
pub(crate) fn answer(call: &Call, answer: Answer) {
    log(call, &answer);
    let hide = |text: String| secrets::hide(&text);
    let _ = call.reply.send(answer.map(hide).map_err(hide));
}

/// One line in the Activity log for each call: who, which tool, and the
/// file or command it named. Never the call's content or its answer.
fn log(call: &Call, answer: &Answer) {
    use crate::activity::{self, Kind};
    let named = ["command", "path", "name"]
        .iter()
        .find_map(|key| call.args.get(*key).and_then(|v| v.as_str()))
        .map(|what| format!(" {what}"))
        .unwrap_or_default();
    let line = format!("MCP: {} called {}{named}", call.client, call.tool);
    match answer {
        Ok(_) => activity::note(Kind::Mcp, secrets::hide(&line)),
        Err(why) => activity::error(Kind::Mcp, secrets::hide(&format!("{line}: {why}"))),
    }
}

impl Host {
    pub fn set_dir(&mut self, dir: PathBuf) {
        self.dir = Some(dir);
    }

    #[cfg(test)]
    pub fn sender(&self) -> Sender<Call> {
        self.tx.clone()
    }

    /// Where HTTP is, or why it isn't. None while the server is off.
    pub fn http(&self) -> Option<Result<SocketAddr, String>> {
        match (&self.server, &self.failed) {
            (Some(server), _) => Some(server.http.clone()),
            (None, Some((_, _, why))) => Some(Err(why.clone())),
            (None, None) => None,
        }
    }

    /// Clients can connect.
    pub fn is_on(&self) -> bool {
        self.server.is_some()
    }

    /// It has somewhere to listen but isn't running: off, or it failed.
    /// (Without anywhere, as in most tests, calls are only sent by hand.)
    pub fn is_off(&self) -> bool {
        self.dir.is_some() && self.server.is_none()
    }

    /// Start or stop the server to match Settings.
    /// Start or stop the server to match Settings, and tell it which
    /// projects are open, by name. True when it was just turned off: the
    /// windows forget what was asked and allowed.
    pub fn sync(
        &mut self,
        ctx: &egui::Context,
        settings: &mut crate::settings::Mcp,
        open: Vec<(String, PathBuf)>,
    ) -> bool {
        let Some(dir) = self.dir.clone() else {
            return false;
        };
        if !settings.enabled {
            self.failed = None;
            return self.server.take().is_some();
        }
        if settings.token.is_empty() {
            match random() {
                Ok(token) => settings.token = token,
                Err(e) => {
                    self.failed = Some((settings.port, String::new(), e.to_string()));
                    return false;
                }
            }
        }
        let (port, token) = (settings.port, &settings.token);
        let current = self.server.as_ref();
        let tried = |f: &(u16, String, String)| f.0 == port && f.1 == *token;
        if !current.is_some_and(|s| s.is_for(&dir, port, token))
            && !self.failed.as_ref().is_some_and(tried)
        {
            // The old one lets go of the port first.
            self.server = None;
            let (tx, wake) = (Mutex::new(self.tx.clone()), ctx.clone());
            let sink = Arc::new(move |call| {
                let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(call);
                wake.request_repaint();
            });
            self.tried = Instant::now();
            (self.server, self.failed) = match Server::start(&dir, port, token, sink) {
                Ok(server) => (Some(server), None),
                Err(why) => (None, Some((port, token.clone(), why))),
            };
        }
        if let Some(server) = &mut self.server {
            server.set_projects(open);
            if server.http.is_err() {
                if self.tried.elapsed() >= RETRY {
                    self.tried = Instant::now();
                    server.start_http();
                }
                ctx.request_repaint_after(RETRY);
            }
        }
        false
    }

    /// The calls that came in, for the app to route.
    pub fn take_calls(&self) -> Vec<Call> {
        self.rx.try_iter().collect()
    }
}

impl WindowCalls {
    /// A call for this window's project.
    pub fn take(&mut self, call: Call) {
        self.inbox.push(call);
    }

    /// A question that wants the window in front, once: what to tell the
    /// user if the app isn't in front either.
    pub fn take_front(&mut self) -> Option<String> {
        self.front.take()
    }

    /// Forget everything asked and allowed: the project or server has gone.
    pub fn reset(&mut self, why: &str) {
        for call in self.inbox.drain(..) {
            answer(&call, Err(why.to_owned()));
        }
        for ask in self.asks.drain(..) {
            answer(&ask.call, Err(why.to_owned()));
        }
        for job in self.jobs.drain(..) {
            answer(&job.call, Err(why.to_owned()));
        }
        self.always.clear();
        self.started.clear();
    }

    /// Answer what can be answered. Gives editor commands to run. Doesn't
    /// draw, so it also works while the window is hidden.
    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        mut ws: Option<&mut Workspace>,
        settings: &Settings,
        state: &State,
    ) -> Vec<Cmd> {
        let mut commands = Vec::new();
        for call in std::mem::take(&mut self.inbox) {
            if call.gone.load(Ordering::Relaxed) {
                continue;
            }
            let Some(ws) = ws.as_deref_mut() else {
                answer(&call, Err("The project was closed".into()));
                continue;
            };
            if call.tool == "command_output" {
                let id = tools::number(&call.args, "id").map(|n| n as u64);
                let out = id
                    .filter(|id| self.started.contains(id))
                    .and_then(|id| Some((id, tools::output(ws, id)?)));
                answer(
                    &call,
                    match out {
                        Some((id, (text, exit))) => Ok(report(&text, exit.as_deref(), id)),
                        None => Err("No such command, or its tab was closed".into()),
                    },
                );
                continue;
            }
            match tools::start(ws, state, &call.tool, &call.args) {
                Ok(Step::Done(text)) => answer(&call, Ok(text)),
                Ok(Step::Work(work)) => {
                    std::thread::spawn(move || answer(&call, work()));
                }
                Ok(Step::Ask(question)) => {
                    if !self.always.contains(&question.kind) {
                        self.front = Some(format!("{} {}", call.client, question.title));
                    }
                    self.asks.push(Ask {
                        call,
                        question,
                        since: None,
                    });
                }
                Err(why) => answer(&call, Err(why)),
            }
        }
        self.asks.retain(|a| !a.call.gone.load(Ordering::Relaxed));
        if let Some(ws) = ws {
            let always = self.always.clone();
            let (go, wait) = std::mem::take(&mut self.asks)
                .into_iter()
                .partition(|a| always.contains(&a.question.kind));
            self.asks = wait;
            let go: Vec<Ask> = go;
            for ask in go {
                commands.extend(self.perform(ctx, ws, settings, state, ask.call));
            }
            self.watch_jobs(ws);
        }
        if !self.asks.is_empty() || !self.jobs.is_empty() {
            // A client leaving, or a command's time running out, says nothing.
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        commands
    }

    /// A command is running for a client, so its terminal needs reading.
    pub fn is_waiting(&self) -> bool {
        !self.jobs.is_empty()
    }

    fn perform(
        &mut self,
        ctx: &egui::Context,
        ws: &mut Workspace,
        settings: &Settings,
        state: &State,
        call: Call,
    ) -> Option<Cmd> {
        match tools::perform(ws, ctx, settings, state, &call.tool, &call.args) {
            Ok(Done::Text(text)) => answer(&call, Ok(text)),
            Ok(Done::Started(tab, wait)) => {
                self.started.insert(tab);
                self.jobs.push(Job {
                    call,
                    tab,
                    wait,
                    until: Instant::now() + wait,
                });
            }
            Ok(Done::Command(cmd)) => {
                answer(&call, Ok("Done".into()));
                return Some(cmd);
            }
            Err(why) => answer(&call, Err(why)),
        }
        None
    }

    /// Answer for commands that have ended, or run out of time.
    fn watch_jobs(&mut self, ws: &mut Workspace) {
        self.jobs.retain(|job| {
            // Cancelled: the command carries on in its tab, for the user.
            if job.call.gone.load(Ordering::Relaxed) {
                return false;
            }
            let late = Instant::now() >= job.until;
            let tab = ws.terminal.tabs.iter().find(|t| t.id == job.tab);
            let ended = tab.is_some_and(|t| t.session.as_ref().is_none_or(|s| s.exit.is_some()));
            if tab.is_some() && !ended && !late {
                return true;
            }
            let result = match tools::output(ws, job.tab) {
                None => Err("The command's tab was closed".into()),
                Some((text, None)) => Ok(format!(
                    "{text}\n\n[still running after {} s. Use command_output with id {}]",
                    job.wait.as_secs(),
                    job.tab
                )),
                Some((text, exit)) => Ok(report(&text, exit.as_deref(), job.tab)),
            };
            answer(&job.call, result);
            false
        });
    }

    /// The question, in a card over the editor. It doesn't stop the user
    /// working, and never takes the keyboard.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        ws: Option<&mut Workspace>,
        settings: &Settings,
        state: &State,
    ) -> Option<Cmd> {
        let ws = ws?;
        let waiting = self.asks.len().checked_sub(1)?;
        let ask = &mut self.asks[0];
        let now = ctx.input(|i| i.time);
        let since = *ask.since.get_or_insert(now);
        let ready = now - since >= SETTLE;
        if !ready {
            ctx.request_repaint_after(Duration::from_secs_f64(SETTLE));
        }
        let chosen = card(ctx, &ask.call.client, &ask.question, waiting, ready)?;
        let ask = self.asks.remove(0);
        ctx.request_repaint();
        if chosen == Choice::Deny {
            answer(&ask.call, Err("The user declined".into()));
            return None;
        }
        if chosen == Choice::Always {
            self.always.insert(ask.question.kind);
        }
        self.perform(ctx, ws, settings, state, ask.call)
    }
}

/// A command's output and how it's getting on.
fn report(text: &str, exit: Option<&str>, id: u64) -> String {
    match exit {
        Some(exit) => format!("{text}\n\n[{exit}]"),
        None => format!("{text}\n\n[still running, id {id}]"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Deny,
    Allow,
    Always,
}

fn card(
    ctx: &egui::Context,
    client: &str,
    question: &Question,
    waiting: usize,
    ready: bool,
) -> Option<Choice> {
    let c = theme::c();
    let mut choice = None;
    let mut rows: Vec<(char, String)> = Vec::new();
    for (mark, line) in &question.lines {
        let chars: Vec<char> = line.chars().collect();
        if chars.is_empty() {
            rows.push((*mark, String::new()));
        }
        rows.extend(chars.chunks(WIDTH).map(|c| (*mark, c.iter().collect())));
    }
    egui::Area::new(egui::Id::unique("mcp_question"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 56.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(620.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(egui_phosphor::regular::PLUGS_CONNECTED).color(c.green));
                        ui.label(theme::title(format!("{client} {}", question.title)));
                        if waiting > 0 {
                            ui.label(widgets::dim(format!("{waiting} more waiting")));
                        }
                    });
                    ui.add_space(6.0);
                    let font = egui::TextStyle::Monospace;
                    let height = ui.text_style_height(&font);
                    let shown = egui::ScrollArea::both()
                        .max_height(260.0)
                        .auto_shrink([false, true])
                        .show_rows(ui, height, rows.len(), |ui, range| {
                            for (mark, line) in &rows[range] {
                                let (text, colour) = match mark {
                                    '+' => (format!("+ {line}"), c.green),
                                    '-' => (format!("- {line}"), c.red),
                                    _ => (line.clone(), c.text),
                                };
                                let text = RichText::new(text).monospace().color(colour);
                                ui.add(egui::Label::new(text).extend());
                            }
                        });
                    if shown.content_size.y > shown.inner_rect.height() + 1.0 {
                        ui.label(widgets::dim(format!(
                            "{} lines: scroll to see them all",
                            rows.len()
                        )));
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if question.kind == Kind::Run {
                            ui.label(widgets::dim("It runs as you, with all you can reach."));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_enabled_ui(ready, |ui| {
                                if ui.button("Allow").clicked() {
                                    choice = Some(Choice::Allow);
                                }
                                let what = match question.kind {
                                    Kind::Edit => "edit",
                                    Kind::Save => "save",
                                    Kind::Run => "command",
                                };
                                let tip = format!(
                                    "Allow every {what}, from any client, until you close the project"
                                );
                                let always = ui.button("Always for this session");
                                if always.on_hover_text(tip).clicked() {
                                    choice = Some(Choice::Always);
                                }
                                if ui.button("Deny").clicked() {
                                    choice = Some(Choice::Deny);
                                }
                            });
                        });
                    });
                });
        });
    choice
}
