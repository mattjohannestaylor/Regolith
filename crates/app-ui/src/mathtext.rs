//! The LaTeX side of the formula editor (D360): the text of a formula built in the visual editor, and whether a
//! formula can be opened there without losing anything.
//!
//! The visual editor knows symbols, fractions, roots, scripts, accents, brackets and matrices. LaTeX knows far more.
//! A formula is opened there only when what the editor would write back draws the same picture; any other is edited
//! as text.

use ratex_gpui::editor::model::{Atom, Row};
use regolith_markdown_render_diagrams::{MATH_EM, MathBackend, Renderer, Theme};

use crate::noteprint::Formula;
use crate::printing::{scaled, svg_drawing};

/// Relations and operators written with a space on both sides.
const SPACED: [&str; 27] = [
    "+",
    "-",
    "=",
    "<",
    ">",
    "\\pm",
    "\\mp",
    "\\times",
    "\\div",
    "\\cdot",
    "\\le",
    "\\leq",
    "\\ge",
    "\\geq",
    "\\ne",
    "\\neq",
    "\\approx",
    "\\equiv",
    "\\sim",
    "\\to",
    "\\rightarrow",
    "\\in",
    "\\subset",
    "\\cup",
    "\\cap",
    "\\land",
    "\\lor",
];

/// Commands that define something, or a comment: the picture does not show them, so they would be lost unseen.
const UNSEEN: [&str; 7] = [
    "\\def",
    "\\gdef",
    "\\edef",
    "\\xdef",
    "\\let",
    "\\newcommand",
    "\\label",
];

fn neutral() -> Theme {
    Theme {
        id: "formula-check".into(),
        foreground: "#000000".into(),
        background: "#ffffff".into(),
    }
}

/// A formula for paper; `None` when it cannot be typeset whole.
pub fn for_paper(tex: &str, block: bool) -> Option<Formula> {
    let theme = Theme {
        id: "print".into(),
        foreground: "#1a1a1a".into(),
        background: "#ffffff".into(),
    };
    let formula = MathBackend.render_math(tex, block, &theme).ok()?;
    let drawing = svg_drawing(&formula.svg, &theme)
        .ok()
        .filter(|d| d.unsupported == 0)?;
    let em = 1.0 / MATH_EM;
    Some(Formula {
        width: drawing.width * em,
        height: drawing.height * em,
        baseline: formula.baseline.map(|b| b * em),
        ops: drawing.ops.iter().map(|op| scaled(op, em)).collect(),
    })
}

fn picture(tex: &str) -> Option<String> {
    MathBackend
        .render_math(tex, true, &neutral())
        .ok()
        .map(|r| r.svg)
}

/// Whether `text` ends with a command such as `\alpha`, which the next letter would run into.
fn ends_with_command(text: &str) -> bool {
    let letters = text
        .bytes()
        .rev()
        .take_while(u8::is_ascii_alphabetic)
        .count();
    letters > 0 && text[..text.len() - letters].ends_with('\\')
}

/// The LaTeX of `row`, as a person would write it: `x^2 + \frac{a}{b}`. An empty slot is `{}`.
pub fn latex_of(row: &Row) -> String {
    write_row(row, true)
}

fn write_row(row: &Row, spaced: bool) -> String {
    let mut out = String::new();
    let mut after_operand = false;
    let mut after_script = false;
    for atom in &row.atoms {
        let is_script = matches!(atom, Atom::SupSub { .. });
        if is_script && after_script {
            // Two scripts in a row have no common base: LaTeX refuses `x^2^3`.
            out.push_str("{}");
        }
        let text = write_atom(atom);
        let operator = matches!(atom, Atom::Sym(s) if SPACED.contains(&s.as_str()));
        if operator && spaced && after_operand {
            out.push(' ');
            out.push_str(&text);
            out.push(' ');
        } else {
            let runs_on = text.starts_with(|c: char| c.is_ascii_alphabetic());
            if runs_on && ends_with_command(&out) {
                out.push(' ');
            }
            out.push_str(&text);
        }
        after_operand = !operator;
        after_script = is_script;
    }
    out.trim_end().to_string()
}

