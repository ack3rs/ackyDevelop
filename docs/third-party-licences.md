# Third-party licences

Licences of the code ackyDevelop builds in or ships. It matters for
releases (#7) and the public launch (#19). ackyDevelop is licensed under [GPLv3](../LICENSE).

Last checked 2026-12-13 against the crate sources in `~/.cargo/registry`.

## Terminal (#12, #36)

| Component | What we use | Licence |
| --- | --- | --- |
| `ghostty-vt` 0.9.0 (Rust bindings) | Terminal state, key and mouse encoders, paste, shell integration helper | Apache-2.0 |
| `ghostty-vt-sys` 0.9.0 | FFI to libghostty-vt | Apache-2.0 |
| libghostty-vt 1.0.1 (Ghostty) | Terminal engine, statically linked into the app | MIT (© Mitchell Hashimoto, Ghostty contributors; `LICENSE-GHOSTTY` in the crate) |
| simdutf, Highway, Wuffs, uucode, Zig's runtime | Compiled into libghostty-vt (checked in the library and Ghostty's `build.zig.zon`, 2026-12-15) | Apache-2.0 OR MIT; Apache-2.0 OR BSD-3-Clause; Apache-2.0 OR MIT; MIT AND Unicode-3.0; MIT |
| Ghostty terminfo (`xterm-ghostty`) | Written to a cache folder; `TERMINFO` points there | MIT |
| `portable-pty` 0.9.0 | Pseudoterminal and child process | MIT |

### Ghostty shell integration scripts

`ghostty-vt` embeds Ghostty's shell integration scripts with
`include_bytes!`, so they are inside the ackyDevelop binary. **The app doesn't
load them**: since #38, Settings › Terminal › **Shell integration** loads our own
scripts (`assets/shell/`), written without using Ghostty's or Kitty's.

The crate's README calls these scripts MIT, but several file headers say
otherwise. **A file's own header takes precedence**:

