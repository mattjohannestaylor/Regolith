#!/usr/bin/env python3
"""REQ-QC-4: every control in the window that takes a mouse press is tied to a real mouse action.

`window.rs` builds the window from elements whose `.id(...)` names the control. This script reads
those ids out of the source (plus the ids passed to a builder helper: the image toolbar's `button`,
and the shared component layer's `kit_action_button`, `kit_header_button` and `kit_radio_row`), and
requires every one of them to be either

  * clicked by a named XTEST scenario, with an app-log marker that the Rust suite asserts, or
  * listed in `CONTROL_NOT_RUN` with a reason (an empty reason is a failure).

The marker is what makes the claim real: the scenario's log must contain it (check it against a run
with `--logs <run dir>`), and `crates/app-ui/tests/x11_capture.rs` must assert it, so a click that
stops reaching the control fails the gate instead of passing silently.

A drag-only surface starts its gesture with `.on_mouse_down(...)` instead of `.on_click(...)`, but it
is still a control and is inventoried the same way (C.6): the tab title that tears a tab into a
window, a canvas card, the split divider, the unfocused pane and the Outline row whose right-click
menu this suite drives. The handler may sit after a multi-line handler in the same element chain
(`.on_mouse_move(...)` then `.on_click(...)`), so the scan follows the chain, not just the line above
the handler.
"""

from __future__ import annotations

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
WINDOW = "crates/app-ui/src/window.rs"

WINDOW_DIR = "crates/app-ui/src/window"


def window_source(root: pathlib.Path = ROOT) -> str:
    """The whole window module: its head file and every child in `src/window/` (D247)."""
    paths = [root / WINDOW, *sorted((root / WINDOW_DIR).glob("*.rs"))]
    return "".join(path.read_text(encoding="utf-8") for path in paths)

SCENARIOS = "scripts/x11_capture.py"
RUST_SUITE = "crates/app-ui/tests/x11_capture.rs"

