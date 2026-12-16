//! Makefiles as first-class citizens (#24): find the project's root
//! Makefile, list its targets without running Make, and start a new one.

use std::path::{Path, PathBuf};

use crate::highlight::Lang;

/// Names GNU Make looks for, in its order.
const NAMES: [&str; 3] = ["GNUmakefile", "makefile", "Makefile"];

/// The project's root Makefile, if there is one.
pub fn find(root: &Path) -> Option<PathBuf> {
    // Compare real names: on a case-insensitive disk `root/makefile`
    // "exists" when the file is `Makefile`.
    let names: Vec<String> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    NAMES
        .iter()
        .find(|n| names.iter().any(|m| m == *n))
        .map(|n| root.join(n))
}

/// Whether `path` is a Makefile (they need real tabs).
pub fn is_makefile(path: &Path) -> bool {
    Lang::from_path(path) == Lang::Make
}

/// A target you can run, with its `## description` if it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    pub help: Option<String>,
    /// Marked `# ackyDevelop: param` (#56): picking it leaves the command at
    /// the prompt, to add arguments before pressing Enter.
    pub edit: bool,
}

/// Whether a line is the `# ackyDevelop: param` comment (#56). Make ignores
/// it; spacing and capitals don't matter.
fn is_param_marker(line: &str) -> bool {
    line.strip_prefix('#')
        .and_then(|c| c.split_once(':'))
        .is_some_and(|(who, what)| {
            who.trim().eq_ignore_ascii_case("ackydevelop")
                && what.trim().eq_ignore_ascii_case("param")
        })
}

/// A rule line's targets you can run, and what follows its colon. None for
/// assignments, directives and anything else.
fn rule(code: &str) -> Option<(Vec<&str>, &str)> {
    let colon = code.find(':')?;
    let rest = &code[colon + 1..];
    // `a := b`, `a ::= b`, `a :::= b` assign; `a::` is a double-colon rule.
    if rest.trim_start_matches(':').starts_with('=') {
        return None;
    }
    let names = &code[..colon];
    // Assignments like `X = a:b`, and conditionals/directives.
    if names.contains('=') || names.trim_start().starts_with(['$', '-']) {
        return None;
    }
    let first = names.split_whitespace().next().unwrap_or_default();
    if matches!(
        first,
        "ifeq"
            | "ifneq"
            | "ifdef"
            | "ifndef"
            | "else"
            | "endif"
            | "include"
            | "export"
            | "define"
            | "endef"
            | "override"
            | "vpath"
    ) {
        return None;
    }
    let names = names
        .split_whitespace()
        .filter(|n| !n.starts_with('.') && !n.contains('%') && !n.contains('$'))
        .collect();
    Some((names, rest))
}

/// Each rule's targets, and its first and last lines (0-based).
pub fn rules(text: &str) -> Vec<(Vec<&str>, usize, usize)> {
    let mut out: Vec<(Vec<&str>, usize, usize)> = Vec::new();
    let mut in_rule = false;
    let mut continued = false;
    for (i, line) in text.lines().enumerate() {
        let was_continued = std::mem::replace(&mut continued, line.ends_with('\\'));
        if was_continued || line.starts_with('\t') {
            if in_rule && let Some((.., end)) = out.last_mut() {
                *end = i;
            }
            continue;
        }
        let code = line.split('#').next().unwrap_or_default();
        if let Some((names, _)) = rule(code) {
            in_rule = true;
            out.push((names, i, i));
        } else if !code.trim().is_empty() {
            in_rule = false;
        }
    }
    out
}

/// The commands of one recipe line, which share a shell.
type RecipeLine = Vec<String>;