| Script | Licence in its header | Loaded by ackyDevelop |
| --- | --- | --- |
| `zsh/.zshenv`, `zsh/ghostty-integration` | **GPLv3** (based on Kitty's zsh integration) | No |
| `bash/ghostty.bash` | **GPLv3** (parts based on Kitty's bash integration) | No |
| `bash/bash-preexec.sh` | No licence header (upstream bash-preexec is MIT) | No |
| `fish/vendor_conf.d/ghostty-shell-integration.fish` | No header; Ghostty MIT | No |
| `elvish/…`, `nushell/…` | No header; Ghostty MIT | No |

What this means:

- **The GPLv3 text ships in the binary** whether or not anyone uses it,
  because `ghostty-vt` has no feature that leaves the scripts out.
- They are never run, but **distributing** the binary
  means passing on the GPLv3 licence and the scripts' source (they are
  plain text, and the source is in the Ghostty and `ghostty-vt`
  repositories).
- **Both texts ship with the app** (Ackers, 2026-12-15): `licences/` holds
  `LICENSE-GHOSTTY`, the GPLv3 (`GPL-3.0.txt`, from gnu.org) and a note saying
  what each covers. `make app` copies them into the app's
  `Contents/Resources/Licences`, and the Linux tarball has them in `licences/`.
  The Homebrew Formula (#7) must install them too.
- **They stay after #38**, because `ghostty-vt` still embeds them. Only a version of the crate that leaves
  them out would change that. Check `licences/README.txt` when updating it.
- Without integration, new terminal tabs still open in the shell's folder:
  the app reads the shell process's folder with `lsof`.

## Menu bar and clipboard (#8)

| Component | Use | Licence |
| --- | --- | --- |
| `muda` 0.22 | Native macOS menu bar | Apache-2.0 OR MIT |
| `arboard` 3.7 | Clipboard text for menu Paste (already used by egui-winit) | MIT OR Apache-2.0 |

## Notifications (#37)

| Component | Use | Licence |
| --- | --- | --- |
| `objc2` 0.6, `objc2-foundation` 0.3, `block2` 0.6 | Objective-C calls from Rust (macOS) | MIT |
| `objc2-user-notifications` 0.3 | Desktop notifications from terminal programs (macOS) | Zlib OR Apache-2.0 OR MIT |

## Go tooling (#13)

| Component | Use | Licence |
| --- | --- | --- |
| `serde_json` 1 | gopls messages (JSON-RPC) | MIT OR Apache-2.0 |
| gopls | Run as a separate program the user installs; not shipped | BSD-3-Clause (Go project) |

## Git (#16, #25)

| Component | Use | Licence |
| --- | --- | --- |
| `similar` 3 | Line diffs for the gutter's change markers | Apache-2.0 |
| git | Run as a separate program (macOS ships it); not shipped | GPLv2 |

## Fonts (#11)

| Component | What we use | Licence |
| --- | --- | --- |
| `fontdb` 0.24.0 | Lists installed fonts and their family names; loads a family's regular face | MIT |
| `ttf-parser` 0.25.1 | Reads glyph widths to spot monospaced fonts | MIT OR Apache-2.0 |
| [Hack](https://github.com/source-foundry/Hack) Bold 3.003 | Titles (#74); bundled, unmodified | MIT and Bitstream Vera (`licences/LICENSE-HACK`) |
| [Inter](https://github.com/rsms/inter) 4.1 Regular and SemiBold | Names and headings on the Welcome screen; bundled, unmodified | SIL Open Font License 1.1 (`licences/LICENSE-INTER`) |

Fonts the user picks are read from their own system at runtime; none are
bundled beyond Hack (Regular, which comes with egui, and Bold) and Inter. ⌘ and other
keys Hack doesn't have come from macOS's own Apple Symbols.

## YAML checking (#48)

| Component | What we use | Licence |
| --- | --- | --- |
| `yaml-rust2` 0.10 | Event parser that finds and locates YAML syntax errors | MIT OR Apache-2.0 |
| `hashlink`, `arraydeque`, `core_detect`, `multiversion_no_op` | Its dependencies | MIT OR Apache-2.0 |
| `encoding_rs` | Its dependency (character encodings) | (Apache-2.0 OR MIT) AND BSD-3-Clause |

## Everything else

Other dependencies (egui, eframe, tree-sitter grammars, rfd, toml, serde…)
are mostly MIT and/or Apache-2.0. The complete list, with each crate's version,
licence and link, is `assets/acknowledgements.txt`, shown on Settings › About (#73).
Run `make acknowledgements` after changing dependencies; `make check` fails until you
do. `make audit` (cargo-deny, `deny.toml`) fails on a licence GPLv3 can't
take in; the fonts' OFL and Ubuntu Font Licence and the root certificates'
CDLA are allowed only for the crates that carry them. What isn't a crate (fonts, icons, Ghostty's own parts) is listed by hand in
`src/acknowledgements.rs`.

**Still to do for a release (#7):** the list names each licence, but MIT, BSD and
others also ask for their full text and copyright line to ship with the app.
`licences/` has only Ghostty's, Hack's, Inter's and the GPLv3. `cargo about` can write the rest.

## Code suggestions (#35)

| Component | Use | Licence |
| --- | --- | --- |
| reqwest 0.12 | HTTP client | MIT OR Apache-2.0 |
| tokio 1 | Background async runtime and cancellation | MIT |
| rustls 0.23 | TLS for suggestion endpoints | Apache-2.0 OR ISC OR MIT |
| `llama-cpp-2` / `llama-cpp-sys-2` 0.1.161 (#18) | Rust bindings to llama.cpp, macOS only | MIT OR Apache-2.0 |
| llama.cpp and ggml (inside `llama-cpp-sys-2`) | Runs On this Mac's models on Metal, statically linked | MIT (© the ggml authors; `licences/LICENSE-LLAMA-CPP`) |
| `sha2` 0.11 (#19) | Checks downloaded models against their SHA-256 | MIT OR Apache-2.0 |

These versions were checked against local crate manifests on 2026-12-14;
the llama.cpp and sha2 rows on 2026-12-22.

### Models On this Mac downloads (#19)

They aren't shipped in the app: Settings › Code Suggestions downloads
one only when you click Download, from Hugging Face at a pinned revision,
and checks its SHA-256.

| Model | Repository | Licence |
| --- | --- | --- |
| Qwen2.5-Coder 0.5B (Q8_0) | `ggml-org/Qwen2.5-Coder-0.5B-Q8_0-GGUF` | Apache-2.0 |
| Qwen2.5-Coder 1.5B (Q8_0) | `ggml-org/Qwen2.5-Coder-1.5B-Q8_0-GGUF` | Apache-2.0 |
| Mellum 4B base (Q8_0) | `JetBrains/Mellum-4b-base-gguf` | Apache-2.0 |