# id (or row family) -> (scenario, app-log marker). The marker is a substring of the line the
# handler logs; it is also required in the Rust suite.
CONTROL_CLICKS: dict[str, tuple[str, str]] = {
    # --- window frame and tabs ---------------------------------------------------------------
    "tab-new": ("tabs-panes", "clicked the new tab button"),
    # D277: one button per pane header (or rail) collapses it and brings it back.
    "files-pane-collapse": ("panes-resize", "collapse files"),
    "files-pane-expand": ("panes-resize", "expand files"),
    "sidebar-pane-collapse": ("panes-resize", "collapse outline"),
    "sidebar-pane-expand": ("panes-resize", "expand outline"),
    "tab-close": ("tabs-controls", "clicked a tab close button"),
    "pane-other-tab": ("tabs-panes", "clicked the other pane tab"),
    # Plan §4.2: Close split is an icon button now (`split-close`); the assertion moved with it.
    "split-close": ("tabs-panes", "clicked close split"),
    # TABS-1: the start surface's only action.
    "start-new-note": ("tab-close-last", "new note button"),
    "save-button": ("save-button", "click    save button"),
    # 2026-12-10: the two square save-toggle icons beside the square Save icon; the marker carries
    # the state after the click. Adding icons changed the anchors, not the ids or log lines.
    "autosave-toggle": ("save-button", "click    autosave toggle on"),
    "instant-save-toggle": ("save-button", "click    instant save toggle on"),
    # D257: the top row's square vault folder button opens the switcher; D258: the overlay scrim closes it.
    "vault-name-button": ("vault-switch", "click    vault name button"),
    # 0.5.4: the vault switcher at the foot of the Files panel, and the text thickness.
    "vault-switcher": ("vault-switcher", "click    vault switcher"),
    "vault-choice": ("vault-switcher", "click    vault switcher row 1"),
    "vault-menu-layer": ("vault-switcher", "vault list closed"),
    "settings-text-weight": ("text-weight", "text weight 700"),
    "overlay-scrim": ("search-vault-text", "overlay closed by the scrim"),
    # --- vault picker and recents (D251) ------------------------------------------------------
    "picker-open": ("picker-portal", "click    picker open folder"),
    "picker-create": ("picker-portal", "click    picker create vault"),
    "picker-recent-row": ("picker-choose", "click    picker recent row 0"),
    "picker-recent-remove": ("picker-choose", "click    picker remove 0"),
    "picker-back": ("vault-switch", "click    picker back"),
    "vault-recent-row": ("vault-recent-menu", "menu item vault.recent 0"),
    "settings-open-vault": ("settings-vault", "click    settings open another vault"),
    "settings-reveal-vault": ("settings-vault", "click    settings reveal vault"),
    "settings-remove-recent": ("settings-vault", "click    settings remove from recents"),
    "settings-reveal-log": ("settings-vault", "click    settings reveal log"),
    # --- menus and the quick actions ---------------------------------------------------------
    "menu": ("menu-rows", "menu View"),
    "menu-item": ("menu-rows", "menu item menu.new_tab"),
    "menu-submenu-item": ("insert-menu", "menu item format.paragraph"),
    # D358: every Outline context row is mapped and clicked individually (all 14).
    "context-item-0": ("context-actions-more", "click    context Jump to this heading"),
    "context-item-1": ("context-actions", "click    context Fold or unfold this heading"),
    "context-item-2": ("context-actions", "click    context Copy heading text"),
    "context-item-3": ("context-actions", "click    context Copy link to this heading"),
    "context-item-4": ("context-actions", "click    context Insert a link at the caret"),
    "context-item-5": ("context-actions", "click    context Open note in a new tab"),
    "context-item-6": ("context-actions-more", "click    context Open note in a split to the right"),
    "context-item-7": ("context-actions-more", "click    context Open note in a split below"),
    "context-item-8": ("context-menu", "click    context Copy note path"),
    "context-item-9": ("context-actions", "click    context Reveal in the file tree"),
    "context-item-10": ("context-actions-more", "click    context Rename this note"),
    "context-item-11": ("context-print", "click    context Print this note"),
    "context-item-12": ("context-actions", "click    context Version history of this note"),
    "context-item-13": ("context-actions-more", "click    context Move this note to the trash"),
    # --- overlay result rows and the formatting row ------------------------------------------
    "overlay-row": ("overlay-click", "clicked notes/Meeting notes.md"),
    "format-button": ("formatting", "formatting "),
    # D267: the headings are direct buttons (covered by `format-button`); only the `»` overflow
    # and its rows remain as separate controls.
    "format-overflow": ("toolbar-overflow", "toolbar overflow menu toggled"),
    "format-overflow-row": ("toolbar-overflow", "formatting format.date"),
    # --- files, outline and tree rows --------------------------------------------------------
    "tree-chevron": ("tree-outline-clicks", "click    chevron "),
    "tree-folder": ("tree-outline-clicks", "click    folder "),
    "tree-file": ("attachment", "click    file attachments/diagram.svg"),
    "outline-chevron": ("tree-outline-clicks", "outline fold "),
    "outline-text": ("tree-outline-clicks", "outline jump to "),
    # The Outline pane's six H1..H6 maximum-level toggles (one id family, each level logged).
    "outline-level": ("outline-levels", "outline max level H1"),
    # Press-only surfaces (C.6). Each starts a gesture with `.on_mouse_down`; the scenario drags or
    # presses it and the marker proves the press reached the control.
    "outline-row": ("context-menu", "outline right-click"),
    "tab-title": ("tabs-controls", "tear-off drag started"),
    "pane-other": ("tabs-panes", "clicked the other pane"),
    "split-divider": ("divider-drag", "started a divider drag"),
    # D277: the side panes' resize handles are press-only surfaces like the split divider.
    "files-pane-handle": ("panes-resize", "started a files pane drag"),
    "sidebar-pane-handle": ("panes-resize", "started an outline pane drag"),
    "canvas-card": ("canvas", "canvas   card moved"),
    # Pan/zoom slice 3: the selected card's SE resize handle. Its press is tested in the card's
    # own handler (no routing handler of its own); the scenario drags it on a text card and on
    # a file card, and the suite asserts each `card resized {id}` line.
    "canvas-card-resize": ("canvas-viewport", "canvas   card resized"),
    # --- settings ---------------------------------------------------------------------------
    "settings-close": ("settings", "settings closed"),
    "settings-scrim": ("settings", "settings closed by the scrim"),
    "settings-load-theme": ("theme-portal", "theme    loaded "),
    "settings-reset-theme": ("appearance-all", "reset to the built-in theme"),
    "settings-spelling": ("spelling", "settings spelling off"),
    "settings-autosave": ("settings-controls", "settings autosave"),
    "settings-trash-ttl": ("settings-controls", "settings trash retention"),
    "settings-font": ("settings-font", "setting fonts.prose = serif"),
    "settings-folders-apply": ("folders", "click    settings folders apply"),
    "settings-font-apply": ("settings-font", "click    settings font apply"),
    # SET-5: one scenario per scale row; the marker carries the factor.
    "settings-text-scale": ("settings-scale-text", "text scale 125 %"),
    "settings-ui-scale": ("settings-scale-ui", "ui scale 110 %"),
    # D268: the Version history section.
    "settings-history-enabled": ("settings-controls", "history enabled"),
    "settings-history-repository": ("settings-controls", "history repository"),
    "settings-history-versions": ("settings-controls", "history flag set versions"),
    "settings-history-saves": ("settings-controls", "history flag set saves"),
    "settings-history-sync": ("settings-controls", "history sync saves"),
    "settings-history-interval": ("settings-controls", "history interval"),
    "settings-history-throttle": ("settings-controls", "history save throttle"),
    # --- history, trash, attachments, panels ------------------------------------------------
    "history-entry": ("history", "previewed version 0"),
    "history-restore": ("history", "restored a version"),
    "history-show-saves": ("history", "showing recent saves"),
    "history-changes": ("history", "history  showing the changes"),
    "history-timeline": ("history", "showing the timeline"),
    "history-pin": ("history", "pinned a version"),
    "formula-inline": ("formula", "formula  kind inline"),
    "formula-block": ("formula", "formula  kind block"),
    "formula-cancel": ("formula", "formula  cancelled"),
    "formula-write": ("formula", "formula  written block"),
    "note-scroll": ("note-clicks", "beside the text"),
    "history-enable": ("history-ask-decline", "turned version history on"),
    "history-card-enable": ("history-ask", "turned version history on"),
    "history-card-decline": ("history-ask-decline", "history not now"),
    "trash-entry": ("trash", "selected trashed note 0"),
    "trash-restore": ("trash", "trash    restored Welcome.md"),
    "trash-purge": ("trash", "permanently deleted a note"),
    "attachment-open": ("attachment", "attachment open with attachments/diagram.svg"),
    "attachment-reveal": ("attachment", "attachment reveal attachments/diagram.svg"),
    "settings-section-link": ("settings-controls", "settings section link Vault"),
    "canvas-board": ("canvas", "canvas   double-click on the board"),
    "trash-empty": ("trash", "trash    emptied the trash: 1 deleted, 0 failed"),
    "attachment-edit-image": ("attachment-edit", "editor opened attachments/hello.png"),
    "attachment-extract-text": ("ocr", "ocr      run attachments/hello.png"),
    "panel-row": ("panel-controls", "panel    opened Daily/2026-10-23.md from a row"),
    "task-check": ("panel-controls", "tasks    toggled a task in Daily/"),
    "frontmatter-index-sort": ("frontmatter-index", "frontmatter sorted by"),
    # --- the right sidebar (D260) -----------------------------------------------------------
    "sidebar-tab": ("sidebar", "sidebar  tab history"),
    "sidebar-row": ("panel-controls", "sidebar  row opens Welcome.md"),
    "property-add": ("properties", "sidebar  adding a property"),
    "property-value": ("properties", "property edited title"),
    # --- templates and properties -----------------------------------------------------------
    "template-row": ("templates", "selected template 0"),
    "template-insert": ("templates", "templates inserted"),
    "template-new-note": ("templates", "created a note from"),
    # --- diagram editor and canvas ----------------------------------------------------------
    "diagram-export-svg": ("excalidraw", "/diagram.svg"),
    "diagram-export-png": ("drawio", "/diagram.png"),
    # Native draw.io editing toolbar and page tabs (scenario `drawio-edit`).
    "drawio-save": ("drawio-edit", "save requested"),
    "drawio-undo": ("drawio-edit", "undo applied"),
    "drawio-redo": ("drawio-inspector", "redo applied"),
    "drawio-add-shape": ("drawio-edit", "added shape "),
    "drawio-add-edge": ("drawio-edit", "added edge "),
    "drawio-delete": ("drawio-inspector", "deleted "),
    "drawio-group": ("drawio-inspector", "grouped "),
    "drawio-ungroup": ("drawio-inspector", "ungrouped "),
    "drawio-front": ("drawio-inspector", "changed z-order"),
    "drawio-back": ("drawio-inspector", "changed z-order"),
    "drawio-style": ("drawio-inspector", "opened the style editor"),
    "drawio-zoom-out": ("drawio-inspector", "zoom "),
    "drawio-zoom-in": ("drawio-inspector", "zoom "),
    "drawio-zoom-fit": ("drawio-inspector", "fit "),
    "drawio-export-svg": ("drawio-inspector", "exported "),
    "drawio-export-png": ("drawio-edit", "exported "),
    "drawio-page-add": ("drawio-edit", "added page "),
    "drawio-page-rename": ("drawio-inspector", "opened the page name editor"),
    "drawio-page-delete": ("drawio-inspector", "page delete requested"),
    "drawio-page-tab": ("drawio-inspector", "page selected "),
    "drawio-page-duplicate": ("drawio-inspector", "duplicated page as "),
    "drawio-shapes-toggle": ("drawio-inspector", "opened the shape palette"),
    "drawio-shape": ("drawio-inspector", "added shape "),
    "drawio-geom-x": ("drawio-inspector", "opened the geometry editor x"),
    "drawio-geom-y": ("drawio-inspector", "opened the geometry editor y"),
    "drawio-geom-width": ("drawio-inspector", "opened the geometry editor width"),
    "drawio-geom-height": ("drawio-inspector", "opened the geometry editor height"),
    "drawio-prop-label": ("drawio-inspector", "editing label "),
    "drawio-prop-rounded": ("drawio-inspector", "set style rounded"),
    "drawio-prop-dashed": ("drawio-inspector", "set style dashed"),
    "drawio-prop-fill": ("drawio-inspector", "opened the property editor fillColor"),
    "drawio-prop-stroke": ("drawio-inspector", "opened the property editor strokeColor"),
    "drawio-prop-stroke-width": ("drawio-inspector", "opened the property editor strokeWidth"),
    "drawio-prop-opacity": ("drawio-inspector", "opened the property editor opacity"),
    "drawio-prop-rotation": ("drawio-inspector", "opened the property editor rotation"),
    "drawio-prop-font-size": ("drawio-inspector", "opened the property editor fontSize"),
    "drawio-prop-font-color": ("drawio-inspector", "opened the property editor fontColor"),
    "drawio-prop-edge-style": ("drawio-inspector", "opened the property editor edgeStyle"),
    "drawio-prop-start-arrow": ("drawio-inspector", "opened the property editor startArrow"),
    "drawio-prop-end-arrow": ("drawio-inspector", "opened the property editor endArrow"),
    "drawio-prop-exit-x": ("drawio-inspector", "opened the property editor exitX"),
    "drawio-prop-exit-y": ("drawio-inspector", "opened the property editor exitY"),
    "drawio-prop-entry-x": ("drawio-inspector", "opened the property editor entryX"),
    "drawio-prop-entry-y": ("drawio-inspector", "opened the property editor entryY"),
    "drawio-layer-tab-": ("drawio-inspector", "selected layer "),
    "drawio-layer-add": ("drawio-inspector", "added layer "),
    "drawio-layer-rename": ("drawio-inspector", "opened the layer name editor"),
    "drawio-layer-delete": ("drawio-inspector", "deleted layer "),
    "drawio-layer-toggle": ("drawio-inspector", "hid layer"),
    "drawio-layer-move": ("drawio-inspector", "moved cells to another layer"),
    "drawio-waypoint-add": ("drawio-inspector", "added waypoint"),
    "drawio-waypoint-delete": ("drawio-inspector", "deleted waypoint"),
    "drawio-waypoint-clear": ("drawio-inspector", "cleared waypoints"),
    "drawio-edge-disconnect-source": ("drawio-inspector", "disconnected source of edge"),
    "drawio-edge-disconnect-target": ("drawio-inspector", "disconnected target of edge"),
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
    "diagram-socket": ("mermaid-socket", "started connecting from A"),
    "canvas-add": ("canvas", "canvas   added card "),
    # Canvas C4: the Add file card button and the zoom group, clicked by canvas-create. The
    # add-file marker is the placed card's own line (the button opens the picker; the scenario
    # then chooses Welcome.md there), and each zoom button logs the board's zoom line.
    "canvas-add-file": ("canvas-create", "canvas   card added "),
    "canvas-zoom-out": ("canvas-create", "canvas   zoom 100%"),
    "canvas-zoom-in": ("canvas-create", "canvas   zoom 125%"),
    "canvas-zoom-fit": ("canvas-create", "canvas   fit zoom 100%"),
    "canvas-card-close": ("canvas-file", "canvas   card text updated "),
    "canvas-link": ("canvas", "canvas   link started"),
    "canvas-delete": ("canvas", "canvas   deleted card "),
    # Shared Canvas toolbar (scenario `canvas-toolbar`): the Canvas mode groups added to the
    # wrapped two-row bar. Every control runs the same board method as the Canvas menu row.
    "canvas-add-link": ("canvas-toolbar", "canvas   link prompt opened"),
    "canvas-add-group": ("canvas-toolbar", "canvas   group added "),
    "canvas-set-node-colour": ("canvas-toolbar", "canvas   node colour editing a"),
    "canvas-bring-front": ("canvas-toolbar", "node brought to front a"),
    "canvas-send-back": ("canvas-toolbar", "node sent to back a"),
    "canvas-group-background": ("canvas-toolbar", "opened GroupBackground"),
    "canvas-group-background-cover": ("canvas-toolbar", "group background style set g cover"),
    "canvas-group-background-ratio": ("canvas-toolbar", "group background style set g ratio"),
    "canvas-group-background-repeat": ("canvas-toolbar", "group background style set g repeat"),
    "canvas-group-background-clear": ("canvas-toolbar", "group background cleared g"),
    "canvas-export-png": ("canvas-toolbar", "canvas   exported "),
    # Canvas C3: the edge popover's controls (scenario `canvas-edges`). The swatch family is
    # `("canvas-edge-colour", index)` — index 0 is Default, 1–6 the presets; the hex Apply
    # shares the colour-set marker.
    "canvas-edge-colour": ("canvas-edges", "canvas   edge colour set edge-3 2"),
    "canvas-edge-hex-apply": ("canvas-edges", "canvas   edge colour set edge-3 #12ab34"),
    "canvas-edge-from-end": ("canvas-edges", "canvas   edge end from arrow edge-3"),
    "canvas-edge-to-end": ("canvas-edges", "canvas   edge end to none edge-3"),
    "canvas-edge-done": ("canvas-edges", "canvas   edge label "),
    # Canvas C6 colours (D338): the node popover's controls (scenario `canvas-colours`).
    # The swatch family is `("canvas-node-colour", index)` — index 0 is Default, 1–6 the
    # presets; the hex Apply shares the colour-set marker; Done logs the popover close.
    "canvas-node-colour": ("canvas-colours", "canvas   node colour set a 2"),
    "canvas-node-hex-apply": ("canvas-colours", "canvas   node colour set c #12ab34"),
    "canvas-node-done": ("canvas-colours", "canvas   node colour popover closed "),
    # --- graph ------------------------------------------------------------------------------
    "graph-less": ("graph-local-controls", "graph    less depth"),
    "graph-more": ("graph-local-controls", "graph    more depth"),
    "graph-direction": ("graph-local-controls", "graph    direction changed"),
    "graph-pin": ("graph-local-controls", "graph    pin toggled"),
    "graph-map": ("graph-controls", "graph    map view"),
    "graph-list": ("graph-views", "graph    list view"),
    "graph-close": ("graph-close", "closed the graph"),
    "graph-zoom-in": ("graph-controls", "graph    zoom 1.25"),
    "graph-zoom-out": ("graph-controls", "graph    zoom 0.8"),
    "graph-fit": ("graph-controls", "graph    fit"),
    "tasks-open": ("panel-controls", "tasks    showing Open"),
    "tasks-done": ("panel-controls", "tasks    showing Done"),
    "tasks-all": ("panel-controls", "tasks    showing All"),
    # --- Calendar and Todo (scenario `calendar-todo`) ---------------------------------------
    "calendar-prev": ("calendar-todo", "calendar prev month"),
    "calendar-today": ("calendar-todo", "calendar today"),
    "calendar-next": ("calendar-todo", "calendar next month"),
    "calendar-show-appointments": ("calendar-todo", "calendar appointments on"),
    "calendar-show-tasks": ("calendar-todo", "calendar tasks on"),
    "calendar-open": ("calendar-todo", "calendar showing Open"),
    "calendar-done": ("calendar-todo", "calendar showing Done"),
    "calendar-all": ("calendar-todo", "calendar showing All"),
    "calendar-task-check": ("calendar-todo", "calendar toggled task in Calendar.md"),
    "calendar-task-row": ("calendar-todo", "calendar open row Calendar.md"),
    "calendar-appointment": ("calendar-todo", "calendar opened Calendar.md"),
    "todo-open": ("calendar-todo", "todo     showing Open"),
    "todo-done": ("calendar-todo", "todo     showing Done"),
    "todo-all": ("calendar-todo", "todo     showing All"),
    "todo-task-check": ("calendar-todo", "todo     toggled task in Calendar.md"),
    "todo-row": ("calendar-todo", "todo     open row Calendar.md"),
    # Bases: the embed header and the rendered-surface controls (scenario `base-edit`).
    "base-embed-header": ("base-edit", "base-embed open base Board.base"),
    "base-cell-": ("base-edit", "selected cell "),
    "base-undo": ("base-edit", "property undo applied"),
    "base-redo": ("base-edit", "property redo applied"),
    "base-view-tab-": ("base-edit", "clicked view tab "),
    "base-card-": ("base-edit", "clicked card "),
    "base-list-item-": ("base-edit", "clicked list item "),
    "base-kanban-card-": ("base-edit", "clicked kanban card "),
    "base-embed-row": ("base-edit", "base-embed open Base One.md"),
    # Base row-2 toolbar controls (scenario `base-toolbar`; `base-edit-cell` is clicked by base-edit).
    "base-save": ("base-toolbar", "save requested"),
    "base-mode": ("base-toolbar", "mode source"),
    "base-search": ("base-toolbar", "search opened"),
    "base-filter": ("base-toolbar", "config edit: Edited filter"),
    "base-sort": ("base-toolbar", "config edit: Edited sort"),
    "base-group": ("base-toolbar", "config edit: Edited group"),
    "base-summary": ("base-toolbar", "config edit: Edited view summary"),
    "base-view-type": ("base-toolbar", "config edit: Edited view type"),
    "base-add-view": ("base-toolbar", "config edit: Edited add view"),
    "base-row-height": ("base-toolbar", "config edit: Edited view option"),
    "base-markers": ("base-toolbar", "config edit: Edited view option"),
    "base-image-fit": ("base-toolbar", "config edit: Edited view option"),
    "base-copy": ("base-toolbar", "copied table to clipboard"),
    "base-export": ("base-toolbar", "exported "),
    "base-new-note": ("base-toolbar", "created note "),
    "base-edit-cell": ("base-edit", "cell edit started"),
    "base-toggle-checkbox": ("base-toolbar", "edited note.done on Tool One.md"),
    "base-kanban-next": ("base-toolbar", "moved Tool One.md to "),
    "graph-local": ("graph-local-controls", "whole-vault scope"),
    "graph-filters": ("graph-controls", "filters toggled"),
    "graph-filter-orphans": ("graph-controls", "orphans filter"),
    "graph-filter-attachments": ("graph-controls", "attachments filter"),
    "graph-filter-unresolved": ("graph-controls", "unresolved filter"),
    "graph-filter-folder": ("graph-controls", "folder filter"),
    "graph-node": ("graph-controls", "node pressed"),
    "graph-row": ("graph-list-row", "graph    row clicked "),
    # --- PDF viewer and toolbar -------------------------------------------------------------
    "pdf-rotate-page": ("pdf-edit", "rotated page 1 by 90"),
    "pdf-save-copy": ("pdf-edit", "saved edited copy"),
    "pdf-zoom-out": ("pdf-tools", "zoom out to"),
    "pdf-zoom-in": ("pdf-tools", "zoom in to"),
    "pdf-fit-width": ("pdf-tools", "fit width to"),
    "pdf-fit-page": ("pdf-tools", "fit page to"),
    "pdf-page-previous": ("pdf-tools", "pdf      previous page"),
    "pdf-page-next": ("pdf-tools", "pdf      next page 2"),
    # D357: the in-note Find bar's buttons, clicked by note-find.
    "note-find-previous": ("note-find", "click    note find previous"),
    "note-find-next": ("note-find", "click    note find next"),
    "note-find-case": ("note-find", "click    note find note-find-case"),
    "note-find-whole-word": ("note-find", "click    note find note-find-whole-word"),
    "note-find-regex": ("note-find", "click    note find note-find-regex"),
    "note-find-wrap": ("note-find", "click    note find note-find-wrap"),
    "note-find-close": ("note-find", "click    note find close"),
    "note-replace-one": ("note-find", "click    note replace one"),
    "note-replace-all": ("note-find", "click    note replace all"),
    # D360
    "start-open-note": ("tab-close-last", "start    open note button"),
    "start-search": ("tab-close-last", "start    search button"),
    "start-today": ("tab-close-last", "start    today's note button"),
    "file-menu-item": ("tree-menu", "click    file menu "),
    "file-submenu-item": ("folder-new-menu", "click    file menu menu.new_txt"),
    "files-new-folder": ("tree-menu", "click    files new folder"),
    "files-sort": ("tree-menu", "click    files sort"),
    "files-new-note": ("tree-menu", "click    files new note"),
    "folder-cancel": ("menu-file-edit", "folder   cancelled"),
    "folder-go": ("menu-file-edit", "folder   created Drafts"),
    # File -> Save as inline bar.
    "save-as-go": ("save-as", "save as blocks/Rich blocks.md -> blocks/Copy.md"),
    "save-as-cancel": ("save-as", "save as cancelled"),
    "rename-cancel": ("tree-menu", "rename   cancelled"),
    "rename-go": ("tree-menu", "rename   README.md -> Read first.md"),
    "completion-row": ("autocomplete", "click    completion row"),
    "files-pane": ("tree-menu", "empty space menu"),
    "prompt-button": ("tree-menu", "prompt   chose "),
    "pdf-find": ("pdf-tools", "pdf      find toggled"),
    "pdf-find-previous": ("pdf-tools", "pdf      find previous"),
    "pdf-find-next": ("pdf-tools", "pdf      find next"),
    "pdf-highlight": ("pdf-tools", "highlight a1 on page 1"),
    "pdf-outline": ("pdf-tools", "pdf      outline toggled"),
    "pdf-close": ("pdf-tools", "closed the PDF tab"),
    "pdf-outline-item": ("pdf-outline-click", "pdf      jumped to page"),
    "pdf-annotation-remove": ("pdf-tools", "removed highlight a1"),
    # D358: the 14 PDF edit commands and 3 toolbar chevrons are each mapped individually.
    "pdf-edit-DeletePage": ("pdf-edit-all", "pdf-edit delete page"),
    "pdf-edit-AddHighlight": ("pdf-edit-all", "pdf-edit add highlight"),
    "pdf-edit-Flatten": ("pdf-edit-all", "pdf-edit flatten annotations"),
    "pdf-edit-FormFields": ("pdf-form", "pdf-edit form fields:"),
    # The dropdown rows carry `pdf-tool-<cluster>-<n>` ids (window/menus.rs).
    "pdf-tool-page-0": ("pdf-edit-all", "pdf-edit crop page"),
    "pdf-tool-page-1": ("pdf-edit-all", "pdf-edit copy page dialog opened"),
    "pdf-tool-markup-0": ("pdf-edit-all", "pdf-edit add free text"),
    "pdf-tool-markup-1": ("pdf-edit-all", "pdf-edit add ink"),
    "pdf-tool-markup-2": ("pdf-edit-all", "pdf-edit add square"),
    "pdf-tool-markup-3": ("pdf-edit-all", "pdf-edit add underline"),
    "pdf-tool-markup-4": ("pdf-edit-all", "pdf-edit add popup"),
    "pdf-tool-objects-0": ("pdf-edit-all", "pdf-edit delete annotation"),
    "pdf-tool-objects-1": ("pdf-edit-all", "pdf-edit attach dialog opened"),
    "pdf-tool-objects-2": ("pdf-edit-all", "pdf edit delete attachment failed"),
    "pdf-tool-Page-more": ("pdf-edit-all", "pdf toolbar Page"),
    "pdf-tool-Markup-more": ("pdf-edit-all", "pdf toolbar Markup"),
    "pdf-tool-Objects-more": ("pdf-edit-all", "pdf toolbar Objects"),
    "pdf-form-set": ("pdf-form", "pdf-edit set form field"),
    # --- merge-conflict bar (each choice logs the ConflictChoice it carried out) --------------
    "conflict-changes": ("conflict", "conflict showing the differences"),
    "conflict-mine": ("conflict", "resolved with Overwrite"),
    "conflict-theirs": ("conflict", "resolved with Reload"),
    "conflict-copy": ("conflict", "resolved with SaveCopy"),
}

