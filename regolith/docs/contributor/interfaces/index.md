# index contract

Requirements: REQ-SRCH-1 to 11, REQ-LNK-2, 3 and 7, REQ-VLT-10. Invariant: INV-NOWRITE.
Code: `crates/index/src/contract.rs`. Tests: `crates/index/tests/acceptance.rs`.

## What it is

Everything derived from the vault: a full-text index, a metadata store (links, tags, headings, block
IDs, properties, tasks, the file table) and the quick-switch matcher. All of it can be rebuilt from the
files at any time (REQ-SRCH-1); nothing in it is the only copy of anything. It reads files through the
`IndexSource` trait, so it is tested without a vault, and it writes only into the cache directory it is
given. `index` depends on `vault-core` and, since D47, on `md-syntax` (it stores `LinkRef` and friends).

`Index` is the object-safe trait; `new_index(source, options)` creates one. Updates arrive as `Change`
values (created, modified, removed, renamed) so a rename updates rows instead of rescanning.
`TaskRow` (path, line, text) is the hand-off to `tasks`.

## Decisions `[A]`

- **Query syntax** (SRCH-5): `parse_query` is pure. Words, `"quoted phrases"`, `-term` and `-"phrase"`, and the
  filters `tag:`, `path:`, `file:`, `prop:key=value`, `in:heading`, `is:task` and `kind:`; a filter value may be
  quoted. **An unknown `key:value` is an ordinary term**, never an error.
- **Tag filters are hierarchical**: `tag:project` matches `project/alpha`; the reverse does not.
- **Prefix matching** applies to the **last term only**, so a query can be typed incrementally.
- **No stemming** (a later decision if wanted); matching ignores case and Unicode normalization form.
- **The `links` field is searchable**, so a note that links to `[[Quantum]]` can match the word
  "quantum" even when it never writes it.
- **Quick switch** (SRCH-7): `quick_switch("")` lists recently opened notes first, then all notes, up
  to the limit; otherwise fuzzy matching over file names, titles, aliases and headings.
- **Resolution** is delegated to the same rules as `vault-core` (LNK-1) so the two never disagree;
  ambiguous links stay ambiguous in the index.

## What the tests exercise

Query parsing tables; search over a small corpus (fields, phrases, filters, prefix, ranking order);
backlinks and unlinked mentions; tags, headings, block IDs and properties; quick switch; incremental
update equals a full rebuild; the cache is derived data and deleting it loses nothing.

## Not covered

Performance budgets at 10,000 and 50,000 notes (benchmarks, 7.5) and the choice of full-text engine
(Gate 1 bake-off): the contract does not depend on either.
