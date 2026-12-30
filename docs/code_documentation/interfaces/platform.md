# platform contract

Requirements: REQ-OFF-1, REQ-WIN-4e, D186. Code: `crates/platform/src/lib.rs`.
Tests: `crates/platform/tests/acceptance.rs`, `crates/vault-core/tests/offline_path.rs`, and the
Windows IPC source assertion in `crates/workspace/tests/acceptance.rs`.

## What it is

A small AGPL-3.0-or-later crate for the narrow operating-system checks required by the offline policy.
It has no Regolith dependencies. Every product crate forbids `unsafe_code` at its crate root, so the
Windows FFI is isolated here behind safe functions and RAII guards for descriptors and token handles.
The one exception is `xtask`, a build tool rather than a product crate: its signal-handling FFI in
`crates/xtask/src/main.rs` is audited `unsafe` behind safe wrappers.

- `path_is_local` rejects UNC and NT device spellings on every platform. On Windows it also rejects
  mapped/unknown drives and every existing reparse-point component before a caller reads the target.
  Fixed local verbatim-drive paths (`\\?\C:\...`) are accepted; verbatim UNC, GLOBALROOT, volume GUIDs,
  root-relative and drive-relative spellings are not treated as already anchored. Missing descendants
  below an already-checked local directory are allowed.
- `create_private_directory` creates only the final Windows IPC directory and associates
  `D:P(A;OICI;FA;;;OW)` with it atomically. Owner Rights inherits to child files and directories; the
  protected DACL does not merge permissive entries from `TEMP` or `LOCALAPPDATA`.
- `reapply_and_verify_private_directory` refuses a foreign-owned directory before changing it, replaces
  its DACL, then reads back the owner, protected bit and exact ACL. A NULL/invalid/broader DACL, absent
  owner, reparse point or verification error fails closed before the workspace writes a lock or socket.

## Dependency decision

`windows-sys` 0.61.2 is a direct Windows-only dependency, licensed MIT OR Apache-2.0. It is required for
stable drive/reparse checks, process-token owner comparison, named security-descriptor read-back and
protected DACL application. The version was already present transitively through `uds_windows`; making
it direct records the actual API dependency rather than relying on that accident.

## Limits

- Windows-only code and acceptance tests (`crates/platform/tests/acceptance.rs`, plus the Windows
  cases in `workspace`, `vault-core` and `app-ui`) run only on a Windows host. This Linux container has
  no Windows 11 runner, so local Linux tests compile and run only the non-Windows branches. The
  manual Tests workflow's `windows` job compiles the workspace with all targets and features and runs
  the targeted `platform` acceptance, `vault-core` offline-path, `pdf-core` library and `app-ui`
  library tests, then drives the compiled debug `Regolith.exe` through
  `scripts/windows_runtime_smoke.py --app`. The manual Release workflow builds and packages the
  Windows zip in `windows_build` and exercises the packaged `Regolith.exe` across five concurrent
  `windows_tests` shard jobs with `scripts/windows_runtime_smoke.py --zip --shards 5 --shard N`.
- Path-based checks are not an atomic defense against a hostile process replacing a parent directory
  between validation and use. Normal per-user profile/runtime parents are the intended boundary.
- The owner-only DACL does not exclude Administrators/SYSTEM or revoke already-open handles. Explicitly
  permissive ACLs on arbitrary pre-existing child files are not repaired by changing the parent.
- Exact ACL comparison is deliberately conservative. If Windows canonicalizes padding differently,
  acquisition refuses rather than accepting a broader or unverified policy.