# Real controls that no scenario clicks yet, or that are containers rather than buttons. A reason
# is mandatory; `scripts/inventory_controls.py` fails on an empty one.
CONTROL_NOT_RUN: dict[str, str] = {
    "overlay-panel": "not a control: its press handler only keeps a click inside the floating "
    "overlay from reaching the scrim behind it (D258)",
    "settings-card": "not a control: its press handler only keeps a click inside the Settings "
    "popup from reaching the backdrop that closes it (SET-6)",
    "canvas-card-editor": "not a control: its press handler only keeps a click inside the "
    "floating card editor from reaching the board behind it (Canvas C2 slice 3)",
    "canvas-edge-popover": "not a control: its press handler only keeps a click inside the "
    "floating edge popover from reaching the board behind it (Canvas C3)",
    "canvas-node-popover": "not a control: its press handler only keeps a click inside the "
    "floating node-colour popover from reaching the board behind it (Canvas C6 colours, D338)",
    "pane-drag-layer": "not a control: a transparent drag layer that exists only while a side "
    "pane handle is held (D277); the handle itself is `files-pane-handle`/`sidebar-pane-handle`",
    "split-drag-layer": "not a control: a transparent drag layer that exists only while the "
    "split divider is held (D278); the divider itself is `split-divider`",
    "pane-row": "not a control: the pane row's mouse-up only ends a drag that a handle or the "
    "split divider started (D277/D278)",
    "diagram-list-row": "dynamic per-item id (`diagram-list-row-<key>`) built in window/diagram.rs "
    "for every Mermaid item; the inventory sees the generic prefix. The static wiring is checked "
    "by req_dgm_6_c_toolbar_mmd_routing_and_docs_are_wired, and no real-window XTEST scenario "
    "clicks a list row yet",
    "canvas-tree-drag-layer": "not a control: a transparent drag layer that exists only while "
    "a tree file is dragged onto the canvas; the drop is exercised by `canvas-create`",
    "graph-canvas-area": "not a control: the graph map surface; its press starts map panning and "
    "its hover listener clears the node preview when the pointer leaves the map (no scenario "
    "drags the empty map yet)",
    "diagram-board": "not a control: the Mermaid/diagram board surface; its mouse handlers track a "
    "connection drag and finish a socket click or drop, exercised by the `mermaid-socket` scenario "
    "through `diagram-socket-*`",
}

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
        "img-text": ("image-editor", "tool Text"),
        "img-text-bigger": ("image-editor", "text size 28"),
        "img-text-smaller": ("image-editor", "text size 24"),
        "img-text-white": ("image-editor", "text colour white"),
        "img-text-yellow": ("image-editor", "text colour yellow"),
        "img-replace": ("image-editor", "replaced attachments/swatch.png"),
        "img-undo": ("image-editor", "applied undo"),
        "img-redo": ("image-editor", "applied redo"),
        "img-save": ("image-editor", "saved a copy swatch-edited.png"),
        "img-save-jxl": ("image-editor", "saved a JPEG XL copy"),
    }
)


