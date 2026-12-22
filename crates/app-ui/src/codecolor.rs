//! The colors of code in a note (D360): which parts of a code block are a comment, a text, a number, a word of the
//! language or a name of a type.
//!
//! One small scanner for every language, driven by a table: how comments and texts are written and which words the
//! language keeps for itself. It reads the block once, from the start to the end, so a long block or a broken one
//! costs no more than its length, and it needs no grammar files. A language it does not know is not colored.

use std::ops::Range;

/// What a part of a code block is. Everything else is plain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Token {
    /// A comment.
    Comment,
    /// A text in quotes, or a value of a data file.
    Text,
    /// A number.
    Number,
    /// A word the language keeps for itself.
    Keyword,
    /// A type, a tag, or a key of a data file.
    Name,
    /// An added line of a diff.
    Added,
    /// A removed line of a diff.
    Removed,
}

struct Language {
    names: &'static [&'static str],
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    /// Signs that open and close a text that ends with its line at the latest.
    quotes: &'static str,
    /// Texts that may go over several lines, longest first.
    long_quotes: &'static [&'static str],
    keywords: &'static str,
    /// Whether keywords are found in any case (SQL).
    any_case: bool,
    /// Whether a word that starts with a capital is a type.
    types: bool,
    /// Whether a word or text followed by `:` or `=` is a key (JSON, YAML, TOML).
    keys: Option<char>,
}

const PLAIN: Language = Language {
    names: &[],
    line_comments: &[],
    block_comment: None,
    quotes: "\"",
    long_quotes: &[],
    keywords: "",
    any_case: false,
    types: false,
    keys: None,
};

const C_COMMENT: Option<(&str, &str)> = Some(("/*", "*/"));

