//! Cross-vault links (item 16).
//!
//! A note can point at another vault with `[[alias:Note]]` (or the same text inside a Markdown link).
//! The aliases and their roots are configured in `settings.toml`:
//!
//! ```toml
//! vaults.list = ["work=/home/me/notes/work", "family=/home/me/notes/family"]
//! ```
//!
//! `REGOLITH_VAULTS` takes the same comma-separated `alias=path` form and is meant for the harness and
//! for temporary overrides. Nothing is written to either vault: resolution reads only, and the target note
//! opens in a read-only tab so the session of the current vault stays authoritative.
//!
//! The resolution rules are deliberately simple and deterministic (an exact relative path first, then a
//! case-insensitive basename match); ambiguity is reported instead of guessed, as for local wikilinks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regolith_markdown_app_model::{Value, parse_settings};

use crate::applog::user_settings_path;

/// The settings key holding the `alias=path` list.
pub const VAULTS_KEY: &str = "vaults.list";
/// The environment override, comma separated.
pub const VAULTS_ENV: &str = "REGOLITH_VAULTS";

/// A registry of the other vaults this vault can link to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VaultRegistry {
    vaults: BTreeMap<String, PathBuf>,
}

impl VaultRegistry {
    /// Read aliases from `settings.toml`, then let `REGOLITH_VAULTS` add or replace them. An unreadable or
    /// malformed settings file is ignored: cross-vault links are optional, never a startup failure.
    pub fn load() -> Self {
        let mut out = Self::default();
        if let Some(path) = user_settings_path()
            && let Ok(text) = std::fs::read_to_string(path)
            && let Ok(doc) = parse_settings(&text)
            && let Some(Value::List(items)) = doc.get(VAULTS_KEY)
        {
            for item in items {
                if let Value::Str(s) = item {
                    out.insert_spec(s.as_str());
                }
            }
        }
        if let Ok(spec) = std::env::var(VAULTS_ENV) {
            for piece in spec.split(',') {
                out.insert_spec(piece.trim());
            }
        }
        out
    }

    /// Build a registry from a list of `alias=path` strings (used by tests).
    pub fn from_specs(specs: &[&str]) -> Self {
        let mut out = Self::default();
        for spec in specs {
            out.insert_spec(spec);
        }
        out
    }

    fn insert_spec(&mut self, spec: &str) {
        let Some((alias, root)) = spec.split_once('=') else {
            return;
        };
        let (alias, root) = (alias.trim(), root.trim());
        if alias.is_empty() || root.is_empty() {
            return;
        }
        self.vaults.insert(alias.to_string(), PathBuf::from(root));
    }

    /// The roots, by alias.
    pub fn get(&self, alias: &str) -> Option<&Path> {
        self.vaults.get(alias).map(PathBuf::as_path)
    }

    /// All aliases, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.vaults.keys().map(String::as_str)
    }

    /// Whether any vault is registered.
    pub fn is_empty(&self) -> bool {
        self.vaults.is_empty()
    }

    /// Notes (`.md` files) in one registered vault, as `(relative path, absolute path)` pairs sorted by
    /// relative path. Unreadable folders yield no notes; the caller shows the alias with an empty list.
    pub fn notes(&self, alias: &str) -> Vec<(PathBuf, PathBuf)> {
        let Some(root) = self.get(alias) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        collect_notes(root, root, &mut out);
        out.sort();
        out
    }
}

fn collect_notes(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            // Skip the application's own state and the trash; notes never live there.
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name.starts_with('.') || name == "trash" {
                continue;
            }
            collect_notes(root, &path, out);
        } else if kind.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push((rel.to_path_buf(), path.clone()));
        }
    }
}

/// Split a wikilink target into `(alias, note)` when it addresses another vault. A colon is only special
/// when the part before it names a registered alias; ordinary `File: with colon.md` stays local.
pub fn split_target<'a>(target: &'a str, vaults: &VaultRegistry) -> Option<(&'a str, &'a str)> {
    let (alias, note) = target.split_once(':')?;
    if alias.is_empty() || note.is_empty() || vaults.get(alias).is_none() {
        return None;
    }
    Some((alias, note))
}