def _family(name: str) -> str:
    """Reduce a control id to the part the inventory names: `property-row-3` -> `property-row`."""
    for family in (
        "menu-item",
        "history-entry",
        "trash-entry",
        "panel-row",
        "template-row",
        "property-row",
        "diagram-node",
        "diagram-socket",
        "diagram-list-row",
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
        "settings-autosave",
        "settings-trash-ttl",
        "settings-text-weight",
        "settings-history-interval",
        "settings-history-throttle",
        "settings-history-repository",
        "panel-open",
        "drawio-page-tab",
        "drawio-shape",
        "base-card-",
        "base-cell-",
        "base-kanban-card-",
        "base-list-item-",
        "base-view-tab-",
    ):
        if name.startswith(family):
            return family
    return name


def _control_name(ident: str) -> str | None:
    """The control family an `.id(...)` argument names, or None for a helper's parameter."""
    literal = re.fullmatch(r'"([^"]+)"', ident)
    if literal:
        return literal.group(1)
    formatted = re.search(r'format!\("([^"{]+)', ident)
    if formatted:
        if formatted.group(1) in ("context-item-", "pdf-edit-", "pdf-tool-"):
            return None  # expanded explicitly in control_ids from the call sites
        return _family(formatted.group(1))
    tuple_id = re.search(r'\(\s*"([^"]+)"', ident)
    if tuple_id:
        return _family(tuple_id.group(1))
    return None


