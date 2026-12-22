//! Recovery snapshots under `.regolith/recovery/` (REQ-VLT-6).
//!
//! One file per note and run, named by a hash of both, so a newer snapshot replaces the older one of
//! the same run and never one that an earlier run left behind.
//! The file is a small text header followed by the raw bytes:
//!
//! ```text
//! REGOLITH-RECOVERY 1
//! path <hex of the vault path>
//! base <size> <mtime_ns> <hash>      (or: base none)
//! data
//! <raw bytes>
//! ```

use crate::contract::{Fingerprint, RecoveryEntry, RecoveryRelation, VaultError, VaultPath};
use crate::vault_impl::{VaultImpl, hash_bytes, relation};

const MAGIC: &str = "REGOLITH-RECOVERY 1";

fn io_err(e: std::io::Error) -> VaultError {
    VaultError::Io(e.to_string())
}

fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<String> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() / 2);
    for i in (0..text.len()).step_by(2) {
        bytes.push(u8::from_str_radix(&text[i..i + 2], 16).ok()?);
    }
    String::from_utf8(bytes).ok()
}

fn dir_of(vault: &VaultImpl) -> std::path::PathBuf {
    vault.root_path().join(".regolith").join("recovery")
}

fn file_name(id: u64) -> String {
    format!("{id:016x}.snap")
}

/// The file a snapshot goes to and its whole content. Makes the folder.
fn file_of(
    vault: &VaultImpl,
    path: &VaultPath,
    bytes: &[u8],
    base: Option<Fingerprint>,
) -> Result<(std::path::PathBuf, Vec<u8>), VaultError> {
    // The id is per run as well as per note (D360): a snapshot from a run that crashed is never
    // overwritten by the next run before the user has decided about it.
    let id = hash_bytes(format!("{}\n{}", vault.run_stamp(), path.as_str()).as_bytes());
    let dir = dir_of(vault);
    if vault.fs().metadata(&dir).is_err() {
        vault.fs().create_dir_all(&dir).map_err(io_err)?;
    }
    let base_line = match base {
        Some(f) => format!("base {} {} {}", f.size, f.mtime_ns, f.hash),
        None => "base none".to_string(),
    };
    let mut content =
        format!("{MAGIC}\npath {}\n{base_line}\ndata\n", hex(path.as_str())).into_bytes();
    content.extend_from_slice(bytes);
    Ok((dir.join(file_name(id)), content))
}

pub(crate) fn stage(
    vault: &VaultImpl,
    path: &VaultPath,
    bytes: &[u8],
    base: Option<Fingerprint>,
) -> Option<(crate::Stager, Vec<u8>)> {
    let (target, content) = file_of(vault, path, bytes, base).ok()?;
    Some((vault.stager_for(&target, false)?, content))
}

pub(crate) fn snapshot(
    vault: &mut VaultImpl,
    path: &VaultPath,
    bytes: &[u8],
    base: Option<Fingerprint>,
) -> Result<(), VaultError> {
    let (target, content) = file_of(vault, path, bytes, base)?;
    vault
        .write_atomic(&target, &content, None, crate::vault_impl::Over::Anything)
        .map(|_| ())
}

struct Parsed {
    path: VaultPath,
    base: Option<Fingerprint>,
    bytes: Vec<u8>,
}

fn next_line(data: &[u8]) -> Option<(&str, &[u8])> {
    let end = data.iter().position(|&b| b == b'\n')?;
    let line = std::str::from_utf8(&data[..end]).ok()?;
    Some((line, &data[end + 1..]))
}

fn parse(data: &[u8]) -> Option<Parsed> {
    let (magic, rest) = next_line(data)?;
    if magic != MAGIC {
        return None;
    }
    let (path_line, rest) = next_line(rest)?;
    let path = VaultPath::new(&unhex(path_line.strip_prefix("path ")?)?).ok()?;
    let (base_line, rest) = next_line(rest)?;
    let base_text = base_line.strip_prefix("base ")?;
    let base = if base_text == "none" {
        None
    } else {
        let mut parts = base_text.split(' ');
        Some(Fingerprint {
            size: parts.next()?.parse().ok()?,
            mtime_ns: parts.next()?.parse().ok()?,
            hash: parts.next()?.parse().ok()?,
        })
    };
    let (data_line, rest) = next_line(rest)?;
    if data_line != "data" {
        return None;
    }
    Some(Parsed {
        path,
        base,
        bytes: rest.to_vec(),
    })
}

pub(crate) fn pending(vault: &VaultImpl) -> Result<Vec<RecoveryEntry>, VaultError> {
    let dir = dir_of(vault);
    let entries = match vault.fs().read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_err(e)),
    };
    let mut out = Vec::new();
    for entry in entries {
        let Some(stem) = entry.name.strip_suffix(".snap") else {
            continue;
        };
        let Ok(id) = u64::from_str_radix(stem, 16) else {
            continue;
        };
        let Ok(data) = vault.fs().read(&dir.join(&entry.name)) else {
            continue;
        };
        match parse(&data) {
            Some(parsed) => {
                let relation = relation(vault, &parsed.path, parsed.base.as_ref());
                out.push(RecoveryEntry {
                    id,
                    path: parsed.path,
                    bytes: parsed.bytes,
                    relation,
                });
            }
            None => {
                // Unreadable: listed with the raw bytes, never deleted.
                if let Ok(path) = VaultPath::new(&format!(".regolith/recovery/{}", entry.name)) {
                    out.push(RecoveryEntry {
                        id,
                        path,
                        bytes: data,
                        relation: RecoveryRelation::DiskChanged,
                    });
                }
            }
        }
    }
    out.sort_by_key(|e| e.id);
    Ok(out)
}

pub(crate) fn discard(vault: &mut VaultImpl, id: u64) -> Result<(), VaultError> {
    let target = dir_of(vault).join(file_name(id));
    match vault.fs().remove_file(&target) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_err(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        assert_eq!(unhex(&hex("a/b café.md")).as_deref(), Some("a/b café.md"));
        assert_eq!(unhex("zz"), None);
        assert_eq!(unhex("abc"), None);
    }

    #[test]
    fn a_snapshot_file_parses_back() {
        let path = VaultPath::new("n.md").expect("valid");
        let mut data =
            format!("{MAGIC}\npath {}\nbase 3 4 5\ndata\n", hex(path.as_str())).into_bytes();
        data.extend_from_slice(b"raw\nbytes");
        let parsed = parse(&data).expect("parses");
        assert_eq!(parsed.path, path);
        assert_eq!(
            parsed.base,
            Some(Fingerprint {
                size: 3,
                mtime_ns: 4,
                hash: 5
            })
        );
        assert_eq!(parsed.bytes, b"raw\nbytes");
        assert!(parse(b"garbage").is_none());
    }
}