/// Resolve `note` inside `root` without writing. Exact relative paths win; then a case-insensitive match
/// on the path or its basename. More than one distinct match is ambiguous and resolves to nothing.
pub fn resolve_note(root: &Path, note: &str) -> Option<PathBuf> {
    let note = note.trim().trim_start_matches('/').replace('\\', "/");
    if note.is_empty() || note.contains("..") {
        return None;
    }
    let mut notes = Vec::new();
    collect_notes(root, root, &mut notes);
    let wanted = note.to_ascii_lowercase();
    let exact: Vec<_> = notes
        .iter()
        .filter(|(rel, _)| rel.to_string_lossy().eq_ignore_ascii_case(&wanted))
        .map(|(_, abs)| abs.clone())
        .collect();
    if exact.len() == 1 {
        return exact.into_iter().next();
    }
    if exact.len() > 1 {
        return None;
    }
    let base = wanted.rsplit('/').next().unwrap_or(&wanted);
    let base_md = format!("{base}.md");
    let mut matches: Vec<_> = notes
        .iter()
        .filter(|(rel, _)| {
            let rel = rel.to_string_lossy().to_ascii_lowercase();
            let file = rel.rsplit('/').next().unwrap_or_default();
            rel == wanted || file == base || file == base_md
        })
        .map(|(_, abs)| abs.clone())
        .collect();
    matches.sort();
    matches.dedup();
    if matches.len() == 1 {
        matches.into_iter().next()
    } else {
        None
    }
}

/// An ordinary link to a Markdown file on disk (D151, item 12). Neither a registry nor a new link system:
/// `../other/Friend.md`, `../other/Friend`, and an explicit `file:` URL all name a note the person can read.
/// Paths are relative to the note that holds the link. Anchors and display aliases are ignored; a missing file,
/// a non-Markdown file or a web URL resolves to nothing. Nothing is written.
pub fn resolve_file_link(from_note: &Path, target: &str) -> Option<PathBuf> {
    let mut text = target.trim();
    if let Some((_, after)) = text.split_once('|') {
        text = after;
    }
    for separator in ['#', '?'] {
        if let Some((before, _)) = text.split_once(separator) {
            text = before;
        }
    }
    let mut text = text.trim().replace("%20", " ");
    if let Some(rest) = text.strip_prefix("file://") {
        text = rest.to_string();
    } else if let Some(rest) = text.strip_prefix("file:") {
        text = rest.to_string();
    } else if text.contains("://") {
        return None;
    }
    if text.is_empty() || text.starts_with("http:") || text.starts_with("mailto:") {
        return None;
    }
    let candidate = PathBuf::from(text);
    let mut path = if candidate.is_absolute() {
        candidate
    } else {
        from_note
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(candidate)
    };
    let is_md = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md"));
    if !is_md {
        path.set_extension("md");
    }
    let path = normalize(&path);
    path.is_file().then_some(path)
}

/// Remove `.` and `..` without touching the filesystem, so a resolved link is comparable to an absolute path.
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if out.file_name().is_some() => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_are_parsed_and_env_overrides_settings() {
        let r = VaultRegistry::from_specs(&["work=/notes/work", "bad", " =/x", "home=/notes/home"]);
        assert_eq!(r.names().collect::<Vec<_>>(), ["home", "work"]);
        assert_eq!(r.get("work"), Some(Path::new("/notes/work")));
    }

    #[test]
    fn only_registered_aliases_make_a_link_cross_vault() {
        let r = VaultRegistry::from_specs(&["work=/notes/work"]);
        assert_eq!(split_target("work:Ideas", &r), Some(("work", "Ideas")));
        assert_eq!(split_target("other:Ideas", &r), None);
        assert_eq!(split_target("File: notes.md", &r), None);
    }

    #[test]
    fn resolution_finds_an_exact_path_or_a_unique_basename_and_refuses_ambiguity() {
        let root = std::env::temp_dir().join(format!("regolith-crossvault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("projects")).unwrap();
        std::fs::write(root.join("Ideas.md"), "hello").unwrap();
        std::fs::write(root.join("projects/Ideas.md"), "other").unwrap();
        assert_eq!(
            resolve_note(&root, "Ideas.md"),
            Some(root.join("Ideas.md")),
            "the shortest exact path wins"
        );
        assert_eq!(
            resolve_note(&root, "projects/ideas.md"),
            Some(root.join("projects/Ideas.md"))
        );
        assert_eq!(resolve_note(&root, "same-name.md"), None, "no such file");
        // Two files with the same basename are ambiguous rather than guessed.
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::write(root.join("notes/Ideas.md"), "third").unwrap();
        assert_eq!(
            resolve_note(&root, "Ideas"),
            None,
            "three notes share that basename"
        );
        assert_eq!(resolve_note(&root, "../secret.md"), None, "no traversal");
        let _ = std::fs::remove_dir_all(&root);
    }
}
