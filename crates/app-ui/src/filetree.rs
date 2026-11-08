//! The file tree model (REQ-FOLD-1, REQ-FOLD-2): which rows show, and what a click does.

use std::collections::BTreeSet;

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
    pub fn rows(&self, files: &[VaultPath]) -> Vec<TreeRow> {
        let mut out = Vec::new();
        self.list(files, "", 0, &mut out);
        out
    }

    fn list(&self, files: &[VaultPath], folder: &str, depth: usize, out: &mut Vec<TreeRow>) {
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let mut subfolders: BTreeSet<String> = BTreeSet::new();
        let mut here: Vec<&VaultPath> = Vec::new();
        for f in files {
            let Some(rest) = f.as_str().strip_prefix(prefix.as_str()) else {
                continue;
            };
            match rest.find('/') {
                Some(i) => {
                    subfolders.insert(rest[..i].to_string());
                }
                None => here.push(f),
            }
        }
        let mut folders: Vec<String> = subfolders.into_iter().collect();
        folders.sort_by_key(|n| n.to_lowercase());
        let own_page: Option<String> = if folder.is_empty() || !self.hide_folder_pages {
            None
        } else {
            VaultPath::new(folder)
                .ok()
                .and_then(|vp| folder_page(files, &vp, &self.conventions))
                .map(|p| p.as_str().to_string())
        };
        for name in folders {
            let path = format!("{prefix}{name}");
            let expanded = self.expanded.contains(&path);
            let page = VaultPath::new(&path)
                .ok()
                .and_then(|vp| folder_page(files, &vp, &self.conventions))
                .map(|p| p.as_str().to_string());
            out.push(TreeRow {
                path: path.clone(),
                name,
                depth,
                kind: RowKind::Folder { expanded, page },
            });
            if expanded {
                self.list(files, &path, depth + 1, out);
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
