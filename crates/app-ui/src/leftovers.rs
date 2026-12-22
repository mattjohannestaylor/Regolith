//! Files a save left behind when the application or the computer stopped in the middle (D360, D18).
//!
//! A save writes `.<name>.regolith-tmp-<process>-<number>` beside the note and moves it into place.
//! After a crash that file stays, hidden and unknown to everyone. Its text may exist nowhere else,
//! so it goes to the trash, where it can be read and put back, unless the note already holds it.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::trash::{TrashError, trash_file};

/// A younger file may belong to a save that is still running, here or on a synchronised computer.
pub const MIN_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// What [`tidy`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tidied {
    /// Files that held nothing new and are gone.
    pub removed: usize,
    /// Files that are now in the trash, under the name they have there.
    pub trashed: Vec<String>,
    /// Files that could not be dealt with and are still there, with the reason.
    pub failed: Vec<String>,
}

/// The name of the note a temporary file was made for. `None` for any other file.
fn made_for(name: &str) -> Option<&str> {
    let (stem, id) = name.strip_prefix('.')?.rsplit_once(".regolith-tmp-")?;
    let (process, number) = id.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (!stem.is_empty() && digits(process) && digits(number)).then_some(stem)
}

/// `Ideas.md` becomes `Ideas (unfinished save).md`, so putting it back never meets the note itself.
fn rescued_name(stem: &str) -> String {
    match stem.rsplit_once('.') {
        Some((name, ext)) if !name.is_empty() => format!("{name} (unfinished save).{ext}"),
        _ => format!("{stem} (unfinished save)"),
    }
}

fn find(root: &Path, now: SystemTime) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                // Hidden folders belong to other programs, or hold no notes. A link is not a folder here.
                if !name.starts_with('.') {
                    folders.push(entry.path());
                }
            } else if kind.is_file()
                && made_for(name).is_some()
                && entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age >= MIN_AGE))
            {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found
}

/// Deal with every left-over file under `root` that is older than [`MIN_AGE`].
pub fn tidy(root: &Path, now: SystemTime) -> Tidied {
    let mut done = Tidied::default();
    let seconds = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    for path in find(root, now) {
        let (Some(folder), Some(stem)) = (
            path.parent(),
            path.file_name().and_then(|n| n.to_str()).and_then(made_for),
        ) else {
            continue;
        };
        let mut rescued = None;
        let result = std::fs::read(&path)
            .map_err(|e| TrashError::Io(e.to_string()))
            .and_then(|bytes| {
                let known = bytes.is_empty()
                    || std::fs::read(folder.join(stem)).is_ok_and(|note| note == bytes);
                if !known {
                    let place = folder.join(rescued_name(stem));
                    let place = place.strip_prefix(root).unwrap_or(&place);
                    let place = place.to_string_lossy().replace('\\', "/");
                    trash_file(root, &place, &bytes, seconds)?;
                    rescued = Some(place);
                }
                std::fs::remove_file(&path).map_err(|e| TrashError::Io(e.to_string()))
            });
        match (result, rescued) {
            (Err(e), _) => done.failed.push(format!("{}: {e}", path.display())),
            (Ok(()), Some(place)) => done.trashed.push(place),
            (Ok(()), None) => done.removed += 1,
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;

    #[test]
    fn only_the_names_a_save_makes_are_recognised() {
        assert_eq!(made_for(".a.md.regolith-tmp-12-3"), Some("a.md"));
        for other in [
            "a.md.regolith-tmp-12-3",
            ".a.md.regolith-tmp-12",
            ".a.md.regolith-tmp-x-3",
            "..regolith-tmp-1-2",
            ".regolith-tmp-1-2",
            ".a.md",
        ] {
            assert_eq!(made_for(other), None, "{other}");
        }
    }

    #[test]
    fn old_leftovers_go_and_their_text_is_kept_when_the_note_does_not_have_it() {
        let root = scratch_root().join(format!("regolith-leftovers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write("sub/a.md", "old");
        write("sub/.a.md.regolith-tmp-1-1", "never saved");
        write("sub/.a.md.regolith-tmp-1-2", "old");
        write(".b.md.regolith-tmp-1-3", "");
        write(".git/.c.md.regolith-tmp-1-4", "not ours");
        write(".mine", "a file of the user");

        // They were made just now, so they may still be in use.
        let now = SystemTime::now();
        assert_eq!(tidy(&root, now), Tidied::default());

        let done = tidy(&root, now + MIN_AGE + Duration::from_secs(60));
        assert_eq!(done.removed, 2);
        assert_eq!(done.trashed, ["sub/a (unfinished save).md"]);
        assert!(done.failed.is_empty(), "{:?}", done.failed);
        assert!(!root.join("sub/.a.md.regolith-tmp-1-1").exists());
        assert!(root.join(".git/.c.md.regolith-tmp-1-4").exists());
        assert!(root.join(".mine").exists());
        assert_eq!(std::fs::read(root.join("sub/a.md")).unwrap(), b"old");
        let trashed = crate::trash::list(&root).unwrap();
        assert_eq!(trashed.len(), 1);
        assert_eq!(trashed[0].bytes, b"never saved");
        crate::trash::restore(&root, &trashed[0].id).unwrap();
        assert_eq!(
            std::fs::read(root.join("sub/a (unfinished save).md")).unwrap(),
            b"never saved"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
