# Regolith test vault

A small vault to try Regolith by hand and to run the vault tests against. Open it with

    cargo run --bin regolith -- test-vault

The application opens a copy of this folder (in its state folder, under `vault-copies/`), so a manual
session never edits the committed notes; delete that copy to start again from these files.

Every note exists for a reason; the reason is in the note. Do not put anything private here: the
tests read it directly, and they never write to it.

One link in this vault is meant to be broken: `Does not exist yet` in [[Welcome]]. The vault test
expects exactly that one.
