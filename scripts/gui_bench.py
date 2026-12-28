#!/usr/bin/env python3
"""Benchmark the real window: a few edits, clicks and one load of each file type (D248).

The unit benchmarks in `crates/*/tests/` time pure code. This one drives the shipped window the
same way the real-window suite does: `scripts/x11_capture.py` starts headless sway with Xwayland,
`xdotool` types and clicks, and the numbers are the application's own `perf` records
(`crates/app-ui/src/perf.rs`): frame build time against the 16 ms budget, one `[shape]` per edit,
and the `action ... in X ms` line every command leaves. Nothing is sampled from outside the
process, so a number here is what the app itself reported.

What it checks:
  * every file type loaded (the app logged `action open <path>`);
  * one shape per edit, not one per line or one per block (the regression that rebuilt the tree
    for every keystroke);
  * the edit median against the keystroke budget (16 ms release; a debug build is allowed the
    20x factor the other benchmarks use);
  * the same typing in a 2,000-note vault costs no more than twice the one-note vault, which is
    what a vault tree rebuilt on every keystroke would break;
  * the frame summaries do not report a run of slow frames.

Run it with:
    REGOLITH_BENCH=1 cargo test -p regolith-markdown-app-ui --features x11-capture \
        --test gui_bench -- --nocapture
or directly:
    python3 scripts/gui_bench.py --out Logs/bench --app target/debug/regolith

It is a benchmark, not a gate: one to two minutes, never part of `cargo xtask verify`.
`REGOLITH_PDFIUM` (or `--pdfium`) adds the PDF load; without it that row says NOT RUN.
"""

import argparse
import json
import os
import pathlib
import re
import shutil
import statistics
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import x11_capture as x11  # noqa: E402

ROOT = x11.ROOT
TMP_ROOT = x11.TMP_ROOT
TEST_VAULT = ROOT / "test_vaults" / "test_vault_primary"
TWO_THOUSAND = 2000

# 42 characters at xdotool's 60 ms delay: long enough for a median, short enough for a smoke run.
TYPED = "benchmark typing should not rebuild the whole tree"

NOTE_ACTIONS = [
    "click:@editor.body=focus-editor",
    f"type:{TYPED}=typed",
    "wait:1=typed-settled",
    "click:@tb.bold=bold",
    "wait:1=bold-settled",
    "click:@header.save=save",
    "wait:1=saved",
    # The window writes a pacing summary every ten seconds; wait for it so the frame numbers are
    # in the log when the app stops.
    "wait:10=frame-summary",
]

# `marker` is the line that proves the file type loaded. Notes and images go through
# `open_note`, which drops an `action open` timer; a PDF restored into its tab calls `open_pdf`
# directly and logs `pdf <name>: open` instead.
CONFIGS: list[dict] = [
    {"scenario": "bench-note", "vault": "test", "tab": "blocks/Rich blocks.md",
     "marker": "action open blocks/Rich blocks.md", "actions": NOTE_ACTIONS},
    {"scenario": "bench-vault-1", "vault": "one", "tab": "Note.md",
     "marker": "action open Note.md", "actions": NOTE_ACTIONS},
    {"scenario": "bench-vault-2k", "vault": "many", "tab": "Note.md",
     "marker": "action open Note.md", "actions": NOTE_ACTIONS},
    {"scenario": "bench-diagram", "vault": "test", "tab": "blocks/Diagrams.md",
     "marker": "action open blocks/Diagrams.md",
     "actions": ["waitlog:action open blocks/Diagrams.md|30=opened",
                 "wait:2=drawn", "wait:10=frame-summary"]},
    {"scenario": "bench-query", "vault": "test", "tab": "blocks/Queries.md",
     "marker": "action open blocks/Queries.md",
     "actions": ["waitlog:action open blocks/Queries.md|30=opened",
                 "wait:2=queried", "wait:10=frame-summary"]},
    {"scenario": "bench-pdf", "vault": "test", "tab": "attachments/pages.pdf",
     "marker": "pdf pages.pdf: open",
     "actions": ["waitlog:pdf pages.pdf: open|60=opened",
                 "click:@pdf.zoom.in=zoom-in",
                 "waitlog:zoom in to|20=zoomed",
                 "click:@pdf.page.next=next-page",
                 "waitlog:next page 2|20=page-two",
                 "wait:10=frame-summary"]},
    # An image restored into its tab opens the attachment viewer, not `open_note`.
    {"scenario": "bench-image", "vault": "test", "tab": "attachments/swatch.png",
     "marker": "attachment opened attachments/swatch.png",
     "actions": ["waitlog:attachment opened attachments/swatch.png|30=opened",
                 "click:@img.open.2=edit",
                 "waitlog:editor opened attachments/swatch.png|30=editor-open",
                 "wait:10=frame-summary"]},
]

