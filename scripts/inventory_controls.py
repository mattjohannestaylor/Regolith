#!/usr/bin/env python3
"""REQ-QC-4: every control in the window that has a click handler is tied to a real mouse click.

`window.rs` builds the window from elements whose `.id(...)` names the control. This script reads
those ids out of the source (plus the ids the image toolbar passes to its `button` helper), and
requires every one of them to be either

  * clicked by a named XTEST scenario, with an app-log marker that the Rust suite asserts, or
  * listed in `CONTROL_NOT_RUN` with a reason (an empty reason is a failure).

The marker is what makes the claim real: the scenario's log must contain it (check it against a run
with `--logs <run dir>`), and `crates/app-ui/tests/x11_capture.rs` must assert it, so a click that
stops reaching the control fails the gate instead of passing silently.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
WINDOW = "crates/app-ui/src/window.rs"
SCENARIOS = "scripts/x11_capture.py"
RUST_SUITE = "crates/app-ui/tests/x11_capture.rs"

# id (or row family) -> (scenario, app-log marker). The marker is a substring of the line the
# handler logs; it is also required in the Rust suite.
CONTROL_CLICKS: dict[str, tuple[str, str]] = {
    # --- window frame and tabs ---------------------------------------------------------------
    "tab-new": ("tabs-panes", "clicked the new tab button"),
    "tab-close": ("tabs-controls", "clicked a tab close button"),
    "pane-other-tab": ("tabs-panes", "clicked the other pane"),
    "close-split": ("tabs-panes", "clicked close split"),
    "graph-button": ("graph-views", "click    graph button"),
    "appearance-button": ("appearance-accents", "click    appearance button"),
    "save-button": ("save-button", "click    save button"),
    # --- menus and the quick actions ---------------------------------------------------------
    "menu-item": ("menu-rows", "menu item menu.new_tab"),
    "context-item": ("context-actions", "click    context "),
    # --- files, outline and tree rows --------------------------------------------------------
    "tree-chevron": ("tree-outline-clicks", "click    chevron "),
    "tree-folder": ("tree-outline-clicks", "click    folder "),
    "outline-chevron": ("tree-outline-clicks", "outline fold "),
    "outline-text": ("tree-outline-clicks", "outline jump to "),
    # --- settings ---------------------------------------------------------------------------
    "settings-theme": ("appearance-all", "settings theme mode"),
    "settings-high-contrast": ("appearance-all", "settings high contrast"),
    "settings-colour-token": ("appearance-all", "selected token accent"),
    "settings-apply-colour": ("appearance-all", "colour accent = #ff8800"),
    "settings-load-theme": ("theme-portal", "theme    loaded "),
    "settings-reset-theme": ("appearance-all", "reset to the built-in theme"),
    "settings-autosave": ("settings-controls", "settings autosave"),
    "settings-trash-ttl": ("settings-controls", "settings trash retention"),
    # --- appearance bar ---------------------------------------------------------------------
    "appearance-accent-default": ("appearance-all", "settings accent reset"),
    "appearance-high-contrast": ("appearance-all", "high contrast on"),
    # --- history, trash, attachments, panels ------------------------------------------------
    "history-entry": ("history", "previewed version 0"),
    "history-restore": ("history", "restored a version"),
    "trash-entry": ("trash", "selected trashed note 0"),
    "trash-restore": ("trash", "trash    restored Welcome.md"),
    "trash-purge": ("trash", "permanently deleted a note"),
    "attachment-edit-image": ("attachment-edit", "editor opened attachments/hello.png"),
    "attachment-extract-text": ("ocr", "ocr      run attachments/hello.png"),
    "panel-open": ("panel-controls", "opened a Backlinks tab"),
    "panel-row": ("panel-controls", "panel    opened Welcome.md from a row"),
    "panel-task-toggle": ("panel-controls", "toggled a task in Daily/"),
    # --- templates and properties -----------------------------------------------------------
    "template-row": ("templates", "selected template 0"),
    "template-insert": ("templates", "templates inserted"),
    "template-new-note": ("templates", "created a note from"),
    "property-row": ("properties", "properties selected "),
    # --- diagram editor and canvas ----------------------------------------------------------
    "diagram-export-svg": ("excalidraw", "exported "),
    "diagram-export-png": ("drawio", "exported "),
    "diagram-save-scene": ("excalidraw-draw", "saved "),
    "diagram-add-node": ("mermaid-editor", "add node n2"),
    "diagram-add-edge": ("mermaid-controls", "add edge A -> B"),
    "diagram-delete-node": ("mermaid-controls", "delete node A"),
    "diagram-direction": ("mermaid-controls", "set direction LR"),
    "diagram-source": ("mermaid-editor", "opened the source editor"),
    "diagram-source-apply": ("mermaid-editor", "source updated the diagram"),
    "diagram-properties": ("mermaid-controls", "opened the property editor"),
    "diagram-rename": ("mermaid-export-rename", "rename node A"),
    "diagram-node": ("mermaid-controls", "selected node A"),
    "canvas-add": ("canvas", "canvas   added card "),
    "canvas-link": ("canvas", "canvas   link started"),
    "canvas-delete": ("canvas", "canvas   deleted card "),
    # --- graph ------------------------------------------------------------------------------
    "graph-less": ("graph-local-controls", "graph    less depth"),
    "graph-more": ("graph-local-controls", "graph    more depth"),
    "graph-direction": ("graph-local-controls", "graph    direction changed"),
    "graph-pin": ("graph-local-controls", "graph    pin toggled"),
    "graph-map": ("graph-controls", "graph    map view"),
    "graph-list": ("graph-views", "graph    list view"),
    "graph-close": ("graph-close", "closed the graph"),
    "graph-local": ("graph-local-controls", "whole-vault scope"),
    "graph-filters": ("graph-controls", "filters toggled"),
    "graph-filter-orphans": ("graph-controls", "orphans filter"),
    "graph-filter-attachments": ("graph-controls", "attachments filter"),
    "graph-filter-unresolved": ("graph-controls", "unresolved filter"),
    "graph-filter-folder": ("graph-controls", "folder filter"),
    "graph-row": ("graph-list-row", "graph    row clicked "),
    # --- PDF viewer and toolbar -------------------------------------------------------------
    "pdf-rotate-page": ("pdf-edit", "rotated page 1 by 90"),
    "pdf-save-copy": ("pdf-edit", "saved edited copy"),
    "pdf-zoom-out": ("pdf-tools", "zoom out to 80%"),
    "pdf-zoom-in": ("pdf-tools", "zoom in to 100%"),
    "pdf-fit-width": ("pdf-tools", "fit width to 400%"),
    "pdf-page-previous": ("pdf-tools", "pdf      previous page"),
    "pdf-page-next": ("pdf-tools", "pdf      next page 2"),
    "pdf-find": ("pdf-tools", "pdf      find toggled"),
    "pdf-find-previous": ("pdf-tools", "pdf      find previous"),
    "pdf-find-next": ("pdf-tools", "pdf      find next"),
    "pdf-highlight": ("pdf-tools", "highlight a1 on page 1"),
    "pdf-outline": ("pdf-tools", "pdf      outline toggled"),
    "pdf-close": ("pdf-tools", "closed the PDF tab"),
    "pdf-outline-item": ("pdf-outline-click", "pdf      jumped to page"),
    "pdf-annotation-remove": ("pdf-tools", "removed highlight a1"),
    "pdf-edit": ("pdf-edit-all", "pdf-edit delete page"),
    "pdf-tool": ("pdf-edit-all", "pdf toolbar Page"),
    "pdf-form-set": ("pdf-form", "pdf-edit set form field"),
    # --- merge-conflict bar (each choice logs the ConflictChoice it carried out) --------------
    "conflict-mine": ("conflict", "resolved with Overwrite"),
    "conflict-theirs": ("conflict", "resolved with Reload"),
    "conflict-copy": ("conflict", "resolved with SaveCopy"),
}

# Real controls that no scenario clicks yet, or that are containers rather than buttons. A reason
# is mandatory; `scripts/inventory_controls.py` fails on an empty one.
CONTROL_NOT_RUN: dict[str, str] = {}

# The image toolbar builds its buttons with a helper, so their ids are mapped here rather than in
# the literal block above. Each button logs a distinct effect line (`image applied ..`).
CONTROL_CLICKS.update(
    {
        "img-rot-l": ("image-editor", "applied rotate-15"),
        "img-rot-r": ("image-editor", "applied rotate+15"),
        "img-flip-h": ("image-editor", "applied flip-h"),
        "img-flip-v": ("image-editor", "applied flip-v"),
        "img-half": ("image-editor", "applied half"),
        "img-double": ("image-editor", "applied double"),
        "img-line": ("image-editor", "drew Line"),
        "img-rect": ("image-editor", "drew Rectangle"),
        "img-ellipse": ("image-editor", "drew Ellipse"),
        "img-pen": ("image-editor", "drew Pen"),
        "img-highlight": ("image-editor", "drew Highlighter"),
        "img-soften": ("image-editor", "drew Soften"),
        "img-pixelate": ("image-editor", "drew Pixelate"),
        "img-marker": ("image-editor", "drew Marker"),
        "img-undo": ("image-editor", "applied undo"),
        "img-redo": ("image-editor", "applied redo"),
        "img-save": ("image-editor", "saved a copy swatch-edited.png"),
        "img-save-jxl": ("image-editor", "saved a JPEG XL copy"),
    }
)


def _family(name: str) -> str:
    """Reduce a control id to the part the inventory names: `property-row-3` -> `property-row`."""
    for family in (
        "context-item",
        "menu-item",
        "history-entry",
        "trash-entry",
        "panel-row",
        "template-row",
        "property-row",
        "diagram-node",
        "pdf-form-set",
        "pdf-outline-item",
        "pdf-annotation-remove",
        "graph-row",
        "tab-close",
        "pane-other-tab",
        "tree-chevron",
        "tree-folder",
        "outline-chevron",
        "outline-text",
        "settings-theme",
        "settings-colour-token",
        "settings-autosave",
        "settings-trash-ttl",
        "panel-open",
    ):
        if name.startswith(family):
            return family
    if name.startswith("pdf-edit-"):
        return "pdf-edit"
    if name.startswith("pdf-tool-") and name.endswith("-more"):
        return "pdf-tool"
    return name


def control_ids(root: pathlib.Path = ROOT) -> list[str]:
    """Every clickable control id in the window source, as sorted unique names."""
    text = (root / WINDOW).read_text(encoding="utf-8")
    lines = text.splitlines()
    found: set[str] = set()
    for i, line in enumerate(lines):
        match = re.match(r"^(\s*)\.on_click\(", line)
        if not match:
            continue
        indent = match.group(1)
        ident = None
        j = i - 1
        while j >= 0:
            prev = lines[j]
            if not prev.strip() or prev.strip().startswith("//"):
                j -= 1
                continue
            parts = re.match(r"^(\s*)(.*)$", prev)
            if parts.group(1) != indent or not parts.group(2).startswith("."):
                break
            if ident is None and ".id(" in prev:
                ident = prev.strip()
                start = ident.index(".id(") + len(".id(")
                ident = ident[start:]
                if ident.endswith(")"):
                    ident = ident[:-1]
                ident = ident.strip()
            j -= 1
        if not ident:
            continue  # a helper whose id is a parameter; its call sites are read below
        literal = re.fullmatch(r'"([^"]+)"', ident)
        if literal:
            found.add(literal.group(1))
            continue
        formatted = re.search(r'format!\("([^"{]+)', ident)
        if formatted:
            found.add(_family(formatted.group(1)))
            continue
        tuple_id = re.search(r'\(\s*"([^"]+)"', ident)
        if tuple_id:
            found.add(_family(tuple_id.group(1)))
            continue
        # `id(id)` and `SharedString::from(format!(..))` helpers: the call site names the control.
        shared = re.search(r'format!\("([^"{]+)', ident)
        if shared:
            found.add(_family(shared.group(1)))
    # The image toolbar builds its buttons with `button("img-...", ..)`; read those call sites.
    for match in re.finditer(r'button\(\s*\n?\s*"([^"]+)"', text):
        found.add(match.group(1))
    # The default accent and the PDF edit buttons are built by helpers whose id is a parameter
    # (`pdf_edit_button`, `pdf_cluster_chevron`); their call sites use these literals.
    if re.search(r'"pdf-edit-\{:[^"]*\}"', text):
        found.add("pdf-edit")
    if re.search(r'"pdf-tool-\{:[^"]*\}-more"', text):
        found.add("pdf-tool")
    return sorted(found)


def scenario_names(root: pathlib.Path = ROOT) -> list[str]:
    text = (root / SCENARIOS).read_text(encoding="utf-8")
    body = text[text.index("SCENARIOS"):]
    body = body[: body.index("\n}")]
    return re.findall(r'^\s{4}"([^"]+)":', body, re.MULTILINE)


def _asserted(marker: str, rust: str) -> bool:
    """True when the marker is a string literal in the Rust suite (not only a comment)."""
    for line in rust.splitlines():
        if line.lstrip().startswith("//"):
            continue
        if '"' in line and marker in line:
            return True
    return False


def control_problems(root: pathlib.Path = ROOT) -> list[str]:
    """Every reason the inventory fails, as short lines a person can act on."""
    problems: list[str] = []
    scenarios = scenario_names(root)
    rust = (root / RUST_SUITE).read_text(encoding="utf-8")
    ids = control_ids(root)
    for control in ids:
        if control in CONTROL_NOT_RUN:
            if not CONTROL_NOT_RUN[control].strip():
                problems.append(f"EMPTY_REASON {control}")
            continue
        click = CONTROL_CLICKS.get(control)
        if click is None:
            problems.append(f"UNMAPPED_CONTROL {control}")
            continue
        scenario, marker = click
        if scenario not in scenarios:
            problems.append(f"UNKNOWN_SCENARIO {control} -> {scenario}")
        if not _asserted(marker, rust):
            problems.append(f"MISSING_CONTROL_ASSERTION {control} -> {marker!r}")
    for control in sorted(set(CONTROL_CLICKS) | set(CONTROL_NOT_RUN)):
        if control not in ids:
            problems.append(f"STALE_CONTROL {control}")
    return problems


def marker_missing(root: pathlib.Path, run: pathlib.Path) -> list[str]:
    """Check every mapping against a real run's per-scenario app logs (`--logs <run dir>`)."""
    missing: list[str] = []
    for control, (scenario, marker) in sorted(CONTROL_CLICKS.items()):
        logs = list(run.glob(f"x11-screenshots-{scenario}/app-log/*.log"))
        text = "".join(path.read_text(encoding="utf-8", errors="replace") for path in logs)
        if not logs:
            missing.append(f"NO_LOG {control} -> {scenario}")
        elif marker not in text:
            missing.append(f"MARKER_ABSENT {control} -> {scenario} / {marker!r}")
    return missing


def main(argv: list[str]) -> int:
    root = ROOT
    problems = control_problems(root)
    ids = control_ids(root)
    print(f"CONTROLS {len(ids)}")
    print(f"CLICKED {len([i for i in ids if i in CONTROL_CLICKS])}")
    print(f"NOT_RUN {len([i for i in ids if i in CONTROL_NOT_RUN])}")
    for problem in problems:
        print(problem)
    log_problems: list[str] = []
    if "--logs" in argv:
        run = pathlib.Path(argv[argv.index("--logs") + 1])
        log_problems = marker_missing(root, run)
        for problem in log_problems:
            print(problem)
    if log_problems or problems:
        print(f"CONTROL INVENTORY FAILED: {len(problems) + len(log_problems)} problem(s)")
        return 1
    print("CONTROL INVENTORY OK")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
