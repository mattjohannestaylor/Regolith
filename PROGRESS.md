# PROGRESS — open work

## 0.5.10 publish and CI validation

- The 0.5.10 commit containing the GitHub Actions fixes, regenerated XTEST references, grouped third-party notices and version bump is prepared on top of `6d5659c` (`0.5.9 - release`); push it to `origin/main` and dispatch the manual **Tests** workflow on that commit.
- **Tests** run `52415342727` on 0.5.9 failed in 3 jobs; the root causes, fixes and local checks are recorded in `docs/changelogs/0.5.10_changelog.md`. Collect the new run's job results and fix any remaining repository failures.
- **Release** workflow has not been dispatched yet; the release build/smokes remain untested on GitHub Actions.

## 1.1 diagram editing and Bases tickets

The three research/planning tickets are written outside the repository and await owner review/approval before implementation starts:

- [x] `/workspace/drawio.md` — full native draw.io editing (currently view-only; first page only).
- [x] `/workspace/guimermaid.md` — GUI editing for all feasible Mermaid diagram kinds (currently visual node/edge editing is flowchart-only).
- [x] `/workspace/base.md` — full `.base` support targeting Obsidian Bases feature parity (deferred from 0.5.9).

Triaged scope from the owner: full editing for draw.io, GUI editing for every Mermaid kind that is at all feasible, and feature parity with Obsidian for `.base`. No repository code changes for these three have begun; each ticket has open owner decisions to answer before its affected slice starts.
