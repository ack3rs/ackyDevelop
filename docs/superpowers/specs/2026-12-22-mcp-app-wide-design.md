# One app-wide MCP server (#28) — design

## Intent

Multi-window is on master: one app, one Dock icon, a window per project.
MCP was left per window. Each window runs its own server, so the windows
fight over the HTTP port, and whichever window won answers every HTTP
client, whatever project the client means. With no window open, nothing
answers at all.

Ackers wants **one MCP server for the whole app**. It runs whenever MCP is
switched on in Settings, for as long as the app runs, with or without
windows. It sends each call to the window that has the call's project
open, and refuses calls for projects that aren't open.

## Goals

- One server per app: one local socket (for `ackydevelop --mcp`) and one
  HTTP listener, started and stopped by the Settings switch alone. Opening
  and closing windows doesn't touch it.
- Every call is for a named project, and goes to the window that has it
  open.
- A call for a project that isn't open is **refused**. The app never opens
  a window, or a project, for a client.
- Approval questions appear in the window whose project the call is for,
  and that window is brought to the front to ask.
- Settings and the status bar show the one server's state.
- On the same branch: the six smaller multi-window bugs from the ticket
  (below).

## Non-goals

- Opening a project on a client's behalf.
- MCP "roots" or any other way for a server to ask the client where it is.
- Changing which tools exist, what they do, or the approval wording.

## Anti-goals

- **A path in a URL or in a setting.** Ackers: "Do not put the path in
  there, that's a security problem."
- Guessing. A call that could mean more than one project, or none, is
  refused, never routed to a best guess.
- Bouncing the Dock icon. Notifications (as now, when the app isn't
  focused) are fine.
- Keys or `.env` reaching a client: the secrets check (`mcp::secrets`) and
  its place on every answer are unchanged.

## How a call names its project

### HTTP: the project's name in the URL

`http://127.0.0.1:<port>/mcp?project=<name>`, e.g. `?project=scansan-api`.

- `<name>` is the project's name as ackyDevelop shows it: its folder's
  name (`projects::Project.name`). Percent-encoding is decoded, so
  `my%20api` means `my api`. The match is exact (case-sensitive).
- **No `project`** in the URL: refused, even when only one project is open.
  (My call, in the outline Ackers said yes to: stricter than the ticket's "use
  the only one open", and a client can't land on the wrong project.)
- **No open project has that name**: refused with
  `scansan-api isn't open in ackyDevelop. Open projects: a, b`
  (or `No project is open in ackyDevelop` when none is).
- **Two open projects share the name** (two folders both called `api`):
  refused with `More than one open project is called api`.
- Error messages list open projects **by name only**, never by path.
- The name is read per request, so one client config entry is one
  project. A request whose URL names no project still gets `initialize`,
  `tools/list` and the other answers that don't need the app; only tool
  calls are refused. (Clients list tools before calling them; refusing
  `initialize` would make a missing `?project` look like a broken server.)
- The token check, the local-host check and every other HTTP rule are
  unchanged.

### The bridge (`ackydevelop --mcp`): the folder it runs in

The bridge already knows the client's working folder and keeps using it.
That path travels only over the app's private socket (0700 folder, 0600
socket); it is never in a URL or a setting.

- The bridge connects to the one socket and sends the folder with each
  call (`{"client", "tool", "args", "folder"}`).
- The app picks the open project the folder is in; if several contain it
  (one project inside another), the innermost wins, as `bridge::choose`
  does today.
- No open project contains the folder: refused with
  `<folder's name> isn't in a project open in ackyDevelop. Open projects: a, b`.
  The bridge no longer falls back to "the only window" when the folder
  doesn't match: same rule as HTTP, no guessing.
- The bridge's own text when the app isn't running stays as it is.
- **Two copies of the app** (say a `cargo run` build next to the installed
  one) are a real case: each process still has its own socket. The bridge
  keeps looking at every socket, sends the folder to each, and each app
  answers with the depth of its best match (or none). The deepest wins;
  two apps tied on the same project are refused with `Two copies of
  ackyDevelop have this project open`. (My call, after the review.) Over
  HTTP the two copies still contend for the port; the second retries
  every 5 s, as today.
- **A bridge started before an upgrade** (old code: sends calls without a
  `folder`) is refused with `Restart your MCP client: it's using an older
  ackyDevelop`. The old format is not kept. (My call, after the review.)

## How it's built

**Approach (Ackers approved): move the server from each window up to the
app.** Considered and dropped:

- *Keep a server per window and have them hand calls to each other.* Keeps
  the port fight and the "who answers" problem.
- *A separate background process that owns the server.* Much more work, a
  second process to manage, and it would need its own way into each
  window's project state.

