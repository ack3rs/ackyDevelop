//! Our shell integration for zsh, bash and fish (#38).
//!
//! Small scripts (`assets/shell/`) that have an interactive shell report its
//! folder (OSC 7) and mark its prompts and commands (OSC 133), and keep
//! `sudo` programs working with our terminal type. The user's own start-up
//! files run as they would anyway. Other shells start unchanged, and their
//! folder is read from the process.

use std::path::{Path, PathBuf};

use portable_pty::CommandBuilder;

/// Each script, and where it goes in the folder the shells read.
const SCRIPTS: [(&str, &str); 3] = [
    (
        "zsh/.zshenv",
        include_str!("../../assets/shell/zsh/.zshenv"),
    ),
    (
        "bash/ackydevelop.bash",
        include_str!("../../assets/shell/bash/ackydevelop.bash"),
    ),
    (
        "fish/vendor_conf.d/ackydevelop.fish",
        include_str!("../../assets/shell/fish/vendor_conf.d/ackydevelop.fish"),
    ),
];

/// Have `shell` load its script, if it's one we know.
pub fn integrate(cmd: &mut CommandBuilder, shell: &str) {
    let name = Path::new(shell).file_name().and_then(|n| n.to_str());
    if !matches!(name, Some("zsh" | "bash" | "fish")) {
        return;
    }
    // Without the scripts the shell still works, unintegrated.
    let Some(dir) = folder() else { return };
    if write(&dir).is_err() {
        return;
    }
    match name {
        Some("zsh") => {
            if let Some(own) = cmd.get_env("ZDOTDIR").map(ToOwned::to_owned) {
                cmd.env("ACKY_ZDOTDIR", own);
            }
            cmd.env("ZDOTDIR", dir.join("zsh"));
        }
        Some("bash") => {
            let script = dir.join("bash/ackydevelop.bash").display().to_string();
            if script.contains('\'') {
                return;
            }
            // The script looks for exactly this text.
            let mut run = format!(". '{script}'");
            if let Some(own) = cmd.get_env("PROMPT_COMMAND").and_then(|c| c.to_str()) {
                run = format!("{run}\n{own}");
            }
            cmd.env("PROMPT_COMMAND", run);
        }
        _ => {
            let own = cmd.get_env("XDG_DATA_DIRS").and_then(|d| d.to_str());
            let own = own.map(str::to_owned);
            if let Some(own) = &own {
                cmd.env("ACKY_XDG_DATA_DIRS", own);
            }
            // What fish uses when it isn't set.
            let rest = own.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
            cmd.env("XDG_DATA_DIRS", format!("{}:{rest}", dir.display()));
        }
    }
}

fn folder() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("acky-test-shell-{}", std::process::id())));
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(if cfg!(target_os = "macos") {
        home.join("Library/Caches/ackyDevelop/shell")
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".cache"))
            .join("ackydevelop/shell")
    })
}

