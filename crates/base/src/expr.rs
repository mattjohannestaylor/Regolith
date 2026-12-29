//! The Bases expression language: lexer, parser and AST with byte spans.
//!
//! Formulas and filter strings use a JavaScript-like expression syntax: literals (`'x'`, `"x"`,
//! numbers, `true`, `false`, `null`, regex `/.../flags`), property references (`note.x`, bare `x`,
//! `file.name`, `formula.x`, `this`), member/bracket access, calls and method calls, list and
//! object literals, unary `!`/`-`/`+`, arithmetic, comparisons, boolean `&&`/`||` and parentheses.
//! There is no assignment, `new`, arrow function or statement; calls are restricted to the
//! evaluator's built-in function and method table. Spans are byte offsets into the expression
//! string (after YAML unquoting), so diagnostics point at the token and the editor can highlight it.

use crate::yaml::{SourceMap, Span};

/// A parsing error with a span and 1-based line/column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExprError {
    /// Byte span in the expression string.
    pub span: Span,
    /// Line in the expression string, from 1.
    pub line: u32,
    /// Column in the expression string, from 1.
    pub col: u32,
    /// Message.
    pub message: String,
}

impl ExprError {
    fn at(source: &str, span: Span, message: impl Into<String>) -> ExprError {
        let lc = SourceMap::new(source).line_col(span.start);
        ExprError {
            line: lc.line,
            col: lc.col,
            span,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ExprError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.col, self.message
        )
    }
}

impl std::error::Error for ExprError {}

/// Unary operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    /// `!`
    Not,
    /// `-`
    Neg,
    /// `+`
    Pos,
}

/// Binary operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Rem,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `===`
    StrictEq,
    /// `!==`
    StrictNe,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `&&`
    And,
    /// `||`
    Or,
}

impl BinaryOp {
    /// The source spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Rem => "%",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::StrictEq => "===",
            BinaryOp::StrictNe => "!==",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
        }
    }
}

/// An object literal field.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectField {
    /// Key text.
    pub key: String,
    /// Span of the key.
    pub key_span: Span,
    /// Value expression.
    pub value: Expr,
}

/// The expression tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    /// Node kind.
    pub kind: ExprKind,
    /// Span of the whole expression node.
    pub span: Span,
}

impl Expr {
    /// Whole node span.
    pub fn span(&self) -> Span {
        self.span
    }
}

