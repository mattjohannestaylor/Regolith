#!/usr/bin/env python3
"""Regenerate crates/*/tests/acceptance_pending.rs (task G0-6).

For every REQ ID in the specification that has NO real test (a `req_<area>_<n>_...` function in some
crates/*/tests/acceptance.rs), write a stub that fails on purpose with the requirement text and the
section's acceptance paragraph. It overwrites every acceptance_pending.rs and deletes the ones that end
up empty. Real tests are never touched. Run it after writing real tests for a requirement, then run
`python3 scripts/check_traceability.py --write`. Edit AREA/OVER below to change which crate owns a
requirement, and EXTRA for pending tests of sub-aspects of requirements that are otherwise covered.
"""
import subprocess
import re, pathlib, collections
root = pathlib.Path(__file__).resolve().parent.parent
SPEC = next((p for p in (root/"ARCHITECTURE_AND_DESIGN.md", root.parent/"ARCHITECTURE_AND_DESIGN.md") if p.exists()), root/"ARCHITECTURE_AND_DESIGN.md")
spec = SPEC.read_text().split("\n")

# ---- requirement definitions and their acceptance paragraphs ----
idpat = re.compile(r'\bREQ-[A-Z]+-\d+')
all_ids = sorted(set(idpat.findall("\n".join(spec))), key=lambda i:(i.split('-')[1], int(i.split('-')[2])))
defs = {}
for n, l in enumerate(spec):
    m = re.match(r'^\| (REQ-[A-Z]+-\d+)(?: `\[[A-Z]\]`)? \| (.*) \|\s*$', l)
    if m and m.group(1) not in defs: defs[m.group(1)] = (n, m.group(2).strip())
    m = re.match(r'^\*\*(REQ-[A-Z]+-\d+)(?: `\[[A-Z]\]`)?\.\*\* (.*)$', l)
    if m and m.group(1) not in defs: defs[m.group(1)] = (n, m.group(2).strip())
missing = [i for i in all_ids if i not in defs]
assert not missing, missing
def acceptance_after(n):
    for k in range(n+1, min(n+60, len(spec))):
        if spec[k].startswith("**Acceptance"): return spec[k].replace("**Acceptance.**","").strip()
        if spec[k].startswith("## ") or spec[k].startswith("### "): break
    return ""

# ---- which crate owns each requirement ----
AREA = {'BLK':'blocks','QRY':'blocks','BUF':'text-buffer','CMD':'md-transforms','DAILY':'vault-core','DGM':'render-diagrams','DRAW':'media',
 'ED':'editor-core','FOLD':'vault-core','GIT':'vcs','GRPH':'graph','IMG':'media','LNK':'vault-core','OCR':'extract',
 'PDF':'pdf-core','PERF':'app-ui','SET':'app-model','SRCH':'index','TASK':'tasks','TBL':'md-transforms','TOC':'md-syntax',
 'TPL':'vault-core','VIS':'app-ui','VLT':'vault-core','WIN':'workspace','XLS':'md-transforms'}
OVER = {'REQ-CMD-1':'app-model','REQ-CMD-2':'app-ui','REQ-CMD-6':'app-ui','REQ-CMD-5':'app-model','REQ-DAILY-3':'workspace',
 'REQ-ED-4':'editor-ui','REQ-ED-7':'editor-ui','REQ-ED-8':'editor-ui','REQ-ED-9':'editor-ui','REQ-ED-10':'editor-ui',
 'REQ-FOLD-2':'app-ui','REQ-GIT-11':'app-ui','REQ-GRPH-5':'app-ui','REQ-GRPH-6':'app-ui','REQ-GRPH-8':'app-ui',
 'REQ-LNK-2':'index','REQ-LNK-3':'index','REQ-LNK-4':'md-transforms','REQ-LNK-5':'md-syntax','REQ-LNK-6':'md-syntax','REQ-LNK-7':'index',
 'REQ-TBL-1':'md-syntax','REQ-TOC-2':'editor-core','REQ-TPL-1':'workspace','REQ-TPL-3':'workspace',
 'REQ-VLT-10':'index','REQ-WIN-11':'app-ui'}
def crate_of(i): return OVER.get(i, AREA[i.split('-')[1]])

# ---- requirements that already have real tests (by test-name convention) ----
real = collections.defaultdict(list)
fnpat = re.compile(r'^fn (req_([a-z]+)_(\d+)[a-z]?_\w+)\s*\(', re.M)
for f in sorted((root/"crates").glob("*/tests/acceptance.rs")):
    for m in fnpat.finditer(f.read_text()):
        real["REQ-%s-%s" % (m.group(2).upper(), m.group(3))].append((f.parent.parent.name, m.group(1)))