ACTION = re.compile(r"perf\s+action (.+?) in ([\d.]+) ms")
SHAPE = re.compile(r"\[shape\] (\d+) lines at \d+ px in ([\d.]+) ms")
# `window 83 frames in 10.0 s: 81 drawn in 9.67 active s (8.4 fps), build avg 0.3 ms, max 0.5 ms,
#  gap max 300.7 ms, input max 16 ms, slow 0, budget 16 ms, rss 260 MB`
SUMMARY = re.compile(
    r"perf\s+window (\d+) frames in ([\d.]+) s: .*?build avg ([\d.]+) ms, max ([\d.]+) ms,"
    r".*?slow (\d+), budget ([\d.]+) ms(?:, rss (\d+) MB)?"
)


def note_text(lines: int) -> str:
    """A plain note of exactly `lines` lines: the same text in both vaults, so a difference in the
    keystroke cost can only come from the number of files beside it."""
    body = [f"Line {i}: a few ordinary words for the shaper to lay out." for i in range(lines)]
    return "# Benchmark note\n\n" + "\n".join(body) + "\n"


def build_vaults(base: pathlib.Path) -> dict[str, pathlib.Path]:
    """The one-note and two-thousand-note vaults, rebuilt so an earlier run cannot seed this one."""
    one = base / "vault-1"
    many = base / "vault-2k"
    for path in (one, many):
        shutil.rmtree(path, ignore_errors=True)
        path.mkdir(parents=True)
    text = note_text(60)
    (one / "Note.md").write_text(text, encoding="utf-8")
    (many / "Note.md").write_text(text, encoding="utf-8")
    notes = many / "notes"
    notes.mkdir()
    for i in range(TWO_THOUSAND):
        (notes / f"n{i:04}.md").write_text(
            f"# Note {i}\n\nOne line of body text for note {i}.\n", encoding="utf-8"
        )
    return {"test": TEST_VAULT, "one": one, "many": many}


def read_log(out: pathlib.Path) -> str:
    """The app's log and stdout for one run. `[shape]` debug lines go to stdout, everything the
    window records goes through the app log."""
    parts = [
        path.read_text(encoding="utf-8", errors="replace")
        for path in sorted((out / "app-log").glob("*.log"))
    ]
    stdout = out / "app.log"
    if stdout.is_file():
        parts.append(stdout.read_text(encoding="utf-8", errors="replace"))
    return "\n".join(parts)


def parse_log(text: str) -> dict:
    """Every number one run produced, from the app's own lines. Pure, so the test can feed it text."""
    actions = [(name.strip(), float(ms)) for name, ms in ACTION.findall(text)]
    opens = [float(ms) for name, ms in actions if name.startswith("open ")]
    edits = [ms for name, ms in actions if name == "edit"]
    shapes = [float(ms) for _, ms in SHAPE.findall(text)]
    summaries = [
        {"frames": int(frames), "seconds": float(seconds), "build_avg": float(avg),
         "build_max": float(build_max), "slow": int(slow), "budget": float(budget),
         "rss": int(rss) if rss else None}
        for frames, seconds, avg, build_max, slow, budget, rss in SUMMARY.findall(text)
    ]
    return {"actions": actions, "opens": opens, "edits": edits, "shapes": shapes,
            "summaries": summaries}