/// Every target's recipe, as the shell commands in each line: lines joined
/// at backslashes and split at `;`, `&&`, `||` and `|`.
fn recipes(text: &str) -> Vec<(&str, Vec<RecipeLine>)> {
    let mut out: Vec<(&str, Vec<RecipeLine>)> = Vec::new();
    // The rule being read, as indexes into `out`.
    let mut current: Vec<usize> = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let mut recipe = String::new();
        if let Some(l) = line.strip_prefix('\t') {
            recipe.push_str(l);
        } else {
            let code = line.split('#').next().unwrap_or_default();
            if let Some((names, rest)) = rule(code) {
                current.clear();
                for name in names {
                    let i = out.iter().position(|(n, _)| *n == name);
                    current.push(i.unwrap_or(out.len()));
                    if i.is_none() {
                        out.push((name, Vec::new()));
                    }
                }
                // `target: deps ; command`
                if let Some((_, command)) = rest.split_once(';') {
                    recipe.push_str(command);
                }
            }
        }
        let mut more = line.ends_with('\\');
        while more {
            let next = lines.next().unwrap_or_default();
            if !recipe.is_empty() {
                recipe.truncate(recipe.trim_end_matches('\\').len());
                recipe.push(' ');
                recipe.push_str(next.trim_start());
            }
            more = next.ends_with('\\');
        }
        let recipe = recipe.split(" #").next().unwrap_or_default();
        // `@`, `-` and `+` are Make's, not the command's.
        let recipe = recipe.trim().trim_start_matches(['@', '-', '+']);
        let commands: RecipeLine = recipe
            .split([';', '|', '&'])
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty())
            .collect();
        if !commands.is_empty() {
            for &i in &current {
                out[i].1.push(commands.clone());
            }
        }
    }
    out
}

/// A command's words as they're written, quotes and all.
fn words(command: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut quote) = (None, None);
    for (i, c) in command.char_indices() {
        if quote.is_none() && c.is_whitespace() {
            out.extend(start.take().map(|s| &command[s..i]));
            continue;
        }
        start.get_or_insert(i);
        match quote {
            Some(q) if q == c => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            _ => {}
        }
    }
    out.extend(start.map(|s| &command[s..]));
    out
}

/// The word that runs Delve as a server (`dlv … --headless`), with the word
/// before it, if this command does.
fn delve_word(command: &str) -> Option<(Option<&str>, &str)> {
    let words: Vec<&str> = command
        .split_whitespace()
        .map(|w| w.trim_matches(['"', '\'']))
        .collect();
    let i = words
        .iter()
        .position(|w| matches!(*w, "$(DLV)" | "${DLV}") || w.rsplit('/').next() == Some("dlv"))?;
    let headless = words
        .iter()
        .any(|w| *w == "--headless" || *w == "--headless=true");
    (headless && !matches!(words[0], "echo" | "printf"))
        .then(|| (i.checked_sub(1).map(|p| words[p]), words[i]))
}

/// What a variable is set to in the Makefile, if it is.
fn variable<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let line = line.trim_start();
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        let line = line.strip_prefix("override ").unwrap_or(line).trim_start();
        let rest = line.strip_prefix(name)?.trim_start();
        let value = rest.trim_start_matches(['?', ':', '+', '!']);
        value.strip_prefix('=').map(str::trim)
    })
}

/// Whether `target` runs the installed `dlv`, rather than one the project
/// brings along (`go tool dlv`, `DLV := bin/dlv`).
pub fn needs_delve(text: &str, target: &str) -> bool {
    recipes(text)
        .iter()
        .filter(|(name, _)| *name == target)
        .flat_map(|(_, lines)| lines.iter().flatten())
        .filter_map(|c| delve_word(c))
        .any(|(before, word)| {
            !matches!(before, Some("tool" | "run"))
                && (word == "dlv"
                    || word.starts_with('$') && variable(text, "DLV").is_none_or(|v| v == "dlv"))
        })
}

/// The targets that run the program under Delve for the Debug window (#60),
/// whatever they're called.
pub fn debug_targets(text: &str) -> Vec<&str> {
    recipes(text)
        .into_iter()
        .filter(|(_, lines)| lines.iter().flatten().any(|c| delve_word(c).is_some()))
        .map(|(name, _)| name)
        .collect()
}

/// The target 🐞 runs: `debug`, else the first that runs Delve.
pub fn debug_target(text: &str) -> Option<String> {
    let targets = debug_targets(text);
    let named = targets.iter().find(|t| **t == "debug");
    named.or(targets.first()).map(|t| (*t).to_owned())
}

/// A `go run` in a recipe, taken apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GoRun {
    /// What the command needs in front: `cd api && PORT=80 `.
    before: String,
    pub package: String,
    args: String,
    /// Build flags, as Delve takes them.
    flags: String,
}