/// Expression node kinds.
#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    /// `null`
    Null,
    /// `true` / `false`
    Bool(bool),
    /// Numeric literal.
    Number(f64),
    /// String literal (decoded).
    String(String),
    /// Regex literal with pattern and flags.
    Regex {
        /// Pattern body (without the slashes).
        pattern: String,
        /// Flags (`g`, `i`, `m`, `s`, `u`).
        flags: String,
    },
    /// Identifier/property reference.
    Ident(String),
    /// `this`
    This,
    /// List literal.
    List(Vec<Expr>),
    /// Object literal.
    Object(Vec<ObjectField>),
    /// Unary operation.
    Unary {
        /// Operator.
        op: UnaryOp,
        /// Operand.
        expr: Box<Expr>,
    },
    /// Binary operation.
    Binary {
        /// Operator.
        op: BinaryOp,
        /// Left operand.
        left: Box<Expr>,
        /// Right operand.
        right: Box<Expr>,
    },
    /// `object.property`
    Member {
        /// Object expression.
        object: Box<Expr>,
        /// Property name.
        property: String,
        /// Span of the property identifier.
        property_span: Span,
    },
    /// `object[index]`
    Index {
        /// Object expression.
        object: Box<Expr>,
        /// Index expression.
        index: Box<Expr>,
    },
    /// `callee(arg, ...)`
    Call {
        /// Function expression (an identifier or a member).
        callee: Box<Expr>,
        /// Argument expressions.
        args: Vec<Expr>,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum TokKind {
    Number(f64),
    String(String),
    Regex { pattern: String, flags: String },
    Ident(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Dot,
    Colon,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Bang,
    EqEq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    End,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokKind,
    span: Span,
}

/// Parse an expression string into its AST. A parse error carries the line, column and span.
pub fn parse_expr(source: &str) -> Result<Expr, ExprError> {
    let tokens = lex(source)?;
    let mut parser = Parser {
        source,
        tokens,
        index: 0,
        depth: 0,
    };
    let expr = parser.parse_or()?;
    let tok = parser.peek();
    if tok.kind != TokKind::End {
        return Err(ExprError::at(
            source,
            tok.span,
            "unexpected extra tokens after the expression",
        ));
    }
    Ok(expr)
}

/// Collect the `formula.<name>` references in an expression, for dependency analysis.
pub fn formula_references(expr: &Expr, out: &mut Vec<(String, Span)>) {
    match &expr.kind {
        ExprKind::Member {
            object,
            property,
            property_span,
        } => {
            if let ExprKind::Ident(name) = &object.kind
                && name.as_str() == "formula"
            {
                out.push((property.clone(), *property_span));
            }
            formula_references(object, out);
        }
        ExprKind::Index { object, index } => {
            if let ExprKind::Ident(name) = &object.kind
                && name.as_str() == "formula"
                && let ExprKind::String(s) = &index.kind
            {
                out.push((s.clone(), index.span));
            }
            formula_references(object, out);
            formula_references(index, out);
        }
        ExprKind::List(items) => {
            for item in items {
                formula_references(item, out);
            }
        }
        ExprKind::Object(fields) => {
            for f in fields {
                formula_references(&f.value, out);
            }
        }
        ExprKind::Unary { expr, .. } => formula_references(expr, out),
        ExprKind::Binary { left, right, .. } => {
            formula_references(left, out);
            formula_references(right, out);
        }
        ExprKind::Call { callee, args } => {
            formula_references(callee, out);
            for a in args {
                formula_references(a, out);
            }
        }
        _ => {}
    }
}

fn lex(source: &str) -> Result<Vec<Token>, ExprError> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut allow_regex = true;
    while i < bytes.len() {
        // Skip whitespace (including newlines, so multi-line expressions work).
        let c = source[i..].chars().next().unwrap_or('\0');
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        let start = i;
        let kind = match c {
            '(' => {
                i += 1;
                allow_regex = true;
                TokKind::LParen
            }
            ')' => {
                i += 1;
                allow_regex = false;
                TokKind::RParen
            }
            '[' => {
                i += 1;
                allow_regex = true;
                TokKind::LBracket
            }
            ']' => {
                i += 1;
                allow_regex = false;
                TokKind::RBracket
            }
            '{' => {
                i += 1;
                allow_regex = true;
                TokKind::LBrace
            }
            '}' => {
                i += 1;
                allow_regex = false;
                TokKind::RBrace
            }
            ',' => {
                i += 1;
                allow_regex = true;
                TokKind::Comma
            }
            '.' => {
                if bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                    let (n, end) = scan_number(source, i)?;
                    i = end;
                    allow_regex = false;
                    TokKind::Number(n)
                } else {
                    i += 1;
                    allow_regex = false;
                    TokKind::Dot
                }
            }
            ':' => {
                i += 1;
                allow_regex = true;
                TokKind::Colon
            }
            '?' => {
                i += 1;
                allow_regex = true;
                TokKind::Question
            }
            '+' => {
                i += 1;
                allow_regex = true;
                TokKind::Plus
            }
            '-' => {
                i += 1;
                allow_regex = true;
                TokKind::Minus
            }
            '*' => {
                i += 1;
                allow_regex = true;
                TokKind::Star
            }
            '%' => {
                i += 1;
                allow_regex = true;
                TokKind::Percent
            }
            '/' => {
                if allow_regex {
                    let (pattern, flags, end) = scan_regex(source, i)?;
                    i = end;
                    allow_regex = false;
                    TokKind::Regex { pattern, flags }
                } else {
                    i += 1;
                    allow_regex = true;
                    TokKind::Slash
                }
            }
            '!' => {
                if source[i..].starts_with("!==") || source[i..].starts_with("!=") {
                    if source[i..].starts_with("!==") {
                        i += 3;
                        allow_regex = true;
                        TokKind::StrictNe
                    } else {
                        i += 2;
                        allow_regex = true;
                        TokKind::Ne
                    }
                } else {
                    i += 1;
                    allow_regex = true;
                    TokKind::Bang
                }
            }
            '=' => {
                if source[i..].starts_with("===") {
                    i += 3;
                    allow_regex = true;
                    TokKind::StrictEq
                } else if source[i..].starts_with("==") {
                    i += 2;
                    allow_regex = true;
                    TokKind::EqEq
                } else {
                    return Err(ExprError::at(
                        source,
                        Span::new(i, i + 1),
                        "assignment is not allowed in a base expression; use `==` to compare",
                    ));
                }
            }
            '<' => {
                if source[i..].starts_with("<=") {
                    i += 2;
                    allow_regex = true;
                    TokKind::Le
                } else {
                    i += 1;
                    allow_regex = true;
                    TokKind::Lt
                }
            }
            '>' => {
                if source[i..].starts_with(">=") {
                    i += 2;
                    allow_regex = true;
                    TokKind::Ge
                } else {
                    i += 1;
                    allow_regex = true;
                    TokKind::Gt
                }
            }
            '&' => {
                if source[i..].starts_with("&&") {
                    i += 2;
                    allow_regex = true;
                    TokKind::AndAnd
                } else {
                    return Err(ExprError::at(
                        source,
                        Span::new(i, i + 1),
                        "unexpected `&`; use `&&` for boolean and",
                    ));
                }
            }
            '|' => {
                if source[i..].starts_with("||") {
                    i += 2;
                    allow_regex = true;
                    TokKind::OrOr
                } else {
                    return Err(ExprError::at(
                        source,
                        Span::new(i, i + 1),
                        "unexpected `|`; use `||` for boolean or",
                    ));
                }
            }
            '"' | '\'' => {
                let (s, end) = scan_string(source, i)?;
                i = end;
                allow_regex = false;
                TokKind::String(s)
            }
            '0'..='9' => {
                let (n, end) = scan_number(source, i)?;
                i = end;
                allow_regex = false;
                TokKind::Number(n)
            }
            _ if is_ident_start(c) => {
                let mut j = i + c.len_utf8();
                while j < bytes.len() {
                    let ch = source[j..].chars().next().unwrap_or('\0');
                    if is_ident_continue(ch) {
                        j += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                let name = source[i..j].to_string();
                i = j;
                allow_regex = false;
                TokKind::Ident(name)
            }
            _ => {
                return Err(ExprError::at(
                    source,
                    Span::new(start, start + c.len_utf8()),
                    format!("unexpected character `{c}`"),
                ));
            }
        };
        out.push(Token {
            kind,
            span: Span::new(start, i),
        });
    }
    out.push(Token {
        kind: TokKind::End,
        span: Span::new(source.len(), source.len()),
    });
    Ok(out)
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c == '$' || c.is_alphabetic()
}

fn is_ident_continue(c: char) -> bool {
    c == '_' || c == '$' || c.is_alphanumeric()
}

fn scan_number(source: &str, start: usize) -> Result<(f64, usize), ExprError> {
    let bytes = source.as_bytes();
    let mut i = start;
    if bytes[i] == b'0' && matches!(bytes.get(i + 1), Some(b'x' | b'X')) {
        i += 2;
        let hex_start = i;
        while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
            i += 1;
        }
        if i == hex_start {
            return Err(ExprError::at(
                source,
                Span::new(start, i),
                "hex literal needs digits",
            ));
        }
        let v = u64::from_str_radix(&source[hex_start..i], 16)
            .map_err(|_| ExprError::at(source, Span::new(start, i), "invalid hex number"))?;
        return Ok((v as f64, i));
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        let e = i;
        i += 1;
        if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
            i += 1;
        }
        let digits = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == digits {
            return Err(ExprError::at(
                source,
                Span::new(start, i.max(e + 1)),
                "exponent needs digits",
            ));
        }
    }
    let text = &source[start..i];
    let value = text.parse::<f64>().map_err(|_| {
        ExprError::at(
            source,
            Span::new(start, i),
            format!("invalid number `{text}`"),
        )
    })?;
    Ok((value, i))
}

