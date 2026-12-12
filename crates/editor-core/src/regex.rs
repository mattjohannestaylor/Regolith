//! (A copy of the engine in `regolith-markdown-index`; see D51.) A small backtracking regular-expression engine for the exact-search mode (REQ-SRCH-9), standard
//! library only. Supported: literals, `.`, classes (`[a-z]`, `[^x]`, `\d \w \s` inside), the escapes
//! `\d \D \w \W \s \S \b \B`, anchors `^ $` (per line), groups `(...)` and `(?:...)`, alternation `|`,
//! the quantifiers `* + ? {n} {n,} {n,m}` with a lazy `?` suffix, and a leading `(?i)`. Matching is per
//! line, so a match never spans a line break. Like the index copy it is fuelled (D5): `step`
//! decrements before recursing, so a per-line budget bounds both the work and the recursion depth;
//! exhaustion gives up on the rest of the line (see [`MATCH_STEPS`]).

#[derive(Clone, Debug)]
enum ClassItem {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

#[derive(Clone, Debug)]
struct Class {
    negated: bool,
    items: Vec<ClassItem>,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Class {
    fn matches(&self, c: char, icase: bool) -> bool {
        let test = |c: char| {
            self.items.iter().any(|item| match item {
                ClassItem::Range(a, b) => *a <= c && c <= *b,
                ClassItem::Digit(pos) => c.is_ascii_digit() == *pos,
                ClassItem::Word(pos) => is_word(c) == *pos,
                ClassItem::Space(pos) => c.is_whitespace() == *pos,
            })
        };
        let mut hit = test(c);
        if !hit && icase {
            hit = c.to_lowercase().any(&test) || c.to_uppercase().any(&test);
        }
        hit != self.negated
    }
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Char(char),
    Any,
    Class(Class),
    Start,
    End,
    WordBoundary(bool),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: u32,
        max: Option<u32>,
        greedy: bool,
    },
}

/// Matching steps allowed per line of editor find (D5). Sized for stack safety: `step` decrements
/// before recursing, so no path nests deeper than this many steps (a few stack frames per step),
/// which keeps the continuation-passing matcher well inside a default stack even in debug builds.
/// The index copy allows 200_000 steps (`MATCH_STEPS` there) but also caps the searched line at
/// 8_192 characters, bounding its depth by the line length; editor find has no line cap, so here
/// the budget itself is the depth bound. When it runs out, matching gives up on the rest of the
/// line — matches already found stand, the remainder reports no match — as in the index copy.
/// Measured (D347, throwaway probe since removed): on a 2 MiB-stack thread, `a*` and `(a*)*`
/// over a 200_000-char line survive 4_096 steps in debug and release, but overflow at 6_144
/// (debug) and at 16_384/65_536/200_000 (release). 4_096 is therefore the measured budget,
/// not an estimate with room to spare — do not raise it toward the index copy's number; that
/// copy's line-length cap, not its fuel, is what bounds its depth.
pub(crate) const MATCH_STEPS: u64 = 4_096;

/// A compiled regular expression.
#[derive(Clone, Debug)]
pub(crate) struct Regex {
    root: Node,
    icase: bool,
    /// Steps left before matching gives up (`u64::MAX` for no limit). Used by editor find.
    fuel: std::cell::Cell<u64>,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    /// Open-group nesting depth, capped in `atom` so a hostile pattern
    /// (`((((…`) is a compile error, not a stack overflow.
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn alt(&mut self) -> Result<Node, String> {
        let mut branches = vec![self.concat()?];
        while self.eat('|') {
            branches.push(self.concat()?);
        }
        Ok(if branches.len() == 1 {
            branches.remove(0)
        } else {
            Node::Alt(branches)
        })
    }

