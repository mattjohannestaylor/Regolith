# PROGRESS — open work

## 0.5.12 push and CI validation

- Push the 0.5.12 commit on top of `b1ae47e` (`0.5.11`) and dispatch the manual **Tests** workflow on that commit.
- Collect the new run's job results; the 0.5.11 failure, catalog fix and local check evidence are recorded in `docs/changelogs/0.5.12_changelog.md` and `docs/changelogs/0.5.11_changelog.md`.
- **Release** workflow has not been dispatched yet; the release build/smokes remain untested on GitHub Actions.

## 1.1 diagram editing and Bases tickets

The three research/planning tickets are written outside the repository and await owner review/approval before implementation starts:

- [x] `/workspace/drawio.md` — full native draw.io editing (currently view-only; first page only).
- [x] `/workspace/guimermaid.md` — GUI editing for all feasible Mermaid diagram kinds (currently visual node/edge editing is flowchart-only).
- [x] `/workspace/base.md` — full `.base` support targeting Obsidian Bases feature parity (deferred from 0.5.9).

Triaged scope from the owner: full editing for draw.io, GUI editing for every Mermaid kind that is at all feasible, and feature parity with Obsidian for `.base`. No repository code changes for these three have begun; each ticket has open owner decisions to answer before its affected slice starts.
