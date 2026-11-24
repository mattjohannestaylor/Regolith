#!/usr/bin/env python3
"""One-time conversion of retired `alias:Note` links to ordinary Markdown file links (D172).

The app no longer keeps a registry of other vaults. This tool is the explicit, reviewable migration
for notes that still use the old address. It NEVER runs automatically and NEVER writes to a note
that has no matching link: by default it only prints a plan; `--apply` writes the changed files and
keeps a `.bak` copy beside each one.

Usage:
    python3 scripts/migrate_cross_vault_links.py --vault /path/to/vault --alias work=/path/to/work
    python3 scripts/migrate_cross_vault_links.py --vault /path/to/vault --settings /path/to/settings.toml
    python3 scripts/migrate_cross_vault_links.py ... --apply

Only the exact byte ranges of the matched links are replaced. The rest of each note is copied
verbatim: the tool does not parse a note and serialize it back (project rule P2).
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import sys
import urllib.parse

# [[alias:Target#Heading|Display]] and [Display](alias:Target.md#Heading)
WIKI = re.compile(r"\[\[(?P<alias>[A-Za-z0-9_-]+):(?P<target>[^\]|]+?)(?:\|(?P<display>[^\]]+))?\]\]")
MARKDOWN = re.compile(r"\[(?P<display>[^\]]*)\]\((?P<alias>[A-Za-z0-9_-]+):(?P<target>[^)\s]+)\)")


def read_aliases(settings: pathlib.Path | None, specs: list[str]) -> dict[str, pathlib.Path]:
    """Read the retired `vaults.list` setting and `REGOLITH_VAULTS`, then explicit CLI specs."""
    out: dict[str, pathlib.Path] = {}
    if settings is not None and settings.is_file():
        text = settings.read_text(encoding="utf-8")
        found = re.search(r"^\s*vaults\.list\s*=\s*\[(.*?)\]", text, re.M | re.S)
        if found:
            for spec in re.findall(r'"([^"]+)"|\'([^\']+)\'', found.group(1)):
                add_spec(out, spec[0] or spec[1])
    env = os.environ.get("REGOLITH_VAULTS", "")
    for spec in env.split(","):
        if spec.strip():
            add_spec(out, spec)
    for spec in specs:
        add_spec(out, spec)
    return out


def add_spec(out: dict[str, pathlib.Path], spec: str) -> None:
    if "=" not in spec:
        return
    alias, root = (part.strip() for part in spec.split("=", 1))
    if alias and root:
        out[alias] = pathlib.Path(root).expanduser()


def find_target(root: pathlib.Path, target: str) -> tuple[pathlib.Path | None, str]:
    """Resolve a retired target inside its vault. Exact relative paths win; a unique basename is allowed."""
    if not target or ".." in pathlib.PurePosixPath(target).parts or target.startswith("/"):
        return None, "unsafe target"
    path = root / target
    if path.is_file() and path.suffix.lower() == ".md":
        return path, ""
    path_with_ext = path.with_suffix(".md") if path.suffix.lower() != ".md" else path
    if path_with_ext.is_file():
        return path_with_ext, ""
    base = path_with_ext.name.casefold()
    matches = sorted(
        p for p in root.rglob("*.md") if ".regolith" not in p.parts and p.name.casefold() == base
    )
    if len(matches) == 1:
        return matches[0], ""
    if len(matches) > 1:
        return None, "ambiguous basename"
    return None, "target not found"


def link_text(display: str, source: pathlib.Path, target: pathlib.Path, fragment: str) -> str:
    rel = os.path.relpath(target, start=source.parent).replace(os.sep, "/")
    quoted = urllib.parse.quote(rel, safe="/.-_~")
    if fragment:
        quoted += "#" + urllib.parse.quote(fragment, safe="-_.~")
    return f"[{display}]({quoted})"


def plan_file(path: pathlib.Path, aliases: dict[str, pathlib.Path]) -> tuple[str, list[dict]]:
    """Return the rewritten text (unchanged when there are no edits) and a list of planned changes."""
    original = path.read_text(encoding="utf-8")
    edits: list[tuple[int, int, str, dict]] = []
    for pattern in (WIKI, MARKDOWN):
        for m in pattern.finditer(original):
            alias = m.group("alias")
            if alias not in aliases:
                continue
            target_text = m.group("target").strip()
            target, _, fragment = target_text.partition("#")
            found, reason = find_target(aliases[alias], target)
            display = m.group("display") or pathlib.PurePosixPath(target).stem
            record = {
                "file": str(path),
                "alias": alias,
                "target": target_text,
                "reason": "" if found else reason,
            }
            if found is None:
                edits.append((m.start(), m.end(), m.group(0), record))
                continue
            record["replacement"] = link_text(display, path, found, fragment)
            edits.append((m.start(), m.end(), record["replacement"], record))
    if not edits:
        return original, []
    # Splice only the matched ranges; all other bytes stay exactly as they were.
    pieces: list[str] = []
    cursor = 0
    for start, end, replacement, _ in sorted(edits):
        pieces.append(original[cursor:start])
        pieces.append(replacement)
        cursor = end
    pieces.append(original[cursor:])
    return "".join(pieces), [record for _, _, _, record in sorted(edits)]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--vault", required=True, type=pathlib.Path, help="the vault whose notes to scan")
    parser.add_argument("--settings", type=pathlib.Path, help="settings.toml holding the retired vaults.list")
    parser.add_argument("--alias", action="append", default=[], metavar="NAME=PATH")
    parser.add_argument("--apply", action="store_true", help="write changed notes (default: dry run)")
    args = parser.parse_args(argv)
    if not args.vault.is_dir():
        parser.error(f"not a directory: {args.vault}")
    aliases = read_aliases(args.settings, args.alias)
    if not aliases:
        parser.error("no aliases; pass --alias NAME=PATH or --settings, or set REGOLITH_VAULTS")

    changed = 0
    unresolved = 0
    for note in sorted(args.vault.rglob("*.md")):
        if ".regolith" in note.parts or "trash" in note.parts:
            continue
        text, edits = plan_file(note, aliases)
        for record in edits:
            print(json.dumps(record, ensure_ascii=False))
            if not record.get("replacement"):
                unresolved += 1
        if not edits or all(not record.get("replacement") for record in edits):
            continue
        changed += 1
        if args.apply:
            backup = note.with_suffix(note.suffix + ".bak")
            if not backup.exists():
                backup.write_bytes(note.read_bytes())
            note.write_text(text, encoding="utf-8")
    print(
        json.dumps(
            {"mode": "apply" if args.apply else "dry-run", "changed_files": changed, "unresolved": unresolved},
            ensure_ascii=False,
        )
    )
    return 0 if unresolved == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
