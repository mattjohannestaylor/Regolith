//! Rename and move planning and applying (REQ-VLT-7).
//!
//! `plan` reads, never writes. For every link in every note it asks: does this link point at
//! something that moves (or live in a note that moves, if it is a relative markdown link)? If the
//! link as written would still reach the same file afterwards, it is left alone. Otherwise the
//! shortest text that does reach it is planned as an edit of the target part only: aliases and
//! fragments are never touched. Links that could mean a moved file and another file are listed as
//! ambiguous and left alone.

use regolith_markdown_syntax::{LinkKind, LinkRef, scan};

use crate::contract::{
    AmbiguousLink, FileKind, LinkCandidate, PlannedEdit, RenamePlan, RenameReport, Resolution,
    Vault, VaultError, VaultPath,
};
use crate::resolve::{fold, join_relative, resolve};
use crate::vault_impl::{VaultImpl, is_markdown};

fn io_err(e: std::io::Error) -> VaultError {
    VaultError::Io(e.to_string())
}

pub(crate) fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// Where a path ends up after moving `from` to `to` (a file or a whole folder).
fn mapped(path: &str, from: &str, to: &str) -> String {
    if path == from {
        to.to_string()
    } else if let Some(rest) = path.strip_prefix(from).and_then(|r| r.strip_prefix('/')) {
        format!("{to}/{rest}")
    } else {
        path.to_string()
    }
}

fn vp(path: &str) -> Result<VaultPath, VaultError> {
    VaultPath::new(path)
}

