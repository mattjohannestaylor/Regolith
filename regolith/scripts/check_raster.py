#!/usr/bin/env python3
"""AC-VIS-1: fail if a raster file exists under crates/ or assets/ outside the allowlist.

The rule is the one in `crates/app-ui/src/rasterpolicy.rs`. Run from anywhere:
    python3 scripts/check_raster.py
Exit status 0 when clean, 1 when a raster file is found.
"""
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXTENSIONS = {"png", "jpg", "jpeg", "webp", "gif", "bmp", "ico", "icns", "tiff"}
SKIP = {"target", ".git"}


def allowlist():
    path = os.path.join(ROOT, "scripts", "raster-allowlist.txt")
    out = []
    if os.path.exists(path):
        for line in open(path, encoding="utf-8"):
            line = line.split("#", 1)[0].strip()
            if line:
                out.append(line)
    return out


def allowed(rel, entries):
    if rel.startswith(".regolith/cache/") or "/.regolith/cache/" in rel:
        return True
    return any(rel == e or (e.endswith("/") and rel.startswith(e)) for e in entries)


def main():
    entries = allowlist()
    bad = []
    for top in ("crates", "assets"):
        base = os.path.join(ROOT, top)
        for dirpath, dirnames, filenames in os.walk(base):
            dirnames[:] = [d for d in dirnames if d not in SKIP]
            for name in filenames:
                ext = name.rsplit(".", 1)[-1].lower() if "." in name else ""
                if ext in EXTENSIONS:
                    rel = os.path.relpath(os.path.join(dirpath, name), ROOT).replace(os.sep, "/")
                    if not allowed(rel, entries):
                        bad.append(rel)
    if bad:
        print("RASTER CHECK FAILED: raster files outside the allowlist:")
        for rel in sorted(bad):
            print(" -", rel)
        return 1
    print("raster check ok: no raster file under crates/ or assets/ outside the allowlist")
    return 0


if __name__ == "__main__":
    sys.exit(main())
