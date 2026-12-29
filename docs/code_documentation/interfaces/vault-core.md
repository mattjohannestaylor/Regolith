# vault-core contract

Requirements: REQ-VLT-1 to 11, REQ-LNK-1 to 3, REQ-FOLD-1 and 3, REQ-DAILY-1, 2 and 4, REQ-TPL-2 and 4.
Invariant: INV-NOWRITE. Code: `crates/vault-core/src/contract.rs`.
Tests: `crates/vault-core/tests/acceptance.rs`, which write only inside a temporary directory.

## What it is

Everything that touches files: reading, atomic writing, watching, conflicts, recovery, the link
graph, rename. It writes a note only when asked to save that note. Operations that edit other notes
(rename) are **planned first** (`plan_rename` writes nothing) and applied afterwards, so the caller
can show exactly what will change.

`Vault` is the object-safe trait; `open_vault(root, options)` opens any local directory and **creates
nothing**, not even `.regolith/` (REQ-VLT-1). Before real-disk I/O it calls `validate_vault_root`, which
rejects UNC/device/mapped-network/reparse roots and anchors relative paths without canonicalizing or
creating them (REQ-OFF-1, D184/D186). `open_vault_with` remains the explicit fault-injection/in-memory
boundary. `VaultPath` is implemented in the contract (it is pure validation: relative, `/`-separated,
no `..`) and has unit tests.

Pure helpers for daily notes, templates and folder pages are here too (`daily_note_path`,
`parse_daily_note_path`, `neighbour_daily_note`, `expand_template`, `merge_template_frontmatter`,
`folder_page`). They never touch the disk, so they are testable without a vault.

## Decisions `[A]`

- **Save protocol** (VLT-3): temp file in the same directory, flush, rename over the target, flush
  the directory; keep the mode; write through symlinks. `save(path, bytes, Some(fingerprint))`
  refuses with `Conflict` when the disk differs (VLT-5). `save(path, bytes, None)` creates and fails
  with `AlreadyExists` if the file exists. The crash test (AC-VLT-2) needs a `FileSystem`
  abstraction with fault injection; that is not in the contract yet, so its test is a pending stub.
- **The snapshot before a bulk operation is not taken here.** `vcs` depends on `vault-core`, so the
  session in `workspace` takes the snapshot and then calls `apply_rename` (REQ-VLT-7, REQ-WIN-8).
- **Link resolution** (LNK-1): match by file name ignoring case and Unicode normalization form
  (NFC and NFD forms of the same name match, VLT-8); a path-qualified link matches by path suffix
  (`z/Beta` finds `y/z/Beta.md`); frontmatter `aliases` count; attachments match by full file name;
  among several candidates the one in the nearest folder wins; **equally near candidates are
  `Ambiguous`, listed in sorted order, never guessed**; a link to a folder resolves to its folder
  page (FOLD-3). The `from` path need not exist.
- **Rename** rewrites wikilinks, embeds, markdown links and links in property values, keeps aliases
  and fragments, uses the shortest unambiguous form, and skips code. Ambiguous links are listed in
  the plan and left alone.
- **Folder page** (FOLD-1): with no conventions given the defaults apply, in order `index.md`,
  `README.md`, `_index.md`, then a note named like the folder.
- **Daily notes** use Moment-style tokens (`YYYY`, `MM`, `DD`, `[literal]`); a `/` in the format makes
  subfolders. Only paths that parse back to a real date in the right folder are daily notes.
- **Templates** expand `{{title}}`, `{{date}}`, `{{time}}` and `{{date:FORMAT}}`/`{{time:FORMAT}}` in
  one pass; anything else, including `<% ... %>`, stays as written. Month and day names are English
  for now (locale support is a later decision). Merging frontmatter adds missing keys only.
- **Conflict copies** (VLT-11): Syncthing (`.sync-conflict-`) and Dropbox (`(... conflicted copy ...)`)
  patterns for now. Never merged. Other sync tools follow when their patterns are verified.
- **Watching**: events for the application's own writes are filtered; ignored paths produce none;
  a burst too large sets `NeedsReconcile`. The tests wait up to 5 seconds, so two of them are slow.
- **Creating a file creates its missing parent folders** (REQ-DAILY-1: a slash in the date format makes
  subfolders on demand); nothing else is created if the save fails. Added while writing `workspace`, with a test.

## Base files and creation time

A vault path whose final component ends in `.base` (case-insensitive, at least one character before the extension) is classified `FileKind::Base` by `is_base` and the directory listing; it is neither a Markdown note nor an attachment. Base files are ordinary link candidates: `[[Board.base]]`, `![[Board.base#View]]` and `[b](Board.base)` resolve to them, `plan_rename` rewrites markdown links to a moved Base and leaves basename-resolved wikilinks that still resolve, and the vault reads and saves them through the normal atomic save protocol. Base files are stored through the workspace session as text documents, but the vault never parses them as Markdown.

Every `FileEntry` carries `created_ns: Option<i128>` filled from `FileSystem::created_ns` when the file system reports a birth time; that trait method has a default returning `None`, and file systems or files that do not report birth time leave the field `None`. The index's `SourceFile` carries the same optional creation time, and Base evaluation uses it with a fallback to modification time.

## New links (0.1.3, REQ-LNK-4, D52)

`format_new_link(format, from, target, fragment, alias, embed, candidates)` writes a link in the configured
syntax (`Wikilink` or `Markdown`) and path style (`Shortest`, `Relative`, `Absolute`). Each candidate text is
probed with `resolve_link_among`; the first that resolves to the target wins. If none does (a wikilink cannot
name the vault root), an absolute markdown link is written `[A]`. Notes lose `.md` in a wikilink and keep it in a
markdown link. Default: wikilink, shortest path. A property test checks every syntax, style, pair of notes and
embed flag against the real resolver.
