"""Where each menu row is drawn, worked out from the menu tables in `window/menus.rs` (D360).

The harness used to hold a measured point for every row, so a new row in a menu meant shifting every
point under it, and the order of the menus was frozen by the tests. Rows are 28 px high, a separator
adds 9 px, and a submenu starts 5 px below its parent row, or higher when it would leave the window.
"""
from __future__ import annotations

import re
from pathlib import Path

SOURCE = Path(__file__).resolve().parent.parent / "crates/app-ui/src/window/menus.rs"
FIRST_ROW, ROW, SEPARATOR, SUBMENU_INSET = 81, 28, 9, 5
# The lowest a submenu's last row can be in the 1080 px high window: a longer submenu moves up to fit.
LOWEST_ROW = 1059
ROW_ID = re.compile(r'\(\s*"([\w.]+)",\s*(?:\|)')


def _body(source: str, start: str, end: str) -> str:
    at = source.index(start)
    return source[at : source.index(end, at)]


def row_heights(source: str | None = None) -> dict[str, int]:
    """The middle of every menu and submenu row at UI scale 1, by row id."""
    source = SOURCE.read_text(encoding="utf-8") if source is None else source
    after = set(re.findall(r'"([\w.]+)"', _body(source, "fn menu_separator_after", "\n    }\n")))
    menus = re.split(r"\bMenuId::\w+,\s*", _body(source, "fn menu_definitions()", "\n    }\n"))[1:]
    out: dict[str, int] = {}
    for menu in menus:
        y = FIRST_ROW
        for row in ROW_ID.findall(menu):
            out[row] = y
            y += ROW + (SEPARATOR if row in after else 0)
    for parent, table in re.findall(
        r'\("([\w.]+)", (\w+)\)', _body(source, "fn submenu_definitions()", "\n    }\n")
    ):
        body = _body(source, f"static {table}: &[MenuRow] =", ";\n")
        # A row's closure can hold a `;`, so a table of rows ends at its own bracket instead.
        if "insert_rows!" not in body:
            body = _body(source, f"static {table}: &[MenuRow] =", "\n];")
        rows = re.findall(r'"([\w.]+)"', body) if "insert_rows!" in body else ROW_ID.findall(body)
        y = out[parent] + SUBMENU_INSET
        steps = [ROW + (SEPARATOR if row in after else 0) for row in rows]
        y -= max(0, y + sum(steps[:-1]) - LOWEST_ROW)
        for row, step in zip(rows, steps):
            out.setdefault(row, y)
            y += step
    return out
