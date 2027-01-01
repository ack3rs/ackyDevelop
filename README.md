<p align="center">
  <img src="assets/icon-256.png" width="128" height="128" alt="ackyDevelop logo: a green robot with antennae">
</p>

<h1 align="center">ackyDevelop</h1>

<p align="center">A native Rust code editor for Go, HTML and HTMX, with Git, a Ghostty terminal and a Go debugger.</p>

<p align="center"><a href="https://www.acky.com/ackydevelop">ackyDevelop website</a></p>

![ackyDevelop workspace with Go and HTMX tabs, a terminal, and the project tree coloured by Git status](docs/screenshots/workspace.png)

## Quick start

Install [stable Rust](https://rustup.rs/) and Git, then clone and run the editor.

```sh
git clone https://github.com/ack3rs/ackyDevelop.git
cd ackyDevelop
cargo run --release --locked -- .
```

Run without the final `-- .` to start on the Welcome screen. For the full feature set, install Go and [gopls](https://go.dev/gopls/), [Delve](https://github.com/go-delve/delve), and GNU Make.

- **macOS** requires the Xcode Command Line Tools (`xcode-select --install`). Use full Xcode 26 or later to compile the app icon when packaging with `make app`.
- **Linux** requires a graphical desktop, a C compiler and the libraries below. The terminal builds Ghostty from source with [Zig 0.17.1](https://ziglang.org/download/). Put `zig` on your `PATH` or set `ZIG` to its absolute path.

  On Ubuntu 24.04, install the build and graphics dependencies:

  ```sh
  sudo apt-get install build-essential pkg-config libwayland-dev libxkbcommon-dev \
    libxkbcommon-x11-0 libegl1-mesa-dev libgl1-mesa-dri libfontconfig1-dev
  ```

Each release (`make release`) builds the macOS app for Apple silicon in GitHub Actions. Intel Macs aren't supported; Linux packages come later (the editor already builds on Linux from source). Releases come with SHA-256 checksums. Releases aren't notarised by Apple yet (that's switched on once Apple's agreements are sorted): see [GitHub Releases](https://github.com/ack3rs/ackyDevelop/releases), or install with Homebrew, which lets the app open:

```sh
brew trust ack3rs/tap   # Homebrew asks you to trust a tap before installing from it
brew install --cask ack3rs/tap/ackydevelop
```

To open a folder or file from the terminal in the running app (or start it), add an alias to `~/.zshrc`:

```sh
alias acky='open -a ackyDevelop'
acky .          # this folder as a project
acky main.go    # in the window whose project holds it
```

## A quick look

**Command palette** (⇧⌘P): every command and setting, filtered as you type.

![Typing “commit” into the command palette narrows it to the Commit commands and settings](docs/screenshots/palette.gif)

**Branches**: pick a branch, then check it out, merge, rebase, compare or push from its options.

![Moving down the branch popup to feat/search and opening its options](docs/screenshots/branches.gif)

**Find in Files** (⇧⌘F): results update as you type.

![Typing “card” into Find in Files shows matches in the CSS and HTML templates](docs/screenshots/find-in-files.gif)

**Plugin Editor**: your own commands for a file or the selected text, as scripts in any language (`#!`), each with a shortcut, file patterns, run on save, and a tool strip button in its own colour.

![The Plugin Editor: a list of plugins and a Python script that formats JSON](docs/screenshots/plugin-editor.png)

**AI profiles**: set up your models once in Settings › AI Profiles, on this Mac or in the cloud, then choose one for code suggestions and one for each prompt. Models on this Mac are marked for what they can do: the small ones only complete code, the Instruct ones follow prompts too. **Test** checks a profile in a second and gives the provider's own reason when it fails, and Activity logs downloads and changes.

![Settings › AI Profiles: two profiles on this Mac, Ollama, Grok and Claude, and the models on this Mac marked Suggestions only or AI prompts too](docs/screenshots/settings-ai-profiles.png)

**AI prompts**: your own prompts in the editor's right-click AI menu, each on the profile you choose for it, saying what code it's sent and whether the answer is shown, replaces the code, goes below it or is copied. A Qwen2.5-Coder Instruct model on this Mac can comment a function while a bigger cloud model looks for bugs, and Activity says what each changed (**AI Comments: +3 lines**). `.env` files and keys are never sent.

![Right-click › AI: AI Comments and Tidy Selection on Ollama, Explain and Find Bugs on Grok](docs/screenshots/ai-menu.png)

**Several windows**: a project in each, all in one app with one Dock icon; switch between them from the Window menu.

| Welcome | Git log |
|---|---|
| ![Welcome screen of recent projects with badges for problems, uncommitted files, ahead and behind, pull requests and issues](docs/screenshots/welcome.png) | ![Git log in the bottom panel with branch labels on each commit](docs/screenshots/git.png) |

| Settings › Appearance |
|---|
| ![Appearance settings with a live Go theme preview and grouped colour swatches](docs/screenshots/settings-appearance.png) |

The pictures are made by driving the app: `make screenshots` (needs ffmpeg for the animations).

## Documentation

- [User guide](docs/README.md) for editing, project settings, the terminal and debugger.
- [Contributing](docs/CONTRIBUTING.md) for local checks, patches and bug reports.
- [Security policy](docs/SECURITY.md) for private vulnerability reports.
- [GPLv3 licence](LICENSE) and [third-party licences](docs/third-party-licences.md).