/// Build flags whose value is the next word.
const VALUED: [&str; 17] = [
    "-C",
    "-asmflags",
    "-buildmode",
    "-compiler",
    "-covermode",
    "-coverpkg",
    "-exec",
    "-gcflags",
    "-installsuffix",
    "-ldflags",
    "-mod",
    "-modfile",
    "-overlay",
    "-p",
    "-pgo",
    "-pkgdir",
    "-tags",
];

/// How the Makefile runs the program: the `run` target's `go run` (or
/// `gow run`), else the first one there is.
pub fn go_run(text: &str) -> Option<GoRun> {
    let recipes = recipes(text);
    let of = |lines: &Vec<RecipeLine>| lines.iter().find_map(go_run_line);
    recipes
        .iter()
        .find(|(name, _)| *name == "run")
        .and_then(|(_, lines)| of(lines))
        .or_else(|| recipes.iter().find_map(|(_, lines)| of(lines)))
}

fn go_run_line(commands: &RecipeLine) -> Option<GoRun> {
    let mut before = String::new();
    for command in commands {
        let words = words(command);
        let Some(run) = go_run_words(&words) else {
            // Where the next command runs, and with what.
            if matches!(words.first(), Some(&("cd" | "export" | "." | "source"))) {
                before.push_str(command);
                before.push_str(" && ");
            }
            continue;
        };
        return Some(GoRun {
            before: before + &run.before,
            ..run
        });
    }
    None
}

fn go_run_words(words: &[&str]) -> Option<GoRun> {
    // Variables for this command: `PORT=80 go run .`
    let set = words
        .iter()
        .take_while(|w| w.find('=').is_some_and(|i| i > 0) && !w.starts_with(['-', '$']))
        .count();
    let (vars, rest) = words.split_at(set);
    let go = rest.first()?;
    if !matches!(*go, "$(GO)" | "${GO}" | "$(GOW)" | "${GOW}")
        && !matches!(go.rsplit('/').next(), Some("go" | "gow"))
    {
        return None;
    }
    // gow has flags of its own before `run`.
    let mut rest = rest[1..]
        .iter()
        .skip_while(|w| w.starts_with('-'))
        .copied()
        .take_while(|w| !w.trim_start_matches(['1', '2']).starts_with(['>', '<']))
        .peekable();
    if rest.next() != Some("run") {
        return None;
    }
    let mut flags = Vec::new();
    while let Some(flag) = rest.next_if(|w| w.starts_with('-')) {
        flags.push(flag);
        if VALUED.contains(&flag.replacen("--", "-", 1).as_str()) {
            flags.extend(rest.next());
        }
    }
    let mut package = vec![rest.next()?];
    if package[0].ends_with(".go") {
        while let Some(file) = rest.next_if(|w| w.ends_with(".go")) {
            package.push(file);
        }
    }
    let mut before = vars.join(" ");
    if !before.is_empty() {
        before.push(' ');
    }
    Some(GoRun {
        before,
        package: package.join(" "),
        args: rest.collect::<Vec<_>>().join(" "),
        // They go inside double quotes; Delve reads single ones.
        flags: flags.join(" ").replace('"', "'"),
    })
}

/// A target to add to the end of a Makefile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Addition {
    pub name: String,
    /// Everything to append, blank line included.
    pub text: String,
}

impl Addition {
    fn new(makefile: &str, name: String, lines: String) -> Self {
        let gap = match makefile {
            "" => "",
            m if m.ends_with("\n\n") => "",
            m if m.ends_with('\n') => "\n",
            _ => "\n\n",
        };
        Self {
            name,
            text: format!("{gap}{lines}"),
        }
    }
}

