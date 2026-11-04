# Changelog

Notable changes to Regolith. The version is `[workspace.package] version` in `Cargo.toml`. Before 0.2.2 the
per-version record is `HANDOFF.md` and `DECISIONS.md`; this file starts there and links back to them.

## 0.2.20 - 2026-11-03

Steps B and C of the brief: the REQ-IMG work that can be written without a build, the batch test through the session,
and the SVG golden checks. Written, not compiled, not run (D54). The golden images are not generated; see
`crates/media/tests/golden/README.md`.

### Added

- `crates/media/Cargo.toml`: the `image` crate's `webp` feature. Lossless WebP only (D89): the crate's encoder has no
  lossy mode, and `image-webp` 0.2.4 (the version `Cargo.lock` already lists) has no lossy encoder either.
- `crates/media/src/batch.rs`: WebP is read (lossless or lossy, as the crate reads it) and written lossless, for
  `Convert(WebP)`. `Compress` re-encodes a WebP losslessly, as it does a PNG.
- `crates/media/src/edit.rs` (exported; D89):
  - `rotate_free(raster, degrees, background)`: nearest-neighbour rotation on a grown canvas; whole quarter turns call
    `rotate90`, so they are exact.
  - `Annotation` (line, rectangle, ellipse, pen, highlighter, blur, pixelate, numbered marker) and `draw` and
    `apply_annotations`.
  - `EditSession`: undo and redo, one step per change, a new change clears the redo steps. It has `apply`, `commit`,
    `annotate`, `rotate_free`, `flip` and `resize`.
  - Unit tests for each operation in the module.
- `crates/media/tests/acceptance.rs`:
  - `req_img_1_photographs_become_lossy_webp_or_jpeg_within_the_size_tolerance` (replaces the stub of that name).
  - `req_img_1_flat_images_stay_lossless_as_webp`: PNG to WebP to PNG, pixel-exact.
  - `req_img_4_a_quarter_turn_given_as_an_angle_is_the_exact_quarter_turn`.
  - `req_img_4_undo_and_redo_restore_each_step_and_a_new_change_clears_redo`.
  - `req_img_4_editor_annotations_are_pixel_stable` and `req_img_4_free_rotation_is_pixel_stable`: golden checks.
  - `req_draw_1_the_drawing_keeps_its_colours_at_two_sizes`: a real check, not a golden.
  - `req_draw_1_svg_golden_scene_is_pixel_stable`: a golden check.
- `crates/media/tests/golden/README.md`: how the goldens are made and checked by eye.
- `crates/workspace/tests/acceptance.rs`: `req_img_2_a_batch_run_equals_its_dry_run_and_links_follow_extension_changes`
  (the stub of that name in `media` is deleted). It builds a git vault with a PNG and a note that embeds it, plans the
  batch with `plan_batch`, runs `Session::image_batch`, and checks that the report equals the plan, the file is renamed,
  the embed link now reads `pic.webp`, and the snapshot holds the original PNG bytes.
- `DECISIONS.md` D89.
- `.gitignore`: `golden-failures/`, where the golden harness writes failure images.

### Changed

- Removed the stub `req_img_1_photographs_...` from `crates/media/tests/acceptance_pending.rs` (a real test of that name
  now exists) and the stub `req_img_2_a_batch_run_equals_...` from the same file.

### Coverage (honest)

- REQ-IMG-1 (lossy size tolerance): JPEG only. WebP output is lossless, so the spec's "lossy WebP or JPEG" is met
  with JPEG. The 75% size bound is `[A]`: it is a guess at what a noisy 160 by 120 photograph does at quality 90, and
  it has not been measured.
- REQ-IMG-2: the dry-run equality, the link update and the snapshot have a test each. The workspace test runs in a git
  repository; a vault without git skips the snapshot, as the code does.
- REQ-IMG-4: the operations exist and have unit tests. The annotation and rotation golden images do not exist yet, so
  the stub `req_img_4_annotation_tools_and_free_rotation_match_golden_images` stays pending until they are generated and
  committed. The stub is deleted then, not before.
- REQ-DRAW-1: the colour check is a real test. The SVG golden does not exist yet; the stub
  `req_draw_1_svg_renders_match_golden_images` stays pending for the same reason.
- Not done, REQ-IMG-4: the text annotation (needs an outline font; the bundled test fonts arrive with `editor-ui`),
  "replace takes a snapshot" and "save as new" (window work, step E).
- Not done, REQ-IMG-1: lossy WebP. It needs a libwebp binding, which is not approved (D89).

### Assumptions to check when it compiles

- `image::codecs::webp::WebPEncoder::new_lossless(&mut out).encode(&buf, w, h, ExtendedColorType::Rgba8)` takes the
  buffer by reference and `self` by value, as read in the published 0.25.10 source.
- `image::codecs::webp::WebPDecoder::new(Cursor)` and `DynamicImage::from_decoder` for WebP, as above.
- `normalize_jpeg(&bytes, 40)` in the lower-quality check returns `Result<Vec<u8>, MediaError>`.
- The golden tests use `Tolerance::SMALL`. If a golden is ever off by more than that on another machine, it is a real
  change to explain, not a tolerance to widen.
- The `draw` function name does not clash with anything the crate re-exports (checked by grep; none found).

### Verification

```
cargo xtask logged cargo test -p regolith-markdown-media --test acceptance req_img
cargo xtask logged cargo test -p regolith-markdown-media --lib edit
cargo xtask logged cargo test -p regolith-markdown-workspace --test acceptance req_img_2
python3 scripts/check_traceability.py
```