    fn concat(&mut self) -> Result<Node, String> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            items.push(self.repeat()?);
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.remove(0),
            _ => Node::Concat(items),
        })
    }

    fn repeat(&mut self) -> Result<Node, String> {
        let atom = self.atom()?;
        let (min, max) = match self.peek() {
            Some('*') => {
                self.pos += 1;
                (0, None)
            }
            Some('+') => {
                self.pos += 1;
                (1, None)
            }
            Some('?') => {
                self.pos += 1;
                (0, Some(1))
            }
            Some('{') => match self.braces()? {
                Some(range) => range,
                None => return Ok(atom),
            },
            _ => return Ok(atom),
        };
        if matches!(atom, Node::Start | Node::End | Node::WordBoundary(_)) {
            return Err("nothing to repeat".to_string());
        }
        let greedy = !self.eat('?');
        Ok(Node::Repeat {
            node: Box::new(atom),
            min,
            max,
            greedy,
        })
    }

    /// `{n}`, `{n,}` or `{n,m}`; anything else is a literal brace (`None`).
    fn braces(&mut self) -> Result<Option<(u32, Option<u32>)>, String> {
        let save = self.pos;
        self.pos += 1;
        let num = |p: &mut Parser| -> Option<u32> {
            let start = p.pos;
            while p.peek().is_some_and(|c| c.is_ascii_digit()) {
                p.pos += 1;
            }
            if p.pos == start {
                None
            } else {
                p.chars[start..p.pos]
                    .iter()
                    .collect::<String>()
                    .parse()
                    .ok()
            }
        };
        let Some(min) = num(self) else {
            self.pos = save;
            return Ok(None);
        };
        let max = if self.eat(',') {
            if self.peek() == Some('}') {
                None
            } else {
                match num(self) {
                    Some(m) => Some(m),
                    None => {
                        self.pos = save;
                        return Ok(None);
                    }
                }
            }
        } else {
            Some(min)
        };
        if !self.eat('}') {
            self.pos = save;
            return Ok(None);
        }
        if max.is_some_and(|m| m < min) {
            return Err("invalid repetition range".to_string());
        }
        if min > 1000 || max.is_some_and(|m| m > 1000) {
            return Err("repetition count too large".to_string());
        }
        Ok(Some((min, max)))
    }

    fn atom(&mut self) -> Result<Node, String> {
        let c = self.peek().ok_or("unexpected end")?;
        self.pos += 1;
        match c {
            '(' => {
                if self.eat('?') && !self.eat(':') {
                    return Err("unsupported group syntax".to_string());
                }
                self.depth += 1;
                if self.depth > 128 {
                    return Err("pattern nested too deeply".to_string());
                }
                let inner = self.alt()?;
                self.depth -= 1;
                if !self.eat(')') {
                    return Err("missing closing parenthesis".to_string());
                }
                Ok(inner)
            }
            ')' => Err("unmatched closing parenthesis".to_string()),
            '[' => self.class(),
            '.' => Ok(Node::Any),
            '^' => Ok(Node::Start),
            '$' => Ok(Node::End),
            '*' | '+' | '?' => Err("nothing to repeat".to_string()),
            '\\' => self.escape(),
            other => Ok(Node::Char(other)),
        }
    }

    fn escape(&mut self) -> Result<Node, String> {
        let c = self.peek().ok_or("trailing backslash")?;
        self.pos += 1;
        let class = |item| {
            Node::Class(Class {
                negated: false,
                items: vec![item],
            })
        };
        Ok(match c {
            'd' => class(ClassItem::Digit(true)),
            'D' => class(ClassItem::Digit(false)),
            'w' => class(ClassItem::Word(true)),
            'W' => class(ClassItem::Word(false)),
            's' => class(ClassItem::Space(true)),
            'S' => class(ClassItem::Space(false)),
            'b' => Node::WordBoundary(true),
            'B' => Node::WordBoundary(false),
            'n' => Node::Char('\n'),
            't' => Node::Char('\t'),
            'r' => Node::Char('\r'),
            other => Node::Char(other),
        })
    }

    fn class(&mut self) -> Result<Node, String> {
        let negated = self.eat('^');
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let c = self.peek().ok_or("missing closing bracket")?;
            self.pos += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let lo = if c == '\\' {
                let e = self.peek().ok_or("trailing backslash")?;
                self.pos += 1;
                match e {
                    'd' => {
                        items.push(ClassItem::Digit(true));
                        continue;
                    }
                    'D' => {
                        items.push(ClassItem::Digit(false));
                        continue;
                    }
                    'w' => {
                        items.push(ClassItem::Word(true));
                        continue;
                    }
                    'W' => {
                        items.push(ClassItem::Word(false));
                        continue;
                    }
                    's' => {
                        items.push(ClassItem::Space(true));
                        continue;
                    }
                    'S' => {
                        items.push(ClassItem::Space(false));
                        continue;
                    }
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                }
            } else {
                c
            };
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&n| n != ']') {
                self.pos += 1;
                let mut hi = self.peek().ok_or("missing closing bracket")?;
                self.pos += 1;
                if hi == '\\' {
                    hi = self.peek().ok_or("trailing backslash")?;
                    self.pos += 1;
                }
                if hi < lo {
                    return Err("invalid character range".to_string());
                }
                items.push(ClassItem::Range(lo, hi));
            } else {
                items.push(ClassItem::Range(lo, lo));
            }
        }
        Ok(Node::Class(Class { negated, items }))
    }
}

