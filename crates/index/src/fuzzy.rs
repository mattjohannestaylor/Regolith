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

/// The ASCII fast path of [`subsequence_score`]. Both inputs are already trimmed; folding ASCII is
/// just lowercasing, so the quick switcher can score every candidate without allocating a folded
/// `String` and a `Vec<char>` per name (the 50k-name benchmark's hot path).
pub(crate) fn subsequence_score_ascii(pattern: &str, text: &str) -> Option<u32> {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    if p.is_empty() {
        return Some(0);
    }
    if p.len() > t.len() {
        return None;
    }
    if p.eq_ignore_ascii_case(t) {
        return Some(1000);
    }
    // Most candidates are not subsequences at all. One greedy pass over the text settles that far
    // cheaper than the `p.len()` dynamic-programming rows a failing name would otherwise walk.
    let mut want = 0;
    for &tc in t {
        if tc.eq_ignore_ascii_case(&p[want]) {
            want += 1;
            if want == p.len() {
                break;
            }
        }
    }
    if want < p.len() {
        return None;
    }
    let neg = i32::MIN / 4;
    let n = t.len();
    // Names are short: two stack buffers keep the 50k-candidate walk free of heap traffic, and the
    // heap path stays for pathological lengths.
    const STACK: usize = 96;
    let mut best_stack = [neg; STACK];
    let mut next_stack = [neg; STACK];
    let mut best_heap: Vec<i32> = Vec::new();
    let mut next_heap: Vec<i32> = Vec::new();
    let (mut best, mut next): (&mut [i32], &mut [i32]) = if n <= STACK {
        (&mut best_stack[..n], &mut next_stack[..n])
    } else {
        best_heap.resize(n, neg);
        next_heap.resize(n, neg);
        (best_heap.as_mut_slice(), next_heap.as_mut_slice())
    };
    for (j, &tc) in t.iter().enumerate() {
        if tc.eq_ignore_ascii_case(&p[0]) {
            let mut s = 10;
            if j == 0 {
                s += 30;
            } else if !t[j - 1].is_ascii_alphanumeric() {
                s += 20;
            }
            s -= (j as i32).min(20);
            best[j] = s;
        }
    }
    if best.iter().all(|&s| s <= neg) {
        return None;
    }
    for &pc in &p[1..] {
        next.fill(neg);
        let mut running = neg;
        let mut any = false;
        for j in 1..n {
            if j >= 2 && best[j - 2] > neg {
                running = running.max(best[j - 2]);
            }
            if !t[j].eq_ignore_ascii_case(&pc) {
                continue;
            }
            let mut cand = neg;
            if best[j - 1] > neg {
                cand = best[j - 1] + 15;
            }
            if running > neg {
                let mut gap = 7;
                if !t[j - 1].is_ascii_alphanumeric() {
                    gap += 12;
                }
                cand = cand.max(running + gap);
            }
            if cand > neg {
                next[j] = cand;
                any = true;
            }
        }
        if !any {
            return None;
        }
        std::mem::swap(&mut best, &mut next);
    }
    let best = best.iter().copied().max().filter(|&s| s > neg / 2)?;
    let mut score = best.max(1) as u32;
    if t[..p.len()].eq_ignore_ascii_case(p) {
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

    #[test]
    fn the_ascii_fast_path_scores_like_the_folded_path() {
        for (pattern, text) in [
            ("", ""),
            ("note 4123 topic5", "note 4123 topic5"),
            ("note", "note 4123 topic5"),
            ("n4t", "note 4123 topic5"),
            ("proj", "project plan"),
            ("proj", "p r o j"),
            ("zzq", "readme"),
            ("rdm", "readme"),
            ("qm", "qm"),
            ("top", "Note 4123 Topic5"),
            ("n", "note 4123 topic5"),
            ("not", "Note 4123 Topic5"),
            ("note 4", "note 4123 topic5"),
            ("note 4123 topic5", "note 4123 topic5"),
            ("note", "note"),
            ("note ", "note 4123 topic5"),
        ] {
            let folded_pattern = pattern.to_ascii_lowercase();
            let folded_text = text.to_ascii_lowercase();
            assert_eq!(
                subsequence_score_ascii(pattern, text),
                subsequence_score(&folded_pattern, &folded_text),
                "{pattern:?} against {text:?}"
            );
        }
    }
}