Expected before the goldens exist: the four `req_img_4_*` and `req_draw_1_svg_golden*` golden tests fail with
`golden ... is missing`; everything else passes. Then generate the goldens as `crates/media/tests/golden/README.md`
says, review them by eye, and rerun. `check_arch.py` should still pass: the only new edge is in `media`'s own
dependencies, which are unchanged apart from the feature.

## 0.2.19 - 2026-11-03

Step A of the 0.2.18 handover brief: the stale "Not implemented yet" doc comments are removed. Written, not compiled,
not run (D54). No behaviour change.

### Changed

- Removed 100 doc comments of the form `/// Not implemented yet: Gate 1 task B<n>.` (98) and one of the form
  `Not implemented yet: the editor tier follows the engine validation (D1, Gate 1 track A).`, plus the bare `///`
  line above each, in the thirteen `crates/*/src/contract.rs` files. Only comments were removed; no code changed.
- Before removing each comment, the function it sat on was checked to delegate to a real implementation. The
  check (a Python script that reads the source, not cargo) found every delegate defined, including the
  `pub(crate)` functions in `crates/editor-ui/src/a11y.rs`, `crate::editor::new_editor` and `open_editor` in
  `editor-core`, and `parse_task_line` used by `tasks_from_rows`. `sidecar_path` is a single `format!`.

### Coverage (honest)

- Traceability: `scripts/check_traceability.py` passes after `--write` (189 requirements, 185 executable, 4 pending).
  `docs/contributor/traceability.md` was regenerated. The spec must be at the repository root for that script; it is
  not in the archive (see below), so it was copied in for the run and removed afterwards.
- Not checked: that the crates compile without the removed lines. Removing doc comments cannot change what compiles,
  but this has not been run.
- Step A is complete. Steps B to I of the brief are not started in this release.

### Not done

- Steps B to I of the brief (REQ-IMG, REQ-DRAW-1, the graph work, the window and block items, editor, PDF and OCR,
  REQ-DGM-1 and the others, and the re-audit).
- `ARCHITECTURE_AND_DESIGN.md` is not in `Archive-0.2.18.zip`. The brief names it as the specification and AGENTS.md
  says to read it first. It was supplied separately as an upload. Please add it to the repository root, so that
  `check_traceability.py` runs without copying it in.

### Assumptions to check when it compiles

- None new. Doc comments are the only change, and they are not compiled into code.

### Verification

```
python3 scripts/check_traceability.py
cargo xtask logged cargo check --workspace --all-targets --locked
cargo xtask logged cargo test --workspace --no-fail-fast
cargo xtask logged cargo clippy --workspace --all-targets -- -D warnings
```

Expected: `check_traceability.py` prints `traceability ok` (189 requirements). `cargo check --locked` should accept
the version change in `Cargo.lock` without rewriting it; if cargo rewrites it, send the diff. The test results
should match 0.2.18, except that the 23 pending stubs still fail on purpose.

### For the owner (not blocked on)

- Run `cargo update -p resvg` if `--locked` complains (0.2.16 added resvg).
- Run `python3 scripts/check_arch.py`, `scripts/check-licenses.sh`, the benchmarks and the macOS and Windows tests.
- Gate 0 checklist items G0-2, G0-3, G0-7 to G0-10 (`docs/contributor/gate0-checklist.md`).
- Releases 0.2.9 to 0.2.18 have never been built. Compile errors from those releases will be fixed before new work,
  as the brief says.

## 0.2.18 - 2026-11-03

Image batch (REQ-IMG-2): the pure run, and the vault operation that uses it, with links following renames. Written,
not compiled, not run (D54).

### Added

