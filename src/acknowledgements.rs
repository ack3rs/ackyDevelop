//! The open-source projects built into the app, for Settings › About (#73).
//!
//! `assets/acknowledgements.txt` lists the crates, from Cargo's own records:
//! `make acknowledgements` writes it, and a test fails when it's out of date.

const CRATES: &str = include_str!("../assets/acknowledgements.txt");

/// What's built in but isn't a crate of its own.
const OTHERS: &[[&str; 3]] = &[
    [
        "Ghostty (libghostty-vt)",
        "MIT",
        "https://github.com/ghostty-org/ghostty",
    ],
    // These four are inside libghostty-vt, where Cargo can't see them.
    [
        "simdutf",
        "Apache-2.0 OR MIT",
        "https://github.com/simdutf/simdutf",
    ],
    [
        "Highway",
        "Apache-2.0 OR BSD-3-Clause",
        "https://github.com/google/highway",
    ],
    [
        "Wuffs",
        "Apache-2.0 OR MIT",
        "https://github.com/google/wuffs",
    ],
    [
        "uucode",
        "MIT AND Unicode-3.0",
        "https://github.com/jacobsandlund/uucode",
    ],
    ["Zig runtime", "MIT", "https://github.com/ziglang/zig"],
    [
        "Kitty's shell integration",
        "GPL-3.0-or-later",
        "https://github.com/kovidgoyal/kitty",
    ],
    [
        "Hack font",
        "MIT AND Bitstream-Vera",
        "https://github.com/source-foundry/Hack",
    ],
    ["Inter font", "OFL-1.1", "https://github.com/rsms/inter"],
    [
        "Phosphor icons",
        "MIT",
        "https://github.com/phosphor-icons/core",
    ],
    [
        "Noto Emoji font",
        "OFL-1.1",
        "https://github.com/googlefonts/noto-emoji",
    ],
    [
        "emoji-icon-font",
        "MIT",
        "https://github.com/jslegers/emoji-icon-font",
    ],
    [
        "Ubuntu font",
        "Ubuntu-font-1.0",
        "https://design.ubuntu.com/font",
    ],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Project {
    pub name: &'static str,
    pub licence: &'static str,
    pub link: &'static str,
}

/// Everything, the parts that aren't crates first.
pub fn all() -> Vec<Project> {
    let others = OTHERS.iter().copied();
    let crates = CRATES.lines().filter_map(|line| {
        let mut parts = line.split('|');
        Some([parts.next()?, parts.next()?, parts.next()?])
    });
    others
        .chain(crates)
        .map(|[name, licence, link]| Project {
            name,
            licence,
            link,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// The crates built into the app on every system we ship, from Cargo.
    fn from_cargo() -> String {
        let mut cargo = Command::new(env!("CARGO"));
        cargo.current_dir(env!("CARGO_MANIFEST_DIR"));
        cargo.args(["tree", "--locked", "--edges", "normal", "--prefix", "none"]);
        // CI sets CARGO_TERM_COLOR=always, which colours the "(*)" marker.
        cargo.args(["--color", "never"]);
        cargo.args(["--format", "{p}|{l}|{r}"]);
        // What we ship: Apple silicon Macs (no Intel), Linux on both chips.
        for target in [
            "aarch64-apple-darwin",
            "aarch64-unknown-linux-gnu",
            "x86_64-unknown-linux-gnu",
        ] {
            cargo.args(["--target", target]);
        }
        let out = cargo.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).unwrap();
        let lines = text.lines().map(|l| l.trim_end_matches(" (*)"));
        let ours = concat!(env!("CARGO_PKG_NAME"), " v");
        let mut lines: Vec<String> = lines
            .filter(|l| !l.is_empty() && !l.starts_with(ours))
            .map(|l| {
                let (package, rest) = l.split_once('|').unwrap();
                // "name v1.2.3 (proc-macro)"
                let mut words = package.split(' ');
                let name = words.next().unwrap();
                let version = words.next().unwrap().trim_start_matches('v');
                let rest = rest.replace("|http://", "|https://");
                format!("{name} {version}|{rest}\n")
            })
            .collect();
        lines.sort();
        lines.dedup();
        lines.concat()
    }

    #[test]
    fn the_list_is_what_cargo_builds_in() {
        let now = from_cargo();
        if std::env::var_os("WRITE_ACKNOWLEDGEMENTS").is_some() {
            let to = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/acknowledgements.txt");
            return std::fs::write(to, now).unwrap();
        }
        let new: Vec<&str> = now.lines().filter(|l| !CRATES.contains(l)).collect();
        let gone: Vec<&str> = CRATES.lines().filter(|l| !now.contains(l)).collect();
        assert!(
            new.is_empty() && gone.is_empty(),
            "The dependencies changed: run `make acknowledgements`.\nNew: {new:#?}\nGone: {gone:#?}"
        );
    }

    #[test]
    fn each_has_a_name_a_licence_and_a_link() {
        let all = all();
        assert_eq!(all.len(), OTHERS.len() + CRATES.lines().count());
        for p in &all {
            assert!(!p.name.is_empty() && !p.licence.is_empty(), "{p:?}");
            assert!(p.link.starts_with("https://"), "{p:?}");
        }
        for name in ["Ghostty (libghostty-vt)", "Hack font"] {
            assert!(all.iter().any(|p| p.name == name), "{name}");
        }
        assert!(all.iter().any(|p| p.name.starts_with("egui 0.")));
    }
}
