//! Which `*` and `~` runs are emphasis (D360): CommonMark's flanking and pairing rules (spec 6.2),
//! so `2 * 3 * 4` stays arithmetic and `***both***` is bold and italic.

/// One pair of markers: where it opens, how many marker bytes it uses, and where it closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pair {
    pub(crate) open: usize,
    pub(crate) width: usize,
    pub(crate) close: usize,
}

/// How many marker runs one search looks through. It bounds the work on a hostile line; no real
/// emphasis holds this many others.
const MAX_RUNS: usize = 512;

/// The length of the run of the byte at `i`.
pub(crate) fn run_len(b: &[u8], i: usize, end: usize) -> usize {
    b[i..end].iter().take_while(|x| **x == b[i]).count()
}

/// Whether the run `from..to` can open and can close emphasis.
fn flanks(text: &str, from: usize, to: usize) -> (bool, bool) {
    let before = text[..from].chars().next_back().unwrap_or(' ');
    let after = text[to..].chars().next().unwrap_or(' ');
    let punct =
        |c: char| !c.is_alphanumeric() && !c.is_whitespace() && (c.is_ascii() || is_symbol(c));
    let opens =
        !after.is_whitespace() && (!punct(after) || before.is_whitespace() || punct(before));
    let closes =
        !before.is_whitespace() && (!punct(before) || after.is_whitespace() || punct(after));
    (opens, closes)
}

/// The non-ASCII punctuation that ordinary prose puts beside a marker: quotes, dashes, the ellipsis
/// and the CJK brackets and stops.
fn is_symbol(c: char) -> bool {
    matches!(c, '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205E}' | '\u{3001}'..='\u{3003}'
        | '\u{3008}'..='\u{3011}' | '\u{FF01}'..='\u{FF0F}' | '«' | '»' | '¡' | '¿')
}

/// The next unescaped run of `marker` at or after `i`, stepping over code spans.
fn next_run(b: &[u8], mut i: usize, end: usize, marker: u8) -> Option<(usize, usize)> {
    while i < end {
        match b[i] {
            b'\\' if i + 1 < end && b[i + 1].is_ascii_punctuation() => i += 2,
            b'`' => {
                let ticks = run_len(b, i, end);
                let mut j = i + ticks;
                i = loop {
                    match b[j..end].iter().position(|x| *x == b'`') {
                        None => break i + ticks,
                        Some(at) => {
                            let n = run_len(b, j + at, end);
                            j += at + n;
                            if n == ticks {
                                break j;
                            }
                        }
                    }
                };
            }
            c if c == marker => return Some((i, run_len(b, i, end))),
            _ => i += 1,
        }
    }
    None
}

/// The outermost `*` pair opened by the run at `i`. Its `open` can be past `i`: the stars before it
/// are text.
pub(crate) fn star_pair(text: &str, i: usize, end: usize) -> Option<Pair> {
    struct Open {
        at: usize,
        left: usize,
        len: usize,
        closes: bool,
    }
    let b = text.as_bytes();
    let first = run_len(b, i, end);
    // An empty pair is what deleting the text of a bold span leaves behind; it is still a pair.
    let empty = (first == 4).then_some(Pair {
        open: i,
        width: 2,
        close: i + 2,
    });
    let (opens, closes) = flanks(text, i, i + first);
    if !opens {
        return empty;
    }
    let mut stack = vec![Open {
        at: i,
        left: first,
        len: first,
        closes,
    }];
    let mut found = None;
    let mut at = i + first;
    for _ in 0..MAX_RUNS {
        let Some((run, len)) = next_run(b, at, end, b'*') else {
            break;
        };
        at = run + len;
        let (opens, closes) = flanks(text, run, at);
        let mut left = len;
        while closes && left > 0 {
            // The rule of three keeps `*a**b*` from pairing across the inner run.
            let Some(k) = stack.iter().rposition(|o| {
                !((o.closes || opens)
                    && (o.len + len).is_multiple_of(3)
                    && !(o.len.is_multiple_of(3) && len.is_multiple_of(3)))
            }) else {
                break;
            };
            stack.truncate(k + 1);
            let opener = &mut stack[k];
            let width = if opener.left >= 2 && left >= 2 { 2 } else { 1 };
            opener.left -= width;
            if k == 0 {
                found = Some(Pair {
                    open: opener.at + opener.left,
                    width,
                    close: run + len - left,
                });
            }
            left -= width;
            if opener.left == 0 {
                stack.pop();
            }
            if stack.is_empty() {
                return found;
            }
        }
        if opens && left > 0 {
            stack.push(Open {
                at: run + len - left,
                left,
                len,
                closes,
            });
        }
    }
    found.or(empty)
}