impl Regex {
    /// Compile a pattern.
    pub(crate) fn new(pattern: &str) -> Result<Regex, String> {
        let (icase, body) = match pattern.strip_prefix("(?i)") {
            Some(rest) => (true, rest),
            None => (false, pattern),
        };
        let mut parser = Parser {
            chars: body.chars().collect(),
            pos: 0,
            depth: 0,
        };
        let root = parser.alt()?;
        if parser.pos != parser.chars.len() {
            return Err("unmatched closing parenthesis".to_string());
        }
        Ok(Regex {
            root,
            icase,
            fuel: std::cell::Cell::new(u64::MAX),
        })
    }

    fn eq(&self, a: char, b: char) -> bool {
        a == b || (self.icase && a.to_lowercase().eq(b.to_lowercase()))
    }

    fn step(
        &self,
        node: &Node,
        input: &[char],
        pos: usize,
        k: &mut dyn FnMut(usize) -> bool,
    ) -> bool {
        let left = self.fuel.get();
        if left == 0 {
            return false;
        }
        self.fuel.set(left - 1);
        match node {
            Node::Empty => k(pos),
            Node::Char(c) => pos < input.len() && self.eq(input[pos], *c) && k(pos + 1),
            Node::Any => pos < input.len() && input[pos] != '\n' && k(pos + 1),
            Node::Class(cl) => {
                pos < input.len() && cl.matches(input[pos], self.icase) && k(pos + 1)
            }
            Node::Start => (pos == 0 || input[pos - 1] == '\n') && k(pos),
            Node::End => (pos == input.len() || input[pos] == '\n') && k(pos),
            Node::WordBoundary(want) => {
                let before = pos > 0 && is_word(input[pos - 1]);
                let after = pos < input.len() && is_word(input[pos]);
                ((before != after) == *want) && k(pos)
            }
            Node::Concat(items) => self.seq(items, 0, input, pos, k),
            Node::Alt(branches) => {
                for b in branches {
                    if self.step(b, input, pos, k) {
                        return true;
                    }
                }
                false
            }
            Node::Repeat {
                node,
                min,
                max,
                greedy,
            } => self.rep(node, *min, *max, *greedy, 0, input, pos, k),
        }
    }

