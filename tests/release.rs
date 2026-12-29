//! `make release` and the Homebrew files (#2), tried in throwaway
//! repositories whose "origin" is a folder: nothing leaves the machine.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn run(dir: &Path, program: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(dir)
        .envs(env.iter().copied());
    // Our own name, and none of the user's git settings or hooks.
    for (key, value) in [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_AUTHOR_NAME", "Test"),
        ("GIT_AUTHOR_EMAIL", "test@example.com"),
        ("GIT_COMMITTER_NAME", "Test"),
        ("GIT_COMMITTER_EMAIL", "test@example.com"),
    ] {
        command.env(key, value);
    }
    command.output().unwrap()
}

fn ok(dir: &Path, program: &str, args: &[&str]) -> String {
    let out = run(dir, program, args, &[]);
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// A repository like ours (its Cargo files and release script) with a
/// local "origin", on `master`.
fn project(name: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("acky-release-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (work, origin) = (base.join("work"), base.join("origin.git"));
    std::fs::create_dir_all(work.join("scripts")).unwrap();
    for file in ["Cargo.toml", "Cargo.lock", "scripts/release.sh"] {
        std::fs::copy(Path::new(ROOT).join(file), work.join(file)).unwrap();
    }
    ok(
        &base,
        "git",
        &["init", "-q", "--bare", "-b", "master", "origin.git"],
    );
    ok(&work, "git", &["init", "-q", "-b", "master"]);
    ok(&work, "git", &["add", "."]);
    ok(&work, "git", &["commit", "-qm", "Start"]);
    ok(
        &work,
        "git",
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    ok(&work, "git", &["push", "-q", "-u", "origin", "master"]);
    let version = ok(
        &work,
        "sh",
        &[
            "-c",
            "sed -n 's/^version = \"\\(.*\\)\"/\\1/p' Cargo.toml | head -1",
        ],
    );
    // Start every test from 0.4.2, whatever ours is.
    let toml = std::fs::read_to_string(work.join("Cargo.toml")).unwrap();
    let lock = std::fs::read_to_string(work.join("Cargo.lock")).unwrap();
    let old = format!("version = \"{}\"", version.trim());
    std::fs::write(
        work.join("Cargo.toml"),
        toml.replacen(&old, "version = \"0.4.2\"", 1),
    )
    .unwrap();
    let ours = format!("name = \"ackydevelop\"\n{old}");
    assert!(lock.contains(&ours));
    let lock = lock.replace(&ours, "name = \"ackydevelop\"\nversion = \"0.4.2\"");
    std::fs::write(work.join("Cargo.lock"), lock).unwrap();
    ok(&work, "git", &["commit", "-qam", "0.4.2"]);
    ok(&work, "git", &["push", "-q"]);
    (work, origin)
}

/// A stand-in for the GitHub CLI: `pr create` prints a URL; `pr merge`
/// merges the release branch into origin's master (fast-forward, as GitHub's
/// merge would leave the same files) and deletes it, unless REFUSE_MERGE.
const FAKE_GH: &str = r#"#!/usr/bin/env bash
set -euo pipefail
case "$1 $2" in
"pr create") echo "https://github.example/pull/1" ;;
"pr merge")
  [[ -z "${REFUSE_MERGE:-}" ]] || { echo "merging is blocked" >&2; exit 1; }
  branch="$(git rev-parse --abbrev-ref HEAD)"
  git push --quiet origin "$branch:master"
  git push --quiet origin --delete "$branch"
  ;;
*) echo "fake gh: $*" >&2; exit 1 ;;
esac
"#;

