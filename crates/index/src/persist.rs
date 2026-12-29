//! The on-disk copy of the index (REQ-VLT-10). Derived data only: it holds each file's fingerprint
//! and text, and everything else is derived from those when the index is opened, so a damaged or
//! outdated cache is simply thrown away and rebuilt from the files (REQ-SRCH-1).

use std::path::Path;

use crate::contract::IndexError;

const MAGIC: &[u8; 10] = b"RGLTHIDX2\n";
const FILE_NAME: &str = "index-v2.bin";

/// One stored file.
pub(crate) struct StoredDoc {
    pub path: String,
    pub size: u64,
    pub mtime_ns: i128,
    /// Creation time where the platform reported it. The cache version was bumped from v1 to
    /// v2 when this field and the all-file `created_ns` metadata landed; a v1 cache is rejected
    /// and rebuilt.
    pub created_ns: Option<i128>,
    /// A note's text, or the text extracted from another file.
    pub text: Option<String>,
}

/// Everything persisted.
pub(crate) struct Stored {
    pub docs: Vec<StoredDoc>,
    pub opens: Vec<(String, u32, u64)>,
    pub tick: u64,
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_u64(out, b.len() as u64);
    out.extend_from_slice(b);
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], IndexError> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| IndexError::Corrupt("truncated".to_string()))?;
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u64(&mut self) -> Result<u64, IndexError> {
        let mut a = [0u8; 8];
        a.copy_from_slice(self.take(8)?);
        Ok(u64::from_le_bytes(a))
    }

    fn i128(&mut self) -> Result<i128, IndexError> {
        let mut a = [0u8; 16];
        a.copy_from_slice(self.take(16)?);
        Ok(i128::from_le_bytes(a))
    }

    fn string(&mut self) -> Result<String, IndexError> {
        let n =
            usize::try_from(self.u64()?).map_err(|_| IndexError::Corrupt("length".to_string()))?;
        String::from_utf8(self.take(n)?.to_vec())
            .map_err(|_| IndexError::Corrupt("text".to_string()))
    }
}

/// Write the cache atomically (temporary file, then rename).
pub(crate) fn save(dir: &Path, stored: &Stored) -> Result<(), IndexError> {
    let mut body = Vec::new();
    put_u64(&mut body, stored.docs.len() as u64);
    for d in &stored.docs {
        put_bytes(&mut body, d.path.as_bytes());
        put_u64(&mut body, d.size);
        body.extend_from_slice(&d.mtime_ns.to_le_bytes());
        match d.created_ns {
            Some(ns) => {
                body.push(1);
                body.extend_from_slice(&ns.to_le_bytes());
            }
            None => body.push(0),
        }
        match &d.text {
            Some(t) => {
                body.push(1);
                put_bytes(&mut body, t.as_bytes());
            }
            None => body.push(0),
        }
    }
    put_u64(&mut body, stored.opens.len() as u64);
    for (path, count, tick) in &stored.opens {
        put_bytes(&mut body, path.as_bytes());
        put_u64(&mut body, u64::from(*count));
        put_u64(&mut body, *tick);
    }
    put_u64(&mut body, stored.tick);
    let mut out = Vec::with_capacity(body.len() + 32);
    out.extend_from_slice(MAGIC);
    put_u64(&mut out, checksum(&body));
    out.extend_from_slice(&body);
    let io = |e: std::io::Error| IndexError::Source(e.to_string());
    std::fs::create_dir_all(dir).map_err(io)?;
    let tmp = dir.join(format!(".{FILE_NAME}.tmp"));
    std::fs::write(&tmp, &out).map_err(io)?;
    std::fs::rename(&tmp, dir.join(FILE_NAME)).map_err(io)?;
    Ok(())
}

/// Read the cache. `Ok(None)` when there is none; `Err(Corrupt)` when it cannot be trusted.
pub(crate) fn load(dir: &Path) -> Result<Option<Stored>, IndexError> {
    let data = match std::fs::read(dir.join(FILE_NAME)) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(IndexError::Source(e.to_string())),
    };
    if data.len() < MAGIC.len() + 8 || &data[..MAGIC.len()] != MAGIC {
        return Err(IndexError::Corrupt("not an index file".to_string()));
    }
    let mut head = Reader {
        data: &data,
        pos: MAGIC.len(),
    };
    let expected = head.u64()?;
    let body = &data[head.pos..];
    if checksum(body) != expected {
        return Err(IndexError::Corrupt("checksum mismatch".to_string()));
    }
    let mut r = Reader { data: body, pos: 0 };
    let count = r.u64()?;
    let mut docs = Vec::new();
    for _ in 0..count {
        let path = r.string()?;
        let size = r.u64()?;
        let mtime_ns = r.i128()?;
        let created_ns = match r.take(1)?[0] {
            0 => None,
            1 => Some(r.i128()?),
            _ => return Err(IndexError::Corrupt("created flag".to_string())),
        };
        let text = match r.take(1)?[0] {
            0 => None,
            1 => Some(r.string()?),
            _ => return Err(IndexError::Corrupt("flag".to_string())),
        };
        docs.push(StoredDoc {
            path,
            size,
            mtime_ns,
            created_ns,
            text,
        });
    }
    let open_count = r.u64()?;
    let mut opens = Vec::new();
    for _ in 0..open_count {
        let path = r.string()?;
        let count = u32::try_from(r.u64()?).unwrap_or(u32::MAX);
        let tick = r.u64()?;
        opens.push((path, count, tick));
    }
    let tick = r.u64()?;
    Ok(Some(Stored { docs, opens, tick }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;

    #[test]
    fn a_saved_cache_loads_back_and_garbage_is_corrupt() {
        let dir = scratch_root().join(format!("regolith-index-persist-{}", std::process::id()));
        let stored = Stored {
            docs: vec![StoredDoc {
                path: "a.md".to_string(),
                size: 3,
                mtime_ns: -5,
                created_ns: Some(-9),
                text: Some("abc".to_string()),
            }],
            opens: vec![("a.md".to_string(), 2, 7)],
            tick: 9,
        };
        save(&dir, &stored).expect("save");
        let back = load(&dir).expect("load").expect("present");
        assert_eq!(back.docs.len(), 1);
        assert_eq!(back.docs[0].mtime_ns, -5);
        assert_eq!(back.docs[0].created_ns, Some(-9));
        assert_eq!(back.docs[0].text.as_deref(), Some("abc"));
        assert_eq!(back.opens, vec![("a.md".to_string(), 2, 7)]);
        assert_eq!(back.tick, 9);
        std::fs::write(dir.join(FILE_NAME), b"garbage, not an index").expect("write");
        assert!(matches!(load(&dir), Err(IndexError::Corrupt(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