const LANGUAGES: &[Language] = &[
    Language {
        names: &["rust", "rs"],
        line_comments: &["//"],
        block_comment: C_COMMENT,
        keywords: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self static struct super trait true type unsafe use where while bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["python", "py", "python3"],
        line_comments: &["#"],
        quotes: "\"'",
        long_quotes: &["\"\"\"", "'''"],
        keywords: "and as assert async await break case class continue def del elif else except False finally for from global if import in is lambda match None nonlocal not or pass raise return self True try while with yield",
        types: true,
        ..PLAIN
    },
    Language {
        names: &[
            "javascript",
            "js",
            "jsx",
            "typescript",
            "ts",
            "tsx",
            "mjs",
            "node",
        ],
        line_comments: &["//"],
        block_comment: C_COMMENT,
        quotes: "\"'",
        long_quotes: &["`"],
        keywords: "abstract any as async await boolean break case catch class const continue debugger declare default delete do else enum export extends false finally for from function get if implements import in instanceof interface keyof let namespace new null number of private protected public readonly return set static string super switch this throw true try type typeof undefined unknown var void while yield",
        types: true,
        ..PLAIN
    },
    Language {
        names: &[
            "c", "h", "cpp", "c++", "cc", "hpp", "cxx", "arduino", "objc", "glsl", "hlsl", "wgsl",
        ],
        line_comments: &["//"],
        block_comment: C_COMMENT,
        quotes: "\"'",
        keywords: "alignas alignof auto bool break case catch char class const constexpr continue decltype default delete do double else enum explicit extern false final float for friend goto if inline int long mutable namespace new noexcept nullptr operator override private protected public register return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while #include #define #ifdef #ifndef #endif #if #else #pragma",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["java", "kotlin", "kt", "scala", "groovy", "dart"],
        line_comments: &["//"],
        block_comment: C_COMMENT,
        quotes: "\"'",
        long_quotes: &["\"\"\""],
        keywords: "abstract as assert boolean break byte case catch char class companion const continue data def default do double else enum extends false final finally float for fun if implements import in instanceof int interface internal is lateinit let long match new null object open operator override package private protected public return sealed short static super switch this throw throws trait true try val var void when while with yield",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["csharp", "cs", "c#"],
        line_comments: &["//"],
        block_comment: C_COMMENT,
        quotes: "\"'",
        keywords: "abstract as async await base bool break byte case catch char class const continue decimal default delegate do double else enum event extern false finally fixed float for foreach get if in int interface internal is lock long namespace new null object operator out override params private protected public readonly record ref return sealed set short sizeof static string struct switch this throw true try typeof uint ulong using var virtual void where while yield",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["go", "golang"],
        line_comments: &["//"],
        block_comment: C_COMMENT,
        quotes: "\"'",
        long_quotes: &["`"],
        keywords: "any bool break byte case chan const continue default defer else error fallthrough false float32 float64 for func go goto if import int int32 int64 interface map nil package range return rune select string struct switch true type uint var",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["swift"],
        line_comments: &["//"],
        block_comment: C_COMMENT,
        long_quotes: &["\"\"\""],
        keywords: "as async await break case catch class continue default defer do else enum extension false for func guard if import in init inout internal is lazy let mutating nil open override private protocol public repeat return self some static struct super switch throw throws true try typealias var weak where while",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["bash", "sh", "shell", "zsh", "fish", "console", "terminal"],
        line_comments: &["#"],
        quotes: "",
        long_quotes: &["\"", "'"],
        keywords: "case cd do done echo elif else esac eval exec exit export fi for function if in local read readonly return set shift source sudo then unset until while",
        ..PLAIN
    },
    Language {
        names: &["powershell", "ps1", "pwsh"],
        line_comments: &["#"],
        block_comment: Some(("<#", "#>")),
        quotes: "\"'",
        keywords: "begin break catch class continue do else elseif end exit filter finally for foreach function if in param process return switch throw trap try until using while",
        any_case: true,
        ..PLAIN
    },
    Language {
        names: &["ruby", "rb"],
        line_comments: &["#"],
        quotes: "\"'",
        keywords: "alias and begin break case class def do else elsif end ensure false for if in module next nil not or redo require rescue retry return self super then true undef unless until when while yield",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["php"],
        line_comments: &["//", "#"],
        block_comment: C_COMMENT,
        quotes: "\"'",
        keywords: "abstract array as break case catch class const continue default do echo else elseif extends false final finally fn for foreach function global if implements include instanceof interface match namespace new null private protected public readonly require return static switch this throw trait true try use var while yield",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["lua"],
        line_comments: &["--"],
        block_comment: Some(("--[[", "]]")),
        quotes: "\"'",
        keywords: "and break do else elseif end false for function goto if in local nil not or repeat return then true until while",
        ..PLAIN
    },
    Language {
        names: &["haskell", "hs", "elm"],
        line_comments: &["--"],
        block_comment: Some(("{-", "-}")),
        keywords: "case class data default deriving do else if import in infix instance let module newtype of then type where",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["r"],
        line_comments: &["#"],
        quotes: "\"'",
        keywords: "break else FALSE for function if in Inf library NA NaN next NULL repeat return TRUE while",
        ..PLAIN
    },
    Language {
        names: &["julia", "jl"],
        line_comments: &["#"],
        block_comment: Some(("#=", "=#")),
        long_quotes: &["\"\"\""],
        keywords: "abstract begin break catch const continue do else elseif end export false finally for function global if import in let local macro module mutable nothing quote return struct true try using where while",
        types: true,
        ..PLAIN
    },
    Language {
        names: &["sql", "sqlite", "postgresql", "mysql"],
        line_comments: &["--"],
        block_comment: C_COMMENT,
        quotes: "'\"",
        keywords: "add all alter and as asc begin between by case check commit constraint create cross database default delete desc distinct drop else end exists foreign from full group having if in index inner insert integer into is join key left like limit not null offset on or order outer primary references returning right rollback select set table text then transaction trigger union unique update using values view when where with",
        any_case: true,
        ..PLAIN
    },
    Language {
        names: &["css", "scss", "less"],
        block_comment: C_COMMENT,
        quotes: "\"'",
        keywords: "@media @import @keyframes @font-face @supports @layer @container !important auto none inherit initial unset",
        keys: Some(':'),
        ..PLAIN
    },
    Language {
        names: &["json", "jsonc", "json5"],
        line_comments: &["//"],
        block_comment: C_COMMENT,
        keywords: "true false null",
        keys: Some(':'),
        ..PLAIN
    },
    Language {
        names: &["yaml", "yml"],
        line_comments: &["#"],
        quotes: "\"'",
        keywords: "true false null yes no on off",
        keys: Some(':'),
        ..PLAIN
    },
    Language {
        names: &["toml", "ini", "cfg", "conf", "properties", "desktop"],
        line_comments: &["#", ";"],
        quotes: "\"'",
        long_quotes: &["\"\"\"", "'''"],
        keywords: "true false",
        keys: Some('='),
        ..PLAIN
    },
    Language {
        names: &["dockerfile", "docker"],
        line_comments: &["#"],
        quotes: "\"'",
        keywords: "ADD ARG CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL RUN SHELL USER VOLUME WORKDIR AS",
        ..PLAIN
    },
    Language {
        names: &["makefile", "make", "cmake", "nix"],
        line_comments: &["#"],
        keywords: "define else endef endif export if ifdef ifeq ifndef ifneq include let in with rec inherit then import",
        ..PLAIN
    },
    Language {
        names: &["latex", "tex"],
        line_comments: &["%"],
        quotes: "",
        ..PLAIN
    },
];

