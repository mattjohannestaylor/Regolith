#!/usr/bin/env python3
"""Check the workspace manifests against docs/code_documentation/crate-graph.toml.

Checks (exit 1 on any failure):
  1. Package names follow D29: regolith-markdown-<dir> (a leading md- is dropped).
  2. Workspace dependency edges equal docs/code_documentation/crate-graph.toml exactly.
  3. The license field of each crate matches the graph file.
  4. Every regolith-markdown crate in the workspace is listed in the graph.

Withdrawn in D102: the no-GUI rule for core crates (INV-ARCH-1) and the permissive/GPL layering (D9). GPUI is a
dependency wherever it is needed, and the whole workspace is AGPL-3.0-or-later (D102, D369).
"""
import json, subprocess, sys, tomllib, pathlib

root = pathlib.Path(__file__).resolve().parent.parent
graph = tomllib.loads((root / "docs/code_documentation/crate-graph.toml").read_text())["crate"]


def pkg_name(d):
    return "regolith-markdown-" + (d[3:] if d.startswith("md-") else d)


run = subprocess.run(["cargo", "metadata", "--format-version", "1"], cwd=root, capture_output=True, text=True)
if run.returncode != 0:
    print("ARCHITECTURE CHECK FAILED: cargo could not resolve the workspace (a cycle, a missing crate or a bad manifest):")
    print(run.stderr.strip())
    sys.exit(1)
meta = json.loads(run.stdout)
by_name = {p["name"]: p for p in meta["packages"]}
errors = []

for d, spec in graph.items():
    name = pkg_name(d)
    p = by_name.get(name)
    if p is None:
        errors.append(f"{d}: package {name} not found (check D29 naming)")
        continue
    if p["license"] != spec["license"]:
        errors.append(f"{d}: license {p['license']!r} != graph file {spec['license']!r}")
    actual = sorted(x["name"] for x in p["dependencies"]
                    if x["name"].startswith("regolith-markdown-") and x["kind"] is None)
    wanted = sorted(pkg_name(x) for x in spec["depends_on"])
    if actual != wanted:
        errors.append(f"{d}: workspace deps {actual} != allowed {wanted}")

extra = sorted(p["name"] for p in meta["packages"]
               if p["name"].startswith("regolith-markdown-") and p["name"] not in {pkg_name(d) for d in graph})
if extra:
    errors.append(f"crates not in crate-graph.toml: {extra}")

if errors:
    print("ARCHITECTURE CHECK FAILED")
    for e in errors:
        print(" -", e)
    sys.exit(1)
print(f"architecture check ok: {len(graph)} crates, edges, names and licences verified")