/// The target that runs the program under Delve for the Debug window (#60).
/// The package, arguments and flags come from the Makefile's `go run`; with
/// none, it's `package`. Variables that exist already are left alone.
pub fn debug_addition(makefile: &str, package: &str, app: &str) -> Addition {
    let run = go_run(makefile).unwrap_or_else(|| GoRun {
        package: package.to_owned(),
        ..Default::default()
    });
    let taken = targets(makefile);
    let name = (0..)
        .map(|n| match n {
            0 => "debug".to_owned(),
            1 => "debug-app".to_owned(),
            n => format!("debug-app-{n}"),
        })
        .find(|n| !taken.iter().any(|t| t.name == *n))
        .expect("endless names");
    let app: String = app
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let mut out = format!("# Debugging: `make {name}` in ackyDevelop opens the Debug window.\n");
    // A name for each run: a session that's ending deletes its build, which
    // mustn't be the next one's (#54).
    let bin = format!("$(or $(TMPDIR),/tmp)/{app}-debug-$$$$");
    for (var, value) in [
        ("DEBUG_PKG", run.package.as_str()),
        ("DEBUG_ARGS", &run.args),
        ("DEBUG_FLAGS", &run.flags),
        ("DEBUG_BIN", &bin),
        ("DLV", "dlv"),
        ("DLV_LISTEN", "127.0.0.1:0"),
    ] {
        if variable(makefile, var).is_none() {
            let value = value.replace('#', "\\#");
            out.push_str(format!("{var:<11} ?= {value}").trim_end());
            out.push('\n');
        }
    }
    let before = &run.before;
    out.push_str(&format!(
        "\n.PHONY: {name}\n{name}: ## Run under the debugger\n\t{before}$(DLV) debug $(DEBUG_PKG) \
         --headless --listen=$(DLV_LISTEN) --output=\"$(DEBUG_BIN)\" \
         --build-flags=\"$(DEBUG_FLAGS)\" -- $(DEBUG_ARGS)\n"
    ));
    Addition::new(makefile, name, out)
}

/// A `run` target, from the Makefile's `go run` under another name or else
/// for `package`.
pub fn run_addition(makefile: &str, package: &str) -> Addition {
    let run = go_run(makefile).unwrap_or_else(|| GoRun {
        package: package.to_owned(),
        ..Default::default()
    });
    let words = [run.flags, run.package, run.args];
    let words: Vec<_> = words.iter().filter(|w| !w.is_empty()).cloned().collect();
    let lines = format!(
        ".PHONY: run\nrun: ## Run the program\n\t{}go run {}\n",
        run.before,
        words.join(" ")
    );
    Addition::new(makefile, "run".to_owned(), lines)
}

/// Whether the folder is a Go project.
pub fn is_go(root: &Path) -> bool {
    root.join("go.mod").is_file() || root.join("go.work").is_file() || has_main(root)
}

/// A folder's Go files make a program: `package main` with a `main`.
fn has_main(dir: &Path) -> bool {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files.map(|e| e.path()).any(|p| {
        p.extension().is_some_and(|x| x == "go")
            && !p.to_string_lossy().ends_with("_test.go")
            && std::fs::read_to_string(&p).is_ok_and(|t| {
                let line = |start: &str| t.lines().any(|l| l.starts_with(start));
                line("package main") && line("func main()") && !line("//go:build ignore")
            })
    })
}

/// How deep to look for main packages.
const MAIN_DEPTH: usize = 5;

/// The module's main packages, as `go run` takes them (`.`, `./cmd/api`).
pub fn main_packages(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, name: &str, depth: usize, out: &mut Vec<String>) {
        if has_main(dir) {
            out.push(name.to_owned());
        }
        if depth == 0 {
            return;
        }
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let folder = e.file_name().to_string_lossy().into_owned();
            let skip = folder.starts_with(['.', '_'])
                || matches!(folder.as_str(), "vendor" | "testdata" | "node_modules");
            // Not through links: they can go round in circles.
            if !skip
                && e.file_type().is_ok_and(|t| t.is_dir())
                && !e.path().join("go.mod").is_file()
            {
                walk(&e.path(), &format!("{name}/{folder}"), depth - 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, ".", MAIN_DEPTH, &mut out);
    out.sort();
    out
}

/// Targets in the order they appear: explicit rules only. Special targets
/// (`.PHONY`), pattern rules (`%.o`), variable assignments and recipe lines
/// are skipped; a target listed twice appears once.
pub fn targets(text: &str) -> Vec<Target> {
    let mut out: Vec<Target> = Vec::new();
    let mut continued = false;
    let mut marker_above = false;
    for line in text.lines() {
        let edit = std::mem::replace(&mut marker_above, is_param_marker(line));
        // Backslash-continued lines belong to the line before.
        let was_continued = continued;
        continued = line.ends_with('\\');
        if was_continued || line.starts_with('\t') {
            continue;
        }
        let (code, comment) = match line.find('#') {
            Some(i) => (&line[..i], Some(&line[i..])),
            None => (line, None),
        };
        let Some((names, _)) = rule(code) else {
            continue;
        };
        let help = comment
            .and_then(|c| c.strip_prefix("##"))
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty());
        for name in names {
            match out.iter_mut().find(|t| t.name == name) {
                Some(t) => {
                    t.edit |= edit;
                    if t.help.is_none() {
                        t.help.clone_from(&help);
                    }
                }
                None => out.push(Target {
                    name: name.to_owned(),
                    help: help.clone(),
                    edit,
                }),
            }
        }
    }
    out
}