/// The language's own words that say what a line of a diff is, and the markup languages, have scanners of their own.
enum Kind {
    Table(&'static Language),
    Markup,
    Diff,
}

fn kind(tag: &str) -> Option<Kind> {
    // ```rust,no_run and ```{.python} name their language first.
    let name = tag
        .trim_start_matches(['{', '.', ' '])
        .split([',', ' ', '{', '}', ':'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match name.as_str() {
        "" => None,
        "html" | "xml" | "svg" | "vue" | "svelte" | "xhtml" => Some(Kind::Markup),
        "diff" | "patch" => Some(Kind::Diff),
        name => LANGUAGES
            .iter()
            .find(|l| l.names.contains(&name))
            .map(Kind::Table),
    }
}

/// The parts of `code` that have a color, in order and never overlapping. Empty for a language that is not known.
pub fn tokens(tag: &str, code: &str) -> Vec<(Range<usize>, Token)> {
    match kind(tag) {
        Some(Kind::Table(language)) => scan(language, code),
        Some(Kind::Markup) => markup(code),
        Some(Kind::Diff) => diff(code),
        None => Vec::new(),
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where the text that starts with `quote` at `at` ends. One that is never closed ends with its line, or with the
/// block when it may be `long`.
fn text_end(code: &str, at: usize, quote: &str, long: bool) -> usize {
    let mut i = at + quote.len();
    while i < code.len() {
        let rest = &code[i..];
        if rest.starts_with(quote) {
            return i + quote.len();
        }
        let Some(c) = rest.chars().next() else { break };
        if c == '\n' && !long {
            return i;
        }
        i += c.len_utf8();
        if c == '\\'
            && let Some(next) = code[i..].chars().next()
            && (long || next != '\n')
        {
            i += next.len_utf8();
        }
    }
    code.len()
}

fn line_end(code: &str, at: usize) -> usize {
    code[at..].find('\n').map_or(code.len(), |n| at + n)
}

/// Whether a key's sign follows at `at`, after spaces.
fn is_key(code: &str, at: usize, sign: Option<char>) -> bool {
    let Some(sign) = sign else { return false };
    let mut rest = code[at..].trim_start_matches([' ', '\t']).chars();
    // In YAML and CSS a colon that is part of a word (a URL, `a:hover`) is followed by something else.
    rest.next() == Some(sign)
        && (sign != ':'
            || rest
                .next()
                .is_none_or(|c| c.is_whitespace() || "\"'[{0123456789".contains(c)))
}

fn scan(language: &Language, code: &str) -> Vec<(Range<usize>, Token)> {
    let keywords: std::collections::HashSet<&str> = language.keywords.split(' ').collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut previous = ' ';
    while let Some(c) = code[i..].chars().next() {
        let rest = &code[i..];
        let start = i;
        let mut found = None;
        if let Some((open, close)) = language.block_comment
            && rest.starts_with(open)
        {
            i = rest[open.len()..]
                .find(close)
                .map_or(code.len(), |n| start + open.len() + n + close.len());
            found = Some(Token::Comment);
        } else if language.line_comments.iter().any(|m| rest.starts_with(m))
            // `#` and `;` in the middle of a word are part of it (`a#b`, `$#`).
            && (previous.is_whitespace() || !"#;".contains(c))
        {
            i = line_end(code, i);
            found = Some(Token::Comment);
        } else if let Some(quote) = language.long_quotes.iter().find(|q| rest.starts_with(**q)) {
            i = text_end(code, i, quote, true);
            found = Some(Token::Text);
        } else if language.quotes.contains(c) && !previous.is_alphanumeric() {
            i = text_end(code, i, &rest[..c.len_utf8()], false);
            let key = is_key(code, i, language.keys);
            found = Some(if key { Token::Name } else { Token::Text });
        } else if c.is_ascii_digit() {
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(rest.len());
            // `0..10` is two numbers.
            let end = rest[..end].find("..").unwrap_or(end).max(1);
            i += end;
            found = Some(Token::Number);
        } else if is_word(c) || "@#!\\".contains(c) {
            let first = c.len_utf8();
            let dashes = language.keys.is_some();
            let end = rest[first..]
                .find(|c: char| !(is_word(c) || (dashes && "-.".contains(c))))
                .map_or(rest.len(), |n| first + n);
            let word = &rest[..end];
            i += end;
            let lower;
            let looked = if language.any_case {
                lower = word.to_ascii_lowercase();
                lower.as_str()
            } else {
                word
            };
            found = if is_key(code, i, language.keys) {
                Some(Token::Name)
            } else if keywords.contains(looked)
                || (c == '\\' && language.names.contains(&"tex") && end > 1)
            {
                Some(Token::Keyword)
            } else if language.types && c.is_uppercase() {
                Some(Token::Name)
            } else {
                None
            };
        } else {
            i += c.len_utf8();
        }
        if let Some(token) = found {
            out.push((start..i, token));
        }
        previous = code[..i].chars().next_back().unwrap_or(' ');
    }
    out
}

fn markup(code: &str) -> Vec<(Range<usize>, Token)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(at) = code[i..].find('<').map(|n| i + n) {
        let rest = &code[at..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(code.len(), |n| at + n + 3);
            out.push((at..i, Token::Comment));
            continue;
        }
        let name = at + 1 + rest[1..].len() - rest[1..].trim_start_matches(['/', '!', '?']).len();
        let end = code[name..]
            .find(|c: char| !(is_word(c) || "-:.".contains(c)))
            .map_or(code.len(), |n| name + n);
        i = end.max(at + 1);
        if end == name {
            continue;
        }
        out.push((name..end, Token::Keyword));
        // The attributes, up to the end of the tag.
        while let Some(c) = code[i..].chars().next() {
            let start = i;
            match c {
                '>' => break,
                '"' | '\'' => {
                    let quote = if c == '"' { "\"" } else { "'" };
                    i = code[i + 1..]
                        .find(quote)
                        .map_or(code.len(), |n| start + n + 2);
                    out.push((start..i, Token::Text));
                }
                c if is_word(c) => {
                    i = code[i..]
                        .find(|c: char| !(is_word(c) || "-:.@".contains(c)))
                        .map_or(code.len(), |n| start + n);
                    out.push((start..i, Token::Name));
                }
                c => i += c.len_utf8(),
            }
        }
    }
    out
}

fn diff(code: &str) -> Vec<(Range<usize>, Token)> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in code.split_inclusive('\n') {
        let token = match line.as_bytes().first() {
            _ if line.starts_with("+++") || line.starts_with("---") => Some(Token::Comment),
            Some(b'+') => Some(Token::Added),
            Some(b'-') => Some(Token::Removed),
            Some(b'@') => Some(Token::Keyword),
            _ => None,
        };
        let end = at + line.trim_end_matches('\n').len();
        if let Some(token) = token {
            out.push((at..end, token));
        }
        at += line.len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colored parts as `text:Token`, in order.
    fn shown(tag: &str, code: &str) -> Vec<String> {
        tokens(tag, code)
            .into_iter()
            .map(|(range, token)| format!("{}:{token:?}", &code[range]))
            .collect()
    }

    #[test]
    fn a_few_lines_of_common_languages() {
        assert_eq!(
            shown("rust", "let x: Vec<u8> = f(\"a\\\"b\", 1_0); // done"),
            [
                "let:Keyword",
                "Vec:Name",
                "u8:Keyword",
                "\"a\\\"b\":Text",
                "1_0:Number",
                "// done:Comment"
            ]
        );
        assert_eq!(
            shown("rust", "fn f<'a>(s: &'a str) { 0..10 }"),
            ["fn:Keyword", "str:Keyword", "0:Number", "10:Number"],
            "a lifetime is not a text"
        );
        assert_eq!(
            shown(
                "py",
                "def f():\n  \"\"\"two\nlines\"\"\"\n  return None # end"
            ),
            [
                "def:Keyword",
                "\"\"\"two\nlines\"\"\":Text",
                "return:Keyword",
                "None:Keyword",
                "# end:Comment"
            ]
        );
        assert_eq!(
            shown("SQL", "SELECT a FROM t -- all"),
            ["SELECT:Keyword", "FROM:Keyword", "-- all:Comment"]
        );
        assert_eq!(
            shown("sh", "echo \"$HOME\" $# # note"),
            ["echo:Keyword", "\"$HOME\":Text", "# note:Comment"]
        );
    }

    #[test]
    fn data_files_show_their_keys() {
        assert_eq!(
            shown("json", "{\"a\": \"b\", \"n\": -1.5, \"ok\": true}"),
            [
                "\"a\":Name",
                "\"b\":Text",
                "\"n\":Name",
                "1.5:Number",
                "\"ok\":Name",
                "true:Keyword"
            ]
        );
        assert_eq!(
            shown("yaml", "site-url: https://x.org # home"),
            ["site-url:Name", "# home:Comment"]
        );
        assert_eq!(
            shown("toml", "[a]\nname = \"x\""),
            ["name:Name", "\"x\":Text"]
        );
    }

    #[test]
    fn markup_and_differences() {
        assert_eq!(
            shown("html", "<!-- c --><a href=\"x\">if</a>"),
            [
                "<!-- c -->:Comment",
                "a:Keyword",
                "href:Name",
                "\"x\":Text",
                "a:Keyword"
            ]
        );
        assert_eq!(
            shown("diff", "--- a\n@@ 1 @@\n-old\n+new\n same"),
            [
                "--- a:Comment",
                "@@ 1 @@:Keyword",
                "-old:Removed",
                "+new:Added"
            ]
        );
    }

    #[test]
    fn an_unknown_language_is_plain() {
        for tag in ["", "nonsense", "text", "mermaid"] {
            assert!(tokens(tag, "let x = 1").is_empty(), "{tag}");
        }
        assert!(!tokens("rust,no_run", "let x").is_empty());
        assert!(!tokens("{.python}", "import x").is_empty());
    }

    #[test]
    fn broken_code_ends_and_its_parts_stay_in_order() {
        let long = "\"'`<!--/*{-é\\".repeat(4000);
        for language in LANGUAGES.iter().map(|l| l.names[0]).chain(["html", "diff"]) {
            for code in [
                "\"never closed",
                "/* never closed",
                "<a b='",
                "é\"é\\",
                "'''",
                "\\",
                "<",
                long.as_str(),
            ] {
                let mut last = 0;
                for (range, _) in tokens(language, code) {
                    assert!(range.start >= last && range.start < range.end, "{language}");
                    assert!(code.get(range.clone()).is_some(), "{language}: {range:?}");
                    last = range.end;
                }
            }
        }
    }
}