    fn seq(
        &self,
        items: &[Node],
        i: usize,
        input: &[char],
        pos: usize,
        k: &mut dyn FnMut(usize) -> bool,
    ) -> bool {
        if i == items.len() {
            return k(pos);
        }
        self.step(&items[i], input, pos, &mut |p| {
            self.seq(items, i + 1, input, p, k)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn rep(
        &self,
        node: &Node,
        min: u32,
        max: Option<u32>,
        greedy: bool,
        count: u32,
        input: &[char],
        pos: usize,
        k: &mut dyn FnMut(usize) -> bool,
    ) -> bool {
        let can_more = max.is_none_or(|m| count < m);
        if greedy {
            if can_more
                && self.step(node, input, pos, &mut |p| {
                    if p == pos && count >= min {
                        return false;
                    }
                    self.rep(node, min, max, greedy, count + 1, input, p, k)
                })
            {
                return true;
            }
            count >= min && k(pos)
        } else {
            if count >= min && k(pos) {
                return true;
            }
            can_more
                && self.step(node, input, pos, &mut |p| {
                    if p == pos && count >= min {
                        return false;
                    }
                    self.rep(node, min, max, greedy, count + 1, input, p, k)
                })
        }
    }

    /// Limit the work of the next matches to `steps` steps in total; `find_from` then stops
    /// searching when they are used up. Deterministic: the same pattern and text use the same steps.
    pub(crate) fn set_fuel(&self, steps: u64) {
        self.fuel.set(steps);
    }

    /// The first match at or after `from`, as a character range.
    pub(crate) fn find_from(&self, input: &[char], from: usize) -> Option<(usize, usize)> {
        for start in from..=input.len() {
            let mut end = None;
            if self.step(&self.root, input, start, &mut |p| {
                end = Some(p);
                true
            }) {
                return end.map(|e| (start, e));
            }
        }
        None
    }

    /// Every non-overlapping match in `line`, as byte ranges within it.
    pub(crate) fn find_all(&self, line: &str) -> Vec<std::ops::Range<usize>> {
        let chars: Vec<char> = line.chars().collect();
        let mut offsets: Vec<usize> = line.char_indices().map(|(i, _)| i).collect();
        offsets.push(line.len());
        let mut out = Vec::new();
        let mut from = 0;
        while from <= chars.len() {
            match self.find_from(&chars, from) {
                Some((s, e)) => {
                    if e > s {
                        out.push(offsets[s]..offsets[e]);
                    }
                    from = if e > s { e } else { s + 1 };
                }
                None => break,
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(pattern: &str, text: &str) -> Vec<String> {
        let re = Regex::new(pattern).expect("valid");
        re.find_all(text)
            .into_iter()
            .map(|r| text[r].to_string())
            .collect()
    }

    #[test]
    fn literals_classes_and_quantifiers() {
        assert_eq!(found(r"A-\d+_[A-Z]", "id: A-12_B"), ["A-12_B"]);
        assert_eq!(found("a.c", "abc a-c"), ["abc", "a-c"]);
        assert_eq!(found("ab*", "a ab abbb"), ["a", "ab", "abbb"]);
        assert_eq!(found("ab{2}", "ab abb abbb"), ["abb", "abb"]);
        assert_eq!(found("a+?", "aaa"), ["a", "a", "a"]);
    }

    #[test]
    fn groups_alternation_and_anchors() {
        assert_eq!(found("(cat|dog)s?", "cats dog bird"), ["cats", "dog"]);
        assert_eq!(found("^ab", "ab ab"), ["ab"]);
        assert_eq!(found("b$", "ab ab"), ["b"]);
        assert_eq!(found(r"\bfoo\b", "foo food foo"), ["foo", "foo"]);
        assert_eq!(found("(?i)hello", "Hello HELLO"), ["Hello", "HELLO"]);
    }

    #[test]
    fn bad_patterns_are_errors() {
        for bad in ["(", ")", "[a", "*a", "a{3,1}", "\\"] {
            assert!(Regex::new(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn empty_matches_do_not_loop() {
        assert!(found("x*", "abc").is_empty());
    }

    #[test]
    fn a_long_line_repeat_is_bounded_by_the_fuel_budget() {
        // D5: `a*` recurses once per character, so over a very long line it would overflow the
        // stack unbounded. The per-line budget stops it well before that: the part matched within
        // the budget stands and the rest of the line reports no match, instead of hanging or
        // overflowing.
        let line = "a".repeat(100_000);
        let re = Regex::new("a*").expect("valid");
        re.set_fuel(MATCH_STEPS);
        let out = re.find_all(&line);
        assert_eq!(
            out.len(),
            1,
            "one match, truncated where the budget ran out"
        );
        assert_eq!(out[0].start, 0);
        assert!(
            out[0].end > 0 && out[0].end < line.len(),
            "matched {} of {} bytes: the budget, not the stack, stopped it",
            out[0].end,
            line.len()
        );
        assert!(
            (out[0].end as u64) <= MATCH_STEPS,
            "each matched character costs a step, so the match cannot outrun the budget"
        );
        // Within budget, the same pattern still matches the whole run.
        let re = Regex::new("a*").expect("valid");
        re.set_fuel(MATCH_STEPS);
        assert_eq!(re.find_all("aaa"), vec![0..3]);
    }

    #[test]
    fn nested_repeats_are_bounded_by_the_fuel_budget() {
        // D5: `(a+)+$` on a run of a's ending in `!` backtracks exponentially without a budget;
        // with one it gives up (no match on this line) instead of hanging.
        let line = format!("{}!", "a".repeat(40));
        let re = Regex::new("(a+)+$").expect("valid");
        re.set_fuel(MATCH_STEPS);
        assert!(
            re.find_all(&line).is_empty(),
            "gives up rather than backtracking for ever"
        );
        // `(a*)*` recurses through both repeat layers per character; the budget bounds that
        // depth too, so a very long line neither overflows nor hangs.
        let long = "a".repeat(100_000);
        let re = Regex::new("(a*)*").expect("valid");
        re.set_fuel(MATCH_STEPS);
        let out = re.find_all(&long);
        assert!(
            out.len() <= 1
                && out
                    .first()
                    .is_none_or(|r| r.start == 0 && r.end < long.len()),
            "one truncated match at most: {out:?}"
        );
    }
}