def _has_mouse_handler(lines: list[str], start: int, indent: int) -> bool:
    """True when the element chain opened at `start` takes a mouse press or click.

    Handler bodies are indented deeper than the chain, and an inline `if`/closure keeps some lines
    at the chain's indent, so only a line dedented below the chain ends it. A same-indent property
    line keeps it going: `.on_mouse_move(...)` before `.on_click(...)` must not hide the click,
    which the old line-above-the-handler scan did.
    """
    j = start
    while j < len(lines):
        raw = lines[j]
        body = raw.strip()
        if not body or body.startswith("//"):
            j += 1
            continue
        depth = len(raw) - len(raw.lstrip())
        if depth < indent:
            return False
        if depth == indent:
            if body.startswith((
                ".on_click(",
                ".on_mouse_down(",
                ".on_mouse_up(",
                ".on_double_click(",
            )):
                return True
            if body.startswith(".id("):
                return False
        j += 1
    return False


def control_ids(root: pathlib.Path = ROOT) -> list[str]:
    """Every clickable or pressable control id in the window source, as sorted unique names."""
    text = window_source(root)
    lines = text.splitlines()
    found: set[str] = set()
    for i, line in enumerate(lines):
        match = re.match(r"^(\s*)\.id\((.+)$", line)
        if not match:
            continue
        indent = len(match.group(1))
        ident = match.group(2).strip()
        while ident.endswith(")") or ident.endswith(","):
            ident = ident[:-1].rstrip()
        name = _control_name(ident)
        if name is None:
            continue  # a helper whose id is a parameter; its call sites are read below
        if _has_mouse_handler(lines, i + 1, indent):
            found.add(name)
    # D255: the component set (`window/components.rs`) owns every click; its constructors take the
    # id first, so read the call sites: `self.button(id, ..)`, `self.list_row(id, ..)`,
    # `self.choice_row(id, ..)`, `self.menu_row(id, ..)` and `self.clickable(id, ..)`.
    for match in re.finditer(
        r"(?:\.(?:button|list_row|choice_row|menu_row|clickable|clickable_event|disclosure)|\bclick_region)\(\s*\n?\s*([^,\n]+(?:\([^)]*\))?)",
        text,
    ):
        name = _control_name(match.group(1).strip().rstrip(","))
        if name:
            found.add(name)
    # Local helper closures take the view first: `toggle(self, "graph-map", ..)`,
    # `plain(self, "pdf-zoom-in", ..)`, `button(self, "conflict-mine", ..)`.
    for match in re.finditer(r'\b(?:toggle|plain|button)\(\s*\n?\s*self,\s*\n?\s*"([^"]+)"', text):
        found.add(match.group(1))
    # A tab takes its index first and its title id second: `self.tab_item(i, "tab-title", ..)`.
    for match in re.finditer(r'\.tab_item\(\s*\n?\s*[^,]+,\s*\n?\s*"([^"]+)"', text):
        found.add(match.group(1))
    # The image toolbar builds its buttons with `button("img-...", ..)` and local helpers such as
    # `calendar_scope_button("calendar-open", ..)` carry the id as their first argument; read those
    # call sites. The lookbehind keeps `run_format_button("insert.file", ..)`, which runs a command
    # id rather than naming a control, from being read as one.
    for match in re.finditer(r'(?<!run_format_)button\(\s*\n?\s*"([^"]+)"', text):
        found.add(match.group(1))
    # Settings actions are built by `kit_action_button("settings-...", ..)`, whose id is a parameter
    # in the helper (D232); read those call sites like the image toolbar's.
    for match in re.finditer(r'kit_action_button\(\s*\n?\s*"([^"]+)"', text):
        found.add(match.group(1))
    # The start page's rows are built by `start_action("start-...", ..)`, same idea (D360).
    for match in re.finditer(r'start_action\(\s*\n?\s*"([^"]+)"', text):
        found.add(match.group(1))
    # The Base row-2 toolbar builds its buttons through a local `item(self, "base-...", ..)`
    # closure calling `fill_button`; read those call sites too.
    for match in re.finditer(r'\bitem\(\s*\n?\s*self,\s*\n?\s*"([^"]+)"', text):
        found.add(match.group(1))
    # The draw.io style-property controls are built in loops over `(id, key, catalog)` tables.
    for match in re.finditer(
        r'\(\s*"(drawio-prop-[a-z0-9-]+)",\s*"[^"]+",\s*"drawio\.[a-z_]+"\s*,?\s*\)', text
    ):
        found.add(match.group(1))
    # The Base embed row attaches its press handler to `line` after its id chain, so the chain
    # scanner cannot see it; it is still a real row control.
    if '("base-embed-row"' in text:
        found.add("base-embed-row")
    # Header actions are built by `kit_header_button("...-button", ..)`, same idea.
    for match in re.finditer(r'kit_header_button\(\s*\n?\s*"([^"]+)"', text):
        found.add(match.group(1))
    # Exclusive rows are built by `kit_radio_row(("settings-...", i), ..)`, same idea.
    for match in re.finditer(r'kit_radio_row\(\s*\n?\s*\("([^"]+)"', text):
        found.add(match.group(1))
    # The Outline context rows are built as `format!("context-item-{i}", ...)` with 14 rows.
    if '"context-item-{i}"' in text:
        found.update(f"context-item-{i}" for i in range(14))
    # The PDF edit buttons and chevrons are built from the enums at their call sites
    # (`PdfEditOp::DeletePage`, `PdfToolCluster::Page`); list each id individually (D358).
    for match in re.finditer(
        r'SharedString::from\(\s*format!\(\s*"pdf-edit-\{:\?\}",\s*PdfEditOp::(\w+)\s*\)\s*\)',
        text,
    ):
        found.add(f"pdf-edit-{match.group(1)}")
    for match in re.finditer(r'"pdf-tool-(?:page|markup|objects)-\d+"', text):
        found.add(match.group(0).strip('"'))
    for match in re.finditer(
        r'SharedString::from\(\s*format!\(\s*"pdf-tool-\{:\?\}-more",\s*PdfToolCluster::(\w+)\s*\)\s*\)',
        text,
    ):
        found.add(f"pdf-tool-{match.group(1)}-more")
    return sorted(found)


