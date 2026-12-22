//! Three-way merge by lines (REQ-VLT-5). Edits that overlap or touch are a conflict; identical edits
//! on both sides are made once.

use crate::contract::Merge3;

/// A change of the base: lines `start..end` of the base become `lines`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hunk<'a> {
    start: usize,
    end: usize,
    lines: Vec<&'a str>,
}

/// Longest-common-subsequence work is limited to this many table cells; beyond it the whole differing
/// middle is one hunk, which can only make the merge more cautious.
const MAX_CELLS: usize = 16_000_000;

fn diff<'a>(base: &[&'a str], other: &[&'a str]) -> Vec<Hunk<'a>> {
    let mut prefix = 0;
    while prefix < base.len() && prefix < other.len() && base[prefix] == other[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < base.len() - prefix
        && suffix < other.len() - prefix
        && base[base.len() - 1 - suffix] == other[other.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let a = &base[prefix..base.len() - suffix];
    let b = &other[prefix..other.len() - suffix];
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    if a.is_empty() || b.is_empty() || a.len() * b.len() > MAX_CELLS {
        return vec![Hunk {
            start: prefix,
            end: prefix + a.len(),
            lines: b.to_vec(),
        }];
    }
    // lcs[i][j]: length of the common subsequence of a[i..] and b[j..].
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[at(i, j)] = if a[i] == b[j] {
                lcs[at(i + 1, j + 1)] + 1
            } else {
                lcs[at(i + 1, j)].max(lcs[at(i, j + 1)])
            };
        }
    }
    let mut hunks: Vec<Hunk<'a>> = Vec::new();
    let (mut i, mut j) = (0, 0);
    let mut open: Option<(usize, Vec<&'a str>)> = None;
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            if let Some((start, lines)) = open.take() {
                hunks.push(Hunk {
                    start: prefix + start,
                    end: prefix + i,
                    lines,
                });
            }
            i += 1;
            j += 1;
        } else if j < m && (i == n || lcs[at(i, j + 1)] >= lcs[at(i + 1, j)]) {
            open.get_or_insert_with(|| (i, Vec::new())).1.push(b[j]);
            j += 1;
        } else {
            open.get_or_insert_with(|| (i, Vec::new()));
            i += 1;
        }
    }
    if let Some((start, lines)) = open.take() {
        hunks.push(Hunk {
            start: prefix + start,
            end: prefix + n,
            lines,
        });
    }
    hunks
}

/// One row of [`compare_lines`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompareRow {
    /// A line both texts have.
    Same(String),
    /// A line only `now` has.
    OnlyNow(String),
    /// A line only `then` has.
    OnlyThen(String),
    /// This many lines, the same in both, are left out here.
    Skipped(usize),
}

/// How `then` differs from `now`, line by line, with `context` unchanged lines around each change. Equal texts
/// give no rows. Line endings are not compared.
pub fn compare_lines(now: &str, then: &str, context: usize) -> Vec<CompareRow> {
    let (now, then): (Vec<&str>, Vec<&str>) = (now.lines().collect(), then.lines().collect());
    let hunks = diff(&now, &then);
    let mut rows = Vec::new();
    let mut at = 0;
    for (i, hunk) in hunks.iter().enumerate() {
        let same = &now[at..hunk.start];
        let before = if i == 0 { 0 } else { context };
        push_same(&mut rows, same, before, context);
        let gone = now[hunk.start..hunk.end].iter();
        rows.extend(gone.map(|l| CompareRow::OnlyNow(l.to_string())));
        rows.extend(
            hunk.lines
                .iter()
                .map(|l| CompareRow::OnlyThen(l.to_string())),
        );
        at = hunk.end;
    }
    if !hunks.is_empty() {
        push_same(&mut rows, &now[at..], context, 0);
    }
    rows
}

/// The first `head` and last `tail` of `lines`, and how many lie between.
fn push_same(rows: &mut Vec<CompareRow>, lines: &[&str], head: usize, tail: usize) {
    let same = |l: &&str| CompareRow::Same(l.to_string());
    // A gap of one line takes as much room as the line.
    if lines.len() <= head + tail + 1 {
        rows.extend(lines.iter().map(same));
        return;
    }
    rows.extend(lines[..head].iter().map(same));
    rows.push(CompareRow::Skipped(lines.len() - head - tail));
    rows.extend(lines[lines.len() - tail..].iter().map(same));
}

