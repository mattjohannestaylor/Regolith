//! A small, tolerant tokenizer for the HTML subset and for SVG (XML), shared by both sanitizers.
//!
//! It never panics, does linear work and keeps no state beyond a position. It is *not* a
//! standards-compliant parser and does not need to be: the sanitizers read its tokens, keep only
//! what the allowlist names, and write the result with their own canonical serializer. What a
//! browser would make of the original text never matters, because the original text is never
//! passed on (D67, D72).

/// Which dialect to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Names are lower-cased; `script` and `style` hold raw text.
    Html,
    /// Names keep their case; `<![CDATA[...]]>` is text.
    Xml,
}

/// One token. Text and attribute values are already entity-decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    /// Character data.
    Text(String),
    /// An opening tag.
    Start {
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
        /// Attributes beyond the per-tag limit that were dropped.
        dropped_attrs: usize,
    },
    /// A closing tag.
    End { name: String },
}

/// Most attributes read from one tag; the rest are dropped.
const MAX_ATTRS: usize = 64;

pub(crate) struct Tokenizer<'a> {
    src: &'a str,
    pos: usize,
    mode: Mode,
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':' || c == '.'
}

/// The attributes of a start tag, whether it was self-closing, and how many were dropped.
type ReadAttrs = (Vec<(String, String)>, bool, usize);

impl<'a> Tokenizer<'a> {
    pub(crate) fn new(src: &'a str, mode: Mode) -> Self {
        Tokenizer { src, pos: 0, mode }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn name_of(&self, raw: &str) -> String {
        match self.mode {
            Mode::Html => raw.to_ascii_lowercase(),
            Mode::Xml => raw.to_string(),
        }
    }

    /// Skip to just after the next `>`; to the end if there is none.
    fn skip_past_gt(&mut self) {
        match self.rest().find('>') {
            Some(i) => self.pos += i + 1,
            None => self.pos = self.src.len(),
        }
    }

    /// Skip the content of an element that is removed with its content, including its end tag.
    /// `script` and `style` hold raw text in HTML; anything else is skipped by counting nested
    /// tags of the same name. If the end tag never comes, the rest of the input is dropped.
    pub(crate) fn skip_content(&mut self, name: &str) {
        if self.mode == Mode::Html && (name == "script" || name == "style") {
            // Compared in place: a lower-case copy of the rest for every tag makes many tags slow.
            let needle = format!("</{name}");
            let found = self
                .rest()
                .as_bytes()
                .windows(needle.len())
                .position(|w| w.eq_ignore_ascii_case(needle.as_bytes()));
            match found {
                Some(i) => {
                    self.pos += i + needle.len();
                    self.skip_past_gt();
                }
                None => self.pos = self.src.len(),
            }
            return;
        }
        let mut depth = 1usize;
        while self.pos < self.src.len() {
            match self.next() {
                Some(Token::Start {
                    name: n,
                    self_closing: false,
                    ..
                }) if n == name => depth += 1,
                Some(Token::End { name: n }) if n == name => {
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
                Some(_) => {}
                None => return,
            }
        }
    }

    fn read_tag_name(&mut self) -> String {
        let rest = self.rest();
        let end = rest.find(|c: char| !is_name_char(c)).unwrap_or(rest.len());
        let raw = &rest[..end];
        self.pos += end;
        self.name_of(raw)
    }

    fn skip_ws(&mut self) {
        let rest = self.rest();
        let n = rest.len()
            - rest
                .trim_start_matches(|c: char| c.is_ascii_whitespace())
                .len();
        self.pos += n;
    }

    /// Read attributes up to and including the closing `>`. `None` when the tag never ends.
    fn read_attrs(&mut self) -> Option<ReadAttrs> {
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut dropped = 0usize;
        let mut self_closing = false;
        loop {
            self.skip_ws();
            let c = self.rest().chars().next()?;
            match c {
                '>' => {
                    self.pos += 1;
                    return Some((attrs, self_closing, dropped));
                }
                '/' => {
                    self.pos += 1;
                    if self.rest().starts_with('>') {
                        self.pos += 1;
                        self_closing = true;
                        return Some((attrs, self_closing, dropped));
                    }
                }
                '<' => {
                    // A new tag starts before this one ended: treat this tag as ended here.
                    return Some((attrs, self_closing, dropped));
                }
                _ => {
                    let rest = self.rest();
                    let end = rest
                        .find(|ch: char| {
                            ch.is_ascii_whitespace() || ch == '=' || ch == '>' || ch == '/'
                        })
                        .unwrap_or(rest.len());
                    let end = if end == 0 { c.len_utf8() } else { end };
                    let name = self.name_of(&rest[..end]);
                    self.pos += end;
                    self.skip_ws();
                    let mut value = String::new();
                    if self.rest().starts_with('=') {
                        self.pos += 1;
                        self.skip_ws();
                        let q = self.rest().chars().next()?;
                        if q == '"' || q == '\'' {
                            let body = &self.rest()[1..];
                            let close = body.find(q)?;
                            value = decode_entities(&body[..close]);
                            self.pos += 1 + close + 1;
                        } else {
                            let rest = self.rest();
                            let end = rest
                                .find(|ch: char| ch.is_ascii_whitespace() || ch == '>')
                                .unwrap_or(rest.len());
                            value = decode_entities(&rest[..end]);
                            self.pos += end;
                        }
                    }
                    if attrs.iter().any(|(n, _)| *n == name) {
                        continue; // the first of a repeated attribute wins
                    }
                    if attrs.len() >= MAX_ATTRS {
                        dropped += 1;
                    } else {
                        attrs.push((name, value));
                    }
                }
            }
        }
    }
}

impl Iterator for Tokenizer<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        loop {
            if self.pos >= self.src.len() {
                return None;
            }
            let rest = self.rest();
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                let text = decode_entities(&rest[..end]);
                self.pos += end;
                return Some(Token::Text(text));
            }
            if let Some(after) = rest.strip_prefix("<!--") {
                match after.find("-->") {
                    Some(i) => self.pos += 4 + i + 3,
                    None => self.pos = self.src.len(),
                }
                continue;
            }
            if self.mode == Mode::Xml && rest.starts_with("<![CDATA[") {
                let body = &rest[9..];
                let (text, used) = match body.find("]]>") {
                    Some(i) => (&body[..i], 9 + i + 3),
                    None => (body, rest.len()),
                };
                let text = text.to_string();
                self.pos += used;
                return Some(Token::Text(text));
            }
            if rest.starts_with("<!") || rest.starts_with("<?") {
                if self.mode == Mode::Xml && rest.starts_with("<!") {
                    // A DOCTYPE with an internal subset ends at `]>`; entities are never expanded.
                    if let Some(open) = rest.find('[')
                        && rest.find('>').is_none_or(|gt| open < gt)
                    {
                        match rest.find("]>") {
                            Some(i) => self.pos += i + 2,
                            None => self.pos = self.src.len(),
                        }
                        continue;
                    }
                }
                self.skip_past_gt();
                continue;
            }
            if rest.starts_with("</") {
                let after = rest.strip_prefix("</").and_then(|r| r.chars().next());
                if after.is_some_and(|c| c.is_ascii_alphabetic()) {
                    self.pos += 2;
                    let name = self.read_tag_name();
                    self.skip_past_gt();
                    return Some(Token::End { name });
                }
                self.skip_past_gt();
                continue;
            }
            let after = rest[1..].chars().next();
            if after.is_some_and(|c| c.is_ascii_alphabetic()) {
                self.pos += 1;
                let name = self.read_tag_name();
                match self.read_attrs() {
                    Some((attrs, self_closing, dropped_attrs)) => {
                        return Some(Token::Start {
                            name,
                            attrs,
                            self_closing,
                            dropped_attrs,
                        });
                    }
                    None => {
                        self.pos = self.src.len();
                        return None;
                    }
                }
            }
            // A `<` that starts nothing: literal text.
            self.pos += 1;
            return Some(Token::Text("<".to_string()));
        }
    }
}

