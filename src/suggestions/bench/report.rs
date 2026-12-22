//! The benchmark's results as markdown, for docs/suggestion-benchmark.md.

use super::corpus::Lang;

/// How one candidate did on one language.
#[derive(Clone, Copy, Debug, Default)]
pub struct Score {
    pub n: usize,
    pub exact: usize,
    /// Summed over the positions; divided by `n` when shown.
    pub similarity: f64,
    /// Answers with nothing to show.
    pub empty: usize,
}

/// Everything measured for one candidate.
#[derive(Debug, Default)]
pub struct Outcome {
    pub name: String,
    /// Why it wasn't run.
    pub skipped: Option<String>,
    /// Loading, then the first answer.
    pub cold_ms: Option<f64>,
    /// Each warm answer, request to reply.
    pub latency_ms: Vec<f64>,
    /// Each warm answer's first token.
    pub ttft_ms: Vec<f64>,
    pub tokens: usize,
    pub decode_s: f64,
    /// Memory the model added to the process.
    pub peak_mb: Option<f64>,
    /// CPU used while idle after unloading, in percent.
    pub idle_cpu: Option<f64>,
    /// From a newer request to the old one stopping.
    pub cancel_ms: Vec<f64>,
    pub langs: Vec<(Lang, Score)>,
    /// Requests that failed (not counted as answers).
    pub errors: usize,
    /// A few answers to read: the line so far, wanted, given.
    pub samples: Vec<(String, String, String)>,
}

/// The sample answers, for reading by hand.
pub fn samples(outcomes: &[Outcome]) -> String {
    let mut out = String::from("# Sample answers\n");
    for o in outcomes {
        out.push_str(&format!(
            "\n## {}\n\n| Line so far | Wanted | Given |\n|---|---|---|\n",
            o.name
        ));
        for (line, wanted, given) in &o.samples {
            let cell = |s: &str| format!("`{}`", s.replace('|', "\\|").replace('`', "'"));
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                cell(line),
                cell(wanted),
                cell(given)
            ));
        }
    }
    out
}

/// Nearest-rank percentile, `p` in 0..=1.
pub fn percentile(values: &[f64], p: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = ((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    Some(sorted[rank - 1])
}

pub fn median(values: &[f64]) -> Option<f64> {
    percentile(values, 0.5)
}

fn ms(v: Option<f64>) -> String {
    v.map_or("—".into(), |v| format!("{v:.0} ms"))
}

fn score(s: Score) -> String {
    if s.n == 0 {
        return "—".into();
    }
    let n = s.n as f64;
    format!(
        "{:.1}% · {:.2}",
        100.0 * s.exact as f64 / n,
        s.similarity / n
    )
}

/// The page: `intro`, then quality and speed tables.
pub fn render(outcomes: &[Outcome], intro: &str, langs: &[Lang]) -> String {
    let mut out = format!("# Suggestion benchmark (#21)\n\n{intro}\n\n");
    out.push_str(
        "## Quality\n\nExact match · edit similarity (1 is identical), per language. **No answer**: nothing shown, which costs less than a wrong suggestion.\n\n| Model |",
    );
    for lang in langs {
        out.push_str(&format!(" {} |", lang.name()));
    }
    out.push_str(" All | No answer | Failed |\n|---|");
    out.push_str(&"---|".repeat(langs.len() + 3));
    out.push('\n');
    for o in outcomes {
        if let Some(why) = &o.skipped {
            out.push_str(&format!("| {} | skipped: {why} |\n", o.name));
            continue;
        }
        out.push_str(&format!("| {} |", o.name));
        let mut all = Score::default();
        for lang in langs {
            let s = o
                .langs
                .iter()
                .find(|(l, _)| l == lang)
                .map(|(_, s)| *s)
                .unwrap_or_default();
            all.n += s.n;
            all.exact += s.exact;
            all.similarity += s.similarity;
            all.empty += s.empty;
            out.push_str(&format!(" {} |", score(s)));
        }
        let empty = if all.n == 0 {
            "—".into()
        } else {
            format!("{:.1}%", 100.0 * all.empty as f64 / all.n as f64)
        };
        out.push_str(&format!(" {} | {empty} | {} |\n", score(all), o.errors));
    }
    out.push_str(
        "\n## Speed and memory\n\n| Model | Cold start | First token | Tokens/s | Answer (median / p90) | Memory | Idle CPU after unload | Cancel |\n|---|---|---|---|---|---|---|---|\n",
    );
    for o in outcomes {
        if let Some(why) = &o.skipped {
            out.push_str(&format!("| {} | skipped: {why} |\n", o.name));
            continue;
        }
        let rate = (o.decode_s > 0.0).then(|| format!("{:.0}", o.tokens as f64 / o.decode_s));
        let answer = match (median(&o.latency_ms), percentile(&o.latency_ms, 0.9)) {
            (Some(m), Some(p)) => format!("{m:.0} / {p:.0} ms"),
            _ => "—".into(),
        };
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} |\n",
            o.name,
            ms(o.cold_ms),
            ms(median(&o.ttft_ms)),
            rate.unwrap_or("—".into()),
            answer,
            o.peak_mb.map_or("—".into(), |m| format!("{m:.0} MB")),
            o.idle_cpu.map_or("—".into(), |c| format!("{c:.1}%")),
            ms(median(&o.cancel_ms)),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::corpus::Lang;
    use super::*;

    fn outcome() -> Outcome {
        Outcome {
            name: "Qwen2.5-Coder 0.5B".into(),
            skipped: None,
            cold_ms: Some(812.0),
            latency_ms: vec![
                100.0, 50.0, 300.0, 200.0, 150.0, 120.0, 80.0, 90.0, 110.0, 400.0,
            ],
            ttft_ms: vec![20.0, 30.0, 40.0],
            tokens: 500,
            decode_s: 2.0,
            peak_mb: Some(612.4),
            idle_cpu: Some(0.0),
            cancel_ms: vec![4.0, 6.0, 5.0],
            langs: vec![
                (
                    Lang::Go,
                    Score {
                        n: 4,
                        exact: 1,
                        similarity: 2.0,
                        empty: 1,
                    },
                ),
                (
                    Lang::Rust,
                    Score {
                        n: 4,
                        exact: 2,
                        similarity: 3.0,
                        empty: 1,
                    },
                ),
            ],
            errors: 0,
            samples: Vec::new(),
        }
    }

    #[test]
    fn medians_and_p90() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[]), None);
        let ten: Vec<f64> = (1..=10).map(f64::from).collect();
        assert_eq!(percentile(&ten, 0.9), Some(9.0));
    }

    #[test]
    fn the_tables_show_quality_then_speed() {
        let skipped = Outcome {
            name: "Apple Intelligence".into(),
            skipped: Some("Run `fm license` in Terminal".into()),
            ..Outcome::default()
        };
        let text = render(
            &[outcome(), skipped],
            "Measured on a test.",
            &[Lang::Go, Lang::Rust],
        );
        assert!(text.contains("Measured on a test."));
        assert!(
            text.contains(
                "| Qwen2.5-Coder 0.5B | 25.0% · 0.50 | 50.0% · 0.75 | 37.5% · 0.62 | 25.0% | 0 |"
            ),
            "{text}"
        );
        assert!(text.contains("| Qwen2.5-Coder 0.5B | 812 ms | 30 ms | 250 | 110 / 300 ms | 612 MB | 0.0% | 5 ms |"), "{text}");
        assert!(
            text.contains("| Apple Intelligence | skipped: Run `fm license` in Terminal |"),
            "{text}"
        );
    }
}