/// Where the `~~` that opens at `i` closes.
pub(crate) fn strike_close(text: &str, i: usize, end: usize) -> Option<usize> {
    let b = text.as_bytes();
    let first = run_len(b, i, end);
    if first == 4 {
        return Some(i + 2);
    }
    if first != 2 || !flanks(text, i, i + 2).0 {
        return None;
    }
    let mut at = i + 2;
    for _ in 0..MAX_RUNS {
        let (run, len) = next_run(b, at, end, b'~')?;
        at = run + len;
        if len == 2 && flanks(text, run, at).1 {
            return Some(run);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(text: &str) -> Option<(usize, usize, usize)> {
        let i = text.find('*').expect("a star");
        star_pair(text, i, text.len()).map(|p| (p.open, p.width, p.close))
    }

    #[test]
    fn stars_between_spaces_are_text() {
        assert_eq!(pair("2 * 3 * 4"), None);
        assert_eq!(pair("a ** b ** c"), None);
        assert_eq!(pair("*nope *"), None);
        assert_eq!(pair("* nope*"), None);
        assert_eq!(pair("**open"), None);
    }

    #[test]
    fn plain_and_nested_pairs() {
        assert_eq!(pair("*a*"), Some((0, 1, 2)));
        assert_eq!(pair("**a**"), Some((0, 2, 3)));
        assert_eq!(
            pair("***a***"),
            Some((0, 1, 6)),
            "italic outside, bold inside"
        );
        assert_eq!(pair("***a** b*"), Some((0, 1, 8)));
        assert_eq!(pair("***a* b**"), Some((0, 2, 7)));
        assert_eq!(pair("*a **b** c*"), Some((0, 1, 10)));
        assert_eq!(pair("**a *b***"), Some((0, 2, 7)));
        assert_eq!(pair("**a* b"), Some((1, 1, 3)), "the first star is text");
        assert_eq!(pair("*a**b*"), Some((0, 1, 5)), "the rule of three");
        assert_eq!(pair("****"), Some((0, 2, 2)), "an emptied bold span");
    }

    #[test]
    fn code_escapes_and_other_scripts() {
        assert_eq!(pair("*a `*` b*"), Some((0, 1, 8)));
        assert_eq!(pair(r"*a\* b*"), Some((0, 1, 6)));
        assert_eq!(pair("*é*"), Some((0, 1, 3)));
        assert_eq!(pair("*日本*語"), Some((0, 1, 7)));
    }

    #[test]
    fn strike_needs_text_beside_it() {
        assert_eq!(strike_close("~~a~~", 0, 5), Some(3));
        assert_eq!(strike_close("~~ a ~~ b", 0, 9), None);
        assert_eq!(strike_close("~~~~", 0, 4), Some(2));
    }

    #[test]
    fn a_hostile_line_stays_fast() {
        let line = "*a ".repeat(100_000);
        let started = std::time::Instant::now();
        let mut i = 0;
        while i < line.len() {
            assert_eq!(star_pair(&line, i, line.len()), None);
            i += 3;
        }
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }
}