print("requirements with real tests:", len(real), "of", len(all_ids))

# ---- extra pending tests for aspects of covered requirements that need machinery not yet specified ----
EXTRA = [
 ("vault-core","req_vlt_4_a_burst_of_ten_thousand_changes_ends_with_a_consistent_state","REQ-VLT-4",
  "AC-VLT-3: a 10,000-file change burst (a git checkout) does not freeze the UI, overflow is handled with a reconcile scan (VaultEvent::NeedsReconcile), and the vault ends with a consistent listing."),
 ("workspace","req_win_10_memory_with_one_two_and_five_windows_stays_within_budget","REQ-WIN-10",
  "AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within the budget in 7.5, and closing the last window returns the session's memory. A benchmark with a regression threshold (resident memory), not a unit test; the live-object counts are tested in req_win_10_five_windows_share_one_watcher_and_one_index_and_the_last_close_releases_both."),
 ("media","req_img_1_exif_orientation_is_applied_and_location_is_stripped_from_jpeg","REQ-IMG-1",
  "Step 2 of the pipeline: EXIF orientation fixtures (all eight orientations) come out with the pixels turned and the orientation tag gone; location (GPS) metadata is removed by default. Needs a JPEG decoder and fixtures the testkit cannot generate yet (F5 JPEG)."),
 ("media","req_img_1_photographs_become_lossy_webp_or_jpeg_within_the_size_tolerance","REQ-IMG-1",
  "Step 4 of the pipeline: a photographic fixture is encoded lossy at the configured quality and its output stays within a size tolerance; a flat fixture stays lossless. Needs the lossy encoders."),
 ("media","req_img_2_a_batch_run_equals_its_dry_run_and_links_follow_extension_changes","REQ-IMG-2",
  "Batch tools: the dry-run list equals what the batch does; a snapshot is taken first (workspace, REQ-WIN-8); links are updated when extensions or names change (vault-core rename). Needs the codecs and the session-level operation."),
 ("media","req_img_4_annotation_tools_and_free_rotation_match_golden_images","REQ-IMG-4",
  "Image editor: free rotation, arrow, line, rectangle, ellipse, text, pen, highlighter, blur or pixelate and numbered markers match golden images; replace takes a snapshot. The exact pixel operations (crop, quarter turns, flips, resize) are tested in acceptance.rs."),
 ("media","req_draw_1_svg_renders_match_golden_images","REQ-DRAW-1",
  "SVG renders through resvg to golden images. Needs the renderer; detection of SVG and draw.io SVG is tested in acceptance.rs."),
 ("extract","req_ocr_2_fixture_images_meet_the_recall_threshold_for_supported_languages","REQ-OCR-2",
  "Fixture images and PDFs with known text meet a word-recall threshold (word_recall in the contract) for every supported Latin-script language, with accented French and German fixtures (the open question of REQ-OCR-2). Needs a real engine."),
 ("extract","req_ocr_3_cpu_stays_within_budget_while_the_ui_stays_responsive","REQ-OCR-3",
  "Low CPU priority and configurable concurrency: while a queue of OCR jobs runs, CPU stays within the budget of 7.5 and the UI thread stays responsive. A benchmark, not a unit test."),
 ("graph","req_grph_3_layout_cost_per_step_grows_like_n_log_n_not_n_squared","REQ-GRPH-3",
  "Repulsion uses a spatial approximation: the time of a step at 1,000, 10,000 and 50,000 nodes grows far slower than quadratically, and a settled graph uses no CPU. A benchmark with a regression threshold (7.5)."),
 ("graph","req_grph_7_a_vault_of_ten_thousand_notes_shows_its_first_frame_within_budget","REQ-GRPH-7",
  "For 10,000 notes and 50,000 links the first frame appears from a cached layout within the budget in 7.5, then refines in the background. Above a configurable node count the default view hides ghost and attachment nodes and says so. A benchmark plus a UI check."),
 ("pdf-core","req_pdf_8_a_thousand_page_pdf_opens_and_scrolls_within_budget","REQ-PDF-8",
  "A 1,000-page PDF opens and scrolls within the budget in 7.5 with memory bounded by the page cache. Needs a backend and a window; the cache and the virtualization arithmetic are tested in acceptance.rs."),
 ("pdf-core","req_pdf_1_render_matches_the_reference_renderer_over_the_corpus","REQ-PDF-1",
  "Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; password prompt and clear failure reasons in the viewer. Needs a backend; reasons are unit-tested in the contract."),
 ("app-model","req_set_4_dates_and_numbers_follow_the_locale","REQ-SET-4",
  "Dates and numbers are formatted by locale (CLDR data), plural rules are applied, and a pseudo-locale scan of the interface sources finds no hard-coded string. The RTL snapshot test lives in app-ui. Needs the formatting library and the toolkit."),
 ("vcs","req_git_9_credentials_are_never_stored_or_prompted_for_by_regolith","REQ-GIT-9",
  "Authentication is git's: credential helpers, the SSH agent and askpass. Regolith stores no credentials and never asks for them itself; a missing credential surfaces as git's own error in the log panel (REQ-GIT-9)."),
 ("md-transforms","req_tbl_3_typing_a_header_cell_grows_the_delimiter_and_body_rows","REQ-TBL-3",
  "Typing a new header cell grows the delimiter row and all body rows in place. Backspace on a fresh empty row removes it. Needs the smart-typing input API of 5.9, not in the md-transforms contract yet."),
 ("md-transforms","req_tbl_2_enter_moves_down_and_shift_enter_scaffolds_the_delimiter_row","REQ-TBL-2",
  "Enter moves down a row; Shift-Enter on a typed header row scaffolds the delimiter and a body row. Needs the smart-typing input API of 5.9."),
 ("md-transforms","req_xls_3_the_plain_paste_shortcut_always_bypasses_conversion","REQ-XLS-3",
  "The plain-paste shortcut always bypasses conversion. The check is on the paste path in the editor, where convert_paste must not be called."),
 ("editor-core","req_ed_14_a_5_mb_note_opens_and_edits_within_budget","REQ-ED-14",
  "Notes up to 5 MB or 100k lines open and edit within budget via virtualization and incremental updates (budgets in 7.5, fixture F3). A benchmark with a regression threshold, not a unit test."),
]

