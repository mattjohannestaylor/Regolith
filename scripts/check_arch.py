#!/usr/bin/env python3
"""Enforce ARCHITECTURE_AND_DESIGN.md 4.2 and 11.1 on the workspace manifests.

Checks (exit 1 on any failure):
  1. Package names follow D29: regolith-markdown-<dir> (a leading md- is dropped).
  2. Workspace dependency edges equal docs/contributor/crate-graph.toml exactly.
  3. INV-ARCH-1: core crates have no GUI or GPU crate anywhere in their dependency tree.
  4. D9 layering: a permissive crate never depends on a GPL crate.
  5. The license field of each crate matches the graph file.
"""
import json, subprocess, sys, tomllib, pathlib
root = pathlib.Path(__file__).resolve().parent.parent
graph = tomllib.loads((root / "docs/contributor/crate-graph.toml").read_text())["crate"]
UI_CRATES = {"editor-ui", "app-ui", "app"}
GUI_DENY = {"gpui", "gpui-pre", "gpui-component", "winit", "wgpu", "vello", "iced", "egui", "eframe",
            "slint", "druid", "xilem", "masonry", "tauri", "wry", "gtk4", "gtk", "qt_core", "cosmic-text-gui"}
def pkg_name(d): return "regolith-markdown-" + (d[3:] if d.startswith("md-") else d)

run = subprocess.run(["cargo", "metadata", "--format-version", "1"], cwd=root, capture_output=True, text=True)
if run.returncode != 0:
    print("ARCHITECTURE CHECK FAILED: cargo could not resolve the workspace (a cycle, a missing crate or a bad manifest):")
    print(run.stderr.strip()); sys.exit(1)
meta = json.loads(run.stdout)
pkgs = {p["id"]: p for p in meta["packages"]}
by_name = {p["name"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
errors = []

def transitive(pid, seen=None):
    seen = seen if seen is not None else set()
    for dep in nodes[pid]["deps"]:
        did = dep["pkg"]
        if did not in seen:
            seen.add(did); transitive(did, seen)
    return seen

for d, spec in graph.items():
    name = pkg_name(d)
    p = by_name.get(name)
    if p is None:
        errors.append(f"{d}: package {name} not found (check D29 naming)"); continue
    if p["license"] != spec["license"]:
        errors.append(f"{d}: license {p['license']!r} != graph file {spec['license']!r}")
    actual = sorted(x["name"] for x in p["dependencies"] if x["name"].startswith("regolith-markdown-") and x["kind"] is None)
    wanted = sorted(pkg_name(x) for x in spec["depends_on"])
    if actual != wanted:
        errors.append(f"{d}: workspace deps {actual} != allowed {wanted}")
    if d not in UI_CRATES:
        bad = sorted({pkgs[t]["name"] for t in transitive(p["id"]) if pkgs[t]["name"] in GUI_DENY})
        if bad: errors.append(f"{d}: INV-ARCH-1 violated, GUI/GPU crates in tree: {bad}")
        gui_edges = sorted(x for x in spec["depends_on"] if x in UI_CRATES)
        if gui_edges: errors.append(f"{d}: core crate depends on UI crate(s) {gui_edges}")
    if spec["license"] == "MIT OR Apache-2.0":
        gpl = sorted(x for x in spec["depends_on"] if graph[x]["license"].startswith("GPL"))
        if gpl: errors.append(f"{d}: permissive crate depends on GPL crate(s) {gpl} (D9, 11.1)")

extra = sorted(p["name"] for p in meta["packages"] if p["name"].startswith("regolith-markdown-")
               and p["name"] not in {pkg_name(d) for d in graph})
if extra: errors.append(f"crates not in crate-graph.toml: {extra}")

if errors:
    print("ARCHITECTURE CHECK FAILED"); [print(" -", e) for e in errors]; sys.exit(1)
print(f"architecture check ok: {len(graph)} crates, edges, names, licenses and INV-ARCH-1 verified")
