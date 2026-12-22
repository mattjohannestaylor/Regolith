//! Pictures and files pasted or dropped into a note (D360): each is copied into the vault's
//! attachments folder, and the note gets a link to it.

use std::path::{Path, PathBuf};

use gpui::{ClipboardEntry, ClipboardItem, ExternalPaths};
use regolith_markdown_editor_engine::Paste;
use regolith_markdown_vault_core::{NewLinkFormat, format_new_link};

use super::editor_image::percent_decode;
use super::*;
use crate::durable;

/// Something to put into the vault.
enum Incoming {
    Picture {
        bytes: Vec<u8>,
        extension: &'static str,
    },
    File(PathBuf),
}

/// What the clipboard holds besides text. A picture that comes with text (a table cell, a word
/// processor) is text to a note.
fn incoming(item: &ClipboardItem) -> Vec<Incoming> {
    let files: Vec<Incoming> = item
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
            _ => None,
        })
        .flatten()
        .cloned()
        .map(Incoming::File)
        .collect();
    if !files.is_empty() {
        return files;
    }
    if let Some(text) = item.text().filter(|text| !text.trim().is_empty()) {
        return file_addresses(&text);
    }
    item.entries()
        .iter()
        .filter_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(Incoming::Picture {
                bytes: image.bytes.clone(),
                extension: image.format.extension(),
            }),
            _ => None,
        })
        .collect()
}

/// The files that `text` names, when it is nothing but `file://` addresses of files that exist. On
/// X11 a copied file arrives only like this.
fn file_addresses(text: &str) -> Vec<Incoming> {
    let paths: Option<Vec<PathBuf>> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let path = PathBuf::from(percent_decode(line.strip_prefix("file://")?));
            path.is_file().then_some(path)
        })
        .collect();
    paths
        .unwrap_or_default()
        .into_iter()
        .map(Incoming::File)
        .collect()
}

/// Copy `item` into the vault and return its path there. A file that is in the vault already is
/// only linked.
fn take_in(
    root: &Path,
    folder_name: &str,
    item: Incoming,
    stamp: &str,
) -> std::io::Result<PathBuf> {
    let folder = root.join(folder_name);
    let (name, bytes) = match item {
        Incoming::Picture { bytes, extension } => {
            (format!("Pasted picture {stamp}.{extension}"), bytes)
        }
        Incoming::File(path) => {
            let real = path.canonicalize()?;
            if !real.is_file() {
                return Err(std::io::Error::other(
                    "only files can be added, not folders",
                ));
            }
            if let Ok(inside) = real.strip_prefix(root.canonicalize()?) {
                return Ok(inside.to_path_buf());
            }
            let name = path
                .file_name()
                .map(|name| link_safe(&name.to_string_lossy()))
                .unwrap_or_else(|| "file".to_string());
            (name, std::fs::read(&real)?)
        }
    };
    // The folder may be a link, or lie behind one, that leads out of the vault.
    let real_root = root.canonicalize()?;
    let nearest = folder.ancestors().find(|dir| dir.exists());
    if !nearest.is_some_and(|dir| {
        dir.canonicalize()
            .is_ok_and(|real| real.starts_with(&real_root))
    }) {
        return Err(std::io::Error::other(
            "the folder for added files leads out of the vault",
        ));
    }
    std::fs::create_dir_all(&folder)?;
    let written = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => {
            durable::write_beside(&folder, stem, extension, &bytes)?
        }
        _ => {
            let path = folder.join(&name);
            durable::write_new(&path, &bytes)?;
            path
        }
    };
    let name = written.file_name().unwrap_or_default();
    Ok(Path::new(folder_name).join(name))
}

