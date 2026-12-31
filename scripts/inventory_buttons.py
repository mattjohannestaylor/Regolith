#!/usr/bin/env python3
"""REQ-QC-1: the formatting row and every top-menu row have a real XTEST click.

This covers the 62-button formatting row and the rows of the fifteen top-level
menus (including the PDF, Mermaid, Excalidraw, draw.io, Canvas, Bases and Graph menus). The lists are read from the
sources: the formatting ids from `FORMAT_BUTTONS` in `crates/app-ui/src/contract.rs`, the menu ids
from `menu_definitions()` in `crates/app-ui/src/window.rs`, and the clicks from the scenarios in
`scripts/x11_capture.py`; nothing is copied from a capture by hand except the scenario/label map
below, which the gate checks against the scenario table. The real-window assertion side lives in
`crates/app-ui/tests/x11_capture.rs`, which asserts each click's `menu item <id>` app-log line.

The remaining app surfaces (PDF toolbar, graph, settings, side panels, image editor) are asserted
per scenario. Do not describe this script as a whole-app inventory.

    python3 scripts/inventory_buttons.py
    python3 scripts/test_inventory_buttons.py

It prints TOTAL n, COVERED id, UNCOVERED id and ASSERTION present|missing lines and exits 0 when it
could read the sources; the Rust test in `crates/app-ui/tests/` owns the pass/fail verdict.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

CONTRACT = "crates/app-ui/src/contract.rs"
WINDOW = "crates/app-ui/src/window.rs"

WINDOW_DIR = "crates/app-ui/src/window"


def window_source(root: pathlib.Path = ROOT) -> str:
    """The whole window module: its head file and every child in `src/window/` (D247)."""
    paths = [root / WINDOW, *sorted((root / WINDOW_DIR).glob("*.rs"))]
    return "".join(path.read_text(encoding="utf-8") for path in paths)

SCENARIOS = "scripts/x11_capture.py"
RUST_SUITE = "crates/app-ui/tests/x11_capture.rs"

# Which scenario clicks which menu row, by the click action's label. The gate verifies both sides
# exist, so a renamed scenario or a deleted click fails the build instead of silently escaping.
MENU_CLICKS = {
    "menu.new_tab": ("menu-rows", "file-new-tab"),
    "menu.save": ("menu-rows-more", "file-save"),
    "menu.print": ("print", "file-print"),
    "menu.close_tab": ("menu-rows-more", "file-close-tab"),
    "menu.open_test_vault": ("menu-rows", "file-test-vault"),
    "menu.rename": ("menu-edit-rest", "rename-row"),
    "menu.search": ("menu-rows-final", "edit-search"),
    "menu.find_pdf": ("pdf-outline-click", "find-pdf-row"),
    # D357: the Find menu (right of Edit) — every row is clicked by note-find.
    "menu.find_note": ("note-find", "find-note-row"),
    "menu.find_next": ("note-find", "find-next-row"),
    "menu.find_previous": ("note-find", "find-previous-row"),
    "menu.find_case": ("note-find", "find-case-row"),
    "menu.find_whole_word": ("note-find", "find-whole-word-row"),
    "menu.find_regex": ("note-find", "find-regex-row"),
    "menu.find_wrap": ("note-find", "find-wrap-row"),
    "menu.replace_note": ("note-find", "find-replace-row"),
    # D360: the File and Edit rows, and the way back and forward.
    "menu.new_note": ("menu-file-edit", "file-new-note"),
    "menu.new_mermaid": ("new-files", "file-new-mermaid"),
    "menu.new_drawio": ("new-files", "file-new-drawio"),
    "menu.new_excalidraw": ("new-files", "file-new-excalidraw"),
    "menu.new_pdf": ("new-files", "file-new-pdf"),
    "menu.new_json": ("new-files", "file-new-json"),
    "menu.new_txt": ("new-files", "file-new-txt"),
    "menu.new_folder": ("menu-file-edit", "file-new-folder"),
    "menu.quick_open": ("menu-file-edit", "file-quick-open"),
    "menu.save_as": ("save-as", "file-save-as"),
    "menu.reopen_tab": ("menu-file-edit", "file-reopen"),
    "menu.quit": ("menu-file-edit", "file-quit"),
    "menu.undo": ("menu-file-edit", "edit-undo"),
    "menu.redo": ("menu-file-edit", "edit-redo"),
    "menu.cut": ("menu-file-edit", "edit-cut"),
    "menu.copy": ("menu-file-edit", "edit-copy"),
    "menu.paste": ("menu-file-edit", "edit-paste"),
    "menu.select_all": ("menu-file-edit", "edit-select-all"),
    "menu.command_palette": ("menu-file-edit", "edit-palette"),
    "menu.back": ("menu-file-edit", "view-back"),
    "menu.forward": ("menu-file-edit", "view-forward"),
    "menu.formatting": ("menu-rows", "edit-formatting"),
    "menu.insert_block": ("menu-edit-rest", "insert-block-row"),
    "menu.insert_headings": ("insert-menu", "insert-headings-menu"),
    "menu.insert_lists": ("insert-menu", "insert-lists-menu"),
    "menu.insert_blocks": ("insert-menu", "insert-blocks-menu"),
    "menu.insert_dates": ("insert-menu", "insert-dates-menu"),
    "menu.insert_image": ("insert-menu", "insert-image-menu"),
    "menu.insert_pdf": ("insert-menu", "insert-pdf-menu"),
    "menu.insert_mermaid": ("insert-menu", "insert-mermaid-menu"),
    "menu.insert_drawio": ("insert-menu", "insert-drawio-menu"),
    "menu.insert_excalidraw": ("insert-menu", "insert-excalidraw-menu"),
    "menu.insert_canvas": ("insert-menu", "insert-canvas-menu"),
    "menu.insert_table": ("insert-menu", "insert-table-menu"),
    # MENU-3: one clicked leaf per Insert submenu; the other rows share a toolbar command id
    # and are in MENU_NOT_RUN below.
    "format.paragraph": ("insert-menu", "insert-headings-paragraph"),
    "format.bullet": ("insert-menu", "insert-lists-bullet"),
    "format.fence": ("insert-menu", "insert-blocks-fence"),
    "format.table_row_above": ("insert-menu", "insert-table-row-above"),
    "insert.mermaid": ("insert-menu", "insert-mermaid-new"),
    "insert.date_day": ("insert-menu", "insert-date-day"),
    "insert.date_month": ("insert-menu", "insert-date-month"),
    "insert.date_year": ("insert-menu", "insert-date-year"),
    "insert.image": ("insert-menu", "insert-image"),
    "insert.new_pdf": ("insert-menu", "insert-new-pdf"),
    "insert.existing_mermaid": ("insert-menu", "insert-existing-mermaid"),
    "insert.existing_drawio": ("insert-menu", "insert-existing-drawio"),
    "insert.existing_excalidraw": ("insert-menu", "insert-existing-excalidraw"),
    "insert.new_canvas": ("insert-menu", "insert-new-canvas"),
    # MENU-2: the top-level PDF, Mermaid, Excalidraw, draw.io, Canvas and Bases menus, the
    # Graph menu's own rows, and the rows the `view-function-menus` scenario clicks.
    # The menu titles themselves are not rows; their dropdown rows are.
    "menu.pdf_page_next": ("view-function-menus", "fn-pdf-page-next"),
    "menu.pdf_zoom_in": ("view-function-menus", "fn-pdf-zoom-in"),
    "menu.pdf_close": ("view-function-menus", "fn-pdf-close"),
    "menu.pdf_open": ("view-function-menus", "fn-pdf-open"),
    "menu.pdf_new": ("view-function-menus", "fn-pdf-new"),
    "menu.mermaid_open": ("menu-views-rest", "view-mermaid-pick"),
    "menu.mermaid_new": ("menu-views-rest", "view-mermaid-new"),
    "menu.excalidraw_open": ("menu-views-rest", "view-excalidraw-pick"),
    "menu.excalidraw_new": ("menu-views-rest", "view-excalidraw-new"),
    "menu.drawio_open": ("menu-views-rest", "view-drawio-pick"),
    "menu.drawio_new": ("menu-views-rest", "view-drawio-new"),
    "menu.graph_local": ("view-function-menus", "fn-graph-local"),
    "menu.graph_filters": ("view-function-menus", "fn-graph-filters"),
    # MENU-2 item 4 (D287): the graph's own menu gained one scope row and two filter rows.
    "menu.graph_whole_vault": ("graph-menu", "menu-graph-whole-vault"),
    "menu.graph_filter_name": ("graph-menu", "menu-graph-filter-name"),
    "menu.graph_filter_tag": ("graph-menu", "menu-graph-filter-tag"),
    "menu.canvas_add": ("view-function-menus", "fn-canvas-add"),
    # Canvas C4: the split add-file row and the zoom rows, clicked in view-function-menus
    # (the add-file row's picker is Esc-closed there; canvas-create clicks the toolbar
    # button's own picker through to a placed card).
    "menu.canvas_add_file": ("view-function-menus", "fn-canvas-add-file"),
    # Canvas C6 groups 1a (D334): Add group is the submenu's last leaf, clicked by canvas-groups.
    "menu.canvas_add_group": ("canvas-groups", "grp-add-group"),
    # Canvas C6 groups 1b (D335): set/clear background, clicked by canvas-group-bg.
    "menu.canvas_group_background": ("canvas-group-bg", "bg-set-open"),
    "menu.canvas_group_background_clear": ("canvas-group-bg", "bg-clear-group"),
    "menu.canvas_link_card": ("canvas-link", "link-open-prompt"),
    # Canvas C6 colours + z-order (D338): the popover opener and the two order rows,
    # clicked by canvas-colours.
    "menu.canvas_node_colour": ("canvas-colours", "colours-open-popover-a"),
    "menu.canvas_bring_to_front": ("canvas-colours", "colours-bring-a-front"),
    "menu.canvas_send_to_back": ("canvas-colours", "colours-send-c-back"),
    # Canvas C6 export (D339): Export PNG, clicked by canvas-export.
    "menu.canvas_export_png": ("canvas-export", "export-png"),
    # Canvas C6 group background styles (D344): the three style rows, clicked by canvas-group-bg.
    "menu.canvas_group_background_cover": ("canvas-group-bg", "bg-style-cover-unchanged"),
    "menu.canvas_group_background_ratio": ("canvas-group-bg", "bg-style-ratio"),
    "menu.canvas_group_background_repeat": ("canvas-group-bg", "bg-style-repeat"),
    "menu.canvas_link": ("view-function-menus", "fn-canvas-link"),
    "menu.canvas_delete": ("view-function-menus", "fn-canvas-delete"),
    "menu.canvas_zoom_in": ("view-function-menus", "fn-canvas-zoom-in"),
    "menu.canvas_zoom_out": ("view-function-menus", "fn-canvas-zoom-out"),
    "menu.canvas_zoom_fit": ("view-function-menus", "fn-canvas-zoom-fit"),
    "menu.graph": ("menu-rows-final", "view-graph"),
    "menu.split_right": ("split", "split-right"),
    "menu.split_down": ("menu-rows-final", "view-split-down"),
    "menu.close_split": ("split", "close-split"),
    "menu.backlinks": ("menu-views-rest", "view-backlinks"),
    "menu.tags": ("menu-views-rest", "view-tags"),
    "menu.tasks": ("menu-views-rest", "view-tasks"),
    "menu.calendar": ("calendar-todo", "view-calendar"),
    "menu.todo": ("calendar-todo", "view-todo"),
    "base.create": ("base-create", "file-new-base"),
    "base.insert": ("base-create", "file-insert-base"),
    "menu.base_open": ("base-create", "base-open-row"),
    "menu.base_close": ("base-create", "base-close-row"),
    "menu.frontmatter_index": ("menu-rows-more", "view-frontmatter-index"),
    "menu.canvas_open": ("menu-views-rest", "view-canvas-pick"),
    "menu.canvas_new": ("menu-views-rest", "view-canvas"),
    "diagram.menu_mermaid": ("menu-views-rest", "view-mermaid"),
    "diagram.menu_excalidraw": ("menu-views-rest", "view-excalidraw"),
    "diagram.menu_drawio": ("menu-views-rest", "view-drawio"),
    "menu.history": ("menu-rows", "note-history"),
    "menu.pin_version": ("menu-rows", "note-pin-version"),
    "menu.trash": ("menu-note-rest", "note-trash"),
    "menu.move_to_trash": ("menu-note-rest", "note-trash-move"),
    "menu.templates": ("menu-rows-more", "note-templates"),
    "menu.properties": ("menu-rows", "note-properties"),
    "menu.daily_note": ("menu-rows-final", "note-today"),
    "menu.weekly_note": ("menu-note-rest", "note-weekly"),
    "menu.monthly_note": ("menu-rows-more", "note-monthly"),
    "menu.fold_all": ("folding", "fold-all"),
    "menu.unfold_all": ("folding", "unfold-all"),
    "menu.previous_daily": ("folders", "note-previous"),
    "menu.next_daily": ("folders", "note-next"),
    "menu.open_vault": ("vault-portal", "vault-open-row-click"),
    "menu.new_vault": ("vault-portal", "vault-new-row-click"),
    "menu.close_vault": ("menu-rows-final", "vault-close-row"),
    "menu.switch_vault": ("vault-switch", "switch-row-click"),
    "menu.settings_appearance": ("appearance-all", "appearance-settings"),
    "menu.settings_editor": ("menu-rows", "settings-page"),
    "menu.settings_vault": ("settings-menu", "menu-vault"),
    "menu.settings_history": ("settings-menu", "menu-history"),
    "menu.settings_help": ("settings-menu", "menu-help"),
}

# Rows that cannot be clicked in this harness, and why. An empty reason is a failure.
#
# MENU-3: the `insert-menu` scenario clicks one row per Insert group. The other 49 leaves carry the
# toolbar button's own command id; the `formatting` scenario clicks each of those buttons and
# `every_formatting_button_is_reachable_by_mouse` asserts the `formatting <id>` line, so a second
# click here would prove the same handler twice, not twice as much.
_INSERT_DUPLICATE_REASON = (
    "same command id as its toolbar button, which the formatting scenario clicks and the Rust "
    "suite asserts (MENU-3)"
)
MENU_NOT_RUN: dict[str, str] = {
    row: _INSERT_DUPLICATE_REASON
    for row in (
        "format.image",
        "format.h1", "format.h2", "format.h3", "format.h4", "format.h5", "format.h6",
        "format.numbered", "format.task", "format.quote", "format.callout", "format.indent",
        "format.outdent",
        "format.math_block", "format.divider", "format.table", "format.convert_table",
        "block.chart", "block.query", "block.svg", "block.html", "format.formula",
        "format.table_row_below", "format.table_col_left", "format.table_col_right",
        "format.table_delete_row", "format.table_delete_col", "format.table_move_row_up",
        "format.table_move_row_down", "format.table_move_col_left", "format.table_move_col_right",
        "format.table_align_none", "format.table_align_left", "format.table_align_center",
        "format.table_align_right", "format.table_sort_asc", "format.table_sort_desc",
        "format.table_format",
    )
}

# The Insert buttons, clicked in `insert-files`; their menu rows carry the same command ids.
MENU_NOT_RUN.update(
    {
        row: "same command id as its toolbar button, which the insert-files scenario clicks"
        for row in ("insert.pdf", "insert.excalidraw", "insert.drawio", "insert.canvas", "insert.file")
    }
)

# MENU-2: the View submenu rows whose command is already a toolbar control (`graph-controls`,
# `graph-views`, `graph-close`, `mermaid-export-rename`, `excalidraw-draw`) or the tab's own Close
# (`tabs-*`). Clicking both paths would prove one handler twice, not twice as much.
_VIEW_DUPLICATE_REASON = (
    "same command as its toolbar control or the tab's Close, which another scenario clicks and "
    "the Rust suite asserts (MENU-2)"
)
_PDF_TOOLBAR_REASON = (
    "calls the method its PDF toolbar button calls, and `pdf-tools`/`pdf-edit` click that button "
    "and assert the effect (MENU-2)"
)
MENU_NOT_RUN.update(
    {
        row: _PDF_TOOLBAR_REASON
        for row in (
            "menu.pdf_page_prev", "menu.pdf_zoom_out", "menu.pdf_fit_width", "menu.pdf_fit_page",
            "menu.pdf_outline", "menu.pdf_highlight", "menu.pdf_rotate_page", "menu.pdf_save_copy",
        )
    }
)
MENU_NOT_RUN.update(
    {
        row: _VIEW_DUPLICATE_REASON
        for row in (
            # MENU-2 item 3: the six View → Mermaid rows call the toolbar's own methods, which the
            # `mermaid-editor` and `mermaid-controls` scenarios click and the Rust suite asserts
            # through those toolbar markers.
            "menu.mermaid_add_node", "menu.mermaid_add_edge", "menu.mermaid_delete_node",
            "menu.mermaid_direction", "menu.mermaid_source", "menu.mermaid_properties",
            "menu.mermaid_export_svg", "menu.mermaid_export_png", "menu.mermaid_close",
            "menu.excalidraw_export_svg", "menu.excalidraw_export_png",
            "menu.excalidraw_save_scene", "menu.excalidraw_close",
            "menu.drawio_export_svg", "menu.drawio_export_png", "menu.drawio_close",
            "menu.graph_orphans", "menu.graph_attachments", "menu.graph_unresolved",
            "menu.graph_folder", "menu.graph_map", "menu.graph_list", "menu.graph_close",
            "menu.canvas_close",
        )
    }
)

# Bases: New and Insert are the File rows' commands; the other rows call the Base toolbar
# control of the same action. Both are clicked and asserted in their own scenarios.
_BASE_FILE_DUPLICATE_REASON = (
    "same command as the File menu's base.create/base.insert row, which base-create clicks and "
    "the Rust suite asserts"
)
_BASE_TOOLBAR_DUPLICATE_REASON = (
    "same command as the Base toolbar control of the same action, which base-toolbar/base-edit "
    "click and the Rust suite asserts"
)
MENU_NOT_RUN.update(
    {
        row: _BASE_FILE_DUPLICATE_REASON
        for row in ("menu.base_new", "menu.base_insert")
    }
)
MENU_NOT_RUN.update(
    {
        row: _BASE_TOOLBAR_DUPLICATE_REASON
        for row in (
            "menu.base_save", "menu.base_mode", "menu.base_search", "menu.base_filter",
            "menu.base_sort", "menu.base_group", "menu.base_summary", "menu.base_view_type",
            "menu.base_add_view", "menu.base_row_height", "menu.base_markers",
            "menu.base_image_fit", "menu.base_copy", "menu.base_export_csv",
            "menu.base_new_note", "menu.base_edit_cell", "menu.base_toggle_checkbox",
            "menu.base_move_card",
        )
    }
)


def normalized(name: str) -> str:
    """The scenario labels dots as hyphens (`format.undo` is `format-undo`); underscores too."""
    return name.replace(".", "-").replace("_", "-")


def formatting_button_ids(root: pathlib.Path = ROOT) -> list[str]:
    """The ids declared in `FORMAT_BUTTONS`, in row order, and nothing else from the file."""
    text = (root / CONTRACT).read_text(encoding="utf-8")
    start = text.index("pub const FORMAT_BUTTONS")
    end = text.index("pub fn format_button_command", start)
    ids = re.findall(r'\bid:\s*"([^"]+)"', text[start:end])
    assert ids, f"no buttons found in FORMAT_BUTTONS of {CONTRACT}"
    assert len(ids) == len(set(ids)), f"duplicate button id in {CONTRACT}: {ids}"
    return ids


def submenu_row_ids(root: pathlib.Path = ROOT) -> list[str]:
    """The format menus and Insert submenu leaves: the quoted ids inside their row tables."""
    text = window_source(root)
    start = text.index("static VIEW_PDF")
    end = text.index("impl RootView", start)
    span = text[start:end]
    ids = re.findall(r'\("((?:menu\.|diagram\.menu_|base\.)[a-z0-9_.]+)",\s*\|', span)
    # The Insert tables follow the function-menu tables and are either `insert_rows!` macros or
    # plain `("id", handler)` entries; read every id from the first Insert table onward.
    insert_at = re.search(r"static INSERT_[A-Z_]+", span)
    assert insert_at, f"no static INSERT_ table in {WINDOW}"
    ids += re.findall(r'"([a-z0-9_.]+)"', span[insert_at.start():])
    assert ids, f"no submenu rows found in {WINDOW}"
    assert len(ids) == len(set(ids)), f"duplicate submenu row in {WINDOW}: {ids}"
    return ids


def menu_row_ids(root: pathlib.Path = ROOT) -> list[str]:
    """Every row id of `menu_definitions()` and the submenu rows. Labels are not rows."""
    text = window_source(root)
    start = text.index("fn menu_definitions()")
    end = text.index("/// The visible menu bar", start)
    ids = re.findall(
        r'\("((?:menu\.|diagram\.menu_|base\.|insert\.)[a-z0-9_.]+)",\s*\|',
        text[start:end],
    )
    # MENU-3: the submenu leaves carry the toolbar's own command ids; the gate must read them too,
    # or the Insert rows would silently escape it.
    ids += submenu_row_ids(root)
    assert ids, f"no menu rows found in {WINDOW}"
    assert len(ids) == len(set(ids)), f"duplicate menu row id in {WINDOW}: {ids}"
    return ids


def scenario_actions(root: pathlib.Path = ROOT) -> dict[str, list[str]]:
    """The action strings of every XTEST scenario, keyed by scenario name."""
    text = (root / SCENARIOS).read_text(encoding="utf-8")
    body = re.search(r"SCENARIOS: dict\[str, list\[str\]\] = \{(.*)\n\}", text, re.S)
    assert body, f"no SCENARIOS table in {SCENARIOS}"
    scenarios: dict[str, list[str]] = {}
    for match in re.finditer(r'^    "([a-z0-9-]+)": \[(.*?)^    \],', body.group(1), re.S | re.M):
        scenarios[match.group(1)] = re.findall(r'"([^"]+)"', match.group(2))
    assert scenarios, f"no scenarios parsed from {SCENARIOS}"
    return scenarios


def clicked_names(root: pathlib.Path = ROOT) -> list[str]:
    """The labels of the click actions in the `formatting` and `insert-files` scenarios, in order."""
    text = (root / SCENARIOS).read_text(encoding="utf-8")
    blocks = [
        re.search(rf'"{name}":\s*\[(.*?)^    \],', text, re.S | re.M) for name in ("formatting", "insert-files")
    ]
    assert all(blocks), f"no formatting or insert-files scenario in {SCENARIOS}"
    # D249: a click is either the old numeric form (ad-hoc runs) or an anchored one.
    names = re.findall(
        r'click(?:right)?:(?:[0-9]+,[0-9]+|@[a-z0-9_.-]+(?:~-?[0-9]+,-?[0-9]+)?)=([^\s",]+)',
        "".join(block.group(1) for block in blocks),
    )
    assert names, f"no click actions in the formatting scenario of {SCENARIOS}"
    return names


def rust_assertion_present(root: pathlib.Path = ROOT) -> bool:
    """The real-window suite must assert every model button's marker, not a hand-written subset."""
    text = (root / RUST_SUITE).read_text(encoding="utf-8")
    return "fn every_formatting_button_is_reachable_by_mouse" in text and (
        "format_buttons()" in text and '"formatting {}"' in text
    )