fn scan_string(source: &str, start: usize) -> Result<(String, usize), ExprError> {
    let bytes = source.as_bytes();
    let quote = bytes[start];
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        let c = source[i..].chars().next().unwrap_or('\0');
        if c == quote as char {
            return Ok((out, i + 1));
        }
        if c == '\n' {
            return Err(ExprError::at(
                source,
                Span::new(start, i),
                "unterminated string literal",
            ));
        }
        if c == '\\' {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            let esc = source[i..].chars().next().unwrap_or('\0');
            i += esc.len_utf8();
            match esc {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'v' => out.push('\u{b}'),
                '0' => out.push('\0'),
                '\\' => out.push('\\'),
                '\'' => out.push('\''),
                '"' => out.push('"'),
                '\n' => {
                    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
                        i += 1;
                    }
                }
                'x' => {
                    if i + 2 > bytes.len() {
                        return Err(ExprError::at(
                            source,
                            Span::new(start, i),
                            "short \\x escape",
                        ));
                    }
                    let v = u32::from_str_radix(&source[i..i + 2], 16).map_err(|_| {
                        ExprError::at(source, Span::new(i, i + 2), "invalid \\x escape")
                    })?;
                    out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                    i += 2;
                }
                'u' => {
                    if source[i..].starts_with('{') {
                        if let Some(close) = source[i..].find('}') {
                            let hex = &source[i + 1..i + close];
                            let v = u32::from_str_radix(hex, 16).map_err(|_| {
                                ExprError::at(
                                    source,
                                    Span::new(i, i + close + 1),
                                    "invalid \\u{} escape",
                                )
                            })?;
                            out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                            i += close + 1;
                        } else {
                            return Err(ExprError::at(
                                source,
                                Span::new(start, i),
                                "unclosed \\u{...} escape",
                            ));
                        }
                    } else {
                        if i + 4 > bytes.len() {
                            return Err(ExprError::at(
                                source,
                                Span::new(start, i),
                                "short \\u escape",
                            ));
                        }
                        let v = u32::from_str_radix(&source[i..i + 4], 16).map_err(|_| {
                            ExprError::at(source, Span::new(i, i + 4), "invalid \\u escape")
                        })?;
                        out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                        i += 4;
                    }
                }
                other => {
                    // JavaScript keeps the character for unknown escapes.
                    out.push(other);
                }
            }
            continue;
        }
        out.push(c);
        i += c.len_utf8();
    }
    Err(ExprError::at(
        source,
        Span::new(start, source.len()),
        "unterminated string literal",
    ))
}

