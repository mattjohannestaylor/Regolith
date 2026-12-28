//! `regolith-markdown-vault-core`: Vault model, file watching, atomic I/O, conflicts, recovery, link graph, properties, rename.
//!
//! Requirements: REQ-VLT, REQ-LNK, REQ-FOLD, REQ-DAILY, REQ-TPL. Allowed dependencies are defined in section 4.2 of
//! `ARCHITECTURE_AND_DESIGN.md` and enforced by `scripts/check_arch.py`.
//! Licence: AGPL-3.0-or-later (D102, D369).
//!
//! Status: implemented. See [`contract`] and
//! `docs/code_documentation/interfaces/vault-core.md`.

#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
mod attributes;
mod canonical;
pub mod contract;
mod dates;
mod glob;
mod newlink;
mod normalize;
mod portable;
mod read;
mod recovery;
mod rename;
mod resolve;
mod staged;
mod stdfs;
mod vault_impl;
pub mod warn;

pub use canonical::{canonical_path, validate_vault_root};
pub use contract::*;
pub use portable::{NameProblem, name_collisions, portable_name_problems};
pub use read::{MAX_ATTACHMENT_BYTES, read_regular};
pub use regolith_markdown_platform::path_is_local;

/// Whether a vault-relative path is ignored by the built-in rules or by `ignore_globs` (REQ-VLT-9). For
/// code that walks the folder itself and must agree with the vault about what a vault holds.
pub fn path_is_ignored(path: &str, ignore_globs: &[String]) -> bool {
    glob::default_ignored(path) || glob::user_ignored(ignore_globs, path)
}

/// The vault's own ignore file at its root (D252): one glob per line in the `ignore_globs` syntax,
/// `#` starts a comment, blank lines are skipped. Its globs are added to `VaultOptions::ignore_globs`.
pub const IGNORE_FILE: &str = ".regolithignore";

/// The globs in the text of an ignore file (D252).
pub fn parse_ignore_file(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// The globs of `<root>/.regolithignore`, or none when the file is missing or unreadable (D252).
pub fn ignore_file_globs(root: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(root.join(IGNORE_FILE))
        .map(|t| parse_ignore_file(&t))
        .unwrap_or_default()
}

/// Normalize a name for comparison: Unicode NFC, then lower case (REQ-VLT-8). The index uses the same
/// folding so that the two never disagree about whether two spellings are the same name.
pub use resolve::fold as fold_name;
pub use staged::{Staged, Stager};

/// Resolve the text of a wiki link target (what sits inside `[[...]]`) written in `from`, by the vault's rules
/// (REQ-LNK-1). A target that does not read as a link is `Unresolved`. Lets a caller that holds only text ask the
/// question without building a parsed link itself.
pub fn resolve_wikilink(vault: &dyn Vault, from: &VaultPath, target: &str) -> Resolution {
    let scanned = regolith_markdown_syntax::scan(&format!("[[{target}]]"));
    match scanned.links.first() {
        Some(link) => vault.resolve_link(from, link),
        None => Resolution::Unresolved,
    }
}
