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
    /// The file list is indexed once (D188). The old implementation rescanned every path for every
    /// folder, and called `folder_page` — itself four linear scans — for every folder too: with a
    /// 66,686-file vault that is hundreds of millions of comparisons on a single frame.
    pub fn rows(&self, files: &[VaultPath]) -> Vec<TreeRow> {
        let root = FolderNode::index(files);
        let mut out = Vec::new();
        self.list_node(&root, "", 0, &mut out);
        out
    }

    fn list_node(&self, node: &FolderNode, folder: &str, depth: usize, out: &mut Vec<TreeRow>) {
        let mut folders: Vec<(&String, &FolderNode)> = node.folders.iter().collect();
        folders.sort_by_key(|(name, _)| name.to_lowercase());
        let own_page: Option<String> = if folder.is_empty() || !self.hide_folder_pages {
            None
        } else {
            VaultPath::new(folder)
                .ok()
                .and_then(|vp| folder_page(&node.files, &vp, &self.conventions))
                .map(|p| p.as_str().to_string())
        };
        for (name, child) in folders {
            let path = if folder.is_empty() {
                name.clone()
            } else {
                format!("{folder}/{name}")
            };
            let expanded = self.expanded.contains(&path);
            let page = VaultPath::new(&path)
                .ok()
                .and_then(|vp| folder_page(&child.files, &vp, &self.conventions))
                .map(|p| p.as_str().to_string());
            out.push(TreeRow {
                path: path.clone(),
                name: name.clone(),
                depth,
                kind: RowKind::Folder { expanded, page },
            });
            if expanded {
                self.list_node(child, &path, depth + 1, out);
            }
        }
        let mut here = node.files.clone();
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

/// One folder in a single-pass index of the vault's files (D188). Only the folder's own direct
/// children are kept, so `folder_page` stays exact while scanning a handful of paths instead of
/// the whole vault.
#[derive(Default)]
struct FolderNode {
    folders: BTreeMap<String, FolderNode>,
    files: Vec<VaultPath>,
}

impl FolderNode {
    fn index(files: &[VaultPath]) -> Self {
        let mut root = Self::default();
        for file in files {
            let parts: Vec<&str> = file.as_str().split('/').collect();
            let mut node = &mut root;
            for part in &parts[..parts.len().saturating_sub(1)] {
                node = node.folders.entry((*part).to_string()).or_default();
            }
            node.files.push(file.clone());
        }
        root
    }
}
