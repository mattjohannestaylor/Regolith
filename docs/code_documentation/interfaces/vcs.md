# vcs contract

Requirements: REQ-GIT-1 to 12, REQ-OFF-1, INV-GIT-1, D6, D185, D186. Code:
`crates/vcs/src/contract.rs`, `crates/vcs/src/git.rs` and `crates/vcs/src/repo.rs`.
Tests: `crates/vcs/tests/acceptance.rs` and `crates/vcs/tests/offline.rs`, which build real repositories
with the real `git` binary in temporary directories.

## What it is

The history layer: hidden **saves** (a linear chain on `refs/regolith/autosave/<device>`),
user-visible **versions** (real commits on the vault's branch), per-note history, restore, and sync.
The rule above all: **a save never touches the index, HEAD, the current branch or the working
tree** (INV-GIT-1), so a user who ignores Regolith's history sees their repository exactly as git left
it. D268: a vault uses only the repository at its own root (`.git` in the vault folder, directory or
gitfile); a repository above the vault is never adopted and `RepoInfo.vault_prefix` no longer exists. D185 keeps local work on the Git CLI, superseding D6's never-implemented libgit2 split. Local
commands prohibit transports and lazy object fetches, and disable hooks, fsmonitor, maintenance,
submodule recursion, external diff/textconv and signing. Only explicit `fetch` and `push` use the
remote runner, so authentication remains git's own (REQ-GIT-9, REQ-OFF-1).

## Decisions `[A]`

- **Unchanged content creates no snapshot commit**; the result says `created: false`.
- **Versions** carry a `Regolith-Snapshot:` trailer naming the save they were made from.
- **A version is skipped, not forced** (D268) when the index has work staged outside the application,
  when HEAD is detached, while a merge has unresolved conflicts, or when the tree equals HEAD. The
  session checks the first three and reports a `HistoryNotice`; `checkpoint` returns
  `Git("nothing to commit")` for the last, which the session treats as a quiet skip.
- **The first version of a new vault has an unborn HEAD.** `checkpoint` updates the index with
  `read-tree <commit>` instead of `reset -q`, which fails before the first commit.
- **Large files**: a warning at 10 MB (`RepoWarning::LargeFile`).
- **Triggers**: `SnapshotTrigger` is `Idle`, `FocusLost`, `LastWindowClosed`, `AppClose` or
  `BeforeBulk(name)`; sync takes a snapshot first with `BeforeBulk("sync")` (REQ-GIT-7). `workspace` uses `BeforeBulk("rename")` and
  `BeforeBulk("restore")`.
- **Thinning** (REQ-GIT-3, D268) keeps everything younger than `keep_all_days`, then the newest save in
  each **rolling** hour bucket up to `hourly_days`, then the newest in each rolling day. Rolling means
  `(now - time) / 3600` (or `/ 86400`), not the save's wall-clock hour, so coverage does not bunch at
  clock boundaries. `max_drops` bounds one run. Thinning **may rewrite save commit ids**, so tests
  identify saves by time and content, never by id.
- **Restore** returns bytes; the caller applies them as an ordinary undoable edit (REQ-GIT-6).
- **Unsafe Git configuration** (D185, D371): custom clean/smudge/process filters, merge drivers,
  `branch.*.mergeOptions` and `pull.twohead` are refused, not bypassed, because they can change the
  command or store the wrong bytes. A configured filter is refused only when the repository's
  attributes select its driver for a path, so a global Git LFS configuration (`filter.lfs.*`) does not
  block a vault with no LFS attributes; a repository that uses `filter=lfs` is still refused.
  Partial/promisor clones, including a leftover `.promisor` pack marker, are refused rather than
  lazily fetched. The typed `VcsError::OfflinePolicyRefusal` names the
  setting but never its command value. `workspace` reports it through `SessionEvent::VcsRefused` and
  keeps note editing available.
- **Inherited Git environment**: repository/index/object redirects, alternate `GIT_CONFIG`, helper
  search paths and Trace2 selectors are removed before Regolith applies its own environment. Trace2
  targets are then explicitly set to `0`: Git 2.56.1 still honors system/global `trace2.*Target` when
  the corresponding variable is unset or empty. Global and system config remain visible to the safety
  fence, including authentication, but their effective paths must be local. The private temporary
  snapshot index is the intentional `GIT_INDEX_FILE` exception, written under
  `VcsOptions.cache_dir/vcs` (`<Data>/Cache/vcs` in the application; owner, 2026-12-24). The Git
  binary, PATH candidates, repository root and temporary index directory are local-only too (D186).
  When `PATH` is empty, unset or lacks `git` (common for GUI and desktop launcher processes), Unix
  lookup falls back to the standard local install directories `/usr/local/bin`, `/usr/bin`, `/bin`,
  `/usr/local/sbin`, `/usr/sbin` and `/sbin`, validating each candidate with `path_is_local` and
  passing the resolved path to `Command` so the unsanitized `PATH` is never searched again. Windows
  keeps its PATH-only lookup.
- **Repository shape and reported paths**: gitfiles and `commondir` must name one local target.
  `objects/info/alternates` and `http-alternates` are refused rather than followed; hydrate a partial
  repository before reopening it. Git-reported absolute Git, pack and exclude paths are validated
  before Regolith opens them. `init.templatedir` is refused with the other path-valued settings that
  could redirect filesystem access. Policy is rechecked immediately before each repository-owned
  process, including explicit snapshot pushes (D186).
- **Clone** accepts only an existing local path, rejects UNC/device-namespace paths before filesystem
  access, and forces Git's local clone mode. Source and destination configuration are checked before
  checkout; the clone uses `--no-checkout` until both pass, so a global smudge/process filter cannot
  run. It is not a remote entry point (D185).
- **Diagnostics** redact URL userinfo and sensitive query values before errors or the Git log panel
  can expose remote credentials.

## What the tests exercise

Saves leave HEAD, index and working tree unchanged; the chain is linear; thinning keeps the intended
ones in rolling buckets and honours the per-run cap; versions, their preconditions and trailers; per-note history, `file_at` and the read-only `changed_between` diff the timeline reads; restore; conflicts and sync
against a local bare remote; warnings; git's standard error is kept for the log panel (REQ-GIT-9) and
authentication stays git's own. The offline suite also exercises real promisor clones, marker-writing
hooks/fsmonitor/filters, configured diff/signing programs, merge-option injection, inherited Git
environment redirects, global clone-time filters, unused global filters, UNC clone refusal, credential redaction, local-only
clone and explicit fetch/push with recursive submodules enabled. D186 regressions cover Trace2
configuration, effective/duplicate configuration environment values, local binary/PATH checks,
gitfile/commondir targets, alternates, unsafe Git-reported pack/exclude paths, temporary indexes,
valueless promisor settings and per-command policy revalidation.

## Not covered

Remote-host authentication flows (git's own), Windows Git runtime behavior and the large-repository
performance budget (7.5). The Linux checks use the installed Git; a Windows `NUL` hooks path and Git
older than 2.45 have not been runtime-verified here. Revalidation is not atomic against a concurrent
external configuration writer, and path checks do not prevent a hostile process from replacing a
parent directory (D186).
