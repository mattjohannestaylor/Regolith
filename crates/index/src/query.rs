//! The query language of REQ-SRCH-5.

use crate::contract::{Filter, Query, Term};

const KEYS: [&str; 7] = ["tag", "path", "file", "prop", "in", "is", "kind"];

fn filter_of(key: &str, value: &str) -> Option<Filter> {
    if value.is_empty() {
        return None;
    }
    match key {
        "tag" => {
            let v = value.trim_start_matches('#');
            (!v.is_empty()).then(|| Filter::Tag(v.to_string()))
        }
        "path" => Some(Filter::Path(value.to_string())),
        "file" => Some(Filter::File(value.to_string())),
        "kind" => Some(Filter::Kind(value.to_lowercase())),
        "prop" => Some(match value.split_once('=') {
            Some((k, v)) => Filter::Property {
                key: k.to_string(),
                value: v.to_string(),
            },
            None => Filter::Property {
                key: value.to_string(),
                value: String::new(),
            },
        }),
        "in" if value.eq_ignore_ascii_case("heading") => Some(Filter::InHeading),
        "is" if value.eq_ignore_ascii_case("task") => Some(Filter::IsTask),
        _ => None,
    }
}

/// Parse a query string. Never fails: anything unrecognized is an ordinary term.
pub(crate) fn parse(input: &str) -> Query {
    let chars: Vec<char> = input.chars().collect();
    let mut q = Query::default();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        let mut negated = false;
        if chars[i] == '-' && i + 1 < chars.len() && !chars[i + 1].is_whitespace() {
            negated = true;
            i += 1;
        }
        if chars[i] == '"' {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && chars[j] != '"' {
                j += 1;
            }
            let text: String = chars[start..j].iter().collect();
            i = (j + 1).min(chars.len());
            if !text.trim().is_empty() {
                q.terms.push(Term {
                    text,
                    phrase: true,
                    negated,
                });
            }
            continue;
        }
        let start = i;
        let mut quoted_value: Option<(String, String)> = None;
        while i < chars.len() && !chars[i].is_whitespace() {
            if chars[i] == ':' && !negated && i + 1 < chars.len() && chars[i + 1] == '"' {
                let key: String = chars[start..i].iter().collect::<String>().to_lowercase();
                if KEYS.contains(&key.as_str()) {
                    let vs = i + 2;
                    let mut j = vs;
                    while j < chars.len() && chars[j] != '"' {
                        j += 1;
                    }
                    quoted_value = Some((key, chars[vs..j].iter().collect()));
                    i = (j + 1).min(chars.len());
                    break;
                }
            }
            i += 1;
        }
        if let Some((key, value)) = quoted_value {
            match filter_of(&key, &value) {
                Some(f) => q.filters.push(f),
                None => q.terms.push(Term {
                    text: format!("{key}:{value}"),
                    phrase: false,
                    negated: false,
                }),
            }
            continue;
        }
        let word: String = chars[start..i].iter().collect();
        if !negated {
            if let Some((k, v)) = word.split_once(':') {
                let key = k.to_lowercase();
                if KEYS.contains(&key.as_str()) {
                    if let Some(f) = filter_of(&key, v) {
                        q.filters.push(f);
                        continue;
                    }
                }
            }
        }
        q.terms.push(Term {
            text: word,
            phrase: false,
            negated,
        });
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unterminated_quotes_run_to_the_end() {
        let q = parse("\"open phrase");
        assert_eq!(q.terms.len(), 1);
        assert!(q.terms[0].phrase);
    }

    #[test]
    fn empty_filter_values_are_terms() {
        assert_eq!(parse("tag:").terms[0].text, "tag:");
    }

    #[test]
    fn a_lone_minus_is_a_term() {
        assert_eq!(parse("-").terms[0].text, "-");
    }
}
