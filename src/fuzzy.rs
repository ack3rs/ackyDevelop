//! Fuzzy matching for the command palette (#9): the query's letters must
//! appear in order (any case); matches at word starts and in runs score
//! higher, so "svall" finds "Save All" and "tgterm" finds "Toggle
//! Terminal".

/// A match: its score (higher is better) and the matched char positions,
/// for highlighting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    pub positions: Vec<usize>,
}

fn is_boundary(prev: Option<char>, c: char) -> bool {
    match prev {
        None => true,
        Some(p) => !p.is_alphanumeric() || (p.is_lowercase() && c.is_uppercase()),
    }
}

/// Score `text` against `query`; None when the letters don't all appear in
/// order. Spaces in the query are ignored. An empty query matches with 0.
pub fn score(query: &str, text: &str) -> Option<Match> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if q.is_empty() {
        return Some(Match {
            score: 0,
            positions: Vec::new(),
        });
    }
    let t: Vec<char> = text.chars().collect();
    let lower: Vec<char> = t
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    // Quick reject: every letter must appear in order.
    let mut it = lower.iter();
    if !q.iter().all(|c| it.any(|t| t == c)) {
        return None;
    }
    // Best score for q[..=i] ending at t[j], by dynamic programming, so a
    // later word start can beat an earlier mid-word letter. Linear per
    // letter: gaps of 3+ cost the same, so a running maximum covers them.
    let n = t.len();
    let neg = i32::MIN / 2;
    let mut best = vec![vec![neg; n]; q.len()];
    let mut from = vec![vec![usize::MAX; n]; q.len()];
    for (i, qc) in q.iter().enumerate() {
        // Running (score, index) maximum of best[i-1][..=j-4].
        let mut far: (i32, usize) = (neg, usize::MAX);
        for j in 0..n {
            if i > 0 && j >= 4 && best[i - 1][j - 4] > far.0 {
                far = (best[i - 1][j - 4], j - 4);
            }
            if lower[j] != *qc {
                continue;
            }
            let boundary = is_boundary(j.checked_sub(1).map(|k| t[k]), t[j]);
            let mut letter = 1 + if boundary { 8 } else { 0 };
            if j == 0 {
                letter += 4;
            }
            if i == 0 {
                // Letters skipped before the first match cost a little.
                best[i][j] = letter - (j as i32).min(10);
                continue;
            }
            let prev = &best[i - 1];
            // Consecutive letters score; gaps cost a little (at most 3).
            let mut top = (neg, usize::MAX);
            let mut consider = |k: usize, link: i32| {
                if prev[k] != neg && prev[k] + link > top.0 {
                    top = (prev[k] + link, k);
                }
            };
            if far.1 != usize::MAX {
                consider(far.1, -3);
            }
            for (back, link) in [(3, -2), (2, -1), (1, 6)] {
                if j >= back {
                    consider(j - back, link);
                }
            }
            if top.1 != usize::MAX {
                best[i][j] = top.0 + letter;
                from[i][j] = top.1;
            }
        }
    }
    let last = q.len() - 1;
    let (end, &top) = best[last]
        .iter()
        .enumerate()
        .filter(|(_, s)| **s != neg)
        .max_by_key(|(j, s)| (**s, std::cmp::Reverse(*j)))?;
    let mut positions = vec![end];
    let mut j = end;
    for i in (1..=last).rev() {
        j = from[i][j];
        positions.push(j);
    }
    positions.reverse();
    // Shorter texts win ties: "Save" over "Save All" for "save".
    Some(Match {
        score: top * 4 - (n as i32).min(80) / 8,
        positions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank<'a>(query: &str, items: &[&'a str]) -> Vec<&'a str> {
        let mut scored: Vec<(i32, &str)> = items
            .iter()
            .filter_map(|t| score(query, t).map(|m| (m.score, *t)))
            .collect();
        scored.sort_by_key(|s| std::cmp::Reverse(s.0));
        scored.into_iter().map(|(_, t)| t).collect()
    }

    #[test]
    fn letters_in_order_at_word_starts_win() {
        let items = [
            "Save",
            "Save As…",
            "Save All",
            "Select All",
            "Toggle Terminal",
            "Terminal",
            "New Terminal",
        ];
        assert_eq!(rank("svall", &items)[0], "Save All");
        assert_eq!(rank("save", &items)[0], "Save");
        assert_eq!(rank("tgterm", &items), ["Toggle Terminal"]);
        assert_eq!(rank("term", &items)[0], "Terminal");
        assert!(score("xyz", "Save").is_none());
        assert!(score("lla", "Save All").is_none(), "order matters");
    }

    #[test]
    fn positions_point_at_the_matched_letters() {
        let m = score("svall", "Save All").unwrap();
        assert_eq!(m.positions, [0, 2, 5, 6, 7]);
        let m = score("gf", "Go to File…").unwrap();
        assert_eq!(m.positions, [0, 6], "word start, not the 'f' mid-word");
        assert_eq!(score("", "x").unwrap().positions, Vec::<usize>::new());
    }

    #[test]
    fn thousands_of_paths_score_quickly() {
        let paths: Vec<String> = (0..5000)
            .map(|i| format!("internal/service{i}/handlers/http_server_{i}.go"))
            .collect();
        let start = std::time::Instant::now();
        let hits = paths
            .iter()
            .filter(|p| score("svchttpsrv", p).is_some())
            .count();
        assert_eq!(hits, 5000);
        // Generous for a debug build running beside the whole suite;
        // typically ~80 ms alone.
        assert!(start.elapsed().as_millis() < 1000, "{:?}", start.elapsed());
    }

    #[test]
    fn camel_case_and_paths_have_word_starts() {
        let m = score("hp", "handleProperties").unwrap();
        assert_eq!(m.positions, [0, 6]);
        let files = ["internal/http/server.go", "main.go", "web/static/app.js"];
        assert_eq!(rank("server", &files)[0], "internal/http/server.go");
        assert_eq!(rank("ihs", &files)[0], "internal/http/server.go");
    }
}
