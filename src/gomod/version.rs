//! Go module versions, ordered as Go orders them: semantic versions, where
//! a prerelease (and so a pseudo-version) comes before its release and
//! `+incompatible` doesn't count.

use std::cmp::Ordering;

/// How big a jump is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bump {
    Patch,
    Minor,
    Major,
}

/// The numbers and prerelease of a version; None if it isn't one.
fn parts(v: &str) -> Option<([u64; 3], Option<&str>)> {
    let v = v.strip_prefix('v')?;
    let v = v.split('+').next()?;
    let (core, pre) = match v.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (v, None),
    };
    let mut nums = [0; 3];
    let mut count = 0;
    for (i, part) in core.split('.').enumerate() {
        if i >= 3 || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        nums[i] = part.parse().ok()?;
        count += 1;
    }
    (count > 0).then_some((nums, pre))
}

/// Prereleases, identifier by identifier: numbers before words, numbers
/// by value, words by text, and a shorter list first.
fn compare_pre(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.split('.'), b.split('.'));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let num = |s: &str| {
                    s.bytes()
                        .all(|c| c.is_ascii_digit())
                        .then(|| s.parse::<u128>().ok())
                        .flatten()
                };
                let order = match (num(x), num(y)) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

/// Order two versions; anything that isn't a version comes first.
pub fn compare(a: &str, b: &str) -> Ordering {
    match (parts(a), parts(b)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some((x, xp)), Some((y, yp))) => x.cmp(&y).then_with(|| match (xp, yp) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(p), Some(q)) => compare_pre(p, q),
        }),
    }
}

/// `candidate` is a later version than `current`.
pub fn newer(current: &str, candidate: &str) -> bool {
    compare(candidate, current) == Ordering::Greater
}

pub fn bump(old: &str, new: &str) -> Bump {
    match (parts(old), parts(new)) {
        (Some((a, _)), Some((b, _))) if a[0] == b[0] && a[1] == b[1] => Bump::Patch,
        (Some((a, _)), Some((b, _))) if a[0] == b[0] => Bump::Minor,
        _ => Bump::Major,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_numbers_not_text() {
        assert_eq!(compare("v1.10.0", "v1.9.9"), Ordering::Greater);
        assert_eq!(compare("v0.31.0", "v0.14.0"), Ordering::Greater);
        assert_eq!(compare("v1.2.3", "v1.2.3"), Ordering::Equal);
    }

    #[test]
    fn prereleases_and_pseudo_versions_come_first() {
        assert_eq!(compare("v1.0.0", "v1.0.0-rc.1"), Ordering::Greater);
        assert_eq!(compare("v1.0.0-rc.10", "v1.0.0-rc.9"), Ordering::Greater);
        assert_eq!(compare("v1.0.0-rc.1", "v1.0.0-beta"), Ordering::Greater);
        assert_eq!(
            compare(
                "v0.0.0-20240101000000-abcdef123456",
                "v0.0.0-20230101000000-abcdef123456"
            ),
            Ordering::Greater
        );
        assert_eq!(
            compare("v1.2.3", "v1.2.3-0.20240101000000-abcdef123456"),
            Ordering::Greater
        );
        assert_eq!(
            compare("v1.2.4-0.20240101000000-abcdef123456", "v1.2.3"),
            Ordering::Greater
        );
    }

    #[test]
    fn incompatible_and_invalid() {
        assert_eq!(compare("v2.0.0+incompatible", "v2.0.0"), Ordering::Equal);
        assert_eq!(
            compare("v2.1.0+incompatible", "v2.0.0+incompatible"),
            Ordering::Greater
        );
        assert_eq!(compare("garbage", "v0.0.1"), Ordering::Less);
        assert_eq!(compare("v1.2", "v1.1.9"), Ordering::Greater);
    }

    #[test]
    fn newer_never_goes_back() {
        assert!(newer("v1.1.0", "v1.2.0"));
        assert!(!newer("v1.2.0", "v1.1.0"));
        assert!(!newer("v1.2.0", "v1.2.0"));
    }

    #[test]
    fn bump_sizes() {
        assert_eq!(bump("v0.14.0", "v0.31.0"), Bump::Minor);
        assert_eq!(bump("v5.5.5", "v5.5.6"), Bump::Patch);
        assert_eq!(bump("v1.9.0", "v2.0.0+incompatible"), Bump::Major);
        assert_eq!(bump("v5.0.12", "v5.2.3"), Bump::Minor);
    }
}