fn write_atom(atom: &Atom) -> String {
    let inner = |row: &Row| write_row(row, true);
    match atom {
        Atom::Frac { num, den } => format!("\\frac{{{}}}{{{}}}", inner(num), inner(den)),
        Atom::Sqrt {
            radicand,
            index: None,
        } => format!("\\sqrt{{{}}}", inner(radicand)),
        Atom::Sqrt {
            radicand,
            index: Some(index),
        } => format!("\\sqrt[{}]{{{}}}", inner(index), inner(radicand)),
        Atom::Accent { accent, base } => format!("{accent}{{{}}}", inner(base)),
        Atom::Delim { open, body, close } => {
            let body = inner(body);
            let gap = if ends_with_command(open) && body.starts_with(|c: char| c.is_alphabetic()) {
                " "
            } else {
                ""
            };
            format!("\\left{open}{gap}{body}\\right{close}")
        }
        Atom::Matrix { rows } => {
            let lines: Vec<String> = rows
                .iter()
                .map(|cells| cells.iter().map(inner).collect::<Vec<_>>().join(" & "))
                .collect();
            format!(
                "\\begin{{pmatrix}} {} \\end{{pmatrix}}",
                lines.join(" \\\\ ")
            )
        }
        Atom::SupSub { sup, sub } => {
            let mut out = String::new();
            for (mark, row) in [('_', sub), ('^', sup)] {
                let Some(row) = row else { continue };
                let primes = mark == '^' && !row.is_empty();
                if primes && row.atoms.iter().all(|a| *a == Atom::Sym("\\prime".into())) {
                    out.extend(row.atoms.iter().map(|_| '\''));
                    continue;
                }
                let text = write_row(row, false);
                out.push(mark);
                if text.chars().count() == 1 {
                    out.push_str(&text);
                } else {
                    out.push_str(&format!("{{{text}}}"));
                }
            }
            out
        }
        symbol @ Atom::Sym(_) => symbol.to_latex(),
    }
}

/// `source` for the visual editor, or `None` when something in it would be lost there.
pub fn visual(source: &str) -> Option<Row> {
    if source.trim().is_empty() {
        return Some(Row::new());
    }
    let comment = source
        .match_indices('%')
        .any(|(at, _)| !source[..at].ends_with('\\'));
    if comment || UNSEEN.iter().any(|command| source.contains(command)) {
        return None;
    }
    let before = picture(source)?;
    let row = ratex_gpui::parse_latex(source);
    (picture(&latex_of(&row))? == before).then_some(row)
}

/// Why `source` cannot stand in a note, if it cannot: what LaTeX says about it, or a sign that would end it early.
pub fn problem(source: &str, block: bool) -> Option<Problem> {
    if source.trim().is_empty() {
        return Some(Problem::Empty);
    }
    let mut escaped = false;
    for c in source.chars() {
        if c == '$' && !escaped {
            return Some(Problem::Dollar);
        }
        escaped = c == '\\' && !escaped;
    }
    MathBackend
        .render_math(source, block, &neutral())
        .err()
        .map(|e| Problem::Latex {
            message: e.message,
            place: e.line.zip(e.column),
        })
}

/// See [`problem`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Nothing is typed.
    Empty,
    /// A `$` that is not written `\$`.
    Dollar,
    /// LaTeX cannot read or draw it.
    Latex {
        /// What is wrong, in LaTeX's words.
        message: String,
        /// The line and column, from 1.
        place: Option<(u32, u32)>,
    },
}

