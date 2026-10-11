# D6 spike: snapshot invariant on libgit2 and gitoxide (2026-10-10)

Throwaway programs, not product code. Built with Rust 1.91.1 on Ubuntu 24.04 (build host, not the reference machine).
Libraries: git2 0.21.0 (libgit2 1.9.7, vendored), gix 0.89.0.

## Test repository
10,000 notes in 100 folders, committed, then put in a deliberately messy state:
one staged edit, one unstaged edit, one untracked file, one ignored file (`*.log`), one deleted file.

## Invariant (INV-GIT-1): snapshot to refs/regolith/autosave/dev without touching user state
| Check | libgit2 | gix |
|---|---|---|
| .git/index byte-identical after | yes | yes |
| HEAD identical after | yes | yes |
| `git status --porcelain=v2` identical after | yes | not re-run separately; index and HEAD unchanged, fsck ok |
| Working-tree files identical after | yes | not re-run separately |
| Only new ref is the hidden one | yes | yes |
| Snapshot content: staged, unstaged and untracked included; ignored excluded; deletion reflected | yes | deletion and edits reflected; ignore rules not implemented in the spike |
| `git fsck` | ok | ok |
| Tree identical to the libgit2 full-scan tree for the same state | n/a | yes |

## Timing (10,000 files)
| Operation | Time |
|---|---|
| libgit2 full scan, first snapshot | 2.08 s |
| libgit2 full scan, nothing changed | 1.67 s |
| libgit2 incremental (previous tree plus 5 changed paths) | 21 ms, tree identical to a full scan |
| gix incremental (tree editor, 3 changed paths) | 3.6 ms |

## Observations
- libgit2's add_all does not remove deleted files; update_all is needed. The incremental path needs `is_path_ignored` per changed path.
- gix 0.89 with default features off requires choosing the `sha1` or `sha256` feature.
- Compile time on the build host: libgit2 1m50s, gix 3m10s.
- The hidden ref IS listed by `git log --all` and IS pushed by `git push --mirror`. Plain `git push`, `git push --all`, `git branch -a`, `git tag` and `git stash list` do not show or push it. It survives `git gc --prune=now`.
- libgit2's license file is GPL-2.0 with a linking exception that allows linking into other programs.

## Not tested
Ignore rules, status, diff, log and checkout in gix; push in either library; Windows and macOS; non-ASCII and very long paths; symlinks; submodules; repositories with LFS.