fn lines_of(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// Merge `mine` and `theirs`, both derived from `base`.
pub(crate) fn merge(base: &str, mine: &str, theirs: &str) -> Merge3 {
    let b = lines_of(base);
    let (ml, tl) = (lines_of(mine), lines_of(theirs));
    let mut hunks: Vec<(u8, Hunk<'_>)> = diff(&b, &ml).into_iter().map(|h| (0, h)).collect();
    hunks.extend(diff(&b, &tl).into_iter().map(|h| (1, h)));
    hunks.sort_by_key(|(_, h)| (h.start, h.end));
    let mut out = String::new();
    let mut pos = 0usize;
    let mut regions = 0usize;
    let mut i = 0;
    while i < hunks.len() {
        // A cluster: hunks that overlap or touch.
        let mut end = hunks[i].1.end;
        let mut j = i + 1;
        while j < hunks.len() && hunks[j].1.start <= end {
            end = end.max(hunks[j].1.end);
            j += 1;
        }
        let cluster = &hunks[i..j];
        let start = cluster[0].1.start;
        for line in &b[pos..start] {
            out.push_str(line);
        }
        let from_mine = cluster.iter().any(|(s, _)| *s == 0);
        let from_theirs = cluster.iter().any(|(s, _)| *s == 1);
        let identical = cluster.len() == 2 && cluster[0].1 == cluster[1].1;
        if from_mine && from_theirs && !identical {
            regions += 1;
        } else {
            // One side's changes, or the same change made on both sides: apply once.
            let mut cursor = start;
            for (_, h) in cluster
                .iter()
                .take(if identical { 1 } else { cluster.len() })
            {
                for line in &b[cursor..h.start] {
                    out.push_str(line);
                }
                for line in &h.lines {
                    out.push_str(line);
                }
                cursor = h.end;
            }
        }
        pos = end;
        i = j;
    }
    if regions > 0 {
        return Merge3::Conflict { regions };
    }
    for line in &b[pos.min(b.len())..] {
        out.push_str(line);
    }
    Merge3::Clean(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comparison_marks_changes_and_leaves_out_what_is_far_from_them() {
        let now = "a\nb\nc\nd\ne\nf\ng\nnew\n";
        let then = "a\nb\nc\nd\ne\nf\ng\nold\nolder\n";
        assert_eq!(
            compare_lines(now, then, 2),
            [
                CompareRow::Skipped(5),
                CompareRow::Same("f".into()),
                CompareRow::Same("g".into()),
                CompareRow::OnlyNow("new".into()),
                CompareRow::OnlyThen("old".into()),
                CompareRow::OnlyThen("older".into()),
            ]
        );
        assert_eq!(compare_lines(now, now, 2), []);
        assert_eq!(compare_lines("a\r\nb", "a\nb\n", 2), []);
        let two = compare_lines("1\nx\n2\n3\n4\n5\n6\ny", "1\n2\n3\n4\n5\n6", 1);
        assert_eq!(
            two,
            [
                CompareRow::Same("1".into()),
                CompareRow::OnlyNow("x".into()),
                CompareRow::Same("2".into()),
                CompareRow::Skipped(3),
                CompareRow::Same("6".into()),
                CompareRow::OnlyNow("y".into()),
            ]
        );
    }

    const BASE: &str = "a\nb\nc\nd\ne\n";

    #[test]
    fn distant_edits_merge() {
        assert_eq!(
            merge(BASE, "A\nb\nc\nd\ne\n", "a\nb\nc\nd\nE\n"),
            Merge3::Clean("A\nb\nc\nd\nE\n".to_string())
        );
    }

    #[test]
    fn touching_edits_conflict() {
        assert_eq!(
            merge(BASE, "a\nB\nc\nd\ne\n", "a\nb\nC\nd\ne\n"),
            Merge3::Conflict { regions: 1 }
        );
    }

    #[test]
    fn identical_edits_are_made_once() {
        assert_eq!(
            merge(BASE, "a\nX\nc\nd\ne\n", "a\nX\nc\nd\ne\n"),
            Merge3::Clean("a\nX\nc\nd\ne\n".to_string())
        );
    }

    #[test]
    fn same_point_insertions_conflict() {
        assert_eq!(
            merge("a\nb\n", "a\nx\nb\n", "a\ny\nb\n"),
            Merge3::Conflict { regions: 1 }
        );
    }
}