def scenario_names(root: pathlib.Path = ROOT) -> list[str]:
    text = (root / SCENARIOS).read_text(encoding="utf-8")
    # Anchor on the declaration: the ANCHORS table above it is also a dict of quoted names (D249).
    start = re.search(r"^SCENARIOS: dict", text, re.MULTILINE)
    assert start, f"no SCENARIOS table in {SCENARIOS}"
    body = text[start.start():]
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


def marker_missing(
    root: pathlib.Path,
    run: pathlib.Path,
    not_run: set[str] | None = None,
    only: set[str] | None = None,
) -> list[str]:
    """Check every mapping against a real run's per-scenario app logs (`--logs <run dir>`)."""
    missing: list[str] = []
    not_run = not_run or set()
    for control, (scenario, marker) in sorted(CONTROL_CLICKS.items()):
        if scenario in not_run or (only is not None and scenario not in only):
            continue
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
        not_run: set[str] = set()
        if "--not-run" in argv:
            not_run = {name.strip() for name in argv[argv.index("--not-run") + 1].split(",") if name.strip()}
            for name in sorted(not_run):
                print(f"NOT_RUN_SCENARIO {name}")
        only: set[str] | None = None
        if "--scenarios" in argv:
            only = {
                name.strip()
                for name in argv[argv.index("--scenarios") + 1].split(",")
                if name.strip()
            }
            print(f"ONLY_SCENARIOS {len(only)}")
        log_problems = marker_missing(root, run, not_run, only)
        for problem in log_problems:
            print(problem)
    if log_problems or problems:
        print(f"CONTROL INVENTORY FAILED: {len(problems) + len(log_problems)} problem(s)")
        return 1
    print("CONTROL INVENTORY OK")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