/// A file name a link can hold: `#`, `|`, `^` and brackets mean something in one.
fn link_safe(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| match c {
            '#' | '|' | '^' | '[' | ']' | '%' | '\\' | ':' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let name = name.trim_start_matches('.').trim();
    if name.is_empty() {
        "file".to_string()
    } else {
        name.to_string()
    }
}

impl RootView {
    /// `pane` takes pasted and dropped files before the editor does.
    pub(super) fn takes_files(&self, pane: Div, cx: &mut Context<Self>) -> Div {
        pane.capture_action(cx.listener(|this, _: &Paste, _, cx| {
            let items = cx
                .read_from_clipboard()
                .map(|item| incoming(&item))
                .unwrap_or_default();
            if !items.is_empty() {
                cx.stop_propagation();
                this.add_files(items, cx);
            }
        }))
        .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
            let items = paths.paths().iter().cloned().map(Incoming::File).collect();
            this.add_files(items, cx);
        }))
    }

    fn add_files(&mut self, items: Vec<Incoming>, cx: &mut Context<Self>) {
        let editor = self.editor();
        if self.open_ref().is_none() || editor.read(cx).is_read_only() {
            self.status = self.msg("paste.no_note");
            cx.notify();
            return;
        }
        let root = self.vault_root.clone();
        let folder = self.vault_folders.attachments().to_string();
        let stamp = jiff::Zoned::now().strftime("%Y-%m-%d %H%M%S").to_string();
        let copied = cx.background_executor().spawn(async move {
            items
                .into_iter()
                .map(|item| take_in(&root, &folder, item, &stamp).map_err(|e| e.to_string()))
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let copied = copied.await;
            let _ = this.update(cx, |this, cx| this.link_files(&editor, copied, cx));
        })
        .detach();
    }

    /// Write a link to each file that arrived at the caret of `editor`.
    fn link_files(
        &mut self,
        editor: &Entity<EditorState>,
        copied: Vec<Result<PathBuf, String>>,
        cx: &mut Context<Self>,
    ) {
        self.refresh_files();
        let from = self
            .all_tabs()
            .find(|tab| tab.editor == *editor)
            .and_then(|tab| tab.open.as_ref())
            .map(|open| open.path.clone());
        let mut links = Vec::new();
        let mut failed = None;
        for path in copied {
            let target = path.and_then(|path| {
                VaultPath::new(&path.to_string_lossy().replace('\\', "/"))
                    .map_err(|e| format!("{e:?}"))
            });
            match target {
                Ok(target) => {
                    self.log
                        .event("paste", &format!("added {}", target.as_str()));
                    links.extend(from.as_ref().and_then(|from| self.file_link(from, &target)));
                }
                Err(reason) => {
                    self.log.event("error", &format!("paste failed: {reason}"));
                    failed = Some(reason);
                }
            }
        }
        if !links.is_empty() {
            let text = links.join("\n");
            editor.update(cx, |ed, cx| {
                let (a, b) = ed.selection();
                ed.replace_range(a.min(b)..a.max(b), &text, cx);
            });
            self.push_editor_edits(editor, cx);
            self.refresh_outline(cx);
            self.schedule_autosave(cx);
        }
        self.status = match failed {
            Some(reason) => self.msgf("paste.failed", &[("reason", &reason)]),
            None => self.msgf(
                "paste.added",
                &[
                    ("folder", self.vault_folders.attachments()),
                    ("count", &links.len().to_string()),
                ],
            ),
        };
        cx.notify();
    }

    /// A link to a file as the vault writes them: pictures and PDFs show in the note.
    fn file_link(&self, from: &VaultPath, target: &VaultPath) -> Option<String> {
        let extension = target.as_str().rsplit('.').next()?.to_lowercase();
        let shown = matches!(
            extension.as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "pdf" | "canvas"
        );
        self.with_session(|s| {
            format_new_link(
                &NewLinkFormat::default(),
                from,
                target,
                None,
                None,
                shown,
                &s.link_candidates(),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use gpui::{ClipboardString, Image, ImageFormat};
    use regolith_markdown_testkit::tempdir::TempDir;

    use super::*;

    #[cfg(unix)]
    #[test]
    fn an_added_file_never_leaves_the_vault() {
        let vault = TempDir::new("paste_link_vault").expect("temp dir");
        let outside = TempDir::new("paste_link_outside").expect("temp dir");
        std::os::unix::fs::symlink(outside.path(), vault.path().join("files")).expect("link");
        let picture = || Incoming::Picture {
            bytes: b"png".to_vec(),
            extension: "png",
        };
        for folder in ["files", "files/new"] {
            assert!(
                take_in(vault.path(), folder, picture(), "s").is_err(),
                "{folder}"
            );
        }
        let left = std::fs::read_dir(outside.path()).expect("list").count();
        assert_eq!(left, 0);
        let path = take_in(vault.path(), "media/2026", picture(), "s").expect("written");
        assert_eq!(path, Path::new("media/2026/Pasted picture s.png"));
    }

    #[test]
    fn a_pasted_file_is_copied_once_and_never_replaces_another() {
        let vault = TempDir::new("paste_vault").expect("temp dir");
        let outside = TempDir::new("paste_outside").expect("temp dir");
        let source = outside.path().join("plan #1.png");
        std::fs::write(&source, b"one").expect("write");
        let add = |path: &Path| {
            take_in(
                vault.path(),
                "attachments",
                Incoming::File(path.to_path_buf()),
                "s",
            )
        };
        let first = add(&source).expect("copied");
        assert_eq!(first, Path::new("attachments/plan -1.png"));
        std::fs::write(&source, b"two").expect("write");
        let second = add(&source).expect("copied");
        assert_eq!(second, Path::new("attachments/plan -1-2.png"));
        let read = |path: &Path| std::fs::read(vault.path().join(path)).expect("read");
        assert_eq!(read(&first), b"one");
        assert_eq!(read(&second), b"two");
        // Already in the vault: nothing is copied.
        assert_eq!(add(&vault.path().join(&first)).expect("linked"), first);
        assert!(add(outside.path()).is_err(), "a folder");
        let picture = Incoming::Picture {
            bytes: b"png".to_vec(),
            extension: "png",
        };
        let path =
            take_in(vault.path(), "attachments", picture, "2026-01-02 030405").expect("written");
        assert_eq!(
            path,
            Path::new("attachments/Pasted picture 2026-01-02 030405.png")
        );
        assert_eq!(link_safe("..hidden|x"), "hidden-x");
        assert_eq!(link_safe("..."), "file");
    }

    #[test]
    fn text_on_the_clipboard_wins_over_its_picture() {
        let picture = || ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, vec![1]));
        let text = |s: &str| ClipboardEntry::String(ClipboardString::new(s.to_string()));
        let count = |entries: Vec<ClipboardEntry>| incoming(&ClipboardItem { entries }).len();
        assert_eq!(count(vec![picture()]), 1);
        assert_eq!(count(vec![text(" "), picture()]), 1);
        assert_eq!(count(vec![text("cell"), picture()]), 0);
        assert_eq!(count(vec![text("cell")]), 0);
        let dir = TempDir::new("paste address").expect("temp dir");
        let file = dir.path().join("a b.txt");
        std::fs::write(&file, b"x").expect("write");
        let address = format!("file://{}", file.display()).replace(' ', "%20");
        assert_eq!(count(vec![text(&format!("{address}\r\n"))]), 1);
        assert_eq!(count(vec![text(&format!("{address}\nand words"))]), 0);
        assert_eq!(count(vec![text("file:///no/such/file")]), 0);
    }
}
