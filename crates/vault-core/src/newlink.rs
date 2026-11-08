//! Formatting a new link (REQ-LNK-4): wikilink or markdown link, with the shortest, a relative or an
//! absolute path. Every candidate text is probed with the real resolver, so a link this writes
//! always resolves to the file it was written for.

use regolith_markdown_syntax::{LinkFragment, LinkKind, LinkRef};

use crate::contract::{
    LinkCandidate, NewLinkFormat, NewLinkPath, NewLinkSyntax, Resolution, VaultPath,
};
use crate::rename::{encode_markdown_path, folder_of, link_name, relative_path};
use crate::resolve::resolve;

fn resolves_to(
    from: &VaultPath,
    target: &VaultPath,
    kind: LinkKind,
    text: &str,
    candidates: &[LinkCandidate],
) -> bool {
    let link = LinkRef {
        range: 0..0,
        kind,
        target: text.to_string(),
        fragment: None,
        alias: None,
        in_frontmatter: false,
    };
    resolve(from, &link, candidates) == Resolution::Resolved(target.clone())
}

fn fragment_text(fragment: &LinkFragment, markdown: bool) -> String {
    let raw = match fragment {
        LinkFragment::Heading(parts) => parts.join("#"),
        LinkFragment::Block(id) => format!("^{id}"),
        LinkFragment::Page(n) => format!("page={n}"),
    };
    if markdown {
        raw.replace(' ', "%20")
    } else {
        raw
    }
}

pub(crate) fn format(
    format: &NewLinkFormat,
    from: &VaultPath,
    target: &VaultPath,
    fragment: Option<&LinkFragment>,
    alias: Option<&str>,
    embed: bool,
    candidates: &[LinkCandidate],
) -> String {
    let markdown = format.syntax == NewLinkSyntax::Markdown;
    let kind = if markdown {
        LinkKind::Markdown
    } else if embed {
        LinkKind::Embed
    } else {
        LinkKind::Wikilink
    };
    let base = link_name(target.as_str()).to_string();
    // The extension a note keeps in a markdown link (`.md`, as the file has it); wikilinks drop it.
    let suffix = target.as_str()[base.len()..].to_string();
    let add = |t: String| if markdown { format!("{t}{suffix}") } else { t };
    let comps: Vec<&str> = base.split('/').collect();
    let relative = add(relative_path(folder_of(from.as_str()), &base));
    let absolute = if markdown {
        format!("/{}", add(base.clone()))
    } else {
        add(base.clone())
    };
    let mut tries: Vec<String> = Vec::new();
    match format.path {
        NewLinkPath::Shortest => {
            for k in 1..=comps.len() {
                tries.push(add(comps[comps.len() - k..].join("/")));
            }
            tries.push(relative);
            tries.push(absolute);
        }
        NewLinkPath::Relative => {
            tries.push(relative);
            tries.push(absolute);
        }
        NewLinkPath::Absolute => tries.push(absolute),
    }
    let chosen = tries
        .into_iter()
        .find(|t| resolves_to(from, target, kind, t, candidates));
    // A wikilink cannot always say which of two same-named files it means (it has no way to name
    // the vault root). Then the link is written as an absolute markdown link, which always can.
    let (as_markdown, text) = match chosen {
        Some(t) => (markdown, t),
        None => (true, format!("/{}", target.as_str())),
    };
    let bang = if embed { "!" } else { "" };
    if as_markdown {
        let default_label = if base.len() == target.as_str().len() {
            target.file_name()
        } else {
            target.stem()
        };
        let label = alias.filter(|a| !a.is_empty()).unwrap_or(default_label);
        let label = label.replace('[', "\\[").replace(']', "\\]");
        let mut path = encode_markdown_path(&text, false);
        if let Some(f) = fragment {
            path.push('#');
            path.push_str(&fragment_text(f, true));
        }
        format!("{bang}[{label}]({path})")
    } else {
        let mut out = format!("{bang}[[{text}");
        if let Some(f) = fragment {
            out.push('#');
            out.push_str(&fragment_text(f, false));
        }
        if let Some(a) = alias.filter(|a| !a.is_empty()) {
            out.push('|');
            out.push_str(a);
        }
        out.push_str("]]");
        out
    }
}