/// A starter Makefile: Go targets for a Go module, else a single target.
pub fn template(root: &Path) -> String {
    if root.join("go.mod").is_file() {
        let mains = main_packages(root);
        go_template(root, mains.first().map_or(".", |m| m))
    } else {
        ".PHONY: all\n\nall: ## Default target\n\t@echo \"Ready\"\n".to_owned()
    }
}

/// The starter Makefile for a Go project that runs `package`.
pub fn go_template(root: &Path, package: &str) -> String {
    let mut text = format!(
        concat!(
            ".PHONY: build run test vet tidy\n",
            "\n",
            "build: ## Build every package\n",
            "\tgo build ./...\n",
            "\n",
            "run: ## Run the main package\n",
            "\tgo run {}\n",
            "\n",
            "test: ## Run the tests\n",
            "\tgo test ./...\n",
            "\n",
            "vet: ## Report suspicious code\n",
            "\tgo vet ./...\n",
            "\n",
            "tidy: ## Tidy go.mod and go.sum\n",
            "\tgo mod tidy\n",
        ),
        package
    );
    text.push_str(&debug_addition(&text, package, &app_name(root)).text);
    text
}

/// What to call the program: the project folder's name.
pub fn app_name(root: &Path) -> String {
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned());
    name.unwrap_or_else(|| "app".to_owned())
}