crates_needing = collections.defaultdict(list)   # crate -> list of (name, req, text, acceptance)
for i in all_ids:
    if i in real: continue
    n, text = defs[i]
    crates_needing[crate_of(i)].append(("req_%s_%s_pending" % (i.split('-')[1].lower(), i.split('-')[2]), i, text, acceptance_after(n)))
for crate, name, req, text in EXTRA:
    crates_needing[crate].append((name, req, text, ""))

def clean(s): return re.sub(r'\s+', ' ', s).strip()
HEAD = '''//! Acceptance tests that cannot be written for real yet (task G0-6).
//!
//! Each test names a requirement of `ARCHITECTURE_AND_DESIGN.md`, fails with `ACCEPTANCE PENDING`,
//! and carries the requirement text and the section's acceptance criteria, so the test that replaces
//! it can be written from the specification without searching. When the interface for a requirement
//! exists, move its test to `acceptance.rs`, write it against the contract, and delete the stub here.
//! `scripts/check_traceability.py` keeps `docs/contributor/traceability.md` in step.

use regolith_markdown_testkit::acceptance::pending;
'''
for crate in sorted(crates_needing):
    items = sorted(crates_needing[crate], key=lambda t:(t[1].split('-')[1], int(t[1].split('-')[2]), t[0]))
    out = [HEAD]
    for name, req, text, acc in items:
        body = clean(text)
        if acc: body += "  ACCEPTANCE: " + clean(acc)
        assert '"##' not in body
        out.append(f'''
#[test]
fn {name}() {{
    pending(
        "{req}",
        r##"{body}"##,
    );
}}
''')
    d = root/"crates"/crate/"tests"; d.mkdir(exist_ok=True)
    (d/"acceptance_pending.rs").write_text("".join(out))
    try:  # keep the generated file rustfmt-clean so CI's `cargo fmt --check` passes
        subprocess.run(["rustfmt", "--edition", "2024", str(d/"acceptance_pending.rs")], check=False, capture_output=True)
    except FileNotFoundError:
        pass
    cargo = root/"crates"/crate/"Cargo.toml"; c = cargo.read_text()
    if "[dev-dependencies]" not in c:
        cargo.write_text(c.rstrip("\n") + '\n\n[dev-dependencies]\nregolith-markdown-testkit = { path = "../testkit" }\n')
    print(f"{crate:16} {len(items):3} pending tests")
print("total pending:", sum(len(v) for v in crates_needing.values()))
# remove stub files that are now empty
for crate_dir in sorted((root/"crates").iterdir()):
    f = crate_dir/"tests"/"acceptance_pending.rs"
    if f.exists() and crate_dir.name not in crates_needing:
        f.unlink(); print(f"{crate_dir.name:16} no pending tests left: removed {f.relative_to(root)}")
