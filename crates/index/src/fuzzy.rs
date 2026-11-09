//! Typo tolerance (REQ-SRCH-4) and the quick-switch matcher (REQ-SRCH-10).

/// How many typos a term of this length may have.
pub(crate) fn max_edits(term: &str) -> u8 {
    match term.chars().count() {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// Edit distance with adjacent transpositions, or `None` when it exceeds `max`.
pub(crate) fn bounded_distance(a: &[char], b: &[char], max: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max {
        return None;
    }
    let n = b.len();
    let mut prev2: Vec<usize> = vec![0; n + 1];
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut cur: Vec<usize> = vec![0; n + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        let mut row_min = cur[0];
        for j in 1..=n {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(prev2[j - 2] + 1);
            }
            cur[j] = v;
            row_min = row_min.min(v);
        }
        if row_min > max {
            return None;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    let d = prev[n];
    (d <= max).then_some(d)
}

fn is_boundary(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(c) => !c.is_alphanumeric(),
    }
}

/// Score `pattern` as a subsequence of `text` (both already folded). Higher is better; `None` when
/// the pattern is not a subsequence. Consecutive characters, word starts and a prefix score extra.
pub(crate) fn subsequence_score(pattern: &str, text: &str) -> Option<u32> {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    if p.is_empty() {
        return Some(0);
    }
    if p.len() > t.len() {
        return None;
    }
    if pattern == text {
        return Some(1000);
    }
    // Dynamic programming over (pattern index, text index) for the best-scoring alignment.
    let neg = i64::MIN / 4;
    let n = t.len();
    let mut best_end: Vec<i64> = vec![neg; n];
    for (j, &tc) in t.iter().enumerate() {
        if tc == p[0] {
            let mut s = 10;
            if j == 0 {
                s += 30;
            } else if is_boundary(Some(t[j - 1])) {
                s += 20;
            }
            s -= (j as i64).min(20);
            best_end[j] = s;
        }
    }
    for pc in p.iter().skip(1) {
        let mut next: Vec<i64> = vec![neg; n];
        let mut running_best = neg;
        for j in 1..n {
            // Best earlier state with a gap: candidates ending before j-1.
            if j >= 2 && best_end[j - 2] > neg {
                running_best = running_best.max(best_end[j - 2]);
            }
            if t[j] != *pc {
                continue;
            }
            let mut cand = neg;
            if best_end[j - 1] > neg {
                cand = best_end[j - 1] + 15;
            }
            if running_best > neg {
                let mut gap = 10 - 3;
                if is_boundary(Some(t[j - 1])) {
                    gap += 12;
                }
                cand = cand.max(running_best + gap);
            }
            if cand > neg {
                next[j] = cand;
            }
        }
        best_end = next;
    }
    let best = best_end.into_iter().max().filter(|&s| s > neg / 2)?;
    let mut score = best.max(1) as u32;
    if t.starts_with(&p) {
        score += 100;
    }
    Some(score.min(900))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn allowances_follow_length() {
        assert_eq!(max_edits("abc"), 0);
        assert_eq!(max_edits("abcd"), 1);
        assert_eq!(max_edits("abcdefgh"), 2);
    }

    #[test]
    fn distances_count_edits_and_transpositions() {
        assert_eq!(bounded_distance(&c("quantum"), &c("qantum"), 1), Some(1));
        assert_eq!(bounded_distance(&c("quantum"), &c("quantun"), 1), Some(1));
        assert_eq!(bounded_distance(&c("abcd"), &c("abdc"), 1), Some(1));
        assert_eq!(bounded_distance(&c("abcdef"), &c("uvwxyz"), 2), None);
        assert_eq!(bounded_distance(&c("same"), &c("same"), 0), Some(0));
    }

    #[test]
    fn subsequences_prefer_prefixes_and_word_starts() {
        let prefix = subsequence_score("proj", "project plan").expect("match");
        let scattered = subsequence_score("proj", "p r o j").expect("match");
        assert!(prefix > scattered);
        assert!(subsequence_score("zzq", "readme").is_none());
        assert!(subsequence_score("rdm", "readme").is_some());
        assert_eq!(subsequence_score("qm", "qm"), Some(1000));
    }
}