- `crates/media/src/batch.rs` (exported):
  - `run_batch(plan, op, read)`: runs exactly the steps of a plan, in order, and returns what was produced and what
    failed. Because it runs only the plan's steps, its results are the plan's dry-run list.
  - Reads PNG and JPEG (JPEG with its EXIF orientation applied). Writes PNG (the crate's own encoder) and JPEG at
    quality 90 `[A]`. A JPEG compress re-encodes with `normalize_jpeg`, which removes the metadata. WebP, GIF and TIFF
    output return `Unsupported` for each step, with the reason in the report.
- `crates/workspace`:
  - `Session::image_batch(op) -> ImageBatchReport` (trait method and `ImageBatchReport` in `contract.rs`). It plans
    over every file in the vault, refuses if an affected document has unsaved changes, takes a snapshot first
    (`BeforeBulk("image batch")`), and for each step saves the new bytes (with the fingerprint, so a changed file is a
    conflict) and then moves it with `plan_rename`/`apply_rename`, which updates links. The index is updated once.
  - `workspace` depends on `media`. `docs/contributor/crate-graph.toml` lists the edge, and `Cargo.toml` adds the path.
- `crates/media/tests/acceptance.rs`: `req_img_2_a_batch_run_does_exactly_the_steps_of_its_dry_run`.

### Coverage (honest)

- REQ-IMG-2 "a batch run equals its dry run": covered by the media test.
- REQ-IMG-2 "links follow extension changes": the session method uses the workspace rename, which already rewrites
  links. Not tested end to end: no workspace test yet builds a vault with a linked image and runs the batch. The stub
  `req_img_2_a_batch_run_equals...` stays pending for that reason.
- "A snapshot is taken first": the code takes it; no test checks the snapshot exists.
- Not done: the batch in the window (no menu or command yet), progress for large vaults, and an undo.
- `check_arch.py` could not run here (it calls `cargo`). The new `workspace -> media` edge is recorded in
  `crate-graph.toml`, so the check should pass; run it on the owner's machine.

### Assumptions to check when it compiles

- `Vault::save(&path, &bytes, Some(&fingerprint))` returns `SaveOutcome`, as the window already uses it.
- `IndexChange::Upsert` and `Remove` take `String`, as the rename code uses them.
- The closure given to `run_batch` borrows `self.vault` immutably; it is dropped before the loop that writes.
- `plan_rename(...).and_then(|plan| apply_rename(&plan))` needs `&mut` on the vault only inside the closure.

### Verification

```
cargo test -p regolith-markdown-media --test acceptance req_img
cargo test -p regolith-markdown-workspace
python3 scripts/check_arch.py
```

## 0.2.17 - 2026-11-03

Photographs: the EXIF orientation is applied to the pixels, and the metadata (including location) is left out. JPEG
only. Written, not compiled, not run (D54).

### Added

- `crates/media/Cargo.toml`: `image = { version = "0.25", default-features = false, features = ["jpeg"] }` (D88).
- `crates/media/src/photo.rs`:
  - `jpeg_exif_orientation(jpeg)`: reads the orientation tag from the APP1 EXIF block, by hand, independent of the
    decoder. `None` when there is no block or tag.
  - `strip_metadata(jpeg)`: removes APP1 (EXIF and XMP) and APP13 (IPTC) segments and keeps the picture data.
  - `normalize_jpeg(jpeg, quality)`: decodes, applies the orientation with `DynamicImage::apply_orientation`, and
    encodes again. The encoder writes no EXIF, so the location goes with the old metadata.
- `crates/media/tests/acceptance.rs`: `req_img_1_exif_orientation_is_applied_and_location_is_stripped_from_jpeg`.
  It builds its own JPEGs, so no fixture files are needed: a gradient photo with an EXIF block for each of the eight
  orientations, with a GPS pointer. For each one it checks the output dimensions (swapped for 5 to 8), that no
  `Exif` or APP1 bytes remain, and that the tag is gone. For orientation 3 it checks that the top-left pixel moved to
  where the bottom-right was.

### Changed

- The stub `req_img_1_exif_orientation...` is removed from `acceptance_pending.rs`, since the real test has its name.
  The other REQ-IMG-1 stub (lossy size tolerance) stays.

### Not done

- REQ-IMG-1, lossy size tolerance: `normalize_jpeg` re-encodes at a quality the caller chooses. The rule that a
  photograph becomes WebP or JPEG within the size tolerance is not written.
- WebP is not enabled. Adding it needs the `webp` feature and its test.
- REQ-IMG-2 (batch run, dry run, link follow) and REQ-IMG-4 (annotation tools, free rotation): not started.
- Lossless pixel checks are approximate: the pixel test allows a tolerance of 40 for JPEG loss.

### Assumptions to check when it compiles

- `JpegDecoder::orientation` comes from the `ImageDecoder` trait; `DynamicImage::from_decoder` takes the decoder by value.
- `image::metadata::Orientation::NoTransforms` is the variant name (checked in the 0.25.10 source).
- `JpegEncoder::new_with_quality(&mut Vec<u8>, quality)` and `encode_image` (checked in the source).
- The EXIF test block writes the GPS pointer with the offset computed from the entry count.

### Verification

```
cargo test -p regolith-markdown-media --test acceptance req_img_1
cargo test -p regolith-markdown-media --test acceptance req_draw_1
```

## 0.2.16 - 2026-11-03

The dependency step. resvg is added and used; image and ocrs are chosen and recorded but not yet added. Written, not
compiled, not run (D54).

### Added

- `crates/media/Cargo.toml`: `[dependencies] resvg = "0.49"` (D88). Apache-2.0 OR MIT. Default features are used.
- `crates/media/src/svg.rs`: `rasterize_svg(svg, width, height) -> Result<Raster, MediaError>`. It parses with
  `usvg::Tree::from_data`, scales the drawing to the frame, renders with `resvg::render`, and converts the premultiplied
  output to straight alpha. Re-exported from the crate root.
- `crates/media/tests/acceptance.rs`: `req_draw_1_a_simple_svg_rasterises_to_the_requested_size_and_colour`. It checks
  size, colour and opacity of a red rectangle, that damaged input is an error, and that an empty frame is out of bounds.
  No golden image is needed.
- `DECISIONS.md`, D88: the versions chosen for the approved dependencies.

### Not done (the dependency step is partial)

- `image 0.25.10` (JPEG and WebP, REQ-IMG-1 and REQ-IMG-2): planned for `crates/media`. Not added: the code that uses
  it (EXIF, the lossy encode, the batch) is not written yet.
- `ocrs 0.13.1` (REQ-OCR-2): planned for `crates/extract`. Not added. It also needs model files, which the fixtures do
  not include, so the test needs model files on the owner's machine.
- `Cargo.lock` is not updated. The new crates appear in `Cargo.lock` only after `cargo update -p resvg` (or any build
  without `--locked`). A build with `--locked` fails until then.
- REQ-DRAW-1 is partial: the golden-image comparison (`req_draw_1_svg_renders_match_golden_images`) stays pending. It
  needs reference images, and the rasteriser's output has not been compared with any.

### Assumptions to check when it compiles

- `resvg::usvg::Tree::from_data`, `Tree::size`, `resvg::tiny_skia::Pixmap::new`, `Pixmap::as_mut` and
  `resvg::render` match the 0.49 source read from crates.io. `Pixmap::data` is used on the owned pixmap.
- `usvg::Error` implements `Display` (checked in the source).
- The raster policy (`scripts/check_raster.py`, REQ-VIS-7) allows raster output inside `crates/media`. Check it passes.

### Verification

```
cargo test -p regolith-markdown-media --test acceptance req_draw_1
cargo deny check licenses
```

## 0.2.15 - 2026-11-03

The rest of REQ-GRPH-2 (depth, direction, pin, the command) and cancellation of the layout (REQ-GRPH-3). Written, not
compiled, not run (D54).

### Added

- `crates/app-ui/src/graphview.rs`:
  - `LOCAL_GRAPH_COMMAND` (`graph.local`), `local_graph_command_spec()`: enabled while a note is open
    (`requires note.open`), default binding `Mod+Alt+G`.
  - `MAX_DEPTH` = 4 `[A]`.
  - `Scope::Local` gains `pinned`: when set, the centre stays where it is when another note opens.
  - Test `req_grph_2_the_local_graph_command_needs_an_open_note_and_has_a_binding`.
- `crates/app-ui/src/window.rs`:
  - A command registry owned by the window (`graph_registry`), with the local-graph command registered. Its handler
    counts dispatches, and the window reads the count straight after `dispatch`, so the work runs on the UI thread.
  - `ShowLocalGraph` action, bound to `ctrl-alt-g` and `cmd-alt-g`. It runs the command through the registry
    (`run_graph_command`): if no note is open the command is refused and logged.
  - Local controls in the graph header while the graph is local: Less and More for depth, a direction button that
    cycles Both, Outgoing, Incoming, and a Pin button.
  - `change_local` applies a change to the scope and lays out again.
  - Cancellation: every layout gets its own `CancelToken`. A new request cancels the previous one, and closing the
    graph (`close_graph`) cancels the running one. The layout checks the token between steps.
  - A "Laying out" status while a layout is running.
- `crates/app-ui/src/catalog.rs`: `graph.both`, `graph.depth`, `graph.incoming`, `graph.laying_out`, `graph.less`,
  `graph.more`, `graph.outgoing`, `graph.pin`, `graph.unpin`.

### Coverage (honest)

- REQ-GRPH-2: depth 1 to 4, direction, pin, the command with its binding, and the pane (the graph pane). Not yet:
  - The command palette is not in the window, so the command is reached through its key binding only.
  - The local graph replaces the note in the middle of the window. The spec asks for a pane that can sit next to the
    note. Splitting the pane is not built.
  - The local view shows notes only, as the default view does.
- REQ-GRPH-3: the layout is off the UI thread, starts from the previous positions, and can be cancelled. The cancel
  is checked between layout steps, so a single step still runs to its end.
- REQ-GRPH-4: unchanged from 0.2.14.

### Assumptions to check when it compiles

- `Surface` is exported from `regolith_markdown_app_model` at the root, next to `Registry` and `new_registry`.
- `Registry::register` returns a `Result`; the window ignores the error on purpose and says so in a comment.
- The closures passed to `change_local` are non-capturing, so they coerce to `fn(&mut Scope)`.
- `Option<AnyElement>` is passed to `.children(...)`. `Option` implements `IntoIterator`.
- `ctrl-alt-g` and `cmd-alt-g` do not clash with a binding in the zorite-editor keymap. If they do, the key-binding
  order decides, so check the log for the `ShowLocalGraph` action.

### Verification

```
cargo test -p regolith-markdown-app-ui --lib graphview
cargo check -p regolith-markdown-app-ui --features window
cargo test -p regolith-markdown-app-ui --features window
```

## 0.2.14 - 2026-11-03

Live refresh (REQ-GRPH-4), layout off the UI thread (REQ-GRPH-3), and the local graph (REQ-GRPH-2). Written, not
compiled, not run (D54). Partial against all three.

### Added

- `crates/app-ui/src/graphview.rs`: `Scope` (`Global`, or `Local` with a centre, a depth and a `Direction`) and
  `local_view`, which collects the notes reached from the centre in at most `depth` steps along the chosen links, with
  the edges between them. Headless tests in the module: `req_grph_2_depth_one_in_both_directions...`,
  `req_grph_2_depth_two...`, `req_grph_2_outgoing_and_incoming...`, `req_grph_2_depth_zero...`. Run with
  `cargo test -p regolith-markdown-app-ui --lib graphview`.
- `crates/app-ui/src/window.rs`:
  - `refresh_graph` reads the index on the UI thread, then runs the layout on a background executor and applies the
    positions when it finishes. The layout starts from the positions of the last layout, so nodes that remain do not
    move (REQ-GRPH-4). A generation counter discards a result that a newer request has overtaken.
  - The graph refreshes after each successful save and when a note opens while a graph is open.
  - `follow_active_note`: a local graph moves to the note that opens.
  - A Local/Whole vault button in the graph header. Local starts at depth 1 in both directions with the open note as
    the centre.
- `crates/app-ui/src/catalog.rs`: `graph.local`, `graph.whole`.

### Changed

- `GraphView` keeps `positions` and no longer holds a layout object. The layout is created and dropped on the worker
  thread (`layout_positions`).
- `build_graph` is replaced by `graph_from_index` (the data) and `open_graph` (the view).

### Coverage (honest)

- REQ-GRPH-2: the local scope exists, with depth 1 both ways, a button, and follow-on-open. Not yet: depth and direction
  controls, the local graph as a command (the spec asks for both a pane and a command), and a pinned centre. The local
  view shows the notes only, as the default view does.
- REQ-GRPH-3: the layout runs on a worker thread. Not yet: cancelling a layout that is no longer wanted. `CancelToken`
  exists in the graph crate but the window does not hold one. Also not yet: a pending indicator while a layout runs.
- REQ-GRPH-4: the layout starts from previous positions, and the graph refreshes on save and on note open. Not yet: a
  refresh when the vault changes outside the app (other editors, sync). The index reconcile events do not reach the
  window's graph yet. The `Layout::update` path in the graph crate is not used; a new layout seeded from the previous
  positions does the same job.

### Assumptions to check when it compiles

- `cx.background_executor().spawn` takes a `Send` future. `GraphData`, `Positions` and the seed are plain data, so they
  are `Send`. `Layout` objects never cross threads.
- `matches!(view.scope, graphview::Scope::Local { .. })` and the `let ... else` on `&mut g.scope` in `follow_active_note`.
- The save hook runs `refresh_graph` inside the `Ok` arm of `save`, while `vault` is borrowed for the `save` call. The
  borrow should end at that call because `SaveOutcome` does not borrow the vault. If the compiler disagrees, move the
  refresh after the `match`.

### Verification

```
cargo test -p regolith-markdown-app-ui --lib graphview
cargo check -p regolith-markdown-app-ui --features window
cargo test -p regolith-markdown-app-ui --features window
```

## 0.2.13 - 2026-11-03

The graph view is in the window. Written, not compiled, not run (D54). Partial against REQ-GRPH-1 to 8.

### Added

- `crates/app-ui/src/graphview.rs` (headless, no window code): `graph_from_notes` builds the graph from notes with
  their links, one node per note, one attachment node per resolved non-note target, one ghost per unresolved link;
  `default_view` keeps notes and the links between them; `fit` places layout positions in a view and `Fit::to_view` /
  `Fit::to_layout` convert both ways. Unit tests in the module: `req_grph_1_the_graph_has_a_node_per_note...`,
  `req_grph_1_the_default_view_keeps_notes...`, plus a self-link test and two `fit` tests. They run in the default
  build: `cargo test -p regolith-markdown-app-ui --lib graphview`.
- `crates/app-ui/src/window.rs`: a Graph button in the title bar. While the graph is open it replaces the note in the
  middle of the window. The header has Map, List and Close. The map draws the links on a canvas (`PathBuilder`,
  `paint_path`) and each node as a circle with a label; hovering a node lights its links and dims the rest; clicking a
  note opens it and closes the graph. The list shows each node with its degree and its neighbours, and clicking opens it.
  `build_graph` reads the live index (`notes`, `links_from`) and lays the graph out with `GRAPH_STEPS` = 300 steps.
- `crates/app-ui/src/catalog.rs`: `action.graph`, `graph.close`, `graph.list`, `graph.map`, `graph.title`.
- `docs/contributor/traceability.md` regenerated.

### Coverage against REQ-GRPH-1 to 8 (honest)

- REQ-GRPH-1: the notes-and-links default view is shown. Not yet: the filter controls and the attachment, tag and
  ghost toggles in the UI. The headless filters existed before.
- REQ-GRPH-2 (local graph, depth, direction, pane and command): not started.
- REQ-GRPH-3: the layout is the existing force-directed one with Barnes-Hut above 200 nodes. It runs on the UI thread
  in `build_graph`, not in the background, and is not cancellable from the UI. The spec requires it off the UI thread.
- REQ-GRPH-4 (incremental layout after link changes): not wired. The graph is built when opened and not refreshed on
  edits. Close and reopen to see changes.
- REQ-GRPH-5: circles, lines and labels in palette colours. Not yet: drawing only visible nodes, and labels that fade
  with zoom. The map is a fixed 960 by 640 pixels.
- REQ-GRPH-6: hover highlight and click-to-open are in. Not yet: pan, zoom, dragging a node, the link preview, and
  modifier-click for a new tab, split or window. Pinned positions do not persist.
- REQ-GRPH-7: the large-graph default (`apply_large_graph_default`, 0.2.12) is not called by the window yet. The layout
  cache under `.regolith/cache/` is not written. The stub `req_grph_7_pending` stays.
- REQ-GRPH-8: the list view is in. Not yet: keyboard movement between connected nodes, and accessible names on the map's
  nodes. The map's circles are divs with ids and no accessible labels.

### Assumptions to check when it compiles

- `Canvas` supports `.absolute()` and `.size_full()` through `Styled`; `div().rounded_full()` and `cursor_pointer()`
  are generated style helpers. These do not appear in the gpui source searched, though the existing window code already
  uses `cursor_pointer`. If either fails, compare with the gpui-pre 0.3.9 source.
- `LinkRow` fields `target`, `target_text` and `kind` are public; the index crate returns them from `links_from`.
- The map sits in a `flex_1` container and is not scrolled. A vault wider than the map is clipped.

### Verification

```
cargo test -p regolith-markdown-app-ui --lib graphview
cargo check -p regolith-markdown-app-ui --features window
cargo test -p regolith-markdown-app-ui --features window
```

## 0.2.12 - 2026-11-03

The large-graph default (REQ-GRPH-7), as a pure function. The graph view itself is not in the window yet.

### Added

- `crates/graph/src/large.rs`: `LARGE_GRAPH_NODES` (10,000, `[A]`), `LargeGraphNotice` and
  `apply_large_graph_default`. Above the limit, ghost, attachment and tag nodes are turned off in the filter, and the
  notice names the kinds that were on before. At or below it, the filter is unchanged and there is no notice. Exported
  from the crate root.
- `crates/graph/tests/acceptance.rs`: `req_grph_7_above_the_node_limit_the_default_hides_ghosts_attachments_and_tags_and_says_so`.
- `docs/contributor/traceability.md` regenerated.

### Found while checking the stubs

- REQ-GRPH-3 (the spatial approximation) is already implemented: `layout.rs` switches to a quadtree (`QuadTree`) above
  200 nodes. Its stub is a benchmark and waits for the owner's machine.
- REQ-GRPH-7's cache part is already implemented and tested. The filters already hide ghost and attachment nodes by
  default at any size, so the threshold is the only new rule.
- The graph crate is not used by the window. `app-ui` imports only its types (`shell.rs`, `contract.rs`). No graph view
  builds a `Filter`, so the large-graph notice has no caller yet. Wiring the graph view into the window is the next
  step for REQ-GRPH-1 to 8.

### Not changed

- The stub `req_grph_7_pending` stays: it also asks for a benchmark of the first frame at 10,000 nodes and a UI check.
- The threshold is not in the settings yet (REQ-SET). The function takes it as an argument.

### Verification

Written, not compiled, not run (D54). Run on the owner's machine:

```
cargo test -p regolith-markdown-graph --test acceptance req_grph_7
cargo test -p regolith-markdown-graph --lib
```

## 0.2.11 - 2026-11-03

Accessibility roles on block cards in the window (REQ-QRY-14, REQ-BLK-13). A correction to D87.

### Added

- `crates/app-ui/src/window.rs`: each block card is a stateful element with a stable id and carries its role and text
  alternative as its accessibility label. A query list is a `List` with `ListItem` rows; a query table is a `Table` with
  a header `Row` of `ColumnHeader` cells and a `Row` of `Cell`s per row; a count is a `Status`; a failed block is an
  `Alert`; a picture is an `Image`. The label is the card's text alternative, which already states the counts.
- `accessible_role` maps the role words of `BlockOutput::role` to gpui's `Role`. The unit test
  `req_qry_14_query_cards_take_list_and_table_roles` covers it (window feature only).
- The gpui calls were checked against the published gpui-pre 0.3.9 source, not written from memory: `div().role(...)`,
  `aria_label` and `.id(...)` are in `StatefulInteractiveElement` (src/elements/div.rs), `Role` is re-exported from the
  gpui root (src/gpui.rs), and the `Role` variants exist in accesskit 0.24.1, the version already in `Cargo.lock`. No
  new dependency was needed.

### Changed

- `DECISIONS.md`, D87: corrected. `jiff` and `ashpd` were already in the manifest from earlier approvals. Still missing:
  resvg, `image`, a JPEG codec and an OCR engine. Adding them needs exact versions and checksummed lock entries, which
  the owner has to produce with cargo.
- Version 0.2.10 to 0.2.11: `Cargo.toml`, the 22 workspace entries in `Cargo.lock`, README status, `HANDOFF.md` header.

### Not changed

- The pending stubs `req_qry_10`, `req_qry_14` and `req_blk_13` in `crates/blocks/tests/acceptance_pending.rs` stay. Their
  window part is now coded, but the role test is in the window feature, and AGENTS rule 11 says a stub goes only when a
  real test in `tests/` replaces it.
- REQ-QRY-10 (click targets and the checkbox): already wired before this release (`CardAction`, `block_actions`);
  this release does not change it.
- No dependency was added (see D87).

### Verification

Written, not compiled, not run (D54). Run these on the owner's machine:

```
cargo check -p regolith-markdown-app-ui --features window
cargo test -p regolith-markdown-app-ui --features window --lib accessibility_tests
```

If `Role::Group`, `SharedString` or `.role()` fail to compile, compare with `gpui-pre-0.3.9/src/elements/div.rs` and
`src/gpui.rs` first.

## 0.2.10 - 2026-11-03

First code change after the 0.2.9 audit. One pending stub replaced by a real test; owner rulings recorded.

### Added

- `crates/vault-core/tests/acceptance.rs`: `req_vlt_4_a_burst_of_ten_thousand_changes_ends_with_a_consistent_state`
  (AC-VLT-3). Writes 10,000 files in a burst, waits for `VaultEvent::NeedsReconcile`, and checks that the listing
  holds every file once and no path twice. Replaces the stub of the same name in `acceptance_pending.rs`, which is deleted.
- `DECISIONS.md`, D87: the owner's approval of the D56 bitmap ruling and of the new dependencies. The scope is recorded
  as the agent reads it, for the owner to confirm.
- `docs/contributor/traceability.md` regenerated. `check_traceability.py` reports 189 requirements, all with a named test,
  185 executable and 4 pending.

### Changed

- Version 0.2.9 to 0.2.10: `Cargo.toml`, the 22 workspace entries in `Cargo.lock`, README status, `HANDOFF.md` header.

### Not changed

- No new dependency was added. The owner's approval is recorded, but the crates need versions chosen, a licence check
  (`scripts/check-licenses.sh`) and a lockfile update that the owner runs. A blind edit to `Cargo.toml` would break `--locked`.
- The 0.2.6 to 0.2.8 record is still missing. The owner reports it was lost with an earlier session.

### Verification

Written, not compiled, not run (D54). The traceability check passed in the sandbox. The new test should pass in
`cargo test -p regolith-markdown-vault-core --test acceptance req_vlt_4`. It writes 10,000 small files, so expect it to
take several seconds. If it fails, the first thing to check is whether `poll_events` reports the burst in batches rather
than in one scan.

## 0.2.9 - 2026-11-03

Version bump and an audit of what is still open. No Rust code changed in this release.

### Changed

- Version 0.2.8 to 0.2.9: `Cargo.toml` (`[workspace.package]`) and the 22 workspace entries in `Cargo.lock` (the
  `regolith-markdown-*` packages and `xtask`). Checked by diff: the only changed lines in `Cargo.lock` are those 22
  `version` lines. The other lines at `0.2.9` in the lock belong to third-party crates and were already there.
- `README.md` status heading and `HANDOFF.md` header point at 0.2.9.

### Gap in the record

- The archive is labelled 0.2.8, but no entry in this file or in `HANDOFF.md` describes 0.2.6, 0.2.7 or 0.2.8.
  The archive has no `.git` directory, so those changes cannot be reconstructed from it. The owner should say what
  they contained, or send the git history, before the next release is written.

### Still open (from the 23 pending stubs and `HANDOFF.md`, section "Not done")

Each item below is written as a stub in an `acceptance_pending.rs` file and fails on purpose until the feature exists.

- Needs a new third-party dependency, which needs a licence check and a `DECISIONS.md` entry first (AGENTS rule 7):
  REQ-DRAW-1 (SVG rasteriser for golden images), REQ-IMG-1 and REQ-IMG-2 (JPEG decoding and lossy encoding),
  REQ-OCR-2 (OCR engine), REQ-TPL-5 (time-zone data for the daylight-saving case), REQ-DGM-1 (a Mermaid renderer
  beyond the current backend, D11).
- Needs a decision by the owner: REQ-DGM-1 and REQ-IMG-4 touch the bitmap ruling in D56 and D31.
- Needs the owner's machine (benchmarks, soak, fault injection, or a visual check): REQ-ED-9, REQ-ED-14, REQ-GRPH-3,
  REQ-GRPH-7, REQ-OCR-3, REQ-PDF-1, REQ-PDF-2 (corpus comparison), REQ-PDF-8, REQ-VLT-4 (10,000-file burst),
  REQ-VLT-8 (macOS and Windows path tests), REQ-WIN-10 (memory), REQ-WIN-11 (multi-window, manual parts).
- Written in code, waiting for the window build: REQ-BLK-13, REQ-QRY-10 and REQ-QRY-14 (platform accessibility tree,
  click targets and list and table roles in the window).

### Verification

Written, not compiled, not run (D54). `cargo check --workspace --locked` should accept the lockfile as edited. If cargo
rewrites it, send the diff.

## 0.2.5 - 2026-11-03

Repository tasks move from shell scripts to a Rust task. The run logs keep the same contents.

### Added

- `crates/xtask` (`regolith-markdown-xtask`, binary `xtask`): `cargo xtask logged COMMAND [ARGS...]` runs a command
  and keeps its whole output in `Logs/` (or `REGOLITH_LOG_DIR`). The header records the command, working directory,
  UTC start time, host, rustc, cargo, toolchain, git commit, changed-path count, a `Cargo.lock` fingerprint and the
  `RUST*`/`CARGO*` environment. Standard library only: no dependencies, no licence check needed. Unit tests cover the
  date arithmetic and the log-name rule.
- `.cargo/config.toml`: the `xtask` alias (`run --quiet --package regolith-markdown-xtask --`).
- `docs/contributor/crate-graph.toml`: the `xtask` entry, which `scripts/check_arch.py` requires for every workspace crate.

### Removed

- `scripts/logged.sh` and `scripts/rlog.sh`, replaced by `cargo xtask logged`.

### Changed

- `Lock fingerprint`: the header now gives `Cargo.lock` as FNV-1a 64-bit, not SHA-256 as the shell script did. SHA-256
  needs a hashing crate, which needs a licence check and a `DECISIONS.md` entry; that is a separate decision.
- `AGENTS.md` (Logging section), `.gitignore` comment and the POST-COMPILE CHECKLIST in `HANDOFF.md` name the xtask.
- Version 0.2.4 to 0.2.5: `Cargo.toml`, the 22 workspace entries in `Cargo.lock` (21 bumped, plus the new `xtask` package with
  no dependencies), the README status and this file.

### Not changed

- The app's own log (`crates/app-ui/src/applog.rs`) is unrelated and unchanged.
- The diagnostic line in `instance.rs` (0.2.4) is unchanged.

### Verification

Written, not compiled, not run (D54). The first owner build of the xtask failed with five type errors in `capture` (a
`&mut Command` passed where `Command` was expected); fixed in this version, before any run. The `cargo xtask` alias
was accepted by cargo (the failure was in compiling the xtask). The xtask's own unit tests are unverified.
`ARCHITECTURE_AND_DESIGN.md` is not in this archive, so its section 4.2 still lacks `xtask`; `check_arch.py` will
compare against `crate-graph.toml`, which now lists it. See `HANDOFF.md`, section 0.2.5.

## 0.2.4 - 2026-11-02

Diagnostics for the intermittent `req_win_4_a_second_launch_is_handed_to_the_running_instance` failure. 0.2.3 is what the
owner ran; this release only adds output, it does not change which instance wins.

### Added

- `workspace`: when a launch finds a lock file but does not hand over to a live instance, it prints one `regolith:`
  line on stderr with the PID, port and OS error (for a refused port, the stale-lock case). No change to which
  instance wins. Written to make the cause of `req_win_4` visible in the next run.

### Changed

- Version 0.2.3 to 0.2.4: `Cargo.toml`, the 21 workspace entries in `Cargo.lock` (edited by hand; no other line of
  the lock file changed), the README status section, `HANDOFF.md` (new section "0.2.4") and this file.

### Verification

Written, not compiled, not run (D54). The cause of `req_win_4` is not yet known. See `HANDOFF.md`, section 0.2.4, for
the commands and what to look for in the log.

## 0.2.3 - 2026-11-02

First version after the owner's second full test run (`cargo test --workspace --no-fail-fast` on 0.2.2: 947 passed,
23 Gate 0 stubs, 1 real failure). The owner's run on 0.2.3 (948 passed, 23 stubs, the same 1 real failure) is
recorded in `HANDOFF.md`, section 0.2.3. The diagnostics added after that run are in 0.2.4.

