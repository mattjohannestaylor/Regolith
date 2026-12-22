//! The file tree model (REQ-FOLD-1, REQ-FOLD-2): which rows show, and what a click does.

use std::collections::{BTreeMap, BTreeSet};

use regolith_markdown_vault_core::{VaultPath, folder_page};

/// What a click asks the shell to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeAction {
    /// Open this file.
    OpenFile(String),
    /// Open this folder page.
    OpenFolderPage(String),
    /// Nothing to open; only the tree changed.
    None,
}

/// Whether a row is a file or a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// A file.
    File,
    /// A folder.
    Folder {
        /// Whether its children show.
        expanded: bool,
        /// Its page by convention, if any.
        page: Option<String>,
    },
}

/// One row of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    /// Vault path.
    pub path: String,
    /// The last path part.
    pub name: String,
    /// Depth, 0 at the vault root.
    pub depth: usize,
    /// File or folder.
    pub kind: RowKind,
}

/// The state of the tree: which folders are open, and the folder-page setting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileTreeState {
    /// Open folders.
    pub expanded: BTreeSet<String>,
    /// The setting that hides a folder page from the file list (REQ-FOLD-2).
    pub hide_folder_pages: bool,
    /// Page names by convention; empty means the defaults of `vault-core`.
    pub conventions: Vec<String>,
}

impl FileTreeState {
    /// A click on a folder's name. It opens the folder page and never collapses the folder: an open
    /// folder stays open, a closed one opens (REQ-FOLD-2). A folder with no page has nothing to
    /// open, so the click toggles it like a plain tree `[A]`.
    pub fn click_folder(&mut self, folder: &str, files: &[VaultPath]) -> TreeAction {
        let Ok(vp) = VaultPath::new(folder) else {
            return TreeAction::None;
        };
        match folder_page(files, &vp, &self.conventions) {
            Some(page) => {
                self.expanded.insert(folder.to_string());
                TreeAction::OpenFolderPage(page.as_str().to_string())
            }
            None => {
                self.toggle(folder);
                TreeAction::None
            }
        }
    }

    /// A click on a folder's chevron: it only opens or closes.
    pub fn click_chevron(&mut self, folder: &str) -> TreeAction {
        self.toggle(folder);
        TreeAction::None
    }

    /// A click on a file.
    pub fn click_file(&self, path: &str) -> TreeAction {
        TreeAction::OpenFile(path.to_string())
    }

    fn toggle(&mut self, folder: &str) {
        if !self.expanded.remove(folder) {
            self.expanded.insert(folder.to_string());
        }
    }

    /// The rows to draw: folders first, then files, each sorted without regard to case. The page of
    /// a folder is left out when the setting hides it.
    ///
    /// Only the folders on screen are indexed. One pass over the file list gives a level's folders
    /// and files; a level is visited only when its folder is expanded, so a collapsed tree on a
    /// 118k-file vault costs one pass instead of building a node for every path (D220). The old
    /// D188 index built the whole trie on every rebuild, which took 129 ms for the 27 rows a
    /// collapsed sidebar actually shows.
    pub fn rows(&self, files: &[VaultPath]) -> Vec<TreeRow> {
        self.rows_with(files, &[])
    }

    /// The same rows, with the vault's folders given as well, so a folder with no file in it shows too.
    pub fn rows_with(&self, files: &[VaultPath], folders: &[String]) -> Vec<TreeRow> {
        let mut out = Vec::new();
        self.list_level(files, folders, "", 0, &mut out);
        out
    }

    /// Folders that were open stay open when they, or a folder above them, get a new name.
    pub fn rename_expanded(&mut self, from: &str, to: &str) {
        self.expanded = std::mem::take(&mut self.expanded)
            .into_iter()
            .map(|folder| match folder.strip_prefix(from) {
                Some("") => to.to_string(),
                Some(rest) if rest.starts_with('/') => format!("{to}{rest}"),
                _ => folder,
            })
            .collect();
    }

    fn list_level(
        &self,
        files: &[VaultPath],
        all_folders: &[String],
        folder: &str,
        depth: usize,
        out: &mut Vec<TreeRow>,
    ) {
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        // The direct children of this level, in one pass. A folder's own files are the ones one
        // level down (used by `folder_page`); a deeper path only proves the folder exists.
        let mut folders: BTreeMap<&str, Vec<VaultPath>> = BTreeMap::new();
        let mut here: Vec<VaultPath> = Vec::new();
        for file in files {
            let Some(rest) = file.as_str().strip_prefix(prefix.as_str()) else {
                continue;
            };
            if rest.is_empty() {
                continue;
            }
            match rest.split_once('/') {
                Some((name, tail)) => {
                    let direct = folders.entry(name).or_default();
                    if !tail.is_empty() && !tail.contains('/') {
                        direct.push(file.clone());
                    }
                }
                None => here.push(file.clone()),
            }
        }
        for path in all_folders {
            if let Some(name) = path.strip_prefix(prefix.as_str())
                && !name.is_empty()
                && !name.contains('/')
            {
                folders.entry(name).or_default();
            }
        }
        let own_page: Option<String> = if folder.is_empty() || !self.hide_folder_pages {
            None
        } else {
            VaultPath::new(folder)
                .ok()
                .and_then(|vp| folder_page(&here, &vp, &self.conventions))
                .map(|p| p.as_str().to_string())
        };
        let mut names: Vec<&str> = folders.keys().copied().collect();
        names.sort_by_key(|name| name.to_lowercase());
        for name in names {
            let direct = folders.remove(name).unwrap_or_default();
            let path = if folder.is_empty() {
                name.to_string()
            } else {
                format!("{folder}/{name}")
            };
            let expanded = self.expanded.contains(&path);
            let page = VaultPath::new(&path)
                .ok()
                .and_then(|vp| folder_page(&direct, &vp, &self.conventions))
                .map(|p| p.as_str().to_string());
            out.push(TreeRow {
                path: path.clone(),
                name: name.to_string(),
                depth,
                kind: RowKind::Folder { expanded, page },
            });
            if expanded {
                self.list_level(files, all_folders, &path, depth + 1, out);
            }
        }
        here.sort_by_key(|f| f.file_name().to_lowercase());
        for f in here {
            if own_page.as_deref() == Some(f.as_str()) {
                continue;
            }
            out.push(TreeRow {
                path: f.as_str().to_string(),
                name: f.file_name().to_string(),
                depth,
                kind: RowKind::File,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_folder_has_a_row_and_open_folders_follow_a_rename() {
        let files = [VaultPath::new("Work/plan.md").unwrap()];
        let folders = ["Empty", "Work", "Work/Later"].map(str::to_string);
        let mut tree = FileTreeState::default();
        tree.expanded
            .extend(["Work".to_string(), "Work/Later".to_string()]);
        let shown = |tree: &FileTreeState| -> Vec<String> {
            tree.rows_with(&files, &folders)
                .into_iter()
                .map(|r| r.path)
                .collect()
        };
        assert_eq!(
            shown(&tree),
            ["Empty", "Work", "Work/Later", "Work/plan.md"]
        );
        tree.rename_expanded("Work", "Job");
        assert_eq!(
            tree.expanded.iter().collect::<Vec<_>>(),
            ["Job", "Job/Later"]
        );
        tree.rename_expanded("Jo", "X");
        assert!(tree.expanded.contains("Job"), "only whole names match");
    }
}
