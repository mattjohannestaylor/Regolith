//! The cached layout as text: one `id<TAB>x<TAB>y` line per node. Numbers are written so that they
//! read back bit for bit; a damaged line is skipped, because a cache is only a hint (REQ-GRPH-7).

use crate::contract::{Point, Positions};

fn escape(id: &str) -> String {
    id.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn unescape(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.push(match chars.next()? {
                't' => '\t',
                'n' => '\n',
                'r' => '\r',
                '\\' => '\\',
                _ => return None,
            });
        } else {
            out.push(c);
        }
    }
    Some(out)
}

pub(crate) fn to_text(positions: &Positions) -> String {
    let mut out = String::new();
    for (id, p) in positions {
        out.push_str(&format!("{}\t{:?}\t{:?}\n", escape(id), p.x, p.y));
    }
    out
}

pub(crate) fn from_text(text: &str) -> Positions {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let (Some(id), Some(x), Some(y), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) else {
            continue;
        };
        if !x.is_finite() || !y.is_finite() || id.is_empty() {
            continue;
        }
        if let Some(id) = unescape(id) {
            out.push((id, Point { x, y }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_awkward_ids_round_trip() {
        let p: Positions = vec![
            (
                "a b\tc.md".to_string(),
                Point {
                    x: 1.0e-7,
                    y: -3.0e10,
                },
            ),
            ("n".to_string(), Point { x: -0.0, y: 0.1 }),
        ];
        assert_eq!(from_text(&to_text(&p)), p);
        assert!(from_text("garbage\n\0\n").is_empty());
    }
}
