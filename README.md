# ackyDevelop

ackyDevelop is a native Rust code editor for Go, HTML and HTMX with Git, a Ghostty terminal and a Go debugger.

![ackyDevelop workspace with Go and HTMX tabs and the project tree](docs/screenshots/workspace.png)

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

The [Build workflow](https://github.com/ack3rs/ackyDevelop/actions/workflows/build.yml) builds the macOS app for Apple silicon. Intel Macs aren't supported; Linux packages come later (the editor already builds on Linux from source). Each run provides platform archives and SHA-256 checksums. The macOS CI packages are ad-hoc signed. Releases are signed and notarised by Apple: see [GitHub Releases](https://github.com/ack3rs/ackyDevelop/releases), or install with Homebrew:

```sh
brew install --cask ack3rs/tap/ackydevelop
```

## Screenshots

| Welcome | Settings › Appearance |
|---|---|
| ![Welcome screen with Open, New Project and Clone Repository controls](docs/screenshots/welcome.png) | ![Appearance settings with the menu of settings pages and colour controls](docs/screenshots/settings-appearance.png) |

## Documentation

- [User guide](docs/README.md) for editing, project settings, the terminal and debugger.
- [Contributing](docs/CONTRIBUTING.md) for local checks, patches and bug reports.
- [Security policy](docs/SECURITY.md) for private vulnerability reports.
- [GPLv3 licence](LICENSE) and [third-party licences](docs/third-party-licences.md).