/// Put the scripts in `dir`, unless they're there already.
fn write(dir: &Path) -> std::io::Result<()> {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    for (name, text) in SCRIPTS {
        let file = dir.join(name);
        if std::fs::read_to_string(&file).is_ok_and(|now| now == text) {
            continue;
        }
        std::fs::create_dir_all(file.parent().unwrap_or(dir))?;
        crate::project_dir::write_atomic(&file, text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::session::{Session, Spawn, path_from_osc7, tests::spec};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    fn fish() -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        let mut files = std::env::split_paths(&path).map(|d| d.join("fish"));
        files.find(|f| f.is_file())
    }

    struct Shell {
        session: Session,
        home: tempfile::TempDir,
    }

    impl Shell {
        /// A shell at its first prompt, with `files` in its home.
        fn new(shell: &Path, files: &[(&str, &str)]) -> Self {
            let home = tempfile::tempdir().unwrap();
            for (name, text) in files {
                let file = home.path().join(name);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            // Stands in for the real one.
            let sudo = home.path().join("bin/sudo");
            fs::create_dir(home.path().join("bin")).unwrap();
            let says = "case $1 in TERMINFO=/*) echo kept-$2;; *) echo plain$1;; esac";
            fs::write(&sudo, format!("#!/bin/sh\n{says}\n")).unwrap();
            let runs = std::os::unix::fs::PermissionsExt::from_mode(0o755);
            fs::set_permissions(&sudo, runs).unwrap();
            let at = home.path().to_str().unwrap().to_owned();
            let session = Session::spawn(
                &Spawn {
                    shell: shell.to_str().unwrap().into(),
                    integration: true,
                    env: vec![
                        ("HOME".into(), at.clone()),
                        ("XDG_CONFIG_HOME".into(), format!("{at}/.config")),
                        // One of the user's own, as ACKY_SITE might be (#54).
                        ("ACKY_USERS_OWN".into(), "theirs".into()),
                    ],
                    cols: 100,
                    rows: 20,
                    ..spec(None)
                },
                || {},
            )
            .unwrap();
            let mut s = Self { session, home };
            s.until("a marked prompt", |s| s.at_prompt());
            s
        }

        fn at_prompt(&mut self) -> bool {
            self.session.term.is_cursor_at_prompt().unwrap()
        }

        fn shows(&mut self, text: &str) -> bool {
            self.session.screen_lines().iter().any(|l| l == text)
        }

        fn reported(&mut self) -> Option<PathBuf> {
            self.session.term.pwd().ok().and_then(path_from_osc7)
        }

        fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
            let start = Instant::now();
            while !done(self) {
                let lines = self.session.screen_lines();
                assert!(
                    start.elapsed() < Duration::from_secs(15),
                    "{what}: {lines:?}"
                );
                self.session.pump();
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Type a command and wait for `text` on a line of its own.
        fn run(&mut self, command: &str, text: &str) {
            // zsh throws away what arrives just before it reads its line.
            std::thread::sleep(Duration::from_millis(200));
            self.session.write(format!("{command}\r").as_bytes());
            self.until(text, |s| s.shows(text) && s.at_prompt());
        }
    }

    /// What every integrated shell does.
    fn behaves(mut s: Shell) {
        // An awkward name, reported whole.
        let dir = s.home.path().join("né w 100%;日本");
        fs::create_dir(&dir).unwrap();
        s.run(&format!("cd '{}'; echo here", dir.display()), "here");
        let dir = dir.canonicalize().unwrap();
        s.until("its folder", |s| {
            s.reported().and_then(|p| p.canonicalize().ok()) == Some(dir.clone())
        });
        // The user's files ran, and nothing of ours is passed on: neither the
        // names we set aside the user's values in, nor anything pointing at
        // our scripts (ZDOTDIR, PROMPT_COMMAND, XDG_DATA_DIRS). Only ours:
        // the user's own environment is theirs (#54). (Counted, not shown: a
        // failure prints the screen.)
        s.run("echo rc-$MINE", "rc-yes");
        let scripts = super::folder().unwrap();
        let ours = scripts.file_name().unwrap().to_str().unwrap();
        let leaks = format!("^ACKY_ZDOTDIR=|^ACKY_XDG_DATA_DIRS=|{ours}");
        s.run(&format!("env | grep -cE '{leaks}'"), "0");
        // The user's own ACKY_ variables reach the shell as they were.
        s.run("echo own-$ACKY_USERS_OWN", "own-theirs");
        // Programs run with sudo know the terminal; its options are left alone.
        s.run("sudo vim", "kept-vim");
        s.run("sudo -v", "plain-v");
        // A running command isn't a prompt, however much it prints.
        std::thread::sleep(Duration::from_millis(200));
        s.session.write(b"echo start; cat\r");
        s.until("cat", |s| s.shows("start"));
        assert!(!s.at_prompt(), "{:?}", s.session.screen_lines());
        s.session.write(b"\x04");
        s.until("the prompt again", |s| s.at_prompt());
        // Nor does resizing lose anything.
        s.run("echo kept", "kept");
        for cols in [60, 100] {
            s.session.resize(cols, 20, 8, 16);
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(300) {
                s.session.pump();
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(s.shows("kept"));
        let lines = s.session.screen_lines();
        let last = lines.iter().rev().find(|l| !l.is_empty()).unwrap();
        assert_eq!(last, "mine>", "{lines:?}");
    }

    #[test]
    fn zsh_reports_its_folder_and_prompts() {
        let zsh = Path::new("/bin/zsh");
        if !zsh.is_file() {
            return;
        }
        behaves(Shell::new(
            zsh,
            &[
                (".zshenv", "MINE=y\n"),
                (
                    ".zshrc",
                    "PATH=$HOME/bin:$PATH\nMINE=${MINE}es\nPS1='mine> '\nprecmd() { true }\n",
                ),
            ],
        ));
    }

    #[test]
    fn zsh_keeps_the_users_own_folder_of_files() {
        let zsh = Path::new("/bin/zsh");
        if !zsh.is_file() {
            return;
        }
        // Set in ~/.zshenv, as people do.
        let mut s = Shell::new(
            zsh,
            &[
                (".zshenv", "export ZDOTDIR=$HOME/z\n"),
                ("z/.zshrc", "MINE=moved\nPS1='mine> '\n"),
            ],
        );
        s.run("echo rc-$MINE-${ZDOTDIR:t}", "rc-moved-z");
    }

    #[test]
    fn bash_reports_its_folder_and_prompts() {
        let bash = Path::new("/bin/bash");
        if !bash.is_file() {
            return;
        }
        let profile = "PATH=$HOME/bin:$PATH\nMINE=yes\nPS1='mine> '\nPROMPT_COMMAND=\"true; $PROMPT_COMMAND\"\n";
        behaves(Shell::new(bash, &[(".bash_profile", profile)]));
        // Still a login shell, and the last command's status is untouched.
        let mut s = Shell::new(bash, &[(".bash_profile", "PS1='mine> '\n")]);
        s.run("shopt -q login_shell && echo login", "login");
        s.run("(exit 7)", "mine>");
        s.run("echo code-$?", "code-7");
    }

    #[test]
    fn fish_reports_its_folder_and_prompts() {
        // Not on every machine.
        let Some(fish) = fish() else {
            eprintln!("fish isn't installed: its script wasn't tested");
            return;
        };
        let config = "set -gx PATH $HOME/bin $PATH\nset -g MINE yes\nfunction fish_prompt\n    echo -n 'mine> '\nend\n";
        behaves(Shell::new(&fish, &[(".config/fish/config.fish", config)]));
    }
}