/// Where the target text sits inside a link's text: (start, end) relative to the link's start.
fn target_span(link: &LinkRef, raw: &str) -> Option<(usize, usize)> {
    match link.kind {
        LinkKind::Wikilink | LinkKind::Embed => {
            let open = if raw.starts_with("![[") {
                3
            } else if raw.starts_with("[[") {
                2
            } else {
                return None;
            };
            let close = raw
                .len()
                .checked_sub(2)
                .filter(|c| raw.ends_with("]]") && *c >= open)?;
            let inner = &raw[open..close];
            let mut end = inner.find(['#', '|']).unwrap_or(inner.len());
            if end > 0 && inner[..end].ends_with('\\') {
                end -= 1;
            }
            let seg = &inner[..end];
            let lead = seg.len() - seg.trim_start().len();
            let trimmed = seg.trim();
            if trimmed.is_empty() {
                return None;
            }
            Some((open + lead, open + lead + trimmed.len()))
        }
        LinkKind::Markdown => {
            // Find `](` at bracket depth zero.
            let bytes = raw.as_bytes();
            let mut depth = 0i32;
            let mut i = 0;
            let mut url_start = None;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' => i += 1,
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth <= 0 && bytes.get(i + 1) == Some(&b'(') {
                            url_start = Some(i + 2);
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            let mut start = url_start?;
            while bytes.get(start).is_some_and(u8::is_ascii_whitespace) {
                start += 1;
            }
            let (body_start, end) = if bytes.get(start) == Some(&b'<') {
                let close = raw[start + 1..].find('>')? + start + 1;
                (start + 1, close)
            } else {
                let mut parens = 0i32;
                let mut j = start;
                while j < bytes.len() {
                    match bytes[j] {
                        b'(' => parens += 1,
                        b')' => {
                            if parens == 0 {
                                break;
                            }
                            parens -= 1;
                        }
                        c if c.is_ascii_whitespace() => break,
                        _ => {}
                    }
                    j += 1;
                }
                (start, j)
            };
            let body = &raw[body_start..end];
            let path_end = body.find('#').unwrap_or(body.len());
            if path_end == 0 {
                return None;
            }
            Some((body_start, body_start + path_end))
        }
    }
}

pub(crate) fn link_name(path: &str) -> &str {
    if is_markdown(path) {
        &path[..path.len() - 3]
    } else {
        path
    }
}

fn new_wiki_target(
    source_after: &VaultPath,
    target_after: &VaultPath,
    original: &str,
    link: &LinkRef,
    after: &[LinkCandidate],
) -> String {
    let had_md = original.to_lowercase().ends_with(".md") && is_markdown(target_after.as_str());
    let name = link_name(target_after.as_str());
    let comps: Vec<&str> = name.split('/').collect();
    let start = original.split('/').count().clamp(1, comps.len());
    for k in start..=comps.len() {
        let mut text = comps[comps.len() - k..].join("/");
        if had_md {
            text.push_str(".md");
        }
        let mut probe = link.clone();
        probe.target = text.clone();
        if resolve(source_after, &probe, after) == Resolution::Resolved(target_after.clone()) {
            return text;
        }
    }
    let mut full = name.to_string();
    if had_md {
        full.push_str(".md");
    }
    full
}

pub(crate) fn relative_path(from_folder: &str, to_path: &str) -> String {
    let a: Vec<&str> = from_folder.split('/').filter(|s| !s.is_empty()).collect();
    let b: Vec<&str> = to_path.split('/').collect();
    let b_dirs = &b[..b.len() - 1];
    let common = a
        .iter()
        .zip(b_dirs.iter())
        .take_while(|(x, y)| x == y)
        .count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..a.len() {
        parts.push("..".to_string());
    }
    parts.extend(b[common..].iter().map(|s| s.to_string()));
    parts.join("/")
}

pub(crate) fn encode_markdown_path(path: &str, wrapped: bool) -> String {
    if wrapped {
        return path.to_string();
    }
    path.replace(' ', "%20")
        .replace('(', "%28")
        .replace(')', "%29")
}

fn new_markdown_target(
    source_after: &VaultPath,
    target_after: &VaultPath,
    original_raw: &str,
    decoded: &str,
    wrapped: bool,
) -> String {
    let mut target = target_after.as_str().to_string();
    if !decoded.to_lowercase().ends_with(".md") && is_markdown(&target) {
        target.truncate(target.len() - 3);
    }
    let text = if original_raw.starts_with('/') {
        format!("/{target}")
    } else {
        let rel = relative_path(folder_of(source_after.as_str()), &target);
        if original_raw.starts_with("./") && !rel.starts_with("..") {
            format!("./{rel}")
        } else {
            rel
        }
    };
    encode_markdown_path(&text, wrapped)
}

fn read_utf8(vault: &VaultImpl, path: &VaultPath) -> Option<String> {
    let bytes = vault.fs().read(&vault.abs(path)).ok()?;
    String::from_utf8(bytes).ok()
}

pub(crate) fn plan(
    vault: &VaultImpl,
    from: &VaultPath,
    to: &VaultPath,
) -> Result<RenamePlan, VaultError> {
    let entries = vault.walk_paths()?;
    let from_s = from.as_str();
    let to_s = to.as_str();
    if !entries.iter().any(|(p, _)| p == from_s) {
        return Err(VaultError::NotFound(from.clone()));
    }
    if entries.iter().any(|(p, _)| p == to_s) {
        return Err(VaultError::AlreadyExists(to.clone()));
    }
    let from_is_folder = entries
        .iter()
        .any(|(p, k)| p == from_s && *k == FileKind::Folder);
    if from_is_folder && to_s.starts_with(&format!("{from_s}/")) {
        return Err(VaultError::InvalidPath(format!(
            "{to_s} is inside {from_s}"
        )));
    }

    let before = vault.all_candidates()?;
    let after: Vec<LinkCandidate> = before
        .iter()
        .filter_map(|c| {
            Some(LinkCandidate {
                path: vp(&mapped(c.path.as_str(), from_s, to_s)).ok()?,
                aliases: c.aliases.clone(),
            })
        })
        .collect();

    let mut edits: Vec<PlannedEdit> = Vec::new();
    let mut ambiguous: Vec<AmbiguousLink> = Vec::new();
    for cand in &before {
        let source = &cand.path;
        if !is_markdown(source.as_str()) {
            continue;
        }
        let Some(text) = read_utf8(vault, source) else {
            continue;
        };
        let source_after = vp(&mapped(source.as_str(), from_s, to_s))?;
        let source_moved = source_after != *source;
        for link in scan(&text).links {
            if link.target.trim().is_empty() {
                continue;
            }
            match resolve(source, &link, &before) {
                Resolution::Unresolved => {}
                Resolution::Ambiguous(list) => {
                    let touches = list
                        .iter()
                        .any(|c| mapped(c.as_str(), from_s, to_s) != c.as_str());
                    if touches {
                        ambiguous.push(AmbiguousLink {
                            source: source.clone(),
                            range: link.range.clone(),
                            candidates: list,
                        });
                    }
                }
                Resolution::Resolved(target) => {
                    let target_after = vp(&mapped(target.as_str(), from_s, to_s))?;
                    let target_moved = target_after != target;
                    let affected =
                        target_moved || (source_moved && link.kind == LinkKind::Markdown);
                    if !affected {
                        continue;
                    }
                    let Some(raw) = text.get(link.range.clone()) else {
                        continue;
                    };
                    let Some((rel_start, rel_end)) = target_span(&link, raw) else {
                        continue;
                    };
                    let old_text = &raw[rel_start..rel_end];
                    let new_text = if link.kind == LinkKind::Markdown {
                        let wrapped = raw[..rel_start].ends_with('<');
                        let still_valid =
                            join_relative(folder_of(source_after.as_str()), &link.target)
                                .is_some_and(|p| {
                                    fold(&p) == fold(target_after.as_str())
                                        || fold(&p) == fold(link_name(target_after.as_str()))
                                });
                        if still_valid {
                            continue;
                        }
                        new_markdown_target(
                            &source_after,
                            &target_after,
                            old_text,
                            &link.target,
                            wrapped,
                        )
                    } else {
                        if resolve(&source_after, &link, &after)
                            == Resolution::Resolved(target_after.clone())
                        {
                            continue;
                        }
                        new_wiki_target(&source_after, &target_after, old_text, &link, &after)
                    };
                    if new_text == old_text {
                        continue;
                    }
                    edits.push(PlannedEdit {
                        path: source.clone(),
                        range: link.range.start + rel_start..link.range.start + rel_end,
                        old_text: old_text.to_string(),
                        new_text,
                    });
                }
            }
        }
    }
    edits.sort_by(|a, b| a.path.cmp(&b.path).then(a.range.start.cmp(&b.range.start)));
    ambiguous.sort_by(|a, b| {
        a.source
            .cmp(&b.source)
            .then(a.range.start.cmp(&b.range.start))
    });
    Ok(RenamePlan {
        from: from.clone(),
        to: to.clone(),
        edits,
        ambiguous,
    })
}

struct Pending {
    path: VaultPath,
    original: Vec<u8>,
    updated: Vec<u8>,
    fingerprint: crate::contract::Fingerprint,
}

pub(crate) fn apply(vault: &mut VaultImpl, plan: &RenamePlan) -> Result<RenameReport, VaultError> {
    // Before any edit is written or the move is made: neither end may pass through a linked
    // intermediate folder out of the vault (the final component itself may be a link, and
    // renaming it moves the link, not its target).
    vault.ensure_intermediate_contained(&plan.from)?;
    vault.ensure_intermediate_contained(&plan.to)?;
    let from_abs = vault.abs(&plan.from);
    let to_abs = vault.abs(&plan.to);
    if vault.fs().metadata(&from_abs).is_err() {
        return Err(VaultError::NotFound(plan.from.clone()));
    }
    if vault.fs().metadata(&to_abs).is_ok() {
        return Err(VaultError::AlreadyExists(plan.to.clone()));
    }

    // Prepare every edited note in memory first: nothing is written if any edit is stale.
    let mut paths: Vec<VaultPath> = plan.edits.iter().map(|e| e.path.clone()).collect();
    paths.sort();
    paths.dedup();
    let mut pending: Vec<Pending> = Vec::new();
    for path in &paths {
        let note = vault.read(path)?;
        let mut mine: Vec<&PlannedEdit> = plan.edits.iter().filter(|e| &e.path == path).collect();
        mine.sort_by_key(|e| std::cmp::Reverse(e.range.start));
        let mut updated = note.bytes.clone();
        let mut previous_start = usize::MAX;
        for edit in mine {
            let slice = note.bytes.get(edit.range.clone());
            if slice != Some(edit.old_text.as_bytes()) || edit.range.end > previous_start {
                return Err(VaultError::Io(format!(
                    "the plan is out of date: {} changed since it was made",
                    path.as_str()
                )));
            }
            previous_start = edit.range.start;
            updated
                .splice(edit.range.clone(), edit.new_text.bytes())
                .for_each(drop);
        }
        pending.push(Pending {
            path: path.clone(),
            original: note.bytes,
            updated,
            fingerprint: note.fingerprint,
        });
    }

    // Each note written, and what it was then.
    let mut written: Vec<(usize, crate::contract::Fingerprint)> = Vec::new();
    let mut failure: Option<VaultError> = None;
    for (i, item) in pending.iter().enumerate() {
        match vault.save_inner(&item.path, &item.updated, Some(&item.fingerprint)) {
            Ok(crate::contract::SaveOutcome::Saved(now)) => written.push((i, now)),
            Ok(crate::contract::SaveOutcome::Conflict { .. }) => {
                failure = Some(VaultError::Io(format!(
                    "{} changed on disk while the rename was applied",
                    item.path.as_str()
                )));
                break;
            }
            Err(e) => {
                failure = Some(e);
                break;
            }
        }
    }

    if failure.is_none()
        && let Some(parent) = to_abs.parent()
        && vault.fs().metadata(parent).is_err()
        && let Err(e) = vault.fs().create_dir_all(parent)
    {
        failure = Some(io_err(e));
    }
    if failure.is_none() {
        if let Err(e) = vault.fs().rename_new(&from_abs, &to_abs) {
            failure = Some(if e.kind() == std::io::ErrorKind::AlreadyExists {
                VaultError::AlreadyExists(plan.to.clone())
            } else {
                io_err(e)
            });
        } else {
            // The rename has landed, so the file is on disk at its new path; syncing the folders
            // only makes the rename itself durable. A failure there is warned about, not reported
            // as a failed rename (as in `write_atomic`, F11): nothing here moves the file back.
            for dir in [from_abs.parent(), to_abs.parent()].into_iter().flatten() {
                if let Err(e) = vault.fs().sync_dir(dir) {
                    crate::warn::emit(&format!(
                        "warning: renamed {} to {} but syncing its folder {} failed ({e}); the file is on disk",
                        from_abs.display(),
                        to_abs.display(),
                        dir.display()
                    ));
                }
            }
        }
    }

    if let Some(error) = failure {
        // Put back what was written, unless somebody has written the note since: their text wins and
        // the note is named instead (D8).
        let mut stuck: Vec<&str> = Vec::new();
        for (i, wrote) in written.iter().rev() {
            let item = &pending[*i];
            match vault.save_inner(&item.path, &item.original, Some(wrote)) {
                Ok(crate::contract::SaveOutcome::Saved(_)) => {}
                _ => stuck.push(item.path.as_str()),
            }
        }
        vault.refresh_known();
        if stuck.is_empty() {
            return Err(error);
        }
        let reason = match error {
            VaultError::Io(reason) => reason,
            other => format!("{other:?}"),
        };
        return Err(VaultError::Io(format!(
            "{reason}. The links to {} were already changed in: {}",
            plan.from.as_str(),
            stuck.join(", ")
        )));
    }

    vault.refresh_known();
    Ok(RenameReport { edited: paths })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapped_moves_files_and_folder_contents() {
        assert_eq!(mapped("a/T.md", "a/T.md", "a/R.md"), "a/R.md");
        assert_eq!(mapped("a/x/T.md", "a", "c"), "c/x/T.md");
        assert_eq!(mapped("ab/T.md", "a", "c"), "ab/T.md");
    }

    #[test]
    fn relative_paths_climb_and_descend() {
        assert_eq!(relative_path("b", "a/R.md"), "../a/R.md");
        assert_eq!(relative_path("a", "a/R.md"), "R.md");
        assert_eq!(relative_path("", "a/b/R.md"), "a/b/R.md");
    }

    #[test]
    fn target_spans_cover_only_the_target() {
        let link = |kind| LinkRef {
            range: 0..0,
            kind,
            target: String::new(),
            fragment: None,
            alias: None,
            in_frontmatter: false,
        };
        let raw = "[[Target#Head|alias]]";
        let (s, e) = target_span(&link(LinkKind::Wikilink), raw).expect("span");
        assert_eq!(&raw[s..e], "Target");
        let raw = "![[Target]]";
        let (s, e) = target_span(&link(LinkKind::Embed), raw).expect("span");
        assert_eq!(&raw[s..e], "Target");
        let raw = "[m](../a/Target.md#h \"t\")";
        let (s, e) = target_span(&link(LinkKind::Markdown), raw).expect("span");
        assert_eq!(&raw[s..e], "../a/Target.md");
        let raw = "[m](<../a/My Note.md>)";
        let (s, e) = target_span(&link(LinkKind::Markdown), raw).expect("span");
        assert_eq!(&raw[s..e], "../a/My Note.md");
    }
}