fn release_with(work: &Path, part: Option<&str>, refuse_merge: bool) -> Output {
    let gh = work.parent().unwrap().join("gh");
    if !gh.exists() {
        std::fs::write(&gh, FAKE_GH).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut env: Vec<(&str, &str)> = vec![("RELEASE_GH", gh.to_str().unwrap())];
    if let Some(p) = part {
        env.push(("PART", p));
    }
    if refuse_merge {
        env.push(("REFUSE_MERGE", "1"));
    }
    run(work, "bash", &["scripts/release.sh"], &env)
}

fn release(work: &Path, part: Option<&str>) -> Output {
    release_with(work, part, false)
}

fn version(work: &Path) -> (String, String) {
    let toml = std::fs::read_to_string(work.join("Cargo.toml")).unwrap();
    let lock = std::fs::read_to_string(work.join("Cargo.lock")).unwrap();
    let after = |text: &str, from: &str| {
        let rest = &text[text.find(from).unwrap()..];
        let line = rest.lines().find(|l| l.starts_with("version = ")).unwrap();
        line.trim_start_matches("version = ")
            .trim_matches('"')
            .to_owned()
    };
    (
        after(&toml, "[package]"),
        after(&lock, "name = \"ackydevelop\""),
    )
}

#[test]
fn a_release_goes_through_a_pull_request_then_tags() {
    let (work, origin) = project("bump");
    let out = release(&work, None);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(version(&work), ("0.4.3".into(), "0.4.3".into()));
    // Committed, tagged and pushed: origin has both.
    assert_eq!(ok(&work, "git", &["status", "--porcelain"]), "");
    let tags = ok(&origin, "git", &["tag"]);
    assert_eq!(tags.trim(), "v0.4.3");
    let tagged = ok(&origin, "git", &["show", "v0.4.3:Cargo.toml"]);
    assert!(tagged.contains("version = \"0.4.3\""));
    let pushed = ok(&origin, "git", &["log", "-1", "--format=%s", "master"]);
    assert_eq!(pushed.trim(), "Release v0.4.3");
    // The tag is on master as merged; the release branch is gone.
    let tagged_at = ok(&origin, "git", &["rev-list", "-n", "1", "v0.4.3"]);
    let master = ok(&origin, "git", &["rev-parse", "master"]);
    assert_eq!(tagged_at, master);
    assert_eq!(ok(&origin, "git", &["branch", "--list", "release/*"]), "");
    assert_eq!(
        ok(&work, "git", &["branch", "--show-current"]).trim(),
        "master"
    );

    let out = release(&work, Some("minor"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(version(&work).0, "0.5.0");
    let out = release(&work, Some("major"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(version(&work).0, "1.0.0");
    let out = release(&work, Some("huge"));
    assert!(!out.status.success());
}

#[test]
fn a_release_refuses_before_changing_anything() {
    let (work, origin) = project("refuse");
    let refused = |why: &str| {
        let out = release(&work, None);
        assert!(!out.status.success(), "{why}");
        let said = String::from_utf8_lossy(&out.stderr).to_lowercase();
        assert!(said.contains(why), "{why}: {said}");
        assert_eq!(version(&work).0, "0.4.2", "{why}: nothing changed");
        assert_eq!(ok(&origin, "git", &["tag"]), "", "{why}: nothing pushed");
    };
    // Uncommitted changes.
    std::fs::write(work.join("note.txt"), "wip").unwrap();
    refused("uncommitted");
    std::fs::remove_file(work.join("note.txt")).unwrap();
    // Another branch.
    ok(&work, "git", &["switch", "-q", "-c", "topic"]);
    refused("master");
    ok(&work, "git", &["switch", "-q", "master"]);
    // Behind origin.
    ok(
        &work,
        "git",
        &["commit", "-q", "--allow-empty", "-m", "ahead"],
    );
    ok(&work, "git", &["push", "-q"]);
    ok(&work, "git", &["reset", "-q", "--hard", "HEAD~1"]);
    refused("up to date");
    ok(&work, "git", &["pull", "-q"]);
    // The tag exists already.
    ok(&work, "git", &["tag", "v0.4.3"]);
    let out = release(&work, None);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("v0.4.3"));
    assert_eq!(version(&work).0, "0.4.2");
}

#[test]
fn an_unmerged_release_is_never_tagged() {
    let (work, origin) = project("unmerged");
    let out = release_with(&work, None, true);
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("Merge it on GitHub"), "{said}");
    assert_eq!(ok(&origin, "git", &["tag"]), "", "no tag without the merge");
    let master = ok(&origin, "git", &["log", "-1", "--format=%s", "master"]);
    assert_eq!(master.trim(), "0.4.2", "master untouched");
    assert_eq!(
        ok(&work, "git", &["branch", "--show-current"]).trim(),
        "master"
    );
    // Its branch is still there, so running it again says so.
    let out = release(&work, None);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("release/v0.4.3"));
}

#[test]
fn building_never_releases() {
    // Only `make release` may bump, tag or push.
    let makefile = std::fs::read_to_string(Path::new(ROOT).join("Makefile")).unwrap();
    let mut target = "";
    for line in makefile.lines() {
        if let Some((name, _)) = line.split_once(':')
            && !line.starts_with('\t')
            && !name.contains(' ')
            && !name.contains('=')
        {
            target = name;
        }
        let releases = line.contains("scripts/release.sh")
            || line.contains("git push")
            || line.contains("git tag");
        if line.starts_with('\t') && releases {
            assert_eq!(target, "release", "{line}");
        }
    }
}

const SUMS: &str = "\
1111111111111111111111111111111111111111111111111111111111111111  ackyDevelop-1.2.3-macos-arm64.zip
3333333333333333333333333333333333333333333333333333333333333333  ackyDevelop-1.2.3-linux-x86_64.tar.gz
4444444444444444444444444444444444444444444444444444444444444444  ackyDevelop-1.2.3-linux-aarch64.tar.gz
";

fn homebrew(kind: &str) -> String {
    homebrew_with(kind, &[])
}

fn homebrew_with(kind: &str, extra: &[&str]) -> String {
    let dir = std::env::temp_dir().join(format!(
        "acky-brew-{}-{kind}{}",
        std::process::id(),
        extra.join("-")
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SHA256SUMS"), SUMS).unwrap();
    let script = Path::new(ROOT).join("scripts/homebrew.sh");
    let sums = dir.join("SHA256SUMS");
    let mut args = vec![
        script.to_str().unwrap(),
        kind,
        "v1.2.3",
        sums.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    let text = ok(&dir, "bash", &args);
    let file = dir.join(format!("{kind}.rb"));
    std::fs::write(&file, &text).unwrap();
    ok(&dir, "ruby", &["-c", file.to_str().unwrap()]);
    text
}

#[test]
fn the_cask_installs_the_signed_app_on_apple_silicon_only() {
    let cask = homebrew("cask");
    let release = "https://github.com/ack3rs/ackyDevelop/releases/download/v#{version}";
    assert!(!cask.contains("intel"), "{cask}");
    for needed in [
        "cask \"ackydevelop\" do",
        "version \"1.2.3\"",
        &format!("sha256 \"{}\"", "1".repeat(64)),
        &format!("url \"{release}/ackyDevelop-#{{version}}-macos-arm64.zip\""),
        // No Intel Macs: the AI features won't run there.
        "depends_on arch: :arm64",
        "app \"ackyDevelop.app\"",
        "~/Library/Application Support/ackyDevelop",
    ] {
        assert!(cask.contains(needed), "{needed}\n{cask}");
    }
}

#[test]
fn an_unsigned_cask_lets_the_app_open() {
    // Signed: Gatekeeper is happy, so the quarantine flag stays.
    assert!(!homebrew("cask").contains("quarantine"));
    let cask = homebrew_with("cask", &["unsigned"]);
    for needed in [
        // Declarative steps: Homebrew deprecated Ruby postflight blocks.
        "postflight_steps do",
        "run \"/usr/bin/xattr\", args: [\"-dr\", \"com.apple.quarantine\", \"{{appdir}}/ackyDevelop.app\"]",
        "caveats",
        "app \"ackyDevelop.app\"",
    ] {
        assert!(cask.contains(needed), "{needed}\n{cask}");
    }
}

#[test]
fn the_formula_installs_linux_builds_with_their_licences() {
    let formula = homebrew("formula");
    let release = "https://github.com/ack3rs/ackyDevelop/releases/download/v1.2.3";
    for needed in [
        "class Ackydevelop < Formula",
        "license \"GPL-3.0-only\"",
        "depends_on :linux",
        &format!("url \"{release}/ackyDevelop-1.2.3-linux-x86_64.tar.gz\""),
        &format!("url \"{release}/ackyDevelop-1.2.3-linux-aarch64.tar.gz\""),
        &format!("sha256 \"{}\"", "3".repeat(64)),
        &format!("sha256 \"{}\"", "4".repeat(64)),
        "bin.install \"ackydevelop\"",
        "licences",
    ] {
        assert!(formula.contains(needed), "{needed}\n{formula}");
    }
}

#[test]
fn a_missing_package_stops_the_homebrew_files() {
    let dir = std::env::temp_dir().join(format!("acky-brew-{}-missing", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sums = dir.join("SHA256SUMS");
    std::fs::write(&sums, SUMS.lines().take(1).collect::<Vec<_>>().join("\n")).unwrap();
    let script = Path::new(ROOT).join("scripts/homebrew.sh");
    let args = [
        script.to_str().unwrap(),
        "formula",
        "v1.2.3",
        sums.to_str().unwrap(),
    ];
    let out = run(&dir, "bash", &args, &[]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("linux-x86_64"));
}
