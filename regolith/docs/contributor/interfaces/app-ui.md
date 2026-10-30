# app-ui contract

Requirements: REQ-CMD-2, REQ-GRPH-5, 6 and 8, REQ-PERF-1, REQ-VIS-2, 4, 5 and 6 (scripted checks).
Code: `crates/app-ui/src/contract.rs`. Tests: `crates/app-ui/tests/acceptance.rs`.

## What it is

The shell: windows, panes, viewers, toolbar, graph and PDF views, built on a toolkit that Gate 1 has not
chosen (D1). Almost none of it can be tested at Gate 0, so the contract is **pure functions over the
models the other crates provide**: what the toolbar and slash menu list, what the graph scene draws and
which list view is equivalent to it, which GPU adapter to pick, whether a theme has the terminal-style
palette, and an audit of the repository against the visual constraints.

## Decisions `[A]`

- **Toolbar**: configured command ids; unknown ids are left out; separators collapse. **Bubble**: shown
  for a finished selection outside Reading mode. **Slash menu**: enabled commands whose id starts with
  `block.`, sorted by label.
- **Graph scene**: circles, lines and labels only, in colors that are tokens of the theme: notes `text`,
  attachments `text-muted`, tags `link`, ghosts and lines `border`, the active note `accent`. Hovering
  a node colors its edges `accent`, keeps its neighbors, and dims everything else. Radius is
  `4 + 1.5 * sqrt(degree)`. A node without a position is not drawn.
- **List view** (GRPH-8): one row per node with degree and neighbors, most connected first.
- **Adapter** (PERF-1): integrated, then discrete, virtual, other, software; the first of the best kind.
- **Visual audit**: in `crates/app-ui`, `crates/editor-ui`, `crates/app` and `assets/` (never `tests/`,
  `docs/` or `target/`): a dependency named like `material` or code that mentions ripple, elevation or
  ink effects (VIS-2); a raster file (VIS-4); code that mentions blur, backdrop, shadow or gradient
  (VIS-6). Comment lines are not scanned. The repository must pass its own audit.

## What the tests exercise

All of the above, plus the audit on a synthetic tree and on this repository.

## Not covered (pending)

The look (REQ-VIS-1, 3), raster limits in rendering (VIS-7), per-window focus, IME, accessibility and
scale (REQ-WIN-11), the folder page click (REQ-FOLD-2), drawing, pan and zoom.