def row_for(scenario: str, tab: str, marker: str, text: str, parsed: dict) -> dict:
    """One report row: medians, the shape count and the frame summary, or None where the run did
    not produce them."""
    edits = parsed["edits"]
    return {
        "scenario": scenario,
        "tab": tab,
        "loaded": marker in text,
        "open_ms": round(parsed["opens"][-1], 1) if parsed["opens"] else None,
        "edits": len(edits),
        "edit_median": round(statistics.median(edits), 2) if edits else None,
        "edit_max": round(max(edits), 2) if edits else None,
        "shapes": len(parsed["shapes"]),
        "shape_median": round(statistics.median(parsed["shapes"]), 2) if parsed["shapes"] else None,
        "frames": sum(s["frames"] for s in parsed["summaries"]) or None,
        "build_avg": (round(statistics.mean([s["build_avg"] for s in parsed["summaries"]]), 2)
                      if parsed["summaries"] else None),
        "build_max": (round(max(s["build_max"] for s in parsed["summaries"]), 2)
                      if parsed["summaries"] else None),
        "slow": sum(s["slow"] for s in parsed["summaries"]) if parsed["summaries"] else None,
        "rss": max((s["rss"] or 0 for s in parsed["summaries"]), default=0) or None,
    }


def problems(rows: list[dict], budget_ms: float) -> list[str]:
    """Everything the run proved wrong, named with the number that missed. Pure."""
    found: list[str] = []
    by_name = {row["scenario"]: row for row in rows}
    for row in rows:
        name = row["scenario"]
        if row.get("skipped"):
            continue
        if not row["loaded"]:
            found.append(f"{name}: the app never logged that it loaded {row['tab']}")
        if row["slow"] is not None and row["slow"] > 5:
            found.append(f"{name}: {row['slow']} slow frames (the 16 ms budget missed)")
        if row["edits"]:
            # One shape per edit, plus the startup shape and the occasional width probe. The
            # regression this guards against shaped 4-8 times per edit (D-record of the editor
            # profile), which is far outside this allowance.
            if row["shapes"] < row["edits"] * 0.5:
                found.append(
                    f"{name}: only {row['shapes']} shape records for {row['edits']} edits; "
                    "REGOLITH_SHAPE_DEBUG did not reach the app"
                )
            if row["shapes"] > row["edits"] * 1.5 + 2:
                found.append(
                    f"{name}: {row['shapes']} shapes for {row['edits']} edits; expected one per edit"
                )
            if row["edit_median"] > budget_ms:
                found.append(
                    f"{name}: edit median {row['edit_median']} ms is over the {budget_ms:.0f} ms budget"
                )
            # The shape is the layout work the keystroke causes; `render` returns before it, so the
            # frame summary does not charge it to the frame.
            if row["shape_median"] is not None and row["shape_median"] > budget_ms:
                found.append(
                    f"{name}: shape median {row['shape_median']} ms is over the "
                    f"{budget_ms:.0f} ms budget"
                )
        if row["frames"] is None:
            found.append(f"{name}: no ten-second frame summary, so its frame cost is unknown")
    small = by_name.get("bench-vault-1", {})
    large = by_name.get("bench-vault-2k", {})
    if small.get("shape_median") and large.get("shape_median"):
        limit = 2 * small["shape_median"] + 2.0
        if large["shape_median"] > limit:
            found.append(
                "bench-vault-2k: typing in a 2,000-note vault shapes in "
                f"{large['shape_median']} ms against {small['shape_median']} ms in a "
                f"one-note vault (limit {limit:.1f} ms); the vault tree is being rebuilt per keystroke"
            )
    return found


