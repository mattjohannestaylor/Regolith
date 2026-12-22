//! What to offer while a link or a tag is being typed (D360): the notes after `[[`, the headings
//! of a note after `[[Note#`, and the vault's tags after `#`.

use std::ops::Range;

/// What the text before the caret asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    Note,
    /// A heading of this note; an empty name is the note itself.
    Heading(String),
    Tag,
}

/// An unfinished link or tag at the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub wanted: Wanted,
    /// What was typed for it so far.
    pub typed: String,
    /// The bytes a choice replaces, up to and with the `]]` after the caret if there is one.
    pub replace: Range<usize>,
}

/// One thing to choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub label: String,
    /// The folder of a note.
    pub detail: String,
    /// The path of a note, the text of a heading, or the name of a tag.
    pub value: String,
}

/// How many offers the list holds.
pub const SHOWN: usize = 8;

/// What is being typed at `caret`, if it is a link or a tag.
pub fn asked_at(text: &str, caret: usize) -> Option<Asked> {
    let before = text.get(..caret)?;
    let line = before.rfind('\n').map_or(0, |at| at + 1);
    let typed = &before[line..];
    let after = &text[caret..];
    let after = &after[..after.find('\n').unwrap_or(after.len())];
    // In inline code, brackets and `#` are only characters.
    if typed.matches('`').count() % 2 == 1 {
        return None;
    }
    if let Some(open) = typed.rfind("[[")
        && !typed[open..].contains("]]")
        && !typed[open + 2..].contains(['|', '['])
    {
        let inner = &typed[open + 2..];
        let end = caret + if after.starts_with("]]") { 2 } else { 0 };
        let (wanted, typed) = match inner.rsplit_once('#') {
            // A block is named by an id nobody can guess from a list.
            Some((_, block)) if block.starts_with('^') => return None,
            Some((page, heading)) => {
                let page = page.split('#').next().unwrap_or_default();
                (Wanted::Heading(page.trim().to_string()), heading)
            }
            None => (Wanted::Note, inner),
        };
        return Some(Asked {
            wanted,
            typed: typed.to_string(),
            replace: line + open..end,
        });
    }
    let hash = typed.rfind('#')?;
    let name = &typed[hash + 1..];
    let starts = typed[..hash]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || c == '(');
    let ends = !after.starts_with(tag_char);
    if name.is_empty() || !starts || !ends || !name.chars().all(tag_char) {
        return None;
    }
    Some(Asked {
        wanted: Wanted::Tag,
        typed: name.to_string(),
        replace: line + hash..caret,
    })
}

fn tag_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '/')
}

/// The offers that answer `typed`, best first. Equally good ones go by length, then stay in the
/// order they came in.
pub fn rank(offers: impl IntoIterator<Item = Offer>, typed: &str) -> Vec<Offer> {
    let mut ranked: Vec<(u8, usize, Offer)> = offers
        .into_iter()
        .filter_map(|offer| {
            let rank = crate::overlays::command_rank(&offer.label, typed)?;
            let length = if typed.trim().is_empty() {
                0
            } else {
                offer.label.chars().count()
            };
            Some((rank, length, offer))
        })
        .collect();
    ranked.sort_by_key(|(rank, length, _)| (*rank, *length));
    ranked.truncate(SHOWN);
    ranked.into_iter().map(|(_, _, offer)| offer).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `¦` marks the caret.
    fn asked(marked: &str) -> Option<(Wanted, String, String)> {
        let caret = marked.find('¦').expect("a caret");
        let text = marked.replace('¦', "");
        asked_at(&text, caret).map(|a| (a.wanted, a.typed, text[a.replace].to_string()))
    }

    #[test]
    fn a_link_a_heading_and_a_tag_are_seen_while_typed() {
        let heading = |page: &str| Wanted::Heading(page.to_string());
        for (text, wanted, typed, replaced) in [
            ("a\nsee [[¦", Wanted::Note, "", "[["),
            ("see [[Wel¦ and", Wanted::Note, "Wel", "[[Wel"),
            ("[[done]] ![[pic¦]] x", Wanted::Note, "pic", "[[pic]]"),
            ("[[Welcome#Uni¦", heading("Welcome"), "Uni", "[[Welcome#Uni"),
            ("[[#Far¦]]", heading(""), "Far", "[[#Far]]"),
            ("[[A#One#Tw¦", heading("A"), "Tw", "[[A#One#Tw"),
            ("#rec¦", Wanted::Tag, "rec", "#rec"),
            ("é (#recipe/so¦)", Wanted::Tag, "recipe/so", "#recipe/so"),
        ] {
            assert_eq!(
                asked(text),
                Some((wanted, typed.to_string(), replaced.to_string())),
                "{text}"
            );
        }
        for text in [
            "plain¦",
            "[[done]]¦",
            "[[Note|al¦",
            "[[Note#^id¦",
            "[[one\ntwo¦",
            "`[[code¦",
            "# ¦",
            "#¦",
            "word#no¦",
            "#mid¦dle",
        ] {
            assert_eq!(asked(text), None, "{text}");
        }
        assert_eq!(asked_at("é", 1), None, "inside a character");
    }

    #[test]
    fn the_closest_name_comes_first() {
        let offer = |label: &str| Offer {
            label: label.to_string(),
            detail: String::new(),
            value: label.to_string(),
        };
        let names = ["The plan", "Plans for May", "Plan", "Explanation", "Other"].map(offer);
        let labels: Vec<String> = rank(names.clone(), "plan")
            .into_iter()
            .map(|o| o.label)
            .collect();
        assert_eq!(labels, ["Plan", "Plans for May", "The plan", "Explanation"]);
        assert_eq!(rank(names, "").len(), 5, "nothing typed keeps the order");
        assert_eq!(
            rank((0..50).map(|i| offer(&i.to_string())), "").len(),
            SHOWN
        );
    }

    /// The editor colours and opens tags by its own scan; the index lists them from the syntax tree.
    #[cfg(feature = "window")]
    #[test]
    fn what_looks_like_a_tag_is_one_in_the_index() {
        use regolith_markdown_editor_engine::syntax::{LinkHit, links};
        use regolith_markdown_syntax::{NodeKind, ParseOptions, parse};
        for text in [
            "#plain and #area/sub here",
            "#größe #日本語 #été/août, #naïve.",
            "#12 #2026 #12a #a12",
            "word#no (#yes) [#yes2] *#yes3* \"#yes4\"",
            "#end/ #a/b/ # #- #_x",
            "x:#no |#no a/#no",
            "Some <b>#bold</b> <span style=\"color: #e03e3e\">#red</span>",
        ] {
            let tree = parse(text, &ParseOptions::default()).snapshot();
            let mut indexed: Vec<String> = tree
                .nodes_in(0..text.len())
                .into_iter()
                .map(|id| tree.node(id))
                .filter(|n| n.kind == NodeKind::Tag)
                .map(|n| text[n.content_range.clone()].to_string())
                .collect();
            indexed.dedup();
            let seen: Vec<String> = links(text)
                .into_iter()
                .filter_map(|(_, hit)| match hit {
                    LinkHit::Tag(name) => Some(name),
                    _ => None,
                })
                .collect();
            assert_eq!(seen, indexed, "{text}");
        }
    }
}