/// The command for `target`, as run or typed into the terminal.
pub fn command(target: &str) -> String {
    format!("make {target}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<String> {
        targets(text).into_iter().map(|t| t.name).collect()
    }

    #[test]
    fn lists_explicit_targets_in_order() {
        let text = "\
.PHONY: build test
GO ?= go
VERSION := $(shell git describe)
LDFLAGS = -X main.version=$(VERSION)

build: deps ## Build the app
\t$(GO) build ./...

test lint: build
\t$(GO) test ./...

deps::
\tgo mod download

%.o: %.c
\tcc -c $<

ifeq ($(OS),Windows_NT)
win: ; echo windows
endif
";
        assert_eq!(names(text), ["build", "test", "lint", "deps", "win"]);
        assert_eq!(
            targets(text)[0].help.as_deref(),
            Some("Build the app"),
            "## comments describe targets"
        );
    }

    #[test]
    fn skips_recipes_continuations_and_assignments() {
        let text = "\
all: one \\
  two: three
\techo a: b
X := a:b
Y = c:d
export PATH := $(PWD)/bin:$(PATH)
$(OBJ): x
";
        assert_eq!(names(text), ["all"]);
    }

    #[test]
    fn a_target_listed_twice_appears_once_with_its_help() {
        let text = "build:\nbuild: ## Build it\n\tgo build\n";
        assert_eq!(
            targets(text),
            [Target {
                name: "build".into(),
                help: Some("Build it".into()),
                edit: false,
            }]
        );
    }

    #[test]
    fn a_comment_directly_above_marks_targets_to_edit_first() {
        let text = "\
# ackyDevelop: param
commit: ## Commit everything
\tgit commit -am \"$(M)\"

#ackydevelop:param
tag push: commit
\tgit push

# ackyDevelop: param

gap:
# ackyDevelop: params
other:
\t# ackyDevelop: param
recipe:
# ackyDevelop: param
X := 1
after:
later:
# ackyDevelop: param
later:
";
        let marked: Vec<_> = targets(text)
            .into_iter()
            .filter(|t| t.edit)
            .map(|t| t.name)
            .collect();
        assert_eq!(marked, ["commit", "tag", "push", "later"]);
        assert_eq!(targets(text)[0].help.as_deref(), Some("Commit everything"));
    }

    #[test]
    fn debug_targets_run_delve_headless_under_any_name() {
        let text = "\
run:
\tgo run .
delve:
\tdlv debug . # not --headless
help:
\t@echo \"dlv debug --headless\" ## shown, not run
debug-test: build
\t@$(DLV) test ./x \\
\t\t--headless --listen=127.0.0.1:0
debug: ; ${DLV} debug --headless .
attach:
\tcd api && /usr/local/bin/dlv attach --headless $(PID)
";
        assert_eq!(debug_targets(text), ["debug-test", "debug", "attach"]);
        assert_eq!(debug_target(text).as_deref(), Some("debug"), "by name");
        let only = "run:\n\tgo run .\ndbg:\n\tdlv debug --headless\n";
        assert_eq!(debug_target(only).as_deref(), Some("dbg"), "else the first");
        assert_eq!(debug_target("debug:\n\techo hi\n"), None);
    }

    fn go_run_of(recipe: &str) -> Option<[String; 4]> {
        let g = go_run(&format!("x:\n\techo hi\nrun:\n{recipe}\n"))?;
        Some([g.before, g.package, g.args, g.flags])
    }

    #[test]
    fn reads_the_package_arguments_and_flags_from_a_go_run_recipe() {
        let is = |recipe: &str, want: [&str; 4]| {
            assert_eq!(go_run_of(recipe).expect(recipe), want, "{recipe}");
        };
        is("\tgo run .", ["", ".", "", ""]);
        is(
            "\t@go run ./cmd/api --port 8080 -v # serve",
            ["", "./cmd/api", "--port 8080 -v", ""],
        );
        is(
            "\tgow -c run -race -tags integration ./cmd/api $(ARGS)",
            ["", "./cmd/api", "$(ARGS)", "-race -tags integration"],
        );
        // Delve wants single quotes inside its build flags.
        is(
            "\t$(GO) run -ldflags \"-X main.v=1\" . \\\n\t\t--name 'a b' > log.txt",
            ["", ".", "--name 'a b'", "-ldflags '-X main.v=1'"],
        );
        // What the command needs around it comes along.
        is(
            "\tcd api && LOG=debug PORT=1 go run main.go util.go -x",
            ["cd api && LOG=debug PORT=1 ", "main.go util.go", "-x", ""],
        );
        assert_eq!(go_run_of("\tgo build . && ./app"), None);
        assert_eq!(go_run_of("\techo go run ."), None);
        // The `run` target first, whatever the order.
        let text = "seed:\n\tgo run ./cmd/seed\nrun:\n\tgo run ./cmd/api\n";
        assert_eq!(go_run(text).unwrap().package, "./cmd/api");
        let text = "seed:\n\tgo run ./cmd/seed\n";
        assert_eq!(go_run(text).unwrap().package, "./cmd/seed");
    }

    const DEBUG_LINES: &str = "\
# Debugging: `make debug` in ackyDevelop opens the Debug window.
DEBUG_PKG   ?= .
DEBUG_ARGS  ?=
DEBUG_FLAGS ?=
DEBUG_BIN   ?= $(or $(TMPDIR),/tmp)/my-app-debug-$$$$
DLV         ?= dlv
DLV_LISTEN  ?= 127.0.0.1:0

.PHONY: debug
debug: ## Run under the debugger
\t$(DLV) debug $(DEBUG_PKG) --headless --listen=$(DLV_LISTEN) --output=\"$(DEBUG_BIN)\" --build-flags=\"$(DEBUG_FLAGS)\" -- $(DEBUG_ARGS)
";

    #[test]
    fn the_debug_target_is_added_after_whats_there() {
        let add = debug_addition("build:\n\tgo build", ".", "my app");
        assert_eq!(add.name, "debug");
        assert_eq!(add.text, format!("\n\n{DEBUG_LINES}"));
        assert_eq!(debug_addition("", ".", "my app").text, DEBUG_LINES);
        let whole = format!("build:\n\tgo build{}", add.text);
        assert_eq!(debug_target(&whole).as_deref(), Some("debug"));
    }

    #[test]
    fn the_debug_target_follows_the_run_recipe_and_keeps_to_whats_defined() {
        let text = "\
DLV := ./tools/dlv
export DEBUG_ARGS = --mine
run:
\tPORT=1 go run -race ./cmd/api --port 80
debug:
\tgo test -v ./...
";
        let add = debug_addition(text, "./ignored", "app");
        assert_eq!(add.name, "debug-app", "`debug` is taken");
        let has = |line: &str| add.text.lines().any(|l| l == line);
        assert!(has("DEBUG_PKG   ?= ./cmd/api"), "{}", add.text);
        assert!(has("DEBUG_FLAGS ?= -race"), "{}", add.text);
        assert!(!add.text.contains("DLV         ?="), "{}", add.text);
        assert!(!add.text.contains("DEBUG_ARGS  ?="), "{}", add.text);
        assert!(has(".PHONY: debug-app"), "{}", add.text);
        assert!(has("debug-app: ## Run under the debugger"), "{}", add.text);
        assert!(add.text.contains("`make debug-app`"), "{}", add.text);
        assert!(
            add.text.contains("\n\tPORT=1 $(DLV) debug "),
            "{}",
            add.text
        );
        let twice = format!("{text}debug-app:\n\techo\n");
        assert_eq!(debug_addition(&twice, ".", "app").name, "debug-app-2");
    }

    #[test]
    fn finds_main_packages_outside_vendor_tests_and_other_modules() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let put = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let main = "package main\n\nfunc main() {}\n";
        assert!(!is_go(root));
        put("go.mod", "module x\n");
        assert!(is_go(root));
        put("lib.go", "package x\n");
        put("cmd/api/main.go", main);
        put("cmd/seed/seed.go", main);
        put("cmd/seed/more.go", "package main\n");
        put("cmd/half/half.go", "package main\n\nfunc helper() {}\n");
        put("cmd/gen/gen.go", &format!("//go:build ignore\n\n{main}"));
        put("cmd/t/main_test.go", main);
        put("vendor/v/main.go", main);
        put("testdata/t/main.go", main);
        put(".hidden/main.go", main);
        put("tools/go.mod", "module tools\n");
        put("tools/main.go", main);
        assert_eq!(main_packages(root), ["./cmd/api", "./cmd/seed"]);
        put("main.go", main);
        assert_eq!(main_packages(root), [".", "./cmd/api", "./cmd/seed"]);
    }

    #[test]
    fn knows_when_a_target_needs_delve_installed() {
        let needs = |text: &str| needs_delve(text, "debug");
        assert!(needs("debug:\n\tdlv debug --headless\n"));
        assert!(needs("debug:\n\t$(DLV) debug --headless\n"));
        assert!(needs("DLV ?= dlv\ndebug:\n\t$(DLV) debug --headless\n"));
        assert!(!needs(
            "DLV := bin/dlv\ndebug:\n\t$(DLV) debug --headless\n"
        ));
        assert!(!needs("debug:\n\t./bin/dlv debug --headless\n"));
        assert!(!needs("debug:\n\tgo tool dlv debug --headless\n"));
        assert!(!needs("debug:\n\techo hi\n"));
    }

    #[test]
    fn finds_root_makefiles_and_knows_their_names() {
        let dir = std::env::temp_dir().join(format!("acky-make-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(find(&dir), None);
        std::fs::write(dir.join("Makefile"), "all:\n").unwrap();
        assert_eq!(find(&dir), Some(dir.join("Makefile")));
        assert!(is_makefile(Path::new("/x/Makefile")));
        assert!(is_makefile(Path::new("/x/rules.mk")));
        assert!(is_makefile(Path::new("/x/RULES.MK")));
        assert!(!is_makefile(Path::new("/x/main.go")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_template_suits_go_modules_and_uses_tabs() {
        let dir = std::env::temp_dir().join(format!("acky-make-tpl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(names(&template(&dir)), ["all"]);
        std::fs::write(dir.join("go.mod"), "module x\n").unwrap();
        let go = template(&dir);
        assert_eq!(names(&go), ["build", "run", "test", "vet", "tidy", "debug"]);
        assert!(go.contains("\n\tgo build"), "recipes must start with a tab");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