### Fixed

- `app`: three warnings in the headless build (`unused import: Path`, and `dark` and `log_dir` assigned but never
  read). `Path` is now imported only with `--features window`, and `unused_assignments` joins the existing `cfg_attr`
  allow on `main`. No behaviour change.

### Attempted, not effective

- `workspace`: `req_win_4_a_second_launch_is_handed_to_the_running_instance` still fails in the full workspace run
  (owner log 2026-11-02 21:55). `acquire` now retries the lock-file connect up to 5 times (see `forward()` in
  `instance.rs`). This was a guess at the cause, and it did not change the result. The same test passes when run
  alone (`-- req_win_4`, 4 of 4). Not yet identified.

### Added

- `workspace`: unit test `an_unreadable_lock_file_is_replaced_by_a_new_instance`, which passed in the owner's run.

### Changed

- Version 0.2.2 to 0.2.3: `Cargo.toml`, the 21 workspace entries in `Cargo.lock` (edited by hand; no other line of
  the lock file changed), the README status section, `HANDOFF.md` (new section "0.2.3") and this file.

### Not changed

- The 23 tests in the 11 `acceptance_pending` targets still fail. They are the Gate 0 stubs and fail on purpose until
  the code they stand for exists (`AGENTS.md`, rule 11).

### Verification

