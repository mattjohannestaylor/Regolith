# Regolith test vault

A small vault to try Regolith by hand and to run the vault tests against. Open it with

    cargo run -p regolith-markdown-app --features window -- test-vault

Every note exists for a reason; the reason is in the note. Do not put anything private here: the
tests read it, and the `.regolith/` folder the app creates inside it is ignored by git.

One link in this vault is meant to be broken: `Does not exist yet` in [[Welcome]]. The vault test
expects exactly that one.
