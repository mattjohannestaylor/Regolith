#!/usr/bin/env python3
"""Regenerate crates/vault-core/src/normalize.rs from the Unicode database (standard library only).

Run with: python3 scripts/gen_normalize.py
The generated module holds single-step canonical decompositions and primary composites for Latin,
Greek and Cyrillic (REQ-VLT-8). It does not use cargo.
"""
import pathlib
import unicodedata as u

RANGES = [(0xC0, 0x24F), (0x300, 0x36F), (0x370, 0x3FF), (0x400, 0x4FF), (0x1E00, 0x1EFF), (0x1F00, 0x1FFF)]
OUT = pathlib.Path(__file__).resolve().parent.parent / "crates/vault-core/src/normalize.rs"

TAIL = '''fn decompose_char(c: char, out: &mut Vec<char>) {
    let cp = c as u32;
    if let Ok(i) = DECOMP.binary_search_by_key(&cp, |e| e.0) {
        let (_, a, b) = DECOMP[i];
        if let Some(first) = char::from_u32(a) {
            decompose_char(first, out);
        }
        if b != 0 {
            if let Some(second) = char::from_u32(b) {
                decompose_char(second, out);
            }
        }
    } else {
        out.push(c);
    }
}

fn compose_pair(a: char, b: char) -> Option<char> {
    let key = (a as u32, b as u32);
    COMPOSE
        .binary_search_by(|e| (e.0, e.1).cmp(&key))
        .ok()
        .and_then(|i| char::from_u32(COMPOSE[i].2))
}

/// Canonical decomposition (NFD) of `text`.
pub(crate) fn nfd(text: &str) -> String {
    let mut chars = Vec::with_capacity(text.len());
    for c in text.chars() {
        decompose_char(c, &mut chars);
    }
    chars.into_iter().collect()
}

/// Canonical composition (NFC) of `text`.
pub(crate) fn nfc(text: &str) -> String {
    if text.is_ascii() {
        return text.to_string();
    }
    let decomposed: Vec<char> = nfd(text).chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(decomposed.len());
    for c in decomposed {
        if let Some(&last) = out.last() {
            if let Some(composed) = compose_pair(last, c) {
                let n = out.len();
                out[n - 1] = composed;
                continue;
            }
        }
        out.push(c);
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_and_decomposed_forms_meet_in_nfc() {
        assert_eq!(nfc("Cafe\\u{301}"), "Caf\\u{e9}");
        assert_eq!(nfc("Caf\\u{e9}"), "Caf\\u{e9}");
        assert_eq!(nfd("Caf\\u{e9}"), "Cafe\\u{301}");
    }

    #[test]
    fn ascii_is_returned_unchanged() {
        assert_eq!(nfc("plain"), "plain");
        assert_eq!(nfd("plain"), "plain");
    }
}'''

dec, comp = [], []
for a, b in RANGES:
    for cp in range(a, b + 1):
        ch = chr(cp)
        d = u.decomposition(ch)
        if not d or d.startswith("<"):
            continue
        parts = [int(x, 16) for x in d.split()]
        if len(parts) == 2:
            dec.append((cp, parts[0], parts[1]))
            if u.normalize("NFC", chr(parts[0]) + chr(parts[1])) == ch:
                comp.append((parts[0], parts[1], cp))
        elif len(parts) == 1:
            dec.append((cp, parts[0], 0))
dec.sort()
comp.sort()
lines = [
    "//! Canonical Unicode normalization for the scripts a vault is likely to contain (Latin, Greek,",
    "//! Cyrillic). Generated from the Unicode database with `scripts/gen_normalize.py`; standard library only",
    "//! (D44). Hangul and combining-mark reordering are not covered, which is enough to match file names",
    "//! typed on different systems (REQ-VLT-8).",
    "",
    "/// Single-step canonical decompositions: (character, first, second); second is 0 for a singleton.",
    "const DECOMP: &[(u32, u32, u32)] = &[",
]
lines += [f"    ({c:#x}, {a:#x}, {b:#x})," for c, a, b in dec]
lines += ["];", "", "/// Primary composites: (first, second, composed), sorted by (first, second).", "const COMPOSE: &[(u32, u32, u32)] = &["]
lines += [f"    ({a:#x}, {b:#x}, {c:#x})," for a, b, c in comp]
lines += ["];", "", TAIL]
OUT.write_text("\n".join(lines) + "\n")
print("wrote", OUT, len(dec), len(comp))