### The parts

- `AckyDevelop` owns one `mcp::host::Host` (today `WindowState.mcp`). Its
  `sync` runs once per frame from `app_frame` (which runs with no windows
  open), keeping the server in step with Settings.
- `Call` gains `to: Target`, where `Target` is `Name(String)` (HTTP) or
  `Folder(PathBuf)` (bridge). The server fills it in; HTTP takes it from
  the request URL, the bridge from the line it sends. A missing `?project`
  on HTTP is answered by the server itself, before the call reaches the
  app.
- The app takes each call off the one channel and finds its window by
  target, among the open windows (root, `others`; not `opening`, not
  closed, not the hidden root's Welcome). It then hands the call to that
  window, with `in_window`, so the tool runs with that window's
  `Workspace`. No window: the refusal above.
- **Per window** (a new small struct in each `WindowState`, made from the
  parts of today's `Host` that belong to a project): questions waiting
  (`asks`), commands being watched (`jobs`), "Always for this session"
  (`always`) and the terminal tabs started for clients (`started`). These
  reset when the window's project closes or changes (as `reset` does
  today) and when the window closes.
- Each window polls its own part in its own frame (`poll` without
  drawing, as now, so hidden windows still answer); the app's frame wakes
  the target window (`request_repaint_of`) when it hands a call over.
- A question for a window that isn't in front brings it forward
  (`ViewportCommand::Focus`), once per question, and posts the
  notification as now if the app isn't focused.
- Switching MCP off answers every waiting call in every window with "The
  MCP server was turned off" and resets every window's part.
- Turning MCP off and on, or changing the port or token, restarts the one
  server, as `sync` does today.

### What you see

- **Settings › MCP Server › Connect with a URL**: the URL with
  `?project=<name of the project in the focused window>`. With no project
  open, the URL shows `?project=<project name>` and a line saying to put
  the project's folder name there. The command line for the bridge is
  unchanged.
- **Status bar**: one state for the whole app (on, on without HTTP,
  failed, off), the same in every window. The texts are today's.
- A failed HTTP bind retries every 5 s as now (another app may hold the
  port); with one server there's no longer another window to wait for.

## The six smaller bugs (same branch, each with its own test)

From the ticket's "Related, also left from this work":

1. A blank frame when waking the app from no windows.
2. Tabs cleared after a cancelled Quit in windows where you chose Don't
   Save.
3. Window commands in a floated tab bring the main window forward first.
4. Close Window is enabled with no windows open.
5. Plugin Editor from Settings does nothing with no windows open.
6. The root NSWindow is found via `firstObject`.

What each fix does (my calls, after the review):

- **2:** "Don't Save" in a window only takes effect if the Quit goes
  ahead. Cancelling the Quit in any window leaves every window's tabs and
  unsaved changes exactly as they were.
- **3:** window commands (Close Window, ⌘\`, the Window menu) used from a
  floated tab act on the window that tab belongs to, without first
  raising its main window over the floated tab.
- **4:** Close Window is greyed when no window is open.
- **5:** with no windows open, Plugin Editor from Settings opens a new
  window on the Welcome screen's Plugins page (the one Welcome already
  has, which edits your own plugins).

Each is fixed test-first where a test can reach it. Item 6 is macOS glue
(objc2) with no test harness; it gets a comment and a manual check
instead, and is ledgered as such.

## Tests

- Two windows with different projects: a call for each goes to its own
  window, and runs against that window's files.
- Close every window: the server is still up; a call answers "isn't
  open"; open the project again and the next call works.
- HTTP: no `?project` → refused; unknown name → refused, listing open
  names only (no `/` in the text); duplicate names → refused; the right
  name → routed.
- Bridge: a folder inside one project → that project; nested projects →
  the innermost; a folder in none → refused, even with one window open.
- A question for a background window: that window is focused and the
  question is drawn there, not in the front window.
- MCP off in Settings with no windows open: the server stops; waiting
  calls are answered "turned off".
- "Always for this session" in one window doesn't allow anything in
  another.
- Closing a window answers its waiting calls ("The project was closed").
- The existing MCP tests (server, bridge, host) are moved, not dropped.

## Constraints

- Never bounce the Dock icon (no `RequestUserAttention`).
- Keys only in global settings; the MCP token stays in global settings.
- `.env`, keys and credentials never leave the machine; the secrets check
  is unchanged.
- No Claude attribution in commits.

## Left to the builder

- Names and file layout of the new per-window struct and the routing
  function.
- Whether the server answers the missing-`?project` refusal as a JSON-RPC
  error or a tool error, as long as the text is the one above.
- How the app wakes a window that has a call for it.
- The order of the six small fixes.