Owner-run on 0.2.3 (`Logs_1.zip`): `cargo check --workspace --all-targets --locked` passed. The targeted
`req_win_4` run passed 4 of 4. `cargo test --workspace --no-fail-fast` failed on `req_win_4` (plus the 23 stubs, as
expected). The clippy run did not enforce `-D warnings`: its recorded command is `-D warnings7`. It reported warnings
across the workspace, including some in `instance.rs` that predate 0.2.3. See `HANDOFF.md`, section 0.2.3.

## 0.2.2 - 2026-11-02

First version after the owner's first full test run (`cargo test --workspace --no-fail-fast` on 0.2.1; 12 targets
failed: 11 Gate 0 stub targets and one real failure).

### Fixed

- `blocks`: `req_blk_15b_a_non_ascii_image_source_never_panics_and_is_dropped` failed on `<img src="éééé">` with
  "kept an image with no safe source: `<img/>`". The test was wrong, not the sanitizer. REQ-BLK-8 and 6.18.4 remove a
  disallowed *attribute* and keep the element (the same rule `req_blk_7_*` already pins for `http:`, `//` and `file:`
  sources), and its fourth input, `ééé.png`, is a legal vault-relative path that must be kept. The test now expects
  `<img/>` with `report.urls == 1` for `éééé`, `dataé:x` and `データ:x`, and `<img src="ééé.png"/>` with
  `report.urls == 0`; it still checks that nothing panics and that the output passes `verify_html_output`.
  **No production code changed.** Recorded in `DECISIONS.md` ("Corrections to tests"); the owner is asked to confirm.