def report(rows: list[dict], failures: list[str], budget_ms: float, dev: bool) -> str:
    """The human table. Widths are fixed so two runs can be compared side by side."""
    head = (f"{'scenario':<16} {'open ms':>8} {'edits':>6} {'edit med':>9} {'edit max':>9} "
            f"{'shapes':>7} {'shape med':>10} {'build avg':>10} {'build max':>10} "
            f"{'slow':>5} {'rss MB':>7}")
    lines = [head, "-" * len(head)]
    for row in rows:
        if row.get("skipped"):
            lines.append(f"{row['scenario']:<16} NOT RUN: {row['skipped']}")
            continue
        cell = lambda key, width: (f"{row[key]:>{width}}" if row[key] is not None else f"{'-':>{width}}")
        lines.append(
            f"{row['scenario']:<16} {cell('open_ms', 8)} {cell('edits', 6)} "
            f"{cell('edit_median', 9)} {cell('edit_max', 9)} {cell('shapes', 7)} "
            f"{cell('shape_median', 10)} {cell('build_avg', 10)} {cell('build_max', 10)} "
            f"{cell('slow', 5)} {cell('rss', 7)}"
        )
    lines.append("")
    if dev:
        lines.append("dev build: the keystroke budget is scaled by 20 (the factor the other "
                     "benchmarks use); the real budget is 16 ms in release.")
    lines.append(f"keystroke budget used: {budget_ms:.0f} ms")
    if failures:
        lines.append("FAIL")
        lines.extend(f"  - {failure}" for failure in failures)
    else:
        lines.append("PASS: every file type loaded, one shape per edit, and the edits and frames "
                     "inside the budget.")
    return "\n".join(lines)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", required=True, help="folder for the logs, bench.json and bench.md")
    parser.add_argument("--app", default=str(ROOT / "target/debug/regolith"),
                        help="window-enabled app binary")
    parser.add_argument("--vault", default=str(TEST_VAULT), help="the suite's vault for the file types")
    parser.add_argument("--pdfium", default=os.environ.get("REGOLITH_PDFIUM"),
                        help="libpdfium.so; without it the PDF row is NOT RUN")
    parser.add_argument("--budget-ms", type=float, default=None,
                        help="keystroke budget; default 16 ms for a release build and 320 ms "
                             "(20x) for a debug one")
    parser.add_argument("--only", default=None,
                        help="comma-separated scenario names, for one row while iterating")
    args = parser.parse_args(argv)

    app = pathlib.Path(args.app).resolve()
    if not app.is_file():
        print(f"gui_bench: no app binary at {app}; build it with "
              "cargo build --bin regolith", file=sys.stderr)
        return 2
    if not pathlib.Path(args.vault).is_dir():
        print(f"gui_bench: no vault at {args.vault}", file=sys.stderr)
        return 2

    out_root = pathlib.Path(args.out).resolve()
    out_root.mkdir(parents=True, exist_ok=True)
    dev = "/release/" not in app.as_posix()
    budget = args.budget_ms if args.budget_ms is not None else (320.0 if dev else 16.0)
    # The engine prints one `[shape]` line per shaping pass only with this set; it reaches the app
    # through sway's environment, which HeadlessSway copies when it starts.
    os.environ["REGOLITH_SHAPE_DEBUG"] = "1"
    vaults = build_vaults(TMP_ROOT / "gui-bench-vaults")

    wanted = set(args.only.split(",")) if args.only else None
    for config in CONFIGS:
        x11.SCENARIOS[config["scenario"]] = config["actions"]

    rows: list[dict] = []
    started = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    try:
        for config in CONFIGS:
            scenario = config["scenario"]
            if wanted and scenario not in wanted:
                continue
            extra = {"tab": config["tab"]}
            if scenario == "bench-pdf" and not args.pdfium:
                rows.append({"scenario": scenario, "tab": config["tab"], "skipped":
                             "set REGOLITH_PDFIUM (or --pdfium) to open the sample PDF"})
                continue
            one = argparse.Namespace(
                out=str(out_root / scenario), vault=str(vaults[config["vault"]]),
                app=str(app), scenario=scenario, settle=0.5, pace=0.5,
                pdfium=args.pdfium, portal=False, dest=None, **extra,
            )
            print(f"=== {scenario} ({config['tab']}) ===", flush=True)
            x11.run_capture(one)
            text = read_log(pathlib.Path(one.out))
            rows.append(row_for(scenario, config["tab"], config["marker"], text,
                                parse_log(text)))
    except (RuntimeError, ValueError) as error:
        print(f"gui_bench: {error}", file=sys.stderr)
        return 1

    failures = problems(rows, budget)
    text = report(rows, failures, budget, dev)
    print(text)
    payload = {
        "started": started,
        "app": str(app),
        "dev": dev,
        "budget_ms": budget,
        "pdfium": args.pdfium,
        "vault": str(args.vault),
        "rows": rows,
        "failures": failures,
    }
    (out_root / "bench.json").write_text(json.dumps(payload, indent=2), encoding="utf-8")
    (out_root / "bench.md").write_text(f"# GUI benchmark\n\n```\n{text}\n```\n", encoding="utf-8")
    print(f"report: {out_root / 'bench.md'}")
    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
