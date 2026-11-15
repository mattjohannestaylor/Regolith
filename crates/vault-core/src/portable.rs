//! Path edge cases (REQ-VLT-8): names that are fine here but break on another system, and names that
//! collide on a case-insensitive or normalizing file system. Pure; nothing is renamed.

use std::collections::BTreeMap;

use crate::contract::VaultPath;
use crate::resolve::fold;

/// Why a name is not portable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameProblem {
    /// A Windows device name (`CON`, `NUL`, `COM1`...), with or without an extension.
    ReservedName(String),
    /// A part ends with a dot or a space, which Windows drops.
    TrailingDotOrSpace(String),
    /// A character Windows forbids in a name: `< > : " | ? *` or a control character.
    IllegalCharacter {
        /// The part.
        part: String,
        /// The character.
        ch: char,
    },
    /// A part longer than 255 bytes `[A]`.
    ComponentTooLong(String),
    /// A whole path longer than 259 characters, the classic Windows limit `[A]`.
    PathTooLong,
}

/// The device names Windows reserves, besides `COM1` to `COM9` and `LPT1` to `LPT9` (and their superscript forms).
const RESERVED: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

fn is_reserved(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim_end()
        .to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        return true;
    }
    for prefix in ["COM", "LPT"] {
        if let Some(n) = stem.strip_prefix(prefix)
            && ((n.len() == 1 && n.as_bytes()[0].is_ascii_digit() && n != "0")
                || matches!(n, "\u{b9}" | "\u{b2}" | "\u{b3}"))
        {
            return true;
        }
    }
    false
}

/// Every reason `path` would not survive a move to Windows, in path order. An empty list means
/// the name is portable. Never rejects anything by itself: the vault keeps the actual name.
pub fn portable_name_problems(path: &VaultPath) -> Vec<NameProblem> {
    let mut out = Vec::new();
    for part in path.as_str().split('/') {
        if is_reserved(part) {
            out.push(NameProblem::ReservedName(part.to_string()));
        }
        if part.ends_with('.') || part.ends_with(' ') {
            out.push(NameProblem::TrailingDotOrSpace(part.to_string()));
        }
        if let Some(ch) = part
            .chars()
            .find(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || (*c as u32) < 0x20)
        {
            out.push(NameProblem::IllegalCharacter {
                part: part.to_string(),
                ch,
            });
        }
        if part.len() > 255 {
            out.push(NameProblem::ComponentTooLong(part.to_string()));
        }
    }
    if path.as_str().chars().count() > 259 {
        out.push(NameProblem::PathTooLong);
    }
    out
}

/// Pairs of different paths that are the same name once case and Unicode normalization are folded
/// (REQ-VLT-8): they cannot both exist on a case-insensitive or normalizing file system. Each pair
/// is ordered, and the list is sorted. The actual names are returned as they are.
pub fn name_collisions(files: &[VaultPath]) -> Vec<(VaultPath, VaultPath)> {
    let mut groups: BTreeMap<String, Vec<&VaultPath>> = BTreeMap::new();
    for f in files {
        groups.entry(fold(f.as_str())).or_default().push(f);
    }
    let mut out = Vec::new();
    for (_, mut group) in groups {
        group.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        group.dedup();
        for i in 0..group.len() {
            for j in i + 1..group.len() {
                out.push((group[i].clone(), group[j].clone()));
            }
        }
    }
    out.sort_by(|a, b| {
        a.0.as_str()
            .cmp(b.0.as_str())
            .then(a.1.as_str().cmp(b.1.as_str()))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_device_names_are_reserved_with_or_without_an_extension_and_in_any_case() {
        for name in [
            "CON",
            "con.txt",
            "Prn",
            "AUX.md",
            "nul",
            "COM1",
            "com9.txt",
            "LPT5",
            "lpt1.md",
            "CONIN$",
            "conout$.txt",
            "COM\u{b9}",
            "LPT\u{b2}.md",
            "COM\u{b3}",
        ] {
            assert!(is_reserved(name), "{name} is a Windows device name");
        }
    }

    #[test]
    fn names_that_only_look_like_device_names_are_fine() {
        for name in [
            "COM0",
            "COM10",
            "LPT0",
            "CONSOLE",
            "console.md",
            "NULL",
            "COM",
            "notes",
            "CONIN",
        ] {
            assert!(!is_reserved(name), "{name} is not reserved");
        }
    }
}
