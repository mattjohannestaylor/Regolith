# What Regolith writes in a vault

Owner's rule (2026-12-25): Regolith must never change someone's personal vault without their explicit instruction in the interface (REQ-VLT-17). This page lists every way the application writes, renames or deletes inside a vault, and what starts it. A new one needs a row here and a test.

## Without being asked

| What | Where | Why it is safe |
|---|---|---|
| Open tabs, caret, folds, graph layout, drafts for crash recovery | `.regolith/` | Regolith's own folder. Nothing else in the vault is read back from it as a note. |
| Search index, thumbnails, extracted text | The install folder's `Data/Cache` | Outside the vault. |
| Leftovers of an interrupted save, a day old or more | Only names of the form `.<name>.regolith-tmp-<process>-<number>` | Regolith made them. A text the note does not hold goes to the trash, never away. |
| Old entries of the trash | `.regolith/trash/` | Off by default: a deleted note is kept until the user empties the trash. A limit applies only when the user picks one in Settings, and a shorter one asks first. |

Opening, reading, searching, following links, looking at the graph, a board, a picture or a PDF, and closing write nothing else. A note is never re-formatted, re-encoded or given a final newline: a file with a byte order mark, Windows or mixed line endings keeps them, and a file that is not UTF-8 is not opened.

## On the user's instruction

| Instruction | What is written | Guard |
|---|---|---|
| Typing in a note, a board or a properties box | That one file. Instant save (on by default), Autosave, Save, or leaving the tab writes it | Only when its text changed; written beside the file and moved into place; refused, with a question, when another program changed the file |
| Opening a file from the tree, a link, a panel or Go to note | Nothing | Only `.md` files reach the note editor; a board, a drawing or a picture opens in its own view, never as text |
| Typing in a box over a drawing | Nothing in the drawing | The drawing does not take the keyboard while a box of the window has it |
| Ticking a task in a list | That one line of that note | The note is read again first; a line that moved is refused |
| New note, folder, canvas, vault; a click on a link to a missing note | One new file or folder | Never replaces an existing one |
| Paste, drop, export, Save a copy | A new file | A taken name gets a number |
| Rename, Move | The file, and the links to it in other notes | The other notes are listed first and a second Enter confirms them |
| Replace original (pictures) | That picture | The old picture is put in the trash first |
| Move to trash | The file moves to `.regolith/trash/` | The copy is on disk before the original goes; a folder goes only once it is empty |
| Delete forever, Empty trash | The entry in the trash | The first click only asks; a second one within four seconds deletes |
| Restore, from the trash or from version history | That one file | Never replaces a file that is there; a version comes back as an edit that can be undone |
| Version history: Create here | `.git/` | Off until the user answers. A vault that already is a repository is asked about first |

## Tests

- `crates/workspace/tests/vault_safety.rs`: a vault as Obsidian leaves it, with byte order marks, mixed line endings, trailing spaces, bytes that are not UTF-8, plugin settings, a foreign trash folder and the user's own repository. Each file and folder is compared byte for byte, with its time and permissions, after opening, reading, waiting past every timer and closing; after one edit; after an edit that is not saved; and after a rename. `req_vlt_17_a` is the control: it proves the comparison sees each kind of change.
- `req_vlt_17_the_window_never_changes_a_vault_it_only_looks_at` in `crates/app-ui/tests/x11_capture.rs` does the same with real clicks in the real window (scenario `vault-safety`), then types in one note and requires that this note alone differs.
- `VaultComparisonTests` in `scripts/test_x11_capture.py` is the control for the window's comparison.
- `the_default_keeps_a_deleted_note_for_good` in `crates/app-ui/src/trash.rs`.
