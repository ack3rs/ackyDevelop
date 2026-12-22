//! How close an answer is to the rest of the line.

/// The answer is the rest of the line (trailing space aside).
pub fn exact(answer: &str, expected: &str) -> bool {
    !expected.is_empty() && answer.trim_end() == expected.trim_end()
}

/// 1 − (Levenshtein distance ÷ the longer length), in characters.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let longer = a.len().max(b.len());
    if longer == 0 {
        return 1.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(ca != cb))
                .min(row[j] + 1)
                .min(above + 1);
            diagonal = above;
        }
    }
    1.0 - row[b.len()] as f64 / longer as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_ignores_only_trailing_space() {
        assert!(exact("total += n", "total += n"));
        assert!(exact("total += n  ", "total += n"));
        assert!(!exact(" total += n", "total += n"));
        assert!(!exact("total", "total += n"));
        assert!(!exact("", "x"));
    }

    #[test]
    fn similarity_is_one_minus_the_edits_over_the_longer() {
        assert_eq!(similarity("abc", "abc"), 1.0);
        assert_eq!(similarity("", ""), 1.0);
        assert_eq!(similarity("", "abcd"), 0.0);
        assert_eq!(similarity("abcd", "abce"), 0.75);
        assert_eq!(similarity("ab", "abcd"), 0.5);
        // Characters, not bytes.
        assert_eq!(similarity("né", "ne"), 0.5);
    }
}