/// Named entities that are decoded. Anything else stays as written (and is escaped on output).
const NAMED: [(&str, char); 24] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("colon", ':'),
    ("Tab", '\t'),
    ("NewLine", '\n'),
    ("lpar", '('),
    ("rpar", ')'),
    ("sol", '/'),
    ("copy", '\u{a9}'),
    ("reg", '\u{ae}'),
    ("trade", '\u{2122}'),
    ("mdash", '\u{2014}'),
    ("ndash", '\u{2013}'),
    ("hellip", '\u{2026}'),
    ("laquo", '\u{ab}'),
    ("raquo", '\u{bb}'),
    ("middot", '\u{b7}'),
    ("times", '\u{d7}'),
    ("bull", '\u{2022}'),
    ("deg", '\u{b0}'),
];

/// Decode character references. Control characters other than tab and line feed are dropped.
pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.chars().filter(|&c| keep_char(c)).collect();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.extend(rest[..i].chars().filter(|&c| keep_char(c)));
        rest = &rest[i..];
        let decoded = decode_one(rest);
        match decoded {
            Some((c, used)) => {
                if keep_char(c) {
                    out.push(c);
                }
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.extend(rest.chars().filter(|&c| keep_char(c)));
    out
}

fn keep_char(c: char) -> bool {
    !(c < ' ' && c != '\t' && c != '\n') && c != '\u{7f}' && c != '\u{0}'
}

fn decode_one(s: &str) -> Option<(char, usize)> {
    let body = s.strip_prefix('&')?;
    // Only the first 11 bytes can hold a name of at most 10 characters; searching the whole
    // rest for `;` would make a text of nothing but `&` quadratic.
    let end = body.as_bytes()[..body.len().min(11)]
        .iter()
        .position(|&b| b == b';')?;
    if end == 0 {
        return None;
    }
    let name = &body[..end];
    let used = end + 2;
    if let Some(num) = name.strip_prefix('#') {
        let value = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse::<u32>().ok()?,
        };
        let c = char::from_u32(value)?;
        return Some((c, used));
    }
    NAMED
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| (*c, used))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str, mode: Mode) -> Vec<Token> {
        Tokenizer::new(s, mode).collect()
    }

    #[test]
    fn tags_attributes_and_text_are_read() {
        let t = toks(
            "<P Class=\"a b\" data-x=1 hidden>Hi &amp; <b>bye</b></p>",
            Mode::Html,
        );
        assert_eq!(
            t[0],
            Token::Start {
                name: "p".into(),
                attrs: vec![
                    ("class".into(), "a b".into()),
                    ("data-x".into(), "1".into()),
                    ("hidden".into(), "".into())
                ],
                self_closing: false,
                dropped_attrs: 0
            }
        );
        assert_eq!(t[1], Token::Text("Hi & ".into()));
        assert_eq!(t[t.len() - 1], Token::End { name: "p".into() });
    }

    #[test]
    fn xml_keeps_the_case_of_names() {
        let t = toks("<linearGradient id='g'/>", Mode::Xml);
        assert_eq!(
            t[0],
            Token::Start {
                name: "linearGradient".into(),
                attrs: vec![("id".into(), "g".into())],
                self_closing: true,
                dropped_attrs: 0
            }
        );
    }

    #[test]
    fn comments_doctypes_and_processing_instructions_vanish() {
        let t = toks("a<!-- x --><!DOCTYPE html><?php x ?>b", Mode::Html);
        assert_eq!(t, vec![Token::Text("a".into()), Token::Text("b".into())]);
        assert_eq!(toks("<!-- never closed <b>", Mode::Html), vec![]);
    }

    #[test]
    fn an_xml_doctype_with_an_internal_subset_is_skipped_whole() {
        let t = toks("<!DOCTYPE svg [<!ENTITY a \"b\">]><svg/>", Mode::Xml);
        assert_eq!(t.len(), 1);
        assert!(matches!(&t[0], Token::Start { name, .. } if name == "svg"));
    }

    #[test]
    fn script_content_is_skipped_as_raw_text() {
        let mut tk = Tokenizer::new("<script>if (a<b) {}</script>after", Mode::Html);
        assert!(matches!(tk.next(), Some(Token::Start { .. })));
        tk.skip_content("script");
        assert_eq!(tk.next(), Some(Token::Text("after".into())));
        let mut tk = Tokenizer::new("<script>never ends", Mode::Html);
        tk.next();
        tk.skip_content("script");
        assert_eq!(tk.next(), None);
    }

    #[test]
    fn nested_elements_of_the_same_name_are_counted_when_skipping() {
        let mut tk = Tokenizer::new("<iframe><iframe></iframe></iframe>x", Mode::Html);
        tk.next();
        tk.skip_content("iframe");
        assert_eq!(tk.next(), Some(Token::Text("x".into())));
    }

    #[test]
    fn references_are_decoded_and_unknown_ones_stay() {
        assert_eq!(
            decode_entities("a&lt;b&#65;&#x42;&colon;&bogus;&amp"),
            "a<bAB:&bogus;&amp"
        );
        assert_eq!(decode_entities(&"&".repeat(10_000)).len(), 10_000);
        assert_eq!(
            decode_entities("&verylongentityname;"),
            "&verylongentityname;"
        );
        assert_eq!(decode_entities("&#0;&#1;x"), "x");
        assert_eq!(decode_entities("&#xD800;"), "&#xD800;");
        assert_eq!(decode_entities("&#99999999999;"), "&#99999999999;");
    }

    #[test]
    fn a_stray_less_than_is_text_and_an_unterminated_tag_ends_the_input() {
        let t = toks("1 < 2", Mode::Html);
        assert_eq!(
            t,
            vec![
                Token::Text("1 ".into()),
                Token::Text("<".into()),
                Token::Text(" 2".into())
            ]
        );
        assert_eq!(toks("<a href=\"x", Mode::Html), vec![]);
    }

    #[test]
    fn hostile_input_never_panics() {
        let pieces = [
            "<",
            ">",
            "</",
            "<a",
            "<!--",
            "-->",
            "\"",
            "'",
            "=",
            "&",
            "&#",
            ";",
            "<![CDATA[",
            "]]>",
            "<!DOCTYPE",
            "[",
            "]",
            " ",
            "é",
            "<script>",
            "</script>",
            "/",
        ];
        let mut state: u64 = 0xDEAD_BEEF_CAFE_F00D;
        for mode in [Mode::Html, Mode::Xml] {
            for _ in 0..2000 {
                let mut s = String::new();
                for _ in 0..(state % 30 + 1) {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    s.push_str(pieces[(state % pieces.len() as u64) as usize]);
                }
                let mut tk = Tokenizer::new(&s, mode);
                let mut guard = 0;
                while let Some(t) = tk.next() {
                    if let Token::Start {
                        name,
                        self_closing: false,
                        ..
                    } = &t
                        && name == "script"
                    {
                        tk.skip_content("script");
                    }
                    guard += 1;
                    assert!(guard < 10_000);
                }
            }
        }
    }
}