fn scan_regex(source: &str, start: usize) -> Result<(String, String, usize), ExprError> {
    let bytes = source.as_bytes();
    let mut i = start + 1;
    let mut pattern = String::new();
    let mut in_class = false;
    let mut closed = false;
    while i < bytes.len() {
        let c = source[i..].chars().next().unwrap_or('\0');
        if c == '\n' {
            return Err(ExprError::at(
                source,
                Span::new(start, i),
                "unterminated regex literal",
            ));
        }
        if c == '\\' {
            pattern.push(c);
            i += 1;
            if i < bytes.len() {
                let n = source[i..].chars().next().unwrap_or('\0');
                pattern.push(n);
                i += n.len_utf8();
            }
            continue;
        }
        if c == '[' {
            in_class = true;
            pattern.push(c);
            i += 1;
            continue;
        }
        if c == ']' && in_class {
            in_class = false;
            pattern.push(c);
            i += 1;
            continue;
        }
        if c == '/' && !in_class {
            i += 1;
            closed = true;
            break;
        }
        pattern.push(c);
        i += c.len_utf8();
    }
    if !closed {
        return Err(ExprError::at(
            source,
            Span::new(start, source.len()),
            "unterminated regex literal",
        ));
    }
    let flag_start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    let flags = source[flag_start..i].to_string();
    let mut seen = Vec::new();
    for f in flags.chars() {
        if !matches!(f, 'g' | 'i' | 'm' | 's' | 'u') {
            if matches!(f, 'y' | 'd' | 'v') {
                return Err(ExprError::at(
                    source,
                    Span::new(flag_start, i),
                    format!("regex flag `{f}` is not supported"),
                ));
            }
            return Err(ExprError::at(
                source,
                Span::new(flag_start, i),
                format!("unknown regex flag `{f}`"),
            ));
        }
        if seen.contains(&f) {
            return Err(ExprError::at(
                source,
                Span::new(flag_start, i),
                format!("duplicate regex flag `{f}`"),
            ));
        }
        seen.push(f);
    }
    Ok((pattern, flags, i))
}

