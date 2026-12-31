# Regolith test vault

A small vault to try Regolith by hand and to run the vault tests against. Open it with

    cargo run --bin regolith -- test_vaults/test_vault_primary

The application opens a copy of this folder (under the data folder's `Cache/test-vaults/`), so a manual
session never edits the committed notes; delete that copy to start again from these files.

Every note exists for a reason; the reason is in the note. Do not put anything private here: the
tests read it directly, and they never write to it.

`notes/` holds a sample of every standalone filetype the File menu and folder New submenu create:
Markdown, Mermaid (`.mermaid` and legacy `.mmd`), draw.io, Excalidraw, canvas, base, PDF, JSON and
plain text.

One link in this vault is meant to be broken: `Does not exist yet` in [[Welcome]]. The vault test
expects exactly that one.