- `docs/contributor/traceability.md` was already out of date at 0.2.1 (`scripts/check_traceability.py` failed on the
  delivered tree because two existing tests were missing from the table). Regenerated; the check passes.

### Changed

- Version 0.2.1 to 0.2.2: `Cargo.toml`, the 21 workspace entries in `Cargo.lock` (edited by hand; no other line of
  the lock file changed), the README status section, and `HANDOFF.md` (new section "0.2.2").

### Not changed

- The 23 tests in the 11 `acceptance_pending` targets still fail. They are the Gate 0 stubs and fail on purpose until
  the code they stand for exists (`AGENTS.md`, rule 11).

### Verification

Written, not compiled, not run (D54: the authoring sessions do not run cargo). `scripts/check_traceability.py` was run
and passes. Expected on the owner's machine: `cargo test -p regolith-markdown-blocks --test acceptance` gives 43 passed,
and `cargo test --workspace --no-fail-fast` fails only the 23 stubs. See `HANDOFF.md`, section 0.2.2, for the commands.

## 0.2.1

Blocks (charts, sanitized SVG and HTML, query blocks), the zorite-editor hook, printing and block views. See
`HANDOFF.md` section 0.2.1, `DECISIONS.md` D76 to D86 and `ARCHITECTURE_AND_DESIGN.md` 6.18.13.
