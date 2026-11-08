//! Message catalogs (REQ-SET-4): named placeholders, the pseudo-locale and missing-message checks.

use crate::contract::Catalog;

pub(crate) fn format(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(c) = rest.chars().next() {
        match c {
            '{' if rest.starts_with("{{") => {
                out.push('{');
                rest = &rest[2..];
            }
            '}' if rest.starts_with("}}") => {
                out.push('}');
                rest = &rest[2..];
            }
            '{' => match rest.find('}') {
                Some(end) => {
                    let name = &rest[1..end];
                    match args.iter().find(|(k, _)| *k == name) {
                        Some((_, v)) => out.push_str(v),
                        None => out.push_str(&rest[..=end]),
                    }
                    rest = &rest[end + 1..];
                }
                None => {
                    out.push_str(rest);
                    rest = "";
                }
            },
            other => {
                out.push(other);
                rest = &rest[other.len_utf8()..];
            }
        }
    }
    out
}

pub(crate) fn lookup<'a>(catalog: &'a Catalog, id: &str) -> Option<&'a str> {
    catalog
        .messages
        .iter()
        .find(|(k, _)| k == id)
        .map(|(_, v)| v.as_str())
}

fn accent(c: char) -> char {
    const LOWER: &str = "áƀçðéƒĝĥíĵķĺɱñóþɋŕšţúṽŵẋýž";
    const UPPER: &str = "ÁƁÇÐÉƑĜĤÍĴĶĹṀÑÓÞǪŔŠŢÚṼŴẊÝŽ";
    if c.is_ascii_lowercase() {
        LOWER.chars().nth((c as u8 - b'a') as usize).unwrap_or(c)
    } else if c.is_ascii_uppercase() {
        UPPER.chars().nth((c as u8 - b'A') as usize).unwrap_or(c)
    } else {
        c
    }
}

fn pseudo(text: &str) -> String {
    let mut out = String::from("[");
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("{{") || rest.starts_with("}}") {
            out.push_str(&rest[..2]);
            rest = &rest[2..];
        } else if c == '{' {
            match rest.find('}') {
                Some(end) => {
                    out.push_str(&rest[..=end]);
                    rest = &rest[end + 1..];
                }
                None => {
                    out.push_str(rest);
                    rest = "";
                }
            }
        } else {
            out.push(accent(c));
            rest = &rest[c.len_utf8()..];
        }
    }
    out.push(']');
    out
}

pub(crate) fn pseudo_localize(catalog: &Catalog) -> Catalog {
    Catalog {
        locale: "en-XA".to_string(),
        messages: catalog
            .messages
            .iter()
            .map(|(k, v)| (k.clone(), pseudo(v)))
            .collect(),
    }
}

pub(crate) fn missing(base: &Catalog, other: &Catalog) -> Vec<String> {
    base.messages
        .iter()
        .filter(|(k, _)| lookup(other, k).is_none())
        .map(|(k, _)| k.clone())
        .collect()
}

pub(crate) fn is_rtl(locale: &str) -> bool {
    let primary = locale
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        primary.as_str(),
        "ar" | "he" | "fa" | "ur" | "ps" | "sd" | "yi" | "ug" | "dv"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_and_escapes() {
        assert_eq!(format("{{x}} {a}{a} {b}", &[("a", "1")]), "{x} 11 {b}");
    }

    #[test]
    fn accents_cover_every_letter() {
        let lower_count = "áƀçðéƒĝĥíĵķĺɱñóþɋŕšţúṽŵẋýž".chars().count();
        assert_eq!(lower_count, 26);
        assert!(
            !pseudo("Open {name}")
                .chars()
                .any(|c| c.is_ascii_alphabetic() && c != 'n' && c != 'a' && c != 'm' && c != 'e')
        );
    }
}
