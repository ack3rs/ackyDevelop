//! The completion benchmark (#21): `make bench-completion`. Test-only, so
//! none of it ships in the app.

mod corpus;
mod report;
mod run;
mod score;

use std::path::Path;

/// The candidates, smallest first: On this Mac's models, then Apple's.
const LOCAL: [&str; 3] = ["qwen2.5-coder-0.5b", "qwen2.5-coder-1.5b", "mellum-4b"];
/// Positions per language; `BENCH_QUICK=1` asks 20.
const POSITIONS: usize = 200;
const SEED: u64 = 21;

fn sh(command: &str, args: &[&str]) -> String {
    std::process::Command::new(command)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// What it ran on, and how to read the tables.
fn intro(n: usize) -> String {
    let memory = sh("sysctl", &["-n", "hw.memsize"])
        .parse::<u64>()
        .unwrap_or(0)
        >> 30;
    format!(
        "Measured on a {} ({}, {memory} GB), macOS {}, {}, at commit {}.\n\n\
         {n} positions per language, part-way through a line inside a function, \
         from public repos at pinned commits: spf13/cobra (Go), BurntSushi/ripgrep \
         (Rust) and colinhacks/zod (TypeScript). The answer wanted is the rest of \
         the line. Each request is built as the editor builds it. Repeat with \
         `make bench-completion`.\n\n\
         - **Cold start**: loading the model, then the first answer.\n\
         - **First token**: the median time to a warm answer's first token.\n\
         - **Answer**: request to reply, warm, as you'd wait for it after the pause.\n\
         - **Memory**: what the model added to the process at its peak.\n\
         - **Cancel**: from a newer request to the one in progress stopping.\n\
         - Apple Intelligence runs in a macOS service, so its memory and tokens \
         aren't counted here.\n\
         - Only the caret's line is scored: answers can go on for several \
         lines (#24), which counts in Answer time.\n\
         - These repos may be in the models' training data, so all scores may be \
         flattered; compare them with each other.",
        sh("sysctl", &["-n", "hw.model"]),
        sh("sysctl", &["-n", "machdep.cpu.brand_string"]),
        sh("sw_vers", &["-productVersion"]),
        sh("date", &["+%Y-%m-%d"]),
        sh("git", &["rev-parse", "--short", "HEAD"]),
    )
}

/// `make bench-completion`: every candidate on the same positions, written
/// to docs/suggestion-benchmark.md (quick runs to target/).
#[test]
#[ignore]
fn bench_completion() {
    let quick = std::env::var_os("BENCH_QUICK").is_some();
    let n = if quick { 20 } else { POSITIONS };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repos = corpus::fetch(&root.join("target/bench-corpus")).expect("the pinned repos");
    let positions: Vec<corpus::Position> = repos
        .iter()
        .flat_map(|(lang, dir)| corpus::positions(*lang, dir, SEED, n))
        .collect();
    let langs = run::langs(&positions);
    let metal = positions.first().and_then(run::warm_up);
    let mut outcomes = Vec::new();
    for id in LOCAL {
        eprintln!("bench: {id}, {} positions", positions.len());
        outcomes.push(run::local(id, &positions));
    }
    eprintln!("bench: Apple Intelligence");
    outcomes.push(run::apple(&positions));
    let mut intro = intro(n);
    if let Some(ms) = metal {
        intro.push_str(&format!(
            "\n- Before these, a first load set up Metal: {ms:.0} ms with the smallest \
             model, paid once after the app starts. Cold starts below exclude it, \
             and had the model file in macOS's file cache: the first load after a \
             restart also reads it from disk (seconds for the larger models)."
        ));
    }
    let text = report::render(&outcomes, &intro, &langs);
    let _ = std::fs::write(
        root.join("target/suggestion-benchmark-samples.md"),
        report::samples(&outcomes),
    );
    let out = if quick {
        root.join("target/suggestion-benchmark-quick.md")
    } else {
        root.join("docs/suggestion-benchmark.md")
    };
    std::fs::write(&out, &text).expect("written");
    eprintln!("bench: wrote {}\n\n{text}", out.display());
}