def menu_assertion_present(root: pathlib.Path = ROOT) -> bool:
    """Every clicked menu row id must be asserted in the real-window suite."""
    text = (root / RUST_SUITE).read_text(encoding="utf-8")
    for row in menu_row_ids(root):
        if row in MENU_NOT_RUN:
            continue
        if f"menu item {row}" not in text:
            return False
    return True


def uncovered(root: pathlib.Path = ROOT) -> list[str]:
    """Buttons with no click in the scenario, or every button when the log assertion was lost."""
    buttons = formatting_button_ids(root)
    if not rust_assertion_present(root):
        return buttons
    clicked = {normalized(name) for name in clicked_names(root)}
    return [button for button in buttons if normalized(button) not in clicked]


def menu_problems(root: pathlib.Path = ROOT) -> list[str]:
    """Each menu row must be clicked by a named scenario, or justified in MENU_NOT_RUN."""
    rows = menu_row_ids(root)
    scenarios = scenario_actions(root)
    problems: list[str] = []
    for row in rows:
        reason = MENU_NOT_RUN.get(row)
        if reason is not None:
            if not reason.strip():
                problems.append(f"EMPTY_REASON {row}")
            continue
        entry = MENU_CLICKS.get(row)
        if entry is None:
            problems.append(f"UNMAPPED_MENU {row}")
            continue
        scenario, label = entry
        actions = scenarios.get(scenario)
        if actions is None:
            problems.append(f"MISSING_SCENARIO {row} -> {scenario}")
            continue
        if not any(action.split("=", 1)[-1] == label for action in actions):
            problems.append(f"MISSING_CLICK {row} -> {scenario} / {label}")
    for row in MENU_CLICKS:
        if row not in rows:
            problems.append(f"STALE_MENU_MAP {row}")
    for row in MENU_NOT_RUN:
        if row not in rows:
            problems.append(f"STALE_NOT_RUN {row}")
    if not menu_assertion_present(root):
        problems.append("MISSING_MENU_ASSERTION")
    return problems


def main() -> int:
    buttons = formatting_button_ids()
    missing = set(uncovered())
    print(f"TOTAL {len(buttons)}")
    print(f"ASSERTION {'present' if rust_assertion_present() else 'missing'}")
    for button in buttons:
        print(("UNCOVERED " if button in missing else "COVERED ") + button)
    rows = menu_row_ids()
    print(f"MENU_TOTAL {len(rows)}")
    print(f"MENU_ASSERTION {'present' if menu_assertion_present() else 'missing'}")
    for row in rows:
        state = "NOT_RUN" if row in MENU_NOT_RUN else "COVERED"
        print(f"MENU {state} {row}")
    problems = menu_problems()
    for problem in problems:
        print(problem)
    if missing or problems or not rust_assertion_present() or not menu_assertion_present():
        print("BUTTON INVENTORY FAILED")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
