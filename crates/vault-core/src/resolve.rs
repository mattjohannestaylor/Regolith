//! Link resolution (REQ-LNK-1, REQ-FOLD-3), shared by the vault, the index and rename planning.

use std::collections::BTreeSet;

use regolith_markdown_syntax::{LinkKind, LinkRef};

use crate::contract::{LinkCandidate, Resolution, VaultPath};
use crate::normalize::nfc;

/// Normalize for comparison: NFC and lower case (REQ-VLT-8). ASCII cannot change under NFC, so it
/// skips the normalization pass; the quick switcher folds every candidate on each keystroke.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        nfc(text).to_lowercase()
    }
}

fn is_note(path: &str) -> bool {
    path.len() >= 3 && path[path.len() - 3..].eq_ignore_ascii_case(".md")
}

fn without_md(path: &str) -> &str {
    if is_note(path) {
        &path[..path.len() - 3]
    } else {
        path
    }
}

fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// Folder distance: steps up from `from`'s folder plus steps down to `to`'s folder.
fn distance(from: &str, to: &str) -> usize {
    let a: Vec<&str> = folder_of(from)
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let b: Vec<&str> = folder_of(to).split('/').filter(|s| !s.is_empty()).collect();
    let common = a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count();
    (a.len() - common) + (b.len() - common)
}

/// Pick among matches: the nearest folder wins; equally near ones are listed.
fn choose(from: &VaultPath, mut matches: Vec<VaultPath>) -> Resolution {
    matches.sort();
    matches.dedup();
    match matches.len() {
        0 => Resolution::Unresolved,
        1 => Resolution::Resolved(matches.remove(0)),
        _ => {
            let best = matches
                .iter()
                .map(|m| distance(from.as_str(), m.as_str()))
                .min()
                .unwrap_or(0);
            let mut nearest: Vec<VaultPath> = matches
                .into_iter()
                .filter(|m| distance(from.as_str(), m.as_str()) == best)
                .collect();
            if nearest.len() == 1 {
                Resolution::Resolved(nearest.remove(0))
            } else {
                Resolution::Ambiguous(nearest)
            }
        }
    }
}

/// Normalize `dir/target` (with `.` and `..`) into a vault path string, or `None` if it escapes.
pub(crate) fn join_relative(dir: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for comp in target.split('/') {
        match comp {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn name_matches(target: &str, candidates: &[LinkCandidate]) -> Vec<VaultPath> {
    let mut forms: Vec<String> = vec![target.to_string()];
    if let Some(stripped) = target.strip_suffix(".md") {
        forms.push(stripped.to_string());
    }
    let mut by_name = Vec::new();
    let mut by_alias = Vec::new();
    for cand in candidates {
        let path = fold(cand.path.as_str());
        let file = path.rsplit('/').next().unwrap_or(&path).to_string();
        let stem = without_md(&file).to_string();
        if target.contains('/') {
            let full = path.clone();
            let noext = without_md(&full).to_string();
            let hit = forms.iter().any(|f| {
                noext == *f
                    || full == *f
                    || noext.ends_with(&format!("/{f}"))
                    || full.ends_with(&format!("/{f}"))
            });
            if hit {
                by_name.push(cand.path.clone());
            }
        } else {
            let hit = forms.iter().any(|f| file == *f || stem == *f);
            if hit {
                by_name.push(cand.path.clone());
            } else if cand.aliases.iter().any(|a| fold(a) == target) {
                by_alias.push(cand.path.clone());
            }
        }
    }
    if by_name.is_empty() {
        by_alias
    } else {
        by_name
    }
}

fn folder_matches(target: &str, candidates: &[LinkCandidate]) -> Vec<VaultPath> {
    let mut folders: BTreeSet<String> = BTreeSet::new();
    for cand in candidates {
        let mut dir = folder_of(cand.path.as_str());
        while !dir.is_empty() {
            folders.insert(dir.to_string());
            dir = folder_of(dir);
        }
    }
    let files: Vec<VaultPath> = candidates.iter().map(|c| c.path.clone()).collect();
    let wanted = target.trim_end_matches('/');
    let mut pages = Vec::new();
    for folder in folders {
        let f = fold(&folder);
        if (f == wanted || f.ends_with(&format!("/{wanted}")))
            && let Ok(vp) = VaultPath::new(&folder)
            && let Some(page) = crate::dates::find_folder_page(&files, &vp, &[])
        {
            pages.push(page);
        }
    }
    pages
}

/// Resolve `link`, as written in `from`, among `candidates`.
pub(crate) fn resolve(
    from: &VaultPath,
    link: &LinkRef,
    candidates: &[LinkCandidate],
) -> Resolution {
    let raw = link.target.trim();
    if raw.is_empty() {
        return Resolution::Resolved(from.clone());
    }
    let target = fold(raw);
    if link.kind == LinkKind::Markdown
        && let Some(joined) = join_relative(folder_of(from.as_str()), raw)
    {
        let wanted = fold(&joined);
        let exact: Vec<VaultPath> = candidates
            .iter()
            .filter(|c| fold(c.path.as_str()) == wanted)
            .map(|c| c.path.clone())
            .collect();
        if !exact.is_empty() {
            return choose(from, exact);
        }
    }
    let target = target.trim_start_matches('/').to_string();
    let found = name_matches(&target, candidates);
    if !found.is_empty() {
        return choose(from, found);
    }
    choose(from, folder_matches(&target, candidates))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_counts_steps_up_and_down() {
        assert_eq!(distance("y/z/Beta.md", "y/Alpha.md"), 1);
        assert_eq!(distance("y/z/Beta.md", "x/Alpha.md"), 3);
        assert_eq!(distance("Gamma.md", "x/Alpha.md"), 1);
        assert_eq!(distance("x/a.md", "x/b.md"), 0);
    }

    #[test]
    fn relative_paths_are_normalized() {
        assert_eq!(join_relative("b", "../a/T.md").as_deref(), Some("a/T.md"));
        assert_eq!(join_relative("b", "./T.md").as_deref(), Some("b/T.md"));
        assert_eq!(join_relative("", "../T.md"), None);
        assert_eq!(join_relative("b", "/T.md").as_deref(), Some("T.md"));
    }
}