/// The change that puts `source` into `text` in place of `range`, as a formula in a line or as a block of its own.
/// Returns the text to put there and where the caret goes in it.
pub fn placed(
    text: &str,
    range: std::ops::Range<usize>,
    source: &str,
    block: bool,
) -> (String, usize) {
    if !block {
        let line: Vec<&str> = source.split_whitespace().collect();
        // Only line breaks are folded: other spaces are the person's.
        let one = if source.contains('\n') {
            line.join(" ")
        } else {
            source.trim().to_string()
        };
        let put = format!("${one}$");
        let caret = put.len();
        return (put, caret);
    }
    let before = &text[..range.start];
    let after = &text[range.end..];
    // A block starts on a line of its own, and the text after it starts on a new one.
    let lead = if before.is_empty() || before.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let tail = if after.starts_with('\n') { "" } else { "\n" };
    let put = format!("{lead}$$\n{}\n$$", source.trim());
    let caret = put.len() + 1;
    (format!("{put}{tail}"), caret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_for_paper_is_whole_and_stands_on_its_baseline() {
        let line = for_paper(
            "\\sqrt{\\frac{a}{b}} + \\hat{\\alpha} \\le \\overrightarrow{AB}",
            false,
        )
        .unwrap();
        assert!(
            line.ops.len() > 8,
            "every letter and rule: {}",
            line.ops.len()
        );
        let baseline = line.baseline.unwrap();
        assert!(0.5 < baseline && baseline < line.height, "{baseline}");
        assert!(
            line.width > 4.0 && line.width < 12.0,
            "in em: {}",
            line.width
        );
        assert!(for_paper("x", true).unwrap().baseline.is_none());
        assert!(for_paper("\\nosuch{", false).is_none());
    }

    #[test]
    fn a_formula_is_written_the_way_a_person_writes_it() {
        for (source, written) in [
            ("x ^ { 2 } + y^2=z^{2}", "x^2 + y^2 = z^2"),
            (
                "\\frac{-b \\pm \\sqrt{b^2-4ac}}{2a}",
                "\\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}",
            ),
            ("\\sum_{i=1}^{n} i", "\\sum_{i=1}^ni"),
            ("\\alpha x+\\beta", "\\alpha x + \\beta"),
            ("e^{i\\pi}", "e^{i\\pi}"),
            ("f'(x)", "f'(x)"),
            ("\\sqrt[3]{x}", "\\sqrt[3]{x}"),
            ("\\hat{x}", "\\hat{x}"),
        ] {
            let row = ratex_gpui::parse_latex(source);
            assert_eq!(latex_of(&row), written, "{source}");
        }
        assert_eq!(latex_of(&Row::new()), "");
    }

    #[test]
    fn a_typed_slash_makes_a_fraction_of_the_term_before_it() {
        for (typed, written) in [
            ("a/b", "\\frac{a}{b}"),
            ("1+2x/3", "1 + \\frac{2x}{3}"),
            ("/2", "\\frac{2}{}"),
        ] {
            let mut row = Row::new();
            let mut cursor = ratex_gpui::editor::cursor::Cursor::start();
            for c in typed.chars() {
                ratex_gpui::editor::input::type_char(&mut row, &mut cursor, c);
            }
            assert_eq!(latex_of(&row), written, "{typed}");
        }
    }

    #[test]
    fn what_the_visual_editor_writes_draws_the_same() {
        for source in [
            "x^2 + y^2 = z^2",
            "\\frac{a}{b} + \\sqrt{x}",
            "\\int_0^1 x \\, dx",
            "\\int_0^\\infty e^{-x} dx",
            "\\left( \\frac{a}{b} \\right)^2",
            "\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}",
            "\\lim_{x \\to 0} x",
            "\\hat{x} + \\vec{v}",
            "f''(x)",
            "a_{ij}^{2}",
        ] {
            let Some(row) = visual(source) else {
                assert_eq!(source, "\\int_0^1 x \\, dx", "opens: {source}");
                continue;
            };
            assert_eq!(picture(&latex_of(&row)), picture(source), "{source}");
        }
    }

    #[test]
    fn a_formula_the_visual_editor_would_damage_stays_text() {
        for source in [
            "\\mathbb{R}",
            "\\text{speed} = v",
            "\\begin{aligned} a &= b \\\\ c &= d \\end{aligned}",
            "\\begin{bmatrix} a \\\\ b \\end{bmatrix}",
            "\\binom{n}{k}",
            "\\color{red} x",
            "a % why",
            "\\def\\x{1} \\x",
            "\\frac{a",
        ] {
            assert_eq!(visual(source), None, "{source}");
        }
        assert!(visual("50 \\%").is_some(), "an escaped % is a sign");
    }

    #[test]
    fn scripts_without_a_base_and_empty_slots_stay_valid() {
        let two = |c: &str| Atom::SupSub {
            sup: Some(Row::syms(c)),
            sub: None,
        };
        let row = Row {
            atoms: vec![Atom::Sym("x".into()), two("2"), two("3")],
        };
        assert_eq!(latex_of(&row), "x^2{}^3");
        assert!(picture(&latex_of(&row)).is_some());
        let empty = Row {
            atoms: vec![Atom::Frac {
                num: Row::syms("a"),
                den: Row::new(),
            }],
        };
        assert_eq!(latex_of(&empty), "\\frac{a}{}");
        assert_eq!(ratex_gpui::parse_latex("\\frac{a}{}"), empty);
    }

    #[test]
    fn a_problem_names_its_place() {
        assert_eq!(problem(" \n", false), Some(Problem::Empty));
        assert_eq!(problem("a $ b", false), Some(Problem::Dollar));
        assert_eq!(problem("5 \\$", false), None);
        assert!(matches!(
            problem("\\frac{a", true),
            Some(Problem::Latex { .. })
        ));
    }

    #[test]
    fn a_formula_is_placed_in_a_line_or_on_lines_of_its_own() {
        assert_eq!(placed("ab", 1..1, " x\n+ y ", false).0, "$x + y$");
        let whole = |text: &str, at: std::ops::Range<usize>, block| {
            let (put, caret) = placed(text, at.clone(), "x", block);
            let mut out = text.to_string();
            out.replace_range(at.clone(), &put);
            out.insert(at.start + caret, '|');
            out
        };
        assert_eq!(whole("ab", 1..1, false), "a$x$|b");
        assert_eq!(whole("", 0..0, true), "$$\nx\n$$\n|");
        assert_eq!(whole("a\n\nb", 2..2, true), "a\n$$\nx\n$$\n|b");
        assert_eq!(whole("ab", 1..1, true), "a\n$$\nx\n$$\n|b");
    }
}