/// Maximum nesting depth accepted by the expression parser (parentheses, collections, calls and
/// prefix operators), so hostile formulas cannot exhaust the stack.
pub const MAX_EXPR_DEPTH: u32 = 64;

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    index: usize,
    depth: u32,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        &self.tokens[self.index.min(self.tokens.len() - 1)]
    }

    fn peek_kind(&self) -> &TokKind {
        &self.peek().kind
    }

    fn bump(&mut self) -> Token {
        let t = self.peek().clone();
        if self.index < self.tokens.len() - 1 {
            self.index += 1;
        }
        t
    }

    fn expect(&mut self, kind: TokKind, what: &str) -> Result<Token, ExprError> {
        if std::mem::discriminant(self.peek_kind()) == std::mem::discriminant(&kind) {
            Ok(self.bump())
        } else {
            let t = self.peek().clone();
            Err(ExprError::at(
                self.source,
                t.span,
                format!("expected {what}"),
            ))
        }
    }

    fn spanned(&self, kind: ExprKind, span: Span) -> Expr {
        Expr { kind, span }
    }

    fn enter_depth(&mut self) -> Result<(), ExprError> {
        if self.depth >= MAX_EXPR_DEPTH {
            let span = self.peek().span;
            return Err(ExprError::at(
                self.source,
                span,
                format!("expression is nested too deeply (limit {MAX_EXPR_DEPTH})"),
            ));
        }
        self.depth += 1;
        Ok(())
    }

    fn parse_or(&mut self) -> Result<Expr, ExprError> {
        self.enter_depth()?;
        let result = self.parse_or_inner();
        self.depth -= 1;
        result
    }

    fn parse_or_inner(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.parse_and()?;
        while self.peek_kind() == &TokKind::OrOr {
            self.bump();
            let right = self.parse_and()?;
            let span = Span::new(left.span.start, right.span.end);
            left = self.spanned(
                ExprKind::Binary {
                    op: BinaryOp::Or,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.parse_equality()?;
        while self.peek_kind() == &TokKind::AndAnd {
            self.bump();
            let right = self.parse_equality()?;
            let span = Span::new(left.span.start, right.span.end);
            left = self.spanned(
                ExprKind::Binary {
                    op: BinaryOp::And,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.parse_relational()?;
        loop {
            let op = match self.peek_kind() {
                TokKind::EqEq => BinaryOp::Eq,
                TokKind::Ne => BinaryOp::Ne,
                TokKind::StrictEq => BinaryOp::StrictEq,
                TokKind::StrictNe => BinaryOp::StrictNe,
                _ => break,
            };
            self.bump();
            let right = self.parse_relational()?;
            let span = Span::new(left.span.start, right.span.end);
            left = self.spanned(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_relational(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.parse_additive()?;
        loop {
            let op = match self.peek_kind() {
                TokKind::Lt => BinaryOp::Lt,
                TokKind::Le => BinaryOp::Le,
                TokKind::Gt => BinaryOp::Gt,
                TokKind::Ge => BinaryOp::Ge,
                _ => break,
            };
            self.bump();
            let right = self.parse_additive()?;
            let span = Span::new(left.span.start, right.span.end);
            left = self.spanned(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = match self.peek_kind() {
                TokKind::Plus => BinaryOp::Add,
                TokKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.bump();
            let right = self.parse_multiplicative()?;
            let span = Span::new(left.span.start, right.span.end);
            left = self.spanned(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, ExprError> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek_kind() {
                TokKind::Star => BinaryOp::Mul,
                TokKind::Slash => BinaryOp::Div,
                TokKind::Percent => BinaryOp::Rem,
                _ => break,
            };
            self.bump();
            let right = self.parse_unary()?;
            let span = Span::new(left.span.start, right.span.end);
            left = self.spanned(
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            );
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, ExprError> {
        self.enter_depth()?;
        let result = self.parse_unary_inner();
        self.depth -= 1;
        result
    }

    fn parse_unary_inner(&mut self) -> Result<Expr, ExprError> {
        let start = self.peek().span.start;
        let op = match self.peek_kind() {
            TokKind::Bang => Some(UnaryOp::Not),
            TokKind::Minus => Some(UnaryOp::Neg),
            TokKind::Plus => Some(UnaryOp::Pos),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            let expr = self.parse_unary()?;
            let end = expr.span.end;
            return Ok(self.spanned(
                ExprKind::Unary {
                    op,
                    expr: Box::new(expr),
                },
                Span::new(start, end),
            ));
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, ExprError> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek_kind().clone() {
                TokKind::Dot => {
                    self.bump();
                    let t = self.bump();
                    let name = match t.kind {
                        TokKind::Ident(s) => s,
                        _ => {
                            return Err(ExprError::at(
                                self.source,
                                t.span,
                                "expected a property name after `.`",
                            ));
                        }
                    };
                    let span = Span::new(expr.span.start, t.span.end);
                    expr = self.spanned(
                        ExprKind::Member {
                            object: Box::new(expr),
                            property: name,
                            property_span: t.span,
                        },
                        span,
                    );
                }
                TokKind::LBracket => {
                    self.bump();
                    let index = self.parse_or()?;
                    let close = self.expect(TokKind::RBracket, "`]`")?;
                    let span = Span::new(expr.span.start, close.span.end);
                    expr = self.spanned(
                        ExprKind::Index {
                            object: Box::new(expr),
                            index: Box::new(index),
                        },
                        span,
                    );
                }
                TokKind::LParen => {
                    self.bump();
                    let mut args = Vec::new();
                    if self.peek_kind() != &TokKind::RParen {
                        loop {
                            args.push(self.parse_or()?);
                            if self.peek_kind() == &TokKind::Comma {
                                self.bump();
                                if self.peek_kind() == &TokKind::RParen {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                    let close = self.expect(TokKind::RParen, "`)`")?;
                    let span = Span::new(expr.span.start, close.span.end);
                    expr = self.spanned(
                        ExprKind::Call {
                            callee: Box::new(expr),
                            args,
                        },
                        span,
                    );
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ExprError> {
        let t = self.peek().clone();
        match t.kind {
            TokKind::Number(n) => {
                self.bump();
                Ok(self.spanned(ExprKind::Number(n), t.span))
            }
            TokKind::String(s) => {
                self.bump();
                Ok(self.spanned(ExprKind::String(s), t.span))
            }
            TokKind::Regex { pattern, flags } => {
                self.bump();
                Ok(self.spanned(ExprKind::Regex { pattern, flags }, t.span))
            }
            TokKind::Ident(ref name) => {
                self.bump();
                let kind = match name.as_str() {
                    "true" => ExprKind::Bool(true),
                    "false" => ExprKind::Bool(false),
                    "null" => ExprKind::Null,
                    "this" => ExprKind::This,
                    _ => ExprKind::Ident(name.clone()),
                };
                Ok(self.spanned(kind, t.span))
            }
            TokKind::LParen => {
                self.bump();
                let inner = self.parse_or()?;
                let close = self.expect(TokKind::RParen, "`)`")?;
                // Keep the inner expression's span but extend it to the parenthesis group.
                Ok(Expr {
                    span: Span::new(t.span.start, close.span.end),
                    ..inner
                })
            }
            TokKind::LBracket => {
                self.bump();
                let mut items = Vec::new();
                if self.peek_kind() != &TokKind::RBracket {
                    loop {
                        items.push(self.parse_or()?);
                        if self.peek_kind() == &TokKind::Comma {
                            self.bump();
                            if self.peek_kind() == &TokKind::RBracket {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                let close = self.expect(TokKind::RBracket, "`]`")?;
                Ok(self.spanned(
                    ExprKind::List(items),
                    Span::new(t.span.start, close.span.end),
                ))
            }
            TokKind::LBrace => {
                self.bump();
                let mut fields = Vec::new();
                if self.peek_kind() != &TokKind::RBrace {
                    loop {
                        let key_tok = self.bump();
                        let key = match key_tok.kind {
                            TokKind::String(s) | TokKind::Ident(s) => s,
                            TokKind::Number(n) => n.to_string(),
                            _ => {
                                return Err(ExprError::at(
                                    self.source,
                                    key_tok.span,
                                    "expected a string or identifier key in an object literal",
                                ));
                            }
                        };
                        self.expect(TokKind::Colon, "`:` after an object key")?;
                        let value = self.parse_or()?;
                        fields.push(crate::expr::ObjectField {
                            key,
                            key_span: key_tok.span,
                            value,
                        });
                        if self.peek_kind() == &TokKind::Comma {
                            self.bump();
                            if self.peek_kind() == &TokKind::RBrace {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                let close = self.expect(TokKind::RBrace, "`}`")?;
                Ok(self.spanned(
                    ExprKind::Object(fields),
                    Span::new(t.span.start, close.span.end),
                ))
            }
            TokKind::Question => Err(ExprError::at(
                self.source,
                t.span,
                "the ternary `? :` operator is not supported; use `if(condition, a, b)`",
            )),
            TokKind::End => Err(ExprError::at(self.source, t.span, "expected an expression")),
            _ => Err(ExprError::at(self.source, t.span, "expected an expression")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedence_matches_javascript() {
        let e = parse_expr("1 + 2 * 3 == 7 && !false").expect("parse");
        // root is &&
        match e.kind {
            ExprKind::Binary { op, left, .. } => {
                assert_eq!(op, BinaryOp::And);
                match left.kind {
                    ExprKind::Binary { op, .. } => assert_eq!(op, BinaryOp::Eq),
                    _ => panic!("expected equality"),
                }
            }
            _ => panic!("expected binary"),
        }
    }

    #[test]
    fn regex_and_method_calls_parse() {
        let e = parse_expr("/a\\/b/gi.matches(\"a/b\")").expect("parse");
        match e.kind {
            ExprKind::Call { callee, .. } => match callee.kind {
                ExprKind::Member {
                    object, property, ..
                } => {
                    assert_eq!(property, "matches");
                    assert!(matches!(
                        object.kind,
                        ExprKind::Regex { ref pattern, ref flags }
                            if pattern == "a\\/b" && flags == "gi"
                    ));
                }
                _ => panic!("expected member call"),
            },
            _ => panic!("expected call"),
        }
    }

    #[test]
    fn errors_carry_line_and_column() {
        let err = parse_expr("a +").expect_err("bad");
        assert_eq!(err.line, 1);
        let err = parse_expr("a\n &&").expect_err("bad");
        assert_eq!(err.line, 2);
    }
}
