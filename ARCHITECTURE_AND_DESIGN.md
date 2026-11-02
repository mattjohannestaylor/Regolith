# Regolith: Native Markdown Vault
## Architecture & Design Document

| | |
|---|---|
| **Status** | Draft 0.2. Planning basis. Gate 0 (foundations) in progress; see the roadmap in 8.5. Repository archive 0.1.1. |
| **Date** | 2026-10-12 (first draft 2026-10-09) |
| **Name** | Regolith (it also names the in-vault directory `.regolith/`) |
| **Audience** | Whoever builds it: a team, a solo developer, an AI coding agent, or a mix |
| **Release model** | One complete release. No user-facing tiers. The build gates in section 8 order the work; they are not releases. |
| **Provenance** | Written from a design brainstorm and a Rust-ecosystem survey, both done on 2026-10-09. On 2026-10-10 the owner made the decisions recorded in section 10 (D9, D12, D18, D29 to D40 among them), the survey was re-verified, and the git spike in `docs/evidence/d6-git/` was run |

**Revision of 2026-10-29.** Rich blocks and query blocks are in scope (levels 1 and 2 of 6.18); scripts and plugins stay out. This revises P4, adds P12, amends D20, D27 and D50, closes D63, and adds D64 to D71, section 6.18, REQ-BLK-1 to REQ-BLK-17 and REQ-QRY-1 to REQ-QRY-14. REQ-TASK-8 is replaced. The next session's work packages are in 6.18.12.

## Contents

0. How to use this document
1. Vision, goals, constraints, non-goals
2. Design principles
3. Functional scope
4. System architecture
5. The live-preview editor
6. Subsystem designs
7. Quality, testing and verification
8. Build plan
9. Risks
10. Decision log
11. Licensing, platforms, distribution

Appendices: A Obsidian-compatibility reference | B Ecosystem survey | C Editor bake-off scoring sheet | D Repository layout and context-file starter | E Glossary

---

## 0. How to use this document

**0.1 Purpose.** This is the single reference for what to build, why, and how to know it is correct. It is implementer-agnostic: "the implementer" means a human, a team, or an AI coding agent. Nothing here assumes a particular tool.

**0.2 Status tags.**

| Tag | Meaning |
|---|---|
| `[V]` | Verified on 2026-10-09 against the project's own README, docs.rs page or release notes. Read, not run. |
| `[U]` | Unverified. General knowledge or inference. Check in Gate 0. |
| `[D]` | Owner decision needed. Has an entry in section 10 with options and a default. |
| `[A]` | Assumed requirement the owner has not explicitly asked for. Confirm or strike in Gate 0. |

**0.3 Normative language.** MUST, MUST NOT, SHOULD, MAY are used as in RFC 2119.

**0.4 IDs.** Requirements are `REQ-<AREA>-<n>`, acceptance criteria `AC-<AREA>-<n>`, invariants `INV-<AREA>-<n>`, decisions `D<n>`, risks `R<n>`. A feature is *started* only when its acceptance tests exist (and fail). A feature is *done* only when they pass in CI. Tests are the specification; prose is the explanation.

**0.5 Freshness.** The Rust GUI and text ecosystems change monthly. Everything in Appendix B was true on 2026-10-09 and may be wrong when you read this. Gate 0 MUST re-verify every `[V]` item before any decision depends on it.

**0.6 Changing this document.** Diverging from it requires a decision-log entry (section 10) saying what changed and why. Acceptance tests MUST NOT be weakened to make them pass without owner sign-off recorded in the log.

---

## 1. Vision, goals, constraints, non-goals

### 1.1 Problem

- Obsidian is closed source and Electron-based. The owner reports it using on the order of 1 GB of RAM in ordinary use with a large vault and plugins.
- Its extension model is a JavaScript plugin runtime that can render arbitrary content inside notes. Notes written against plugin dialects (Dataview queries, Templater, plugin code blocks) degrade to unreadable text in every other viewer.
- Its core omits features that heavy users install plugins for. The owner's own installed set (14 plugins, section 3.2) is the evidence: tables, table of contents, folder pages, git, search, toolbar, tasks, image handling, PDF annotation, diagrams, OCR.
- The open-source alternatives surveyed (Appendix B) are web UIs hosted in Tauri or Electron, or keep notes in a database instead of plain files, or are unfinished. No finished native-UI, folder-of-files, live-preview, git-native application was found.

### 1.2 Thesis

Obsidian minus the plugin runtime, plus the features everyone installs anyway: native, open source, git-native, with notes that are ordinary markdown files and stay readable everywhere.

### 1.3 Goals

| ID | Goal |
|---|---|
| G1 | A folder of plain `.md` files is the only source of truth. Any other tool can read or write the vault at the same time. |
| G2 | Live-preview editing (Obsidian-style hybrid) in a native Rust UI. |
| G3 | The complete feature set of section 3.2 is built in: tables, TOC, folder pages, git, ranked search, toolbar, tasks, images, PDF, diagrams, OCR. |
| G4 | An existing Obsidian vault opens as-is and is never modified unless the user edits a note. |
| G5 | Lean: a fraction of Obsidian's memory and CPU, fast startup (budgets in 7.5). |
| G6 | No data loss. Untouched content round-trips byte-for-byte. |
| G7 | Accessible and international as release requirements: IME, bidi, screen readers. |
| G8 | Verifiable headlessly, so it can be built and checked without a human watching a window. |

### 1.4 Hard constraints (from the owner)

| ID | Constraint |
|---|---|
| HC-1 | Native Rust application. No Electron, no Tauri, no embedded web view for any core UI. |
| HC-2 | Live-preview editing is mandatory. A source-only editor is not an acceptable release. |
| HC-3 | Plain `.md` files in ordinary folders are the only source of truth. |
| HC-4 | Free and open source software. |
| HC-5 | One complete release. Every feature in section 3 ships together. Shipping something that "only half works" is not acceptable. |
| HC-6 | Git versioning, ranked search and an editing toolbar are built in, not plugins. |
| HC-7 | No plugin runtime that can render into note bodies. Declarative blocks and query blocks (6.18) are not code and are in scope; scripts, macros and user-defined block kinds are level 3 and out of scope (D65). |
| HC-8 | Visual language: modern, terminal-inspired, simple and lightweight. Material Design and its derivatives are excluded. See 6.14. |
| HC-9 | Vector-only UI. Every element the application draws itself (icons, shapes, borders, controls, logo, empty states) is vector paths or text in outline fonts. No bitmap assets ship in the application. The only raster content on screen is images that live in or are attached to the user's vault (and derived caches of them). Exact boundaries are in 6.14 and D31, D32. |

### 1.5 Non-goals

| Item | Why | If the owner overrides |
|---|---|---|
| Plugin runtime or JavaScript in notes (Dataview, DataviewJS, Templater, community plugins) | Violates P4. It is the source of the portability problem. | None planned. See D20. |
| Mobile apps | Different toolkit and effort. | Folder plus git works with third-party mobile editors. |
| Hosted sync, accounts, real-time collaboration, telemetry | Against the local-first thesis. | Git is the sync story. |
| AI features | Not requested. | Separate project. |
| Publishing or site generation | Not requested. | Not planned (D50). |
| CSS-snippet theming | Needs a web engine. | Token-based themes (6.13). |
| Obsidian Canvas, Bases and other proprietary file types `[A]` | Not requested. | Shown as file cards; open externally. |
| Vim or Emacs modal editing `[A]` | Not requested. | Revisit after release. |
| Table formula engine `[D]` | Large feature, little value to portability. | See D10. |
| Weekly, monthly or other periodic notes; a calendar panel `[A]` | Daily notes only was chosen (D34). | Revisit after release. |
| Cross-vault links, search and graph `[A]` | Each vault is its own world with its own index (REQ-WIN-7). | Open the other vault in another window. |
| Full GUI editors for Mermaid diagrams `[D]` | A product in itself. | See D11. A snippet palette is in scope. |
| PDF editing, form filling, exporting annotated PDFs `[A]` | Not requested. | Annotations live in a sidecar (6.8). |
| Audio and video playback | Owner decision (D39): keeps the application lean and avoids a media stack. | File card; open externally. |
| Rich-text color and font via inline HTML | Breaks P4. | None. HTML is interpreted only inside an `rg-html` block, through the allowlist of 6.18.4. |

### 1.6 Definition of done (release gate)

| ID | Criterion |
|---|---|
| DOD-1 | Every requirement has passing acceptance tests in CI on Linux (Fedora 44 KDE first). Windows 11 is a later target and its CI job runs as an early warning until then (D48); macOS is not supported (D46). |
| DOD-2 | All invariants hold under fuzz and soak testing (7.6) for a nightly run of at least 24 hours with no violation. |
| DOD-3 | Performance budgets (7.5) are met on the reference hardware defined in Gate 0. |
| DOD-4 | The data-safety suite, including save fault injection, is green. |
| DOD-5 | The manual QA matrix (7.7) is signed off: IME (at least Japanese, Chinese, Korean), a screen reader per OS, scale factors, Wayland and X11. |
| DOD-6 | The owner's real vault and at least two public vaults open with zero panics and zero writes on open, and rendered fidelity has been reviewed by eye. |
| DOD-7 | The owner uses it as their only daily driver for at least 14 days with no data loss and no open P1 bug. |
| DOD-8 | Licenses audited and third-party notices generated. |
| DOD-9 | Installable packages for each target platform install and uninstall cleanly. |
| DOD-10 | User documentation and contributor documentation exist. |

---

## 2. Design principles

| ID | Principle | What it means in practice |
|---|---|---|
| P1 | **Files are the database.** | Derived data (index, caches) is disposable and rebuildable. Deleting `.regolith/cache/` loses nothing. |
| P2 | **The buffer is truth; rendering is decoration.** | No code path parses a note and serializes it back. Edits are text edits. This is what keeps diffs clean and files unmolested. |
| P3 | **Never rewrite what you do not understand or were not asked to touch.** | Unknown syntax is text. Edits are targeted. Opening a note never writes to it (INV-NOWRITE). |
| P4 | **No plugin dialect, no executable content inside notes.** A note is plain Markdown. It may also carry *declarative blocks* and *query blocks* (6.18): text in a fenced block that any viewer shows as code and that this application draws. Blocks never run code, reach the network or write (P12). | A note renders sensibly in any markdown viewer, and opening one from anyone is safe: blocks can only draw. |
| P5 | **Obsidian vaults open as-is.** | Support the markdown-adjacent Obsidian dialect; preserve the rest; never touch `.obsidian/`. |
| P6 | **Native and lean.** | No web view. Budgets are release criteria, not aspirations. |
| P7 | **Verifiable headlessly.** | Core crates have no GUI dependency. The editor model is testable without a window. A software-rendered golden-image harness exists. |
| P8 | **Safety before features.** | Any bug class that can lose or corrupt user text stops the line (8.3). |
| P9 | **Core is UI-free; UI is replaceable.** | The editor engine sits behind an adapter (5.11). A CLI exists because the core is a library. |
| P10 | **Accessibility, bidi, IME and i18n are requirements.** | They are bake-off MUSTs (5.12), not polish. |
| P11 | **Terminal-inspired, vector-only UI.** | Flat, text-led, dense and quiet. Never Material Design. Icons and chrome are vector; bitmaps appear only for the user's own images (HC-8, HC-9, 6.14). |
| P12 | **A block is data, never code.** Everything a block shows is computed from its own text, the vault index and the clock, by code that ships with the application. | A note can come from anyone; opening it must not be able to do anything but draw. |

---

## 3. Functional scope

### 3.1 Baseline vault features

Not on the owner's plugin list, but any Obsidian replacement needs them. Confirmed by the owner on 2026-10-10 (D18): all of BV-1 to BV-14 are in the release. BV-12 to BV-14 are drafted in 6.15 to 6.17; their acceptance tests are a Gate 0 task.

| ID | Feature |
|---|---|
| BV-1 | File explorer: create, rename, move, delete to OS trash, drag and drop, filter, sort, hidden-file toggle. Folder-note aware (6.11). |
| BV-2 | Tabs and split panes. Per-tab caret and scroll; undo history per document (6.17). Reopen closed tab. |
| BV-3 | Quick switcher (fuzzy over filename, title, alias, heading) and command palette. |
| BV-4 | Links: completion on `[[`, create on click, broken-link styling, rename with link update (6.1). |
| BV-5 | Backlinks, outgoing links, unlinked mentions with one-click link. |
| BV-6 | Tag pane and tag search, nested tags. |
| BV-7 | Properties (frontmatter) panel with typed editing and a raw view. |
| BV-8 | Outline panel and heading folding. |
| BV-9 | Attachment location policy and orphan-attachment finder. |
| BV-10 | Hover previews for links. |
| BV-11 | Settings, themes, hotkeys (6.12, 6.13). |
| BV-12 | Daily notes (Obsidian-compatible, daily only) and templates (6.15). |
| BV-13 | Graph view: global and local (6.16). |
| BV-14 | Multiple windows, including several on one vault, and multiple vaults (6.17). |
| BV-15 | Rich blocks and query blocks (6.18): charts, SVG, a safe HTML subset, and live queries over notes, tasks, links, tags and headings, written as fenced `rg-*` blocks. Added 2026-10-29 (D65). |

### 3.2 The reference-plugin feature set

Each row replaces one or more plugins from the owner's installed list. The version is the one seen, to anchor "what behavior did the owner actually use".

| ID | Reference plugin (version seen) | Native feature | Design |
|---|---|---|---|
| F-TBL | Advanced Tables 0.23.2 | Table editing: navigation, alignment, row and column operations, sort. Formulas `[D10]`. | 6.6 |
| F-TOC | Automatic Table Of Contents 1.8.0 | Outline panel and a live `[TOC]` marker. Never writes generated text into the file. | 6.11 |
| F-DRAW | Diagrams 1.5.4 (draw.io) | Render draw.io SVGs; open in an external editor; refresh on change. | 6.7 |
| F-TOOL | Editing Toolbar 4.1.1 | Fixed toolbar, selection bubble, slash menu and command palette. Standard markdown only. | 6.12 |
| F-XLS | Excel to Markdown Table 0.4.0 | Paste spreadsheet data as a markdown table. | 6.6 |
| F-FOLD | Folder notes 1.8.26 | A note acts as its folder's page, by convention. | 6.11 |
| F-GIT | Git 2.39.0 | Built-in versioning and sync. | 6.4 |
| F-IMG | Image Converter 1.4.6 | Ingest pipeline, batch tools, image editor. | 6.7 |
| F-MMD | Mermaid GUI Editor 0.2.3, Mermaid Tools 1.4.1 | Native Mermaid rendering, snippet palette, error display. GUI editors `[D11]`. | 6.10 |
| F-SRCH | Omnisearch 1.30.1 | Ranked, typo-tolerant vault search and quick switcher. | 6.3 |
| F-PDF | PDF++ 0.40.31 | PDF viewer, highlights, backlinks, copy-with-link. | 6.8 |
| F-TASK | Tasks 8.4.0 | Task parsing, task panel, recurrence, saved views. | 6.5 |
| F-OCR | Text Extractor 0.7.0 | PDF text and OCR, indexed for search. | 6.9 |

### 3.3 Markdown dialect matrix

`RENDER` means rendered in live preview and reading mode. `PRESERVE` means kept byte-exact and shown as plain text or code. Details are in Appendix A.

| Construct | Level | Notes |
|---|---|---|
| ATX and setext headings | RENDER | Setext MUST be supported. Some engines skip it `[V]`. |
| Emphasis, strong, strikethrough | RENDER | |
| Inline code, fenced code, indented code | RENDER | Fenced: syntax highlighting, copy, fold. |
| Links (inline, reference, autolink) and images | RENDER | |
| Lists (nested, tight and loose), task lists with custom statuses | RENDER | Ordered lists renumber on edit. |
| Blockquotes, thematic breaks | RENDER | |
| GFM tables | RENDER | 6.6 |
| Footnotes | RENDER | Hover to preview. |
| HTML inline and block | RENDER (safe subset), else PRESERVE | Never executes scripts. |
| Hard breaks, escapes, entities | RENDER | |
| Wikilinks with alias, heading, block targets | RENDER | |
| Embeds of notes, images, PDFs | RENDER | Other types as file cards. |
| Callouts | RENDER | Foldable, nested; unknown types get a default style. |
| Tags | RENDER | Clickable. |
| Highlights, comments, block IDs | RENDER | Comments hidden unless caret is inside. |
| Math (inline and block) | RENDER | 6.10 |
| Inline footnotes | RENDER | |
| YAML frontmatter | RENDER as properties panel | Targeted edits only (5.8). |
| Mermaid fences | RENDER | 6.10 |
| Other plugin blocks (dataview, dataviewjs, tasks, query, excalidraw, Templater tags) | PRESERVE | Ordinary code with a quiet "unsupported block" badge. |
| `table-of-contents` fence from the TOC plugin `[U]` | RENDER (read-only) | Interpreted live, never rewritten. |
| Canvas, Bases and other Obsidian file types `[U]` | PRESERVE | File card; open externally. |

---

## 4. System architecture

### 4.1 Overview

```
+---------------------------------------------------------------------+
| app (binary): wiring, startup, lifecycle                            |
+---------------------------------------------------------------------+
| app-ui: panes, tabs, file tree, palette, settings, viewers (PDF,    |
|         image editor, history, tasks, search, backlinks)            |
| editor-ui: engine adapter: paint, input handler (IME), a11y bridge  |
+----------------------------+----------------------------------------+
| editor-core (headless)     | feature cores (headless)               |
|  selections, decorations,  |  vault-core  index   vcs    tasks      |
|  reveal rules, display map |  media  extract  render-diagrams       |
|  editor commands           |  pdf-core  app-model                   |
|                            |  graph  workspace                      |
+----------------------------+----------------------------------------+
| md-syntax | md-transforms | text-buffer          (pure, no I/O)     |
+---------------------------------------------------------------------+
| cli (binary): reindex, search, lint, roundtrip-check                |
+---------------------------------------------------------------------+
```

Rule: everything above the line `editor-core / feature cores` that touches a GUI toolkit is confined to `editor-ui`, `app-ui` and `app`. All other crates MUST build and test with no GUI toolkit and no GPU. CI enforces this by building them on a headless runner (INV-ARCH-1).

### 4.2 Crates

Crate boundaries matter more than directory names. The names in this table are directory names under `crates/` and stay short. Published package names (the `name` in each `Cargo.toml`) follow the convention in D29: `regolith-markdown-<crate>`, for example `regolith-markdown-text-buffer`. The `md-` prefix is dropped when it would repeat the namespace: `md-syntax` becomes `regolith-markdown-syntax` and `md-transforms` becomes `regolith-markdown-transforms`.

| Crate | Responsibility | May depend on |
|---|---|---|
| `text-buffer` | Rope, line index, grapheme and word boundaries, transactions, undo/redo | none |
| `md-syntax` | Block and inline parsing with the marker contract (5.4), Obsidian extension scanner, incremental update | `text-buffer` |
| `md-transforms` | Pure editing commands: format toggles, list operations, table operations, smart-paste conversions | `text-buffer`, `md-syntax` |
| `editor-core` | Selection set, decoration model, reveal rules, display map, coordinate mapping, editor commands | the three above |
| `vault-core` | Vault model, file watching, atomic I/O, conflicts, recovery, link graph, properties, rename | `md-syntax` |
| `index` | Metadata store, full-text index, quick-switch matcher, unlinked-mention finder | `vault-core`, `md-syntax` (D47) |
| `extract` | PDF text extraction, OCR engine trait, job queue | `vault-core` |
| `vcs` | Git integration: snapshots, checkpoints, history, sync | `vault-core` |
| `tasks` | Task parsing, recurrence, queries, saved views | `md-syntax`, `index` |
| `graph` | Graph model from a node and edge list, filters, local-graph extraction, force-directed layout (deterministic, cancellable), hit-testing | none |
| `workspace` | Vault sessions, shared document models, window and pane layout model, single-instance handoff, recent vaults | `vault-core`, `editor-core`, `index`, `vcs` |
| `media` | Image pipeline, SVG and draw.io detection, thumbnails | none |
| `render-diagrams` | Mermaid and math to SVG and bitmap, with cache | none |
| `blocks` | Block registry use, chart-to-SVG, SVG and HTML sanitizers, query language (parse, plan, evaluate, results) for the rich and query blocks of 6.18 | `md-syntax`, `index`, `tasks`, `render-diagrams` (D64) |
| `pdf-core` | PDF document abstraction, rendering backend trait, annotation store | none |
| `app-model` | Command registry, keymaps, settings, theme tokens, i18n catalogs, event bus | none |
| `editor-ui` | Adapter implementing the editor-engine boundary (5.11) | toolkit, `editor-core` |
| `app-ui` | Shell and viewers | toolkit, all cores |
| `app` | Binary | all |
| `cli` | Headless binary | cores only |
| `testkit` | Fixtures, generators, golden harness, fault injection (dev-only) | cores |

### 4.3 Concurrency model

- The UI thread owns editor state and input. It never blocks on disk, network, git, parsing of large inputs, rendering of diagrams, OCR or indexing.
- Workers run indexing, extraction, git, diagram rendering, image processing and PDF page rendering. Jobs are cancellable, prioritized (interactive, then visible, then background) and report progress to one status service shown in the UI.
- Core crates expose synchronous APIs plus job handles. The choice of async runtime versus thread pool is an implementation detail inside `app`, not a core dependency.
- Derived data is versioned by buffer version or file hash. A stale result arriving late MUST be discarded, never applied.
- Background work is throttled when the window is unfocused (index and OCR continue at reduced priority).
- One process, one UI thread, any number of windows (6.17). Workers (index, git, extraction, layout) run once per vault session, not once per window.

### 4.4 On-disk layout

```
<vault>/
  *.md, folders, attachments ...        user content: the only source of truth
  .regolith/
    config.toml                         vault settings                 (tracked)
    hotkeys.toml, themes/, snippets/    user customization              (tracked)
    views/                              saved task views                (tracked)
    templates/                          note templates                  (tracked)
    cache/                              index, extracted text, thumbs,
                                        rendered diagrams               (NEVER tracked)
    recovery/                           snapshots of unsaved buffers    (NEVER tracked)
    state.toml                          window, tabs, folds             (NEVER tracked)
  .obsidian/                            never read for settings, never written
```

- Untracked paths are added to `.git/info/exclude`, not to the user's `.gitignore`.
- User-global settings live in the platform config directory and are overridden by vault settings.
- Per-user state that belongs to no vault (open and recent vaults, global window hints) lives in the platform state directory, never inside a vault (REQ-WIN-6).
- Sidecars next to user files are allowed only where unavoidable (PDF annotations, 6.8) and are plain, documented formats.
- `.obsidian/` is ignored for indexing, never modified, and not required.

### 4.5 State and events

- A command registry is the only way features are invoked: toolbar, menus, palette, hotkeys and slash menu all dispatch the same commands.
- A document model per open file in each vault session (6.17), shared by every window and tab that shows the file, tracks: buffer, version, disk fingerprint, dirty state, conflict state, and attached views.
- Subsystems publish events (file changed, note indexed, link graph changed, snapshot taken). The UI subscribes. Core crates never import UI types.

### 4.6 Errors, logging, privacy

- Errors are typed, non-modal where possible, and carry a plain-language message plus technical detail behind a "Details" control.
- Panics in workers are contained and reported; a panic in the UI thread triggers recovery-snapshot restore on next start.
- Logs are local and rotating. There is no telemetry and no crash upload.
- Network access happens only for: user-initiated or scheduled git remote operations, remote images the user chose to load, and an update check the user enabled (D22).

---

## 5. The live-preview editor

This is the critical subsystem. Everything else is conventional by comparison. Section 5.12 defines how the engine is chosen.

### 5.1 Requirements

| ID | Requirement |
|---|---|
| REQ-ED-1 | Live preview is the default mode. Source mode and Reading mode also exist. Switching preserves caret, selection, scroll and undo history. |
| REQ-ED-2 | The buffer is the source of truth. No edit path reserializes a parsed tree. |
| REQ-ED-3 | Opening, viewing, scrolling and mode switching never modify bytes on disk. |
| REQ-ED-4 | Proportional prose fonts are supported; monospace is used for code. |
| REQ-ED-5 | Reveal rules (5.5) hold for every supported construct. |
| REQ-ED-6 | Every widget edit maps to a source edit on exactly the intended byte ranges. |
| REQ-ED-7 | Correct IME composition, bidirectional text, grapheme-cluster editing, emoji and CJK. |
| REQ-ED-8 | Screen-reader exposure of text, caret and selection; full keyboard operation; high-contrast and reduced-motion support. |
| REQ-ED-9 | Performance budgets in 7.5. |
| REQ-ED-10 | Spell-check through the operating system's service; ignores code and URLs. |
| REQ-ED-11 | Undo and redo: formatting commands are one step, typing coalesces by word, widget edits are one step, selection is restored. |
| REQ-ED-12 | Find and replace within a note: regex, case, whole word, replace-all as one undo step. |
| REQ-ED-13 | Folding of headings, list items and callouts. Fold state is stored in `state.toml`, never in the note. |
| REQ-ED-14 | Notes up to 5 MB or 100k lines open and edit within budget via virtualization and incremental parsing. |

### 5.2 Pipeline

```
 keystrokes / commands / external reloads
              |
              v
   +-----------------+  edit deltas   +----------------------+
   |  text-buffer    | -------------> |  md-syntax           |
   |  rope + undo    |                |  incremental parse   |
   +-----------------+ <- text ------ |  + marker contract   |
              |                       +----------------------+
              | selections, view state, overlays   |
              v                                    v
   +----------------------------------------------------------+
   | editor-core                                              |
   |   decorations = f(syntax, selections, view, overlays)    |
   |   display map = apply(decorations, buffer)               |
   +----------------------------------------------------------+
              | display lines + widget slots
              v
   +---------------------------+   +---------------------------+
   | text layout               |   | widget providers          |
   | shape, wrap, bidi, fonts  |   | image, table, math,       |
   +---------------------------+   | mermaid, embed, code      |
              |                    +---------------------------+
              +----------> paint <------------+
                              |
              input handler  /  IME  /  a11y bridge
```

Decorations and the display map are pure functions of their inputs and MUST be unit-testable with no window (INV-ED-5).

### 5.3 Buffer and undo

| ID | Requirement |
|---|---|
| REQ-BUF-1 | Rope-backed UTF-8 buffer with logarithmic edits and a line index. `[V]` Ropey is used by both gpui-component and writ. |
| REQ-BUF-2 | Preserve line-ending style (LF, CRLF, mixed), BOM presence and trailing-newline state exactly. New text uses the file's dominant ending. |
| REQ-BUF-3 | Non-UTF-8 files open read-only with a clear message. Never transcode lossily. |
| REQ-BUF-4 | A transaction is a list of byte-range replacements plus selection before and after. Undo and redo operate on transactions. |
| REQ-BUF-5 | Every edit source (typing, commands, transforms, widget edits, external-reload merges) uses the same transaction API. Downstream layers consume edit deltas (range replaced, new length). |
| REQ-BUF-6 | Grapheme and word boundaries come from Unicode segmentation. Deletion operates on grapheme clusters. |
| REQ-BUF-7 | The buffer carries a monotonically increasing version. All derived data is keyed by it. |

### 5.4 Syntax service

**The marker contract.** For every syntax node the parser exposes:

- `kind`, `range` (whole node), `content_range`
- `open_markers` and `close_markers`: byte ranges that may be concealed
- `substitution`: optional replacement text for a marker (a bullet glyph for `-`, a checkbox for `[ ]`)
- `attrs`: heading level, link destination range, image alt range, callout type and fold flag, task status, code language, table structure (rows, columns, cell ranges, alignment)
- parent and children

All ranges are byte offsets into the buffer at a given version. A node never refers to text that is not in the buffer.

**Incremental contract.** `apply(delta) -> SyntaxChange { dirty_range, version }`. Readers (UI, workers) receive immutable snapshots. On any uncertainty the service reparses a larger region, up to the whole document, rather than guess.

**Parser options** (D3):

| Option | For | Against |
|---|---|---|
| A. tree-sitter-md (block tree plus inline trees) | Incremental, error-tolerant on half-typed syntax. `[V]` Used by writ; optional dependency of gpui-component. | CommonMark conformance must be measured `[U]`. Obsidian syntax needs a separate scanner. |
| B. pulldown-cmark per dirty region with offset ranges | Strict CommonMark, very fast, extension flags for tables, math, footnotes, GFM, wikilinks `[V]`. Markion derives preview and Visual Edit blocks from it `[V]`. | Not incremental by itself; region-splitting heuristics needed. Markion falls back to full derivation when context is uncertain `[V]`. |
| C. comrak AST with source positions | Rich extensions: alerts, wikilinks, math, front matter, footnotes `[V]`. | Positions and marker ranges for every inline element must be verified `[U]`. Not incremental. |

**Default (D3).** Two tiers. The editor uses A or B, decided by the bake-off. Indexing and export use pulldown-cmark or comrak, which need strict semantics but not incrementality. A differential test harness (7.6) compares block structure between the tiers across the whole corpus and records accepted deviations.

**Obsidian extensions** (wikilinks, embeds, callouts, tags, highlights, comments, block IDs, inline footnotes) are scanned by a separate layer that runs only over text nodes, never inside code, math or HTML. Precedence, highest first: code, math, comments, wikilinks and embeds, standard links and images, tags, highlights, block IDs, footnotes. Appendix A lists the rules to verify against Obsidian's behavior.

### 5.5 Decorations and reveal rules

**Decoration kinds.**

| Kind | Effect |
|---|---|
| `Mark` | Style span: weight, slant, color, underline, strike, background, font class |
| `Conceal` | Hide a byte range, optionally with a substitution |
| `LineStyle` | Heading scale, quote bar, callout box, list hanging indent |
| `InlineWidget` | Checkbox, inline image, inline math (an inline box in the text flow) |
| `BlockWidget` | Replaces a line range: table, image, mermaid, math block, embed, properties |
| `Fold` | Hides lines behind a placeholder |
| `Gutter` | Fold chevrons, git change marks |

Other subsystems contribute **overlays** through the same mechanism: search and find matches, spell-check squiggles, git inline diff, broken-link styling, current-line highlight. Decorations resolve by priority, then insertion order, deterministically.

**Reveal rules.** These are defaults and MUST be covered by tests (AC-ED-3).

| Rule | Behavior |
|---|---|
| R1 | An inline element's markers are revealed when a selection endpoint (the caret, if collapsed) is inside the element or touching its boundary. A large selection reveals only elements at its endpoints, so select-all does not explode the document. |
| R2 | Block markers (`#`, `>`, list markers, task boxes, callout header) are revealed when the caret is on that line. Unrevealed list markers show a substitution glyph. |
| R3 | A block widget (table, image on its own line, mermaid, math block, embed, properties) shows rendered output while the caret is outside. When the caret or selection enters its range, it swaps to source editing for that block. Leaving snaps it back. A table MAY edit in-grid instead, provided the edit is source-backed (5.8). |
| R4 | Reveal state is frozen while an IME composition is active. |
| R5 | Reveal never changes the buffer. |
| R6 | Reveal transitions never delay input handling. Animation is optional and skippable (reduced-motion). |

### 5.6 Display map and coordinate mapping

The display map turns buffer plus decorations into display lines made of segments:

- `Text{src_range, style}`
- `Substitution{src_range, text, style}`
- `InlineBox{src_range, size, widget_id}`
- `Concealed{src_range}`
- `BlockSlot{src_range, widget_id, height_hint}`

**Required operations:** `src_to_display(offset, affinity)`, `display_to_src(position)`, `caret_rect`, `selection_rects(range)`, `hit_test(point) -> (offset, affinity)`.

**Invariants** (property-tested):

| ID | Invariant |
|---|---|
| INV-ED-1 | Every caret-valid source offset maps to exactly one display position, and `display_to_src(src_to_display(x)) == x`. Offsets strictly inside a concealed range are not caret-valid and snap to the nearest boundary by affinity. |
| INV-ED-2 | Concealed ranges are atomic for caret movement and deletion. Reveal rule R1 makes this rarely observable, because markers adjacent to the caret are visible. |
| INV-ED-3 | Copying any selection yields exactly the buffer bytes between its endpoints. Alternate copy formats (rendered text, HTML) are explicit commands. |
| INV-ED-4 | The display map is derived. All edits go through the buffer. |
| INV-ED-5 | Decorations and display map are pure functions: same inputs, same output. |
| INV-ED-6 | Layout-cache invalidation is conservative. Any change that could alter a line's display invalidates it. |

### 5.7 Layout and virtualization

- Layout is per line or per block. Only the viewport plus an overscan margin is fully laid out. Other lines use cached or estimated heights, held in a prefix-sum structure. `[V]` writ describes this approach explicitly (viewport-only layout, persistent height cache, pinned scroll anchor). `[V]` zorite-editor instead auto-grows to its content height and leaves scrolling to the host, so a single very large note may not be virtualized there; E2 in 5.12 tests exactly this.
- The scroll position is an anchor (line, offset within line), re-pinned after every rebuild so height corrections off-screen never move visible content.
- Widgets with asynchronous size (image decode, Mermaid, math) reserve a placeholder from known dimensions (image headers are probed without a full decode). When a size change lands above the viewport, the scroll offset is compensated by the delta. `[V]` zorite-editor exposes a scroll-compensation hook for exactly this case.
- Soft wrap supports hanging indents for lists and quotes. Heading scale and per-line heights vary.
- The text engine provides shaping, bidi reordering, line breaking (including CJK), font fallback, color emoji and variable fonts. `[V]` Parley provides rich-text layout, shaping, line breaking, bidi and inline boxes.

### 5.8 Block widgets

| Widget | Rendered form | Edit model |
|---|---|---|
| Table | Grid with alignment, inline styles in cells | Reveal source on caret, or in-grid cell editing. Either way: source-backed, Tab navigation, only the edited table changes (6.6). |
| Image | Inline or block image, async load, drag-resize | Resize writes the size suffix into the link text. Caret on the line reveals source. |
| Fenced code | Syntax-highlighted block, language label, copy button, fold | Edited as source inside the fence. |
| Callout | Icon, title, accent color, foldable, nestable | Header line reveals on caret. Chevron clicks change view state only, so reading never dirties a note; a separate command edits the `+`/`-` suffix (D26). |
| Math | Typeset inline and block | Click or caret reveals source. |
| Mermaid | Rendered diagram | Caret or selection reveals source; error state shows message with line and column. |
| Embed `![[note]]` | Read-only inline render of the target (or heading or block) with an open affordance | Read-only by default; editing in place is D25. |
| Footnote | Reference with hover preview; definitions at foot | Source edit. |
| Properties (frontmatter) | Typed property rows | **Targeted span edits.** Edit only the changed key's lines. Never parse-and-dump YAML. Preserve comments, key order and unknown formatting. |
| HTML | Safe subset rendered; unsupported shown as source | Source edit. Never executes scripts. |

**Rich blocks and query blocks (6.18)** are block widgets too: `rg-svg`, `rg-html`, `rg-chart` and `rg-query` follow rule R3 exactly like Mermaid, math and `[TOC]`, through the fenced-block provider of D68.

### 5.9 Input handling

- **Smart Enter and Tab.** List continuation, renumbering, indent and outdent with children, container-aware cycling. `[V]` writ implements tree-sitter-aware Tab cycling.
- **Auto-pair** for brackets, quotes and markdown delimiters. Off inside code and during IME composition.
- **Smart paste.** URL over a selection becomes a link. Image data goes to the media pipeline. Spreadsheet data becomes a table (6.6). HTML becomes markdown. A plain-paste shortcut bypasses all conversions. Each conversion is one undo step.
- **Drag and drop.** Files are copied into the attachment location and linked. Text drops as text.
- **Selection semantics.** Click, drag with edge auto-scroll, shift-extend, double-click word, triple-click line, all operating across concealed ranges. Vertical movement keeps a goal column.
- **Links.** Modifier-click opens in live preview; plain click in reading mode. Hover shows a preview popover.
- **Completion popups.** `[[`, `![[`, `#`, and slash commands.
- **Spell-check.** OS service, squiggles, suggestion menu.

### 5.10 Accessibility, bidi, fonts

- The accessibility tree MUST expose text, caret and selection. D16 decides what to expose for concealed text; the default is rendered text for unfocused lines and source for the active line, to be validated with real screen-reader users.
- Bidi: caret and selection follow visual order in mixed-direction text. `[V]` gpui-bidi exists as a separate crate for this on GPUI.
- Fonts: system fallback for CJK and emoji, user-selectable prose and code fonts, and bundled fonts for deterministic golden tests.
- IME: preedit renders without shifting document geometry, the candidate window anchors to the caret rectangle, and composition suspends reveal changes and auto-pair (R4).

### 5.11 Engine adapter boundary

The rest of the application MUST NOT depend on a particular editor engine's internals. `editor-ui` implements an adapter exposing, at minimum (illustrative, exact signatures decided in Gate 0):

- `open(document, text, options)`, `text()` (byte-exact), `apply(transaction)`
- `selection()`, `set_selection()`, `scroll_to(target)`
- `set_overlay(kind, ranges)` for search hits, git diff, diagnostics
- `set_providers(...)` for images, embeds, Mermaid, math
- events: `Changed`, `SelectionChanged`, `LinkActivated`, `WidgetAction`, `ContextMenuRequested`
- test hooks: synthetic key, mouse and IME events; headless render to image

If an existing engine is adopted (C1 or C2), `editor-core` and the editor tier of `md-syntax` may shrink to adapter code around that engine's own scanner, decorations and display map. The crate boundaries in 4.2 then describe the adapter, and the invariants and acceptance tests in 5.6, 5.13 and 7.2 apply to its observable behavior rather than to code you wrote. The index-and-export tier of `md-syntax`, `md-transforms`, `vault-core` and everything else is unaffected.

### 5.12 Engine selection: bake-off protocol

**Status (D1).** The owner adopted C1 (zorite-editor on GPUI) provisionally on 2026-10-10. The procedure below is now validation of that choice, not an open competition. The kill-switch stays.

**Known gaps in C1, found by reading its published source (0.11.1), not by running it.** These become the first items on the validation list.

| ID | Gap | Why it matters | Likely fix |
|---|---|---|---|
| ZG1 | `normalize_loaded` rewrites text containing `$$` math forms when a note loads, and the change is saved on the first edit `[V]` | Breaks REQ-ED-2, REQ-ED-3 and INV-RT: editing one line would change bytes elsewhere in the file | Remove the normalization from the load path, or make it display-only. Small, but it must be done and tested |
| ZG2 | No accessibility code in the editor `[V]` | E6 and REQ-ED-8. GPUI's core provides AccessKit with text and selection APIs, so the missing part is the editor's own tree (R3) | Build and test the text, caret and selection tree in the stage 1 smoke test |
| ZG3 | The buffer is a `String`, not a rope `[V]` | Each edit moves up to the whole note in memory. Probably fine at 1 MB `[U]`; REQ-ED-14 requires 5 MB | Measure at 5 MB; swap the buffer only if the numbers fail |
| ZG4 | Designed to auto-grow inside a host scroll view, fed text by a host that stores notes in a database `[V]`. It has windowed painting and a shaping window around the viewport `[V]` | Our host is a file-based vault. Large-note scrolling and memory are unmeasured | E2 and E13 on F2, F3 and F5 |
| ZG5 | Two files hold most of the code: `lib.rs` with 7,184 lines and `element.rs` with 4,363 `[V]`. Single author. Depends on the pre-1.0 `gpui-pre` snapshot `[V]` | Fork and maintenance cost (R23) | Pin the version, keep the editor behind the adapter boundary, upstream small fixes |
| ZG6 | Coverage of the Obsidian dialect (wikilinks, embeds, callouts, block IDs, tags) is unchecked beyond the alert and block-link hooks seen `[U]` | REQ-DIA requirements in 3.3 | F6 corpus in stages 2 and 3 |

**Candidates** (all facts `[V]` from docs and READMEs, none hands-on yet; details in Appendix B):

| ID | Candidate | License | Notes |
|---|---|---|---|
| C1 | zorite-editor 0.11 on GPUI | MIT | Marker hiding with display-to-source offset maps, block widgets for images, code, tables, math and Mermaid, IME, undo, soft wrap, spell-check hooks, scroll compensation, bidi sibling crate. Built for a host app that stores notes in SQLite. The editor auto-grows inside a host scroll view. |
| C2 | writ 0.19 architecture (winit, wgpu, Vello, Parley) | MIT | Rope buffer, incremental tree-sitter-md, per-line Parley layout, segment map, virtualized layout, headless core, headless rasterizer for golden tests. Monospace font required; ATX headings only; Rust and Bash highlighting only; small project. No widget toolkit. |
| C3 | gpui-component Editor as base plus a custom display map | Apache-2.0 | Code-editor oriented: highlighting, folding, decorations, undo, search, LSP. Its display map handles soft wrap and folding; concealment and inline widgets would be new work. |
| C4 | Custom engine on Parley (plus a painter) following the pipeline in 5.2 | n/a | Fallback. Highest cost, full control. |
| C0 | Control: plain source editor on the best candidate | n/a | Baseline for latency, memory, IME and accessibility. |

Seen on 2026-10-10 and not yet candidates: twrite 0.21 (GPUI text editor engine with a headless core) and bezel-editor 0.2 (block-style editor, likely a poor fit for byte-exact source editing `[U]`). Add either to the bake-off only if a first look shows live-preview capability. gpui-component's editor (C3) exposes role and value to screen readers but not caret or selection `[V]`.

Priors before any measurement: C1 leads on feature completeness, C2 on architectural clarity and headless testability. These are expectations from documentation, not results.

**Pass criteria.**

| ID | Criterion | Pass condition | Level |
|---|---|---|---|
| E1 | Typing latency | p99 key-to-frame at most 16 ms on a 1 MB note | MUST |
| E2 | Open and scroll | Open 1 MB note at most 300 ms. 60 fps scroll with images present | MUST |
| E3 | Conceal and reveal | Every `RENDER` construct in 3.3 hides and reveals per 5.5 with no jitter on neighboring lines | MUST |
| E4 | Mapping | Arrows, Home/End, word jump, click, drag and shift-select are correct across concealed ranges. Copy yields source bytes | MUST |
| E5 | IME | CJK composition mid-line on a line that reveals syntax: no geometry shift, candidate window at caret, commit and cancel correct on every target OS | MUST |
| E6 | Screen reader | Text, caret and selection exposed; verified with a reader on each target OS | MUST for release. A gap is acceptable at bake-off time only with a costed plan |
| E7 | Bidi and scripts | RTL and mixed caret movement, ZWJ emoji, combining marks, grapheme deletes | MUST |
| E8 | Widgets | Table, image, code, callout, task checkbox, math, Mermaid, embed, footnote and properties each edit and round-trip | MUST |
| E9 | Async content | Image and diagram size changes never shift visible content | MUST |
| E10 | Undo | Coherent across typing, commands, widget edits and paste transforms | MUST |
| E11 | Proportional fonts | Proportional prose with hanging indents, CJK line breaking, font fallback | MUST |
| E12 | Round-trip | INV-RT-1 and INV-RT-2 under 100,000 randomized edit operations | MUST |
| E13 | Memory | RSS within budget with 20 images and 10 diagrams visible | SHOULD |
| E14 | Platforms | Linux (Wayland and X11) and Windows, per D19 and D46 | MUST for selected targets |
| E15 | Testability | Headless render and synthetic input work in CI with no GPU | MUST |
| E16 | Maintainability | Upstream activity, bus factor, API churn, cost to fork, license | SHOULD (scored) |
| E17 | Custom vector drawing | The toolkit lets the application draw its own shapes, borders, path icons and text, with no bitmap assets and no component kit that forces a look (HC-8, HC-9). A capability check only: how a candidate's default widgets look is not scored (D40) `[U]` | Check only, not scored |
| E18 | Multiple windows | Several windows share one document model and one event loop; per-window IME, focus, accessibility tree and scale factor work; windows open, move between monitors of different scale, and close independently (BV-14, REQ-WIN-11) | MUST |
| E19 | Hybrid and fallback graphics | On a hybrid-graphics machine the candidate starts on the integrated GPU by default, can be forced onto the discrete GPU, and falls back to software rendering when no adapter works (REQ-PERF-1) `[U]` | MUST on Linux |

**Decision rule.** A candidate qualifies if every MUST passes, or has a costed, bounded fix plan within the limit in D41, set before the bake-off starts. Among qualifiers, choose the lowest total cost of ownership; break ties toward a permissive license and a headless-testable core. Record evidence (benchmark logs, golden images, screen recordings) in the repository.

**Kill switch.** If no candidate qualifies by the time-box, stop and take the owner's decision D17 *before* building anything on top. Do not proceed by default.

**Time-box.** Set by the owner (D41). Each candidate gets the same budget. Run candidates in parallel where possible.

**Procedure.** The same for every candidate; cheap filters come first.

1. *Shared harness, before any candidate.* The fixture generator, a scripted input driver, timing capture and the scoring sheet (Appendix C). The control C0 runs on it first to set baselines.
2. *Stage 1, smoke test (about one day each).* E1 and E2 on F1 to F3, E5 with one real input method, E6 with Orca on Fedora. A candidate with no plausible path on E5 or E6 stops here, and the reason is recorded.
3. *Stage 2, vertical slice (most of the time-box).* Every candidate builds the same slice: headings, bold, italic, strikethrough, inline code, links and wikilinks, lists and task items, blockquote and callout, fenced code, a table, an asynchronous image embed, a math block and a Mermaid placeholder widget, all with reveal per 5.5. E3, E4 and E7 to E12 are judged on the slice. The remaining constructs in 3.3 get a written, costed plan, not an implementation.
4. *Stage 3, platform checks.* E14, E15, E17, E18 (a second window) and E19 (integrated GPU, discrete GPU, software), then the Windows VM run.
5. *Stage 4, decision.* One scoring sheet per candidate per platform, evidence archived under `bakeoff/<candidate>/`, the decision rule applied, and D1 to D3 recorded in the decision log.

**Order.** Front-runner first (D42). C1 goes through stages 1 to 4 first. If it passes every MUST, or its gaps are fixable within the limit in D41, it qualifies and the decision rule is applied to it alone. C2 is tried only if C1 fails, or if the owner asks for a side-by-side comparison. C3 and C4 are reserved for the case where both fail, and feed D17.

**Fixtures.** Generated from a seed by a script in the repository, so every run is reproducible. Densities are `[A]`.

| ID | Fixture | Used by |
|---|---|---|
| F1, F2, F3 | Generated notes of 50 KB, 1 MB and 5 MB with lines of about 80 columns. Block mix: 60% paragraphs (about two inline marks each, a link or wikilink in every fifth), 15% list and task items, 6% headings, 4% blockquotes and callouts, 3% fenced code of 20 lines, 1% tables of 5 by 5, 1% images, 0.2% math, 0.1% Mermaid, the remainder blank lines | E1 to E4, E10, E13 |
| F4 | Mixed-script text: English, French with accents, Japanese, Simplified Chinese, Korean, Arabic and Hebrew inside left-to-right paragraphs, ZWJ emoji sequences, combining marks, Devanagari | E5, E7, E11 |
| F5 | 20 images (PNG, JPEG, WebP, AVIF, SVG) from 200 px to 4000 px, plus a provider that delivers sizes late with delays from 50 ms to 2 s | E2, E9, E13 |
| F6 | Round-trip corpus: every construct in 3.3, the dialect edge cases, and a seeded random-edit generator (typing, commands, undo, redo, paste, widget edits, reload) | E3, E4, E12 |
| F7 | A fixed accessibility walkthrough with expected announcements: read a concealed line by character, word and line; select across a link; focus a task checkbox, a table cell and an image | E6 |

**Measurement.** Release builds on the reference machine, on AC power with the performance power profile. Each test runs three times and the median is reported, once on the integrated GPU (the default) and once with the discrete GPU forced. The scripted driver injects input, so no result is hand-timed.

| Criterion | Method |
|---|---|
| E1 | Inject 2,000 keystrokes at random positions in F2, in three contexts: a plain paragraph, a revealing line, and inside a table cell. Record event receipt to frame submitted for each key. Report p50, p95 and p99. Cross-check one run per candidate against compositor frame timing `[U]` |
| E2 | Cold open of F2 to the first frame showing text. Then scroll F2 at constant speed for 10 seconds with the F5 images and record frame times. Pass: p99 at most 16.7 ms and no frame over 50 ms |
| E3, E4 | Scripted caret walks over F6. Compare decoration snapshots, and check that neighboring lines never move vertically |
| E5 | Manual, from a written checklist, with real input methods: fcitx5 with a Japanese and a Chinese method on Fedora, and Microsoft IME in the Windows VM `[U]`. Record screen video |
| E6 | F7 with Orca on Fedora KDE and NVDA in the Windows VM. Record the announcements |
| E7 to E10 | Scripted tests on F4 and F5 |
| E12 | 100,000 seeded operations against the model oracle |
| E13 | PSS from `/proc/<pid>/smaps_rollup` on Linux and private working set on Windows, with F5 and ten diagrams visible |
| E15 | A CI job using a software Vulkan driver `[U]` |
| E18, E19 | Scripted window creation and moves. A manual check of adapter choice with the vendor's tools |

**Known pre-conditions.** C2 requires a monospace font, so it fails E11 until proportional layout is added; that fix cost goes on its scoring sheet. C1 and C3 are GPUI-based, so if either wins, D2 is GPUI and gpui-component's widgets are candidates for the chrome. If C2 or C4 wins there is no toolkit, and the cost estimate must include building the chrome (panes, tabs, tree, palette) and wiring AccessKit directly. The bake-off result is also the answer to D2 and D3.

### 5.13 Editor acceptance criteria

These apply to whichever engine is chosen, and to the adapter if one is adopted. They are the executable form of 5.1 to 5.10.

| ID | Criterion | Method |
|---|---|---|
| AC-ED-1 | INV-RT-1 and INV-RT-2 hold under 100,000 randomized operations (typing, commands, undo, redo, paste, widget edits, reloads) | Soak and property tests against a model oracle |
| AC-ED-2 | INV-ED-1 to INV-ED-6 hold for random documents and random decoration sets | Property tests on the display map, no window needed |
| AC-ED-3 | Reveal rules R1 to R6 hold for every `RENDER` construct in 3.3: caret before, inside, touching and after the element; collapsed and ranged selections; select-all | Golden decoration snapshots per construct and caret position |
| AC-ED-4 | Each widget renders correctly with reveal on and off, in light, dark and high-contrast themes | Golden images from the headless harness (7.4) |
| AC-ED-5 | Smart Enter and Tab, auto-pair, smart paste and drag-drop behave per 5.9, each as one undo step | Table-driven tests: (text, selection, input) to (text, selection) |
| AC-ED-6 | Synthetic IME composition on a revealing line leaves geometry unchanged, freezes reveal state (R4) and commits and cancels correctly | Adapter test hooks, plus the manual pass in 7.7 |
| AC-ED-7 | Performance budgets in 7.5 hold for generated notes at 50 KB, 1 MB and 5 MB | Benchmarks with regression thresholds |
| AC-ED-8 | Text, caret and selection are exposed to accessibility APIs; every feature is operable by keyboard alone | Accessibility-tree tests where the toolkit allows, plus the manual pass in 7.7 |
| AC-ED-9 | An asynchronous image or diagram size change above the viewport does not move visible content | Scripted scroll test with delayed providers |
| AC-ED-10 | Undo and redo are coherent across typing, commands, widget edits and paste conversions, and restore selection | Table-driven and soak tests |

---

## 6. Subsystem designs

### 6.1 Vault and files

| ID | Requirement |
|---|---|
| REQ-VLT-1 | Any directory is a vault. No required files. `.regolith/` is created lazily, only when something needs to be written there. |
| REQ-VLT-2 | Opening a vault, indexing it and browsing never modifies a user file (INV-NOWRITE). |
| REQ-VLT-3 | Saves are atomic: write a temp file in the same directory, flush, rename over the target, flush the directory. Preserve file mode. Write through symlinks. Use the platform's replace primitive on Windows. |
| REQ-VLT-4 | Watch the tree with debouncing and handle overflow with a reconcile scan. Ignore the app's own writes using a write token. A file fingerprint is (size, mtime, content hash). |
| REQ-VLT-5 | Before saving, compare the disk fingerprint to the last known. Clean buffer: reload silently. Dirty buffer: attempt a three-way merge using the last-saved text as base; on conflict show a resolver (reload, overwrite, save copy, side-by-side diff). |
| REQ-VLT-6 | Recovery: snapshot dirty buffers to `.regolith/recovery/` every 5 seconds (configurable). After a crash, offer restore with the original path and its relation to the file on disk. Never delete unreadable snapshots automatically. |
| REQ-VLT-7 | Rename and move update links vault-wide: wikilinks (shortest-path and path-based), markdown links, embeds and frontmatter link values; skip code. Show a preview, apply as one operation, and take a snapshot first (6.4). Ambiguous links are listed, not guessed. |
| REQ-VLT-8 | Path edge cases: case-insensitive filesystems with two names differing by case; Unicode normalization (compare normalized, preserve the actual name); Windows reserved names, trailing dots and spaces, long paths; symlink loops; hidden files. |
| REQ-VLT-9 | Ignore defaults: `.git`, `.obsidian`, `.regolith/cache`, `node_modules`, OS junk. User-configurable globs. |
| REQ-VLT-10 | 50,000 notes: startup uses persisted metadata and does not read every file. A background reconcile catches changes made while the app was closed. |
| REQ-VLT-11 | Third-party sync tools (Syncthing, Dropbox) create conflict copies and temp files. Recognize common conflict-file patterns and surface them; never merge them automatically. |

**Acceptance.** AC-VLT-1: hash the vault tree before and after open, index, browse and mode-switch; identical. AC-VLT-2: fault injection kills the process at each step of the save protocol; the file is always entirely old or entirely new. AC-VLT-3: a 10,000-file change burst (a git checkout) does not freeze the UI and ends with a consistent index. AC-VLT-4: rename matrix over link styles, case-insensitive pairs and Unicode names. AC-VLT-5: CI runs the path tests on macOS and Windows.

### 6.2 Links, backlinks, properties

| ID | Requirement |
|---|---|
| REQ-LNK-1 | Resolution follows Obsidian's observable behavior (Appendix A): wikilinks match by filename, case-insensitively; ambiguity prefers the nearest folder; path-qualified links match by path; aliases from frontmatter participate. |
| REQ-LNK-2 | A links table stores, per link: source, byte range, target (resolved or not), fragment (heading or block ID), kind (wikilink, markdown, embed). It powers backlinks, rename, broken-link styling and orphan detection. |
| REQ-LNK-3 | Backlinks show context snippets. Unlinked mentions use multi-pattern matching over titles and aliases, excluding already-linked spans and code, and can be converted to links in one click. |
| REQ-LNK-4 | New-link format is configurable: wikilink or markdown link; shortest, relative or absolute path. |
| REQ-LNK-5 | Properties: parse YAML frontmatter into typed values (text, list, number, checkbox, date, date-time) for display and querying. Writes are targeted span edits (5.8). |
| REQ-LNK-6 | Tags come from inline `#tag` (nested with `/`) and frontmatter. Tag rules follow Appendix A. |
| REQ-LNK-7 | Heading and block-ID indexes power completion for `[[Note#` and `[[Note#^`. |

**Acceptance.** Golden tests of resolution over a fixture vault including ambiguity, aliases, Unicode, and nested headings; property tests that rename-with-update leaves every previously-resolving link resolving to the same target.

### 6.3 Search

Goal: the "non-shit search" requirement. Ranked, typo-tolerant, snippet-rich, instant.

| ID | Requirement |
|---|---|
| REQ-SRCH-1 | A full-text index, stored in `.regolith/cache/`, rebuildable at any time. `[V]` HelixNotes and VaultCore use Tantivy for this; Zorite uses SQLite FTS5 with a trigram index. See D5. |
| REQ-SRCH-2 | Fields: path, title, aliases, headings, tags, properties, body (markers stripped), code (lower weight), extracted text (6.9), outgoing links, kind, folder, mtime. |
| REQ-SRCH-3 | Ranking: BM25 with field boosts (title above aliases above headings above body above code). Small tie-break boosts for recency and incoming links. |
| REQ-SRCH-4 | Typo tolerance by term length: terms under 4 characters exact; 4 to 7 allow one edit; 8 or more allow two. Prefix matching on the last term for as-you-type. Fuzzy hits score below exact hits. |
| REQ-SRCH-5 | Query syntax: quoted phrases, `-term`, and filters `tag:`, `path:`, `file:`, `prop:key=value`, `in:heading`, `is:task`, `kind:`. |
| REQ-SRCH-6 | Results grouped by note, with up to three highlighted snippets and a jump to the exact location. Keyboard-driven, with a preview pane. |
| REQ-SRCH-7 | Incremental updates from the watcher; startup reconciles by fingerprint. Commits are batched for near-real-time visibility. |
| REQ-SRCH-8 | CJK works: n-gram tokenization at minimum; a dictionary tokenizer is optional. No stemming by default; optional per language. |
| REQ-SRCH-9 | A secondary exact and regex mode streams over files in parallel, for punctuation, code and phrases that tokenization breaks. |
| REQ-SRCH-10 | Quick switcher: a separate in-memory fuzzy matcher over filename, title, aliases and headings, with recency and frequency boosts. `[V]` The nucleo crate (0.5.0, MPL-2.0) is the likely matcher; see 11.1 for the license handling. |
| REQ-SRCH-11 | Metadata (links, tags, tasks, properties, file table) lives in a small embedded database next to the text index (D5). |

**Acceptance.** AC-SRCH-1: a curated relevance set (queries with expected top-3) over a fixture vault, tracked as a regression metric. AC-SRCH-2: typo, prefix, phrase, negation, filter and CJK cases. AC-SRCH-3: p95 latency within budget on a generated 50,000-note vault. AC-SRCH-4: delete the cache, rebuild, and results are identical. AC-SRCH-5: a file edit becomes searchable within one second.

### 6.4 Git versioning and sync

Principle: present *versions*, not git. Underneath, it is real git, so power users keep their tools.

| ID | Requirement |
|---|---|
| REQ-GIT-1 | Detect an existing repo at or above the vault root. Offer init, clone or "no git". Add the app's untracked paths to `.git/info/exclude`. Warn about `core.autocrlf` rewriting notes, LFS and very large files; never change the user's git config silently. |
| REQ-GIT-2 | **Autosave snapshots** go to a hidden ref (for example `refs/regolith/autosave/<device>`) as a linear chain of commits. Triggers: idle for 20 seconds (configurable), the vault losing focus (no window of that vault focused, REQ-WIN-9), the last window of the vault closing, app close, and before any bulk operation (rename with links, batch image conversion, restore). |
| REQ-GIT-3 | A snapshot contains the working-tree state honoring ignore rules (tracked plus untracked-not-ignored). It MUST NOT touch the index, HEAD, the current branch or the working tree (INV-GIT-1). `[V]` Built from a detached in-memory index, which leaves the real `.git/index` byte-identical (spike, 10,000 files). **Incremental by default:** seed the in-memory index from the previous snapshot's tree and apply only the paths the file watcher reported, checking `is_path_ignored` for each and removing deleted paths. `[V]` This took 21 ms and produced a tree identical to a full scan. A full rescan costs about 2 seconds at 10,000 files `[V]`, so it runs only at startup, after a watcher overflow, and after external changes touching many files, never on the idle-autosave path. |
| REQ-GIT-4 | Retention thinning: keep every snapshot for 7 days, then one per hour for 30 days, then one per day, never dropping snapshots referenced by a checkpoint. Unchanged files cost nothing because blobs deduplicate. |
| REQ-GIT-5 | **Checkpoints** are real commits on the current branch, with a generated message (changed files summary) the user can edit. Cadence: manual by default, with optional daily and on-close checkpoints `[D23]`. |
| REQ-GIT-6 | Per-note history merges real commits and snapshots, labeled. A diff viewer renders the markdown diff at word level using the editor's own rendering. Restore takes a snapshot first, then writes the chosen version as an ordinary undoable edit. |
| REQ-GIT-7 | Sync runs: snapshot, fetch, fast-forward or merge or rebase per setting, push. It never force-pushes and never auto-resolves a conflict silently. |
| REQ-GIT-8 | Conflicts open a per-file three-way resolver (base, ours, theirs; take ours, theirs, both, or edit). Conflict markers are never left in a note unless the user chooses to resolve manually, and then the editor shows conflict regions as dedicated blocks. |
| REQ-GIT-9 | Authentication is delegated entirely to git (SSH agent, credential helpers, signing). The app stores no credentials. Git's stderr is visible in a log panel. |
| REQ-GIT-10 | Library split (D6): libgit2 through the `git2` crate for local reads, status, log, diff and snapshots; the real `git` binary for fetch, push and merge. `[V]` gix 0.89 also passes the snapshot invariant and is a possible later swap behind the `vcs` trait. `[V]` libgit2 is GPL-2.0 with a linking exception that allows linking into other programs; list it in the third-party notices. `[U]` Push support in gitoxide is not confirmed. If `git` is missing, local features still work and sync explains what is needed. |
| REQ-GIT-11 | Status surfaces: per-file marks in the tree, ahead and behind counts in the status bar, optional change marks in the editor gutter. |
| REQ-GIT-12 | Snapshots are local by default. Pushing them to a private ref for cross-device history is optional `[D23]`. `[V]` The hidden ref is visible to `git log --all` and is pushed by `git push --mirror`; plain `git push` and `git push --all` do not push it, and `git gc` keeps it. The first-run help says so (D43). |

**Acceptance.** AC-GIT-1 (INV-GIT-1): `git status`, index, HEAD and branch are byte-identical before and after a snapshot. AC-GIT-2: scenario tests on temp repos, including a bare-repo remote on disk, for push, pull, divergence and conflict. AC-GIT-3: sync with the `git` binary absent degrades correctly. AC-GIT-4: thinning never drops a referenced snapshot. AC-GIT-5: snapshot time for 10,000 files with one changed is within budget.

### 6.5 Tasks

| ID | Requirement |
|---|---|
| REQ-TASK-1 | A task is a list item with a checkbox. Status is any single character: space is to-do, `x` or `X` is done, others are custom statuses. |
| REQ-TASK-2 | Metadata stays in the line as plain text, in either of two syntaxes, both parsed. Emoji tokens (Tasks plugin style) `[U]`: due, start, scheduled, created, done, cancelled, recurrence, priority, id, depends-on. Dataview-style inline fields: `[due:: 2026-10-12]`. The writer format is configurable (D24). |
| REQ-TASK-3 | Completing a task toggles the box and optionally stamps a done date. Completing a recurring task inserts the next occurrence per the rule, for both "fixed schedule" and "when done" modes. |
| REQ-TASK-4 | Recurrence subset: every N days, weeks, months or years; weekday lists; day-of-month and "last day"; month-end clamping; time-zone and DST-safe date math. |
| REQ-TASK-5 | A task panel with filters (status, due ranges, tags, path, priority), grouping, sorting and limits. Saved views are TOML files in `.regolith/views/` (tracked). Clicking jumps to the line; the checkbox toggles in place. |
| REQ-TASK-6 | In-place toggles from the panel use a verified targeted edit: re-read the file, locate the line by number and text hash, and abort and re-index if it changed. |
| REQ-TASK-7 | Quick-add captures a task into a configured inbox note. |
| REQ-TASK-8 | Task queries exist only as `rg-query` blocks (6.18.7), written in the declarative YAML of REQ-QRY-1. No other part of a note body is read as a query: Dataview, Tasks and Obsidian `query` fences stay code (A.8). Saved views stay in `.regolith/views/` and can be used by a block (REQ-QRY-11). *Replaces the earlier rule that note bodies hold no query language (D27, superseded by D65 and D66).* |

**Acceptance.** Parser golden tests over both syntaxes and custom statuses; recurrence table tests (month ends, leap years, DST); toggle round-trip tests proving only the target line changes.

### 6.6 Tables and clipboard transforms

| ID | Requirement |
|---|---|
| REQ-TBL-1 | GFM pipe tables render as grids with alignment and inline styles. Escaped pipes and `<br>` inside cells are handled. |
| REQ-TBL-2 | Tab and Shift-Tab move between cells; Tab in the last cell appends a row; Enter moves down a row; Shift-Enter on a typed header row scaffolds the delimiter and a body row. `[V]` writ implements this. |
| REQ-TBL-3 | Typing a new header cell grows the delimiter row and all body rows in place. Backspace on a fresh empty row removes it. |
| REQ-TBL-4 | Commands: insert and delete row or column, move row or column, align left, center or right, sort by column, format table. |
| REQ-TBL-5 | Auto-format normalizes column padding for the table being edited, only while it is being edited, and never at open or on other tables. Setting, default on for the active table. |
| REQ-TBL-6 | Ragged rows are padded only when the user edits that table. |
| REQ-TBL-7 | Copy a table as TSV, markdown or HTML. Convert a selected TSV or CSV block to a table. |
| REQ-XLS-1 | Smart paste detects spreadsheet data from the clipboard. `[U]` Excel, Sheets, Numbers and LibreOffice Calc all place tab-separated text on the clipboard alongside HTML, so tab-separated parsing needs no HTML clipboard support. Prefer TSV; use HTML table markup only to recover structure that TSV loses. |
| REQ-XLS-2 | Parsing handles quoted cells, embedded newlines (to `<br>`), pipe escaping, trailing empties, header detection (first row by default, with a prompt setting) and right-alignment of numeric columns (setting). Large pastes ask for confirmation. One undo step. |
| REQ-XLS-3 | The plain-paste shortcut always bypasses conversion. |
| REQ-TBL-8 | Formulas `[D10]`. Default: out. If in: results are written as plain cell text and the formula lives in a trailing HTML comment, so notes degrade gracefully. |

**Acceptance.** Table operations are pure functions with table-driven tests and property tests (operations preserve the cell grid; format is idempotent). Paste conversion uses clipboard payloads captured from real Excel, Sheets, Numbers and LibreOffice and stored as fixtures.

### 6.7 Media: images, SVG, draw.io

**Image ingest pipeline** (paste, drop, picker, optional URL):

1. Decode (PNG, JPEG, WebP, GIF, TIFF, BMP, SVG passthrough; AVIF decode per D38; HEIC is not supported, matching Obsidian).
2. Apply EXIF orientation. Strip location metadata by default.
3. Resize to a configured maximum (default long edge 2560 px; never upscale).
4. Encode by policy. Defaults: flat-color screenshots stay lossless (PNG with optimization, or lossless WebP); photographs become lossy WebP or JPEG at a configured quality.
5. Name from a template with variables `{note}`, `{note-slug}`, `{date:FORMAT}`, `{n}`, `{hash8}`, `{original}`, `{ext}`.
6. Store by policy: vault attachments folder, next to the note, per-note subfolder, or a subfolder of the note's folder.
7. Deduplicate by content hash; offer reuse.
8. Insert the link, in wikilink or markdown style per vault setting.

| ID | Requirement |
|---|---|
| REQ-IMG-1 | The pipeline above, with a per-vault policy and an optional "ask each time" dialog. |
| REQ-IMG-2 | Batch tools: convert, compress or rename existing images in a folder or the vault, with a dry-run list, a snapshot first, and link updates when extensions or names change. |
| REQ-IMG-3 | Drag-resize in the editor writes the size suffix into the link text. Default syntax follows Obsidian (`![[img.webp\|300]]` and `![alt\|300](path)`); see D15. |
| REQ-IMG-4 | Image editor (modal): crop (free and fixed aspect), rotate (90 degrees and free), flip, resize, annotate (arrow, line, rectangle, ellipse, text, pen, highlighter, blur or pixelate, numbered markers), undo and redo, save as new or replace (replace takes a snapshot). |
| REQ-IMG-5 | Thumbnails are cached under `.regolith/cache/`. |
| REQ-DRAW-1 | SVG renders through a Rust SVG renderer. `[V]` gpui-component depends on resvg; writ depends on resvg. |
| REQ-DRAW-2 | A draw.io SVG (the SVG embeds the diagram source) is detected, rendered, and offers "open in external editor" with a configurable command. The file is watched and re-rendered on change. `[U]` Detection by the embedded diagram attribute on the root element. |
| REQ-DRAW-3 | Raw `.drawio` files show a file card with "open externally". |
| REQ-DRAW-4 | Audio, video and unknown types show a file card. |

**Acceptance.** Golden outputs for the pipeline (dimension and size tolerances), EXIF orientation fixtures, dedupe test, batch dry-run equals batch result, link updates after extension change, image-editor operations as golden images, SVG render goldens, draw.io detection fixtures.

### 6.8 PDF viewer and annotations

| ID | Requirement |
|---|---|
| REQ-PDF-1 | Page-virtualized viewer: continuous scroll, zoom and fit modes, thumbnails, outline, text layer for selection and search, internal and external links, dark-mode invert, password prompt, a clear reason on failure with "open in system viewer". |
| REQ-PDF-2 | Rendering backend behind a trait (D7). `[V]` Zorite's gpui-pdf uses the pure-Rust hayro renderer. `[U]` PDFium bindings are the high-fidelity alternative; MuPDF is AGPL. |
| REQ-PDF-3 | Link and embed syntax: `[[file.pdf#page=3]]` and `![[file.pdf#page=3]]`. |
| REQ-PDF-4 | Highlights (text selection or area) with color and optional note. Stored in a sidecar JSON file with stable annotation IDs (D14). The PDF itself is never modified. |
| REQ-PDF-5 | Copy selection as a quote with a backlink: inserts a blockquote and a link of the form `[[file.pdf#annot=<id>\|file, p. 3]]`. |
| REQ-PDF-6 | The PDF's side panel lists notes that reference it, grouped by page. |
| REQ-PDF-7 | PDF++ link compatibility is page-level only. `[U]` PDF++ selection indices refer to the text-item numbering of the JavaScript PDF library it uses, which another renderer cannot reproduce reliably. Import `page=` and ignore `selection=`. |
| REQ-PDF-8 | Memory bounded: rendered pages live in an LRU cache keyed by page and zoom (PDF pages are vault content, so raster output is allowed under HC-9; see D32). A 1,000-page PDF opens and scrolls within budget. |

**Acceptance.** Render comparison against a reference renderer over a corpus (scanned, math-heavy, CJK, large) with a pixel-difference threshold; selection and search map to correct rectangles; annotation round-trip; link format golden tests.

### 6.9 Text extraction and OCR

| ID | Requirement |
|---|---|
| REQ-OCR-1 | Sources: PDF text layers (fast path), scanned PDFs and images (OCR). Output feeds the `extracted` search field and is cached by content hash under `.regolith/cache/`. |
| REQ-OCR-2 | An `OcrEngine` trait with interchangeable implementations. Release scope is Latin-script languages only (D8). `[V]` The pure-Rust ocrs engine is early preview and recognizes Latin script only. `[U]` Its accuracy on accented characters (French, German and similar) is untested. `[U]` Tesseract bindings cover many languages and are the fallback if ocrs is not accurate enough. `[U]` The Windows OCR API is a candidate once Windows is a target (D48). |
| REQ-OCR-3 | A prioritized job queue: files the user opened first, then the rest. Low CPU priority, user-visible progress, pause and resume, cancel, configurable concurrency. Disabled by default until the user opts in and picks languages. |
| REQ-OCR-4 | Extraction failures never block indexing of the rest. |

**Acceptance.** Fixture images and PDFs with known text meet a recall threshold for supported languages; cache hits skip work; the queue honors cancellation; CPU stays within a budget while the UI is responsive.

### 6.10 Diagrams and math

| ID | Requirement |
|---|---|
| REQ-DGM-1 | Mermaid fences render natively to SVG and are displayed as vector content (HC-9, D31: the toolkit may rasterize at the final GPU stage). Pre-rendered bitmap caches of diagrams are not allowed. `[V]` Several pure-Rust renderers now exist: mermaid-rs-renderer (claims 23 diagram types), ariel-rs (28), rusty-mermaid (25), mmdflux. writ uses mermaid-rs-renderer. Fidelity is unmeasured (D11). |
| REQ-DGM-2 | Render off the UI thread, cache by content hash and theme, re-render on theme change, enforce a timeout, and on error show the message with line and column plus the raw source. |
| REQ-DGM-3 | A snippet palette inserts a starter for each major Mermaid diagram type. Source gets syntax highlighting. |
| REQ-DGM-4 | Math uses a KaTeX-compatible renderer. `[V]` RaTeX is used by writ, Zorite and Markion. Inline math is a baseline-aligned inline box. Glyph color follows the theme. |
| REQ-DGM-5 | A fidelity corpus: the owner's real diagrams plus the official examples. Each is tagged "acceptable" or "differs from the reference renderer", and regressions are tracked. |

### 6.11 TOC, outline, folder notes

| ID | Requirement |
|---|---|
| REQ-TOC-1 | An outline panel lists headings as a collapsible tree, highlights the current section and jumps on click. |
| REQ-TOC-2 | A `[TOC]` line renders as a live clickable table of contents and is never replaced by generated text. `[V]` Markion uses the same marker. Optionally interpret the TOC plugin's code-fence form read-only `[U]`. |
| REQ-FOLD-1 | A folder's page is found by convention, checked in order: `index.md`, `README.md`, `_index.md`, then a note named like the folder. Configurable. |
| REQ-FOLD-2 | Clicking a folder opens its page without collapsing the folder. The folder page can be hidden from the file list (setting). |
| REQ-FOLD-3 | `[[Folder]]` resolves to the folder page. Renaming a folder keeps the convention consistent (with preview). |

### 6.12 Toolbar, slash menu, commands, keymaps

| ID | Requirement |
|---|---|
| REQ-CMD-1 | Every action is a registered command with ID, label, default keybinding and an enabled-when predicate. Toolbar, menus, palette, hotkeys and slash menu dispatch commands. |
| REQ-CMD-2 | Surfaces: a configurable fixed toolbar, a floating bubble on selection, a `/` slash menu for block insertion, and a command palette showing shortcuts. |
| REQ-CMD-3 | Commands: bold, italic, strikethrough, highlight, inline code, link, wikilink, image, headings 1 to 6 and paragraph, bullet, numbered and task lists, quote, callout (type picker), code block (language), table (size picker), horizontal rule, footnote, math, indent and outdent, clear formatting. All emit standard markdown or the Obsidian dialect in Appendix A. No HTML color or font spans. |
| REQ-CMD-4 | Format toggles are idempotent and invertible: applying twice restores the original text and selection; partial overlaps and nested markers are handled; word-at-caret is used when the selection is empty. |
| REQ-CMD-5 | Hotkeys are customizable with conflict detection, platform-appropriate defaults, and a printable cheat sheet. |
| REQ-CMD-6 | A Print command prints the open note through the system print dialog, so the system's own "Print to PDF" covers PDF output (D50). `[A]` A note prints as in Reading mode (rendered headings, lists, tables, images and diagrams) in light print colors whatever the current theme, with page breaks that never split a line of text and no application chrome. Printing never changes the note. The command has a default keybinding that does not clash with the command palette. |

**Acceptance.** Every command has table-driven tests: (text, selection) in, (text, selection) out. Property tests: toggle twice is the identity; commands change only intended ranges.

### 6.13 Settings, themes, fonts, i18n

| ID | Requirement |
|---|---|
| REQ-SET-1 | Settings are TOML. Precedence: defaults, then user-global, then vault. Unknown keys are preserved. |
| REQ-SET-2 | Themes are token files: colors, typography scale, spacing, code theme. Light, dark and auto. A high-contrast theme ships. Reduced-motion and UI-scale settings exist. The visual language is defined in 6.14. |
| REQ-SET-3 | Prose, code and UI fonts are independent. Readable line length is configurable. |
| REQ-SET-4 | All user-visible strings come from message catalogs. English ships; others are contributed. The UI mirrors for right-to-left locales. Dates and numbers follow the locale. |

**Acceptance.** Theme token validation; a pseudo-locale test catches hard-coded strings; an RTL snapshot test.

### 6.14 Visual language

Owner direction (HC-8, HC-9, P11): the interface looks like a modern terminal application, not like a web or Material Design product. Simple and lightweight in appearance and in cost.

| ID | Requirement |
|---|---|
| REQ-VIS-1 | The look is modern and terminal-inspired: flat surfaces, text-led controls, hairline borders, minimal chrome, high information density, restrained motion. |
| REQ-VIS-2 | Material Design and its derivatives are excluded. The application MUST NOT use ripple or ink effects, elevation shadows, floating action buttons, large-radius tonal containers, or the Material icon set or component kits. |
| REQ-VIS-3 | The default UI font is proportional. The terminal character comes from styling (REQ-VIS-1, REQ-VIS-5): palette, hairline rules, flat text-led controls and a quiet status line, not from a monospace character grid. Chrome is not required to align to a cell grid. The UI font stays user-selectable and independent of the prose and code fonts (REQ-SET-3), so a monospace UI remains possible but is not the design target or the acceptance baseline. Code, the source view and any terminal-like panel use the code font. |
| REQ-VIS-4 | All application-drawn graphics are vector (HC-9). Icons are path data or glyphs from an outline font, drawn at any UI scale without bitmap variants. Prefer text and box-drawing characters over icons where they read clearly. |
| REQ-VIS-5 `[A]` | Themes are terminal-style palettes: background, foreground, selection, cursor, accent, and a 16-color ANSI-style set that also feeds code and diagram colors. Dark and light schemes ship, plus a high-contrast scheme. Text and control contrast meets WCAG AA. |
| REQ-VIS-6 `[A]` | No blur, backdrop, drop-shadow or gradient effects. Motion is short and optional and honors the reduced-motion setting (REQ-SET-2). |
| REQ-VIS-7 | Raster content is limited to: (a) images embedded in or attached to the user's vault, and rendered pages of PDFs in the vault (D32); (b) thumbnails and other caches derived from (a) under `.regolith/cache/`; (c) operating-system-mandated application icons (for example `.ico`, `.icns` and launcher PNGs), generated from the vector source at build time and never edited by hand; (d) test and harness output (7.4), which is never shipped. Everything else is vector. D31 (what "vector-only on screen" means) and D32 (PDF pages) settle the boundaries. |

**Acceptance.** AC-VIS-1: a CI check fails if any raster file (`png`, `jpg`, `webp`, `gif`, `bmp`, `ico`, `icns`, `tiff`) exists under `crates/` or `assets/`, other than an allowlist for build-generated OS icons. AC-VIS-2: icon and chrome goldens at 100%, 150%, 200% and 300% UI scale show no resampling artifacts. AC-VIS-3: theme token validation checks contrast ratios and required keys, including the ANSI set. AC-VIS-4: a visual review checklist, signed off by the owner, confirms none of the elements excluded by REQ-VIS-2 appear.

### 6.15 Daily notes and templates

Scope (D34): daily notes only, Obsidian-compatible. Weekly, monthly and other periodic notes and a calendar panel are non-goals.

| ID | Requirement |
|---|---|
| REQ-DAILY-1 | The command "Open today's note" opens the note for the current local date, creating it if it does not exist. Settings: folder (default the vault root), date format (default `YYYY-MM-DD`, Moment-style tokens `[U]`) and an optional template file. A slash in the format creates subfolders on demand (for example `YYYY/MM/YYYY-MM-DD`). |
| REQ-DAILY-2 | "Open daily note for a date" (typed date or picker), "Previous daily note" and "Next daily note" (the nearest existing notes by date in the configured folder and format). "Today" is computed when the command runs and never cached, so midnight rollover and timezone changes behave. |
| REQ-DAILY-3 | Creation is lazy (D35). A new daily note exists first as an unsaved buffer pre-filled from the template. The file is written on the first user edit or an explicit save, not merely because template text was inserted. Closing an untouched new daily note writes nothing. Opening a vault never creates a daily note (INV-NOWRITE). An optional "open today's note on startup" setting only opens the buffer. |
| REQ-DAILY-4 | Daily notes are ordinary notes. `[[2026-10-10]]` resolves by the normal rules (REQ-LNK-1). The date format is used only to name new notes and to find neighbours. A note whose name does not parse under the format is simply not a daily note, and nothing is ever renamed. |
| REQ-TPL-1 | The template folder is a setting. Default: `.regolith/templates/` (tracked). It may point at any vault folder (for example `Templates/`) so existing vaults work. `.obsidian/` is never read (4.4). Templates are plain markdown files. |
| REQ-TPL-2 | Variables: `{{title}}`, `{{date}}`, `{{time}}`, `{{date:FORMAT}}` and `{{time:FORMAT}}` `[U]` (the set in Obsidian's core Templates plugin; D36). Defaults: `YYYY-MM-DD` and `HH:mm`. Unknown `{{...}}` text is left as written. There is no scripting and no code execution (P4); Templater tags are not interpreted. |
| REQ-TPL-3 | Commands: "Insert template" (at the caret, one undoable transaction), "New note from template" (also in the file tree context menu), and the daily-note path above. Variables are expanded once at insertion and the result is ordinary text. |
| REQ-TPL-4 `[A]` | Inserting a template that has frontmatter into a note that already has frontmatter merges the two: existing keys win, only missing keys are added, nothing is overwritten. |
| REQ-TPL-5 | Dates and times use the local timezone. Month and weekday names follow the locale (REQ-SET-4). The template picker is a searchable list using the quick-switcher matcher (REQ-SRCH-10). |

**Acceptance.** Golden expansion over a template fixture (every variable, format tokens, bracketed literals, unknown variables, frontmatter merge). Date edge cases: DST changes, leap day, year boundary, midnight rollover while the app stays open, formats containing slashes, characters invalid in paths. AC-DAILY-1: hash the vault tree before and after "Open today's note" followed by closing the untouched buffer; identical. Invoking the command twice opens the same note. Previous and next work across gaps in the dates.

### 6.16 Graph view

Reads the link graph (REQ-LNK-2). Never writes to any note (INV-NOWRITE). Layout and filtering live in the headless `graph` crate; drawing lives in `app-ui`.

| ID | Requirement |
|---|---|
| REQ-GRPH-1 | **Global graph.** Nodes are notes. Optional node kinds: attachments, tags, and unresolved links (as ghost nodes). Edges are resolved links, with the link kind (wikilink, markdown, embed) available for filtering. Filters: text query, path or folder glob, tags, orphans on or off, attachments on or off, unresolved on or off. Color groups defined by query. Settings are stored in `.regolith/config.toml` (tracked). |
| REQ-GRPH-2 | **Local graph.** For the active note: depth 1 to N (default 1), direction (incoming, outgoing, both), follows the active note or can be pinned. Available as a pane and as a command. |
| REQ-GRPH-3 | Layout is force-directed, runs off the UI thread in the `graph` crate, is cancellable, and is deterministic for a given graph and seed. Repulsion uses a spatial approximation (Barnes-Hut or equivalent); no per-tick O(n squared) work at scale. The simulation stops when it settles. A settled graph causes no redraws and no CPU use (INV-PERF idle CPU). |
| REQ-GRPH-4 | Link changes update the layout incrementally from the previous positions. Nodes do not jump or reshuffle. |
| REQ-GRPH-5 | Drawing follows HC-9 and 6.14: filled circles, lines and text, with colors from the theme palette (REQ-VIS-5). No glow, gradient or shadow effects. Only visible nodes and edges are drawn. Labels fade in with zoom. |
| REQ-GRPH-6 | Interaction: pan, zoom, drag a node, hover to highlight its neighbors and show the link preview (BV-10), click to open the note, modifier-click to open in a new tab, split or window (6.17). Dragged and pinned positions persist in `state.toml` (untracked), never in notes. |
| REQ-GRPH-7 | Scale `[A]`: for a vault of 10,000 notes and 50,000 links, the first frame appears from a cached layout (derived data under `.regolith/cache/`, disposable) within the budget in 7.5, then refines in the background. Above a configurable node count the default view applies a filter or hides ghost and attachment nodes, and says so, instead of drawing an unreadable mass. |
| REQ-GRPH-8 | Accessibility: every graph has an equivalent list view of the same filtered data (nodes with their degree, neighbors on selection). Keyboard navigation moves between connected nodes. The accessibility tree exposes the focused node's name and degree. |

**Acceptance.** Same seed and graph give identical layout. Filters match a naive reference implementation on random graphs. Local graph at depth N matches a breadth-first reference. Incremental update moves unchanged nodes less than a set distance. A settled graph produces no frames and about zero CPU. Benchmarks meet 7.5. Goldens at several UI scales. The list view contains exactly the nodes in the drawn graph.

### 6.17 Windows and vaults

The application is one process. It can hold several vaults open, and each vault can be shown in any number of windows (D33). Per-window work is only presentation. Everything with a cost or a risk exists once per vault.

| ID | Requirement |
|---|---|
| REQ-WIN-1 | A **vault session** exists per open vault and owns: the vault model, watcher, index, git service, extraction queue and the document models. Every window on that vault is a view onto the session. The session is created when the first window opens and released, with its memory, when the last window closes. |
| REQ-WIN-2 | A document model is per file per session (4.5), shared by every tab, pane and window that shows the file. Caret and scroll are per view; the buffer, undo history and dirty state are per document. An edit in one window appears in the others at the same buffer version, with no file round trip. |
| REQ-WIN-3 | Closing a window with a dirty document that is also open elsewhere does not prompt. Closing the last view of a dirty document follows the normal unsaved-changes flow. Recovery snapshots (REQ-VLT-6) are per document and unaffected by which window is closed. |
| REQ-WIN-4 | Single instance per user. Launching the app again, or opening a vault that is already open, hands the request to the running process and opens a new window or focuses an existing one. The handoff uses an OS local-IPC endpoint keyed by the vault's canonical path, so no lock file is written into the vault (REQ-VLT-1, INV-NOWRITE) `[U]`. |
| REQ-WIN-5 | Commands: new window on this vault, open another vault in a new window or in this window, move a tab to a new window, move a tab to an existing window. Dragging a tab out to make a window SHOULD work, subject to toolkit support. There is no fixed limit on windows. |
| REQ-WIN-6 | Window layout (panes, tabs, folds, geometry) is stored per vault in `.regolith/state.toml` (untracked) as a list of windows and restored on reopen. The list of open vaults and recent vaults lives in the platform state directory, outside any vault. Position restore is best effort where the platform forbids it (Wayland compositors decide placement `[U]`). |
| REQ-WIN-7 | Vaults are isolated. Links, search, graph and tags never cross vaults, and there is no cross-vault search. Each vault has its own `.regolith/`, index and settings. |
| REQ-WIN-8 | A bulk operation (rename with links, batch image tools, restore) is a session-level operation. It takes the snapshot first, applies once, and every window on the vault updates from the same event. |
| REQ-WIN-9 | Git triggers are per vault, not per window (REQ-GIT-2). The "blur" trigger fires when no window of that vault has focus (debounced), so moving between a vault's windows takes no snapshots. |
| REQ-WIN-10 `[A]` | Memory: opening another window on an open vault adds no second index or watcher and costs at most the budget in 7.5. Closing the last window of a vault releases its index and watcher. |
| REQ-WIN-11 | Every window has its own focus, IME context, accessibility tree and scale factor, and can sit on a monitor with a different scale from another window (7.7). All windows are driven by the one UI thread and one event loop `[U]`; verify in the bake-off (E18). |

**Acceptance.** AC-WIN-1: a headless model test attaches N views to one document; edits, undo and dirty state agree at every step. AC-WIN-2: a second launch for an already open vault produces no second watcher or index and focuses or opens a window. AC-WIN-3: memory with 1, 2 and 5 windows on one vault stays within budget, and closing the last window returns the session's memory. AC-WIN-4: git snapshot triggers over scripted focus changes between three windows of one vault produce no snapshot until all lose focus. AC-WIN-5: layout round trip restores windows, panes and tabs. AC-WIN-6: a rename with link updates seen from two windows shows one consistent result. Manual: mixed-scale monitors, window restore, closing windows in every order.

### 6.18 Rich blocks and query blocks

Added 2026-10-29 at the owner's direction (D64 to D71). It reverses P4 and D27 in one narrow way: a note may carry *declarative blocks* and *query blocks*, rendered by the application from plain-text fenced code. It does not reverse the ban on executable content.

#### 6.18.1 Scope: three levels, two of them in

| Level | What | Status |
|---|---|---|
| 1 | **Declarative blocks:** diagrams, math, SVG, a safe HTML subset and charts, written as text in a fenced block and drawn by the application | **In (this release)** |
| 2 | **Query blocks:** a declarative query over the vault's index, shown live as a list, table, count, chart or task list | **In (this release)** |
| 3 | **Scripts, macros, user-defined block kinds, plugins** that run code | **Out of scope.** Not planned. Reopening it needs a new decision and a sandbox design first (D65) |

The rule that holds all of it together is **P12: a block is data, never code.** Nothing in a block runs, fetches from the network, reads a file outside the vault, or writes anything. Everything a block shows is computed from its own text, the vault index and the clock.

#### 6.18.2 What a block is

A block is a fenced code block (three or more backticks or tildes, at any container depth the Markdown parser accepts) whose **info string starts with a registered kind**. The note stays valid Markdown: every other viewer shows the fence as code, labelled with the kind.

| Kind | Source language | What it draws | Level | Notes |
|---|---|---|---|---|
| `mermaid` | Mermaid | SVG diagram | 1 | REQ-DGM-1 to REQ-DGM-5; already built |
| `$$ ... $$` | LaTeX math | SVG | 1 | REQ-DGM-4; not a fence |
| `[TOC]` | a line | live table of contents | 1 | REQ-TOC-2; already built in the model |
| `rg-svg` | SVG markup | sanitized SVG | 1 | 6.18.5 |
| `rg-html` | the HTML subset of 6.18.4 | a laid-out page fragment | 1 | D67 |
| `rg-chart` | YAML (6.18.6) | SVG chart | 1 | bar, line, area, pie, scatter |
| `rg-query` | YAML (6.18.7) | list, table, count, chart or task rows | 2 | D66 |

- **The `rg-` prefix is on purpose (D64).** A reader who fences real HTML or SVG to *show* the markup must keep seeing code. Only `rg-` kinds, plus `mermaid`, are interpreted. The prefix also keeps Obsidian's own `query` and `dataview` fences meaning what they mean there (A.8: they are not interpreted).
- The registry is closed: built-in kinds only. An unknown `rg-*` kind is shown as code with a small "unknown block" badge and is never run (D20 stands).
- After the kind, the info string may carry nothing else in this release; extra words are ignored and flagged. All options live in the block's YAML.

#### 6.18.3 Requirements

| ID | Requirement |
|---|---|
| REQ-BLK-1 | A fenced block whose info string starts with a registered kind (`mermaid`, `rg-svg`, `rg-html`, `rg-chart`, `rg-query`) is a block, at any container depth. Any other fence, including `html`, `svg`, `query` and unknown `rg-*` kinds, stays code. The note's bytes are never changed by recognizing or drawing a block. |
| REQ-BLK-2 | Reveal follows R3: with no selection endpoint inside the block, the editor shows the drawn output; with the caret or an endpoint inside, it shows the source. Output and results are never written into the note (INV-NOWRITE, INV-BLK-1). |
| REQ-BLK-3 | Blocks are drawn off the UI thread through the render service of 6.10: a request returns at once, the result arrives later, results are cached by (kind, content hash, theme, width bucket, and for queries the index version and the date), a slow block times out (default 2 s, a setting) and cancels, and a stale result stays visible with a "refreshing" mark until the new one arrives. |
| REQ-BLK-4 | Block output is vector: SVG text or a vector scene (HC-9, D31). A decoded bitmap may exist in memory while a block is on screen or being printed (D57). Nothing bitmap is stored in the cache, in the note or in the vault. |
| REQ-BLK-5 | The registry is closed (D20). There are no user-defined kinds, no includes, no imports, no expressions that call code, and no templating inside a block. |
| REQ-BLK-6 | A block's source is untrusted input. Limits: 16 KB for `rg-chart`, `rg-query` and `rg-svg`, 64 KB for `rg-html`, nesting depth 32, 2,000 elements for HTML, 5,000 data points for a chart. A block over its limit shows an error and draws nothing. |
| REQ-BLK-7 | A block never touches the network. It reads no file except images in the vault that a block names, and `data:` images within the limits of 6.18.4. External `http`, `https` and `mailto` links are drawn as links and open in the system handler only on a user click, showing the address first. |
| REQ-BLK-8 | `rg-html` is sanitized against the allowlist of 6.18.4 before it is laid out. Disallowed elements, attributes, CSS properties and URL schemes are removed, never repaired into something else, and the block shows a count of what was removed. |
| REQ-BLK-9 | `rg-svg` is sanitized against 6.18.5 before it is drawn: no scripts, no animation, no `foreignObject`, no external references. |
| REQ-BLK-10 | `rg-chart` takes the YAML of 6.18.6 and produces a deterministic SVG: the same input and theme give the same bytes. Colors come from the theme's terminal palette (REQ-VIS-5). |
| REQ-BLK-11 | The YAML used by blocks is the strict subset of 6.18.6: block and flow collections, plain and quoted scalars, comments. Anchors, aliases, tags, merge keys, multiple documents, tab indentation, duplicate keys, depth over 8 and size over 16 KB are errors with a line and column. |
| REQ-BLK-12 | Every block that fails shows its error where the block would be: a message, the line and column, and the source, so the user can fix it without leaving the note. A failing block never stops the note from opening or editing. |
| REQ-BLK-13 | Every block has a text alternative for assistive technology: a `title` or `alt` key if given, otherwise a generated summary ("Chart: bar, 3 series, 12 points"). Query results are exposed as a list or a table with roles, not as a picture. |
| REQ-BLK-14 | Printing draws blocks at print size with the same renderers (D69). A block that fits on a page is not split; a wider one is scaled to the page width. `rg-html` may be a bitmap at print resolution (D57); charts, SVG and diagrams stay vector. |
| REQ-BLK-15 | The parsers and sanitizers of blocks (YAML subset, SVG, HTML, query, chart) never panic and finish in bounded time on any input. They are fuzzed, and they are property-tested against the invariants of 6.18.8. |
| REQ-BLK-16 | The slash menu offers each block kind with a small valid starter (like REQ-DGM-3), and a command "Insert block" exists for each kind. |
| REQ-BLK-17 | The editor engine adapter exposes a **fenced-block provider** hook (D68): given the kind and source, the width and the theme, it returns a view and its height, or `None` to leave the fence as code. |

#### 6.18.4 The safe HTML subset (`rg-html`)

The allowlist below is the whole of what is accepted. Anything not listed is removed. It is enforced by our own sanitizer after a standards-compliant HTML parser (candidate: `ammonia`, built on html5ever; D67), never by the layout backend.

| Part | Allowed |
|---|---|
| Elements | `div span p br hr h1 h2 h3 h4 h5 h6 ul ol li dl dt dd table caption colgroup col thead tbody tfoot tr th td strong b em i u s code kbd samp pre blockquote sub sup small mark abbr a img figure figcaption details summary` |
| Removed with their content | `script style iframe object embed applet form input button select textarea label link meta base template noscript svg math audio video source track canvas` |
| Attributes | `title lang dir id` on any element; `colspan rowspan scope` on `td th`; `start reversed` on `ol`; `href` on `a`; `src alt width height` on `img`; `open` on `details`; `style` (filtered below). No `class`, no `on*` attribute, no `data-*`, no `srcset`. |
| `style` properties | `color background-color border border-width border-style border-color border-radius padding margin` (and the side variants), `width min-width max-width height min-height`, `display` (`block inline inline-block flex none`), `flex flex-direction flex-wrap flex-grow flex-shrink gap justify-content align-items align-self`, `font-size font-weight font-style font-family` (generic families only: `serif sans-serif monospace`, and `inherit`), `line-height letter-spacing text-align text-decoration text-transform white-space vertical-align`, `overflow` (`visible hidden`), `opacity`. |
| Values | lengths in `px em rem % pt`; colors as `#rgb #rrggbb rgb() hsl()` or a named color; the theme variables `var(--rg-bg)`, `--rg-fg`, `--rg-muted`, `--rg-accent`, `--rg-border`. No `url()`, no `calc()`, no `!important`, no other `var()`, no `@` rules, no `expression`. |
| `a[href]` | `#anchor`; a vault-relative path (resolves like a Markdown link); `http`, `https`, `mailto` (REQ-BLK-7). No `javascript:`, no `data:`, no other scheme. |
| `img[src]` | a vault-relative path to a PNG, JPEG, WebP, GIF or SVG file; or `data:image/png`, `jpeg`, `webp`, `gif`, `svg+xml` up to 512 KB each, 4 MB per block. No `http` images: no tracking pixels. SVG images go through the sanitizer of 6.18.5. |
| Default look | The block inherits the theme: text color, font, link color and background come from the tokens. A block draws on the note's background and never paints outside its box. |

#### 6.18.5 SVG sanitization (`rg-svg` and SVG images)

Allowed elements: `svg g defs title desc path rect circle ellipse line polyline polygon text tspan textPath linearGradient radialGradient stop clipPath mask pattern symbol use marker image`. Removed with content: `script foreignObject animate animateMotion animateTransform set style a switch`. Attributes: presentation attributes and geometry only; no `on*`; `href` only as `#id` (for `use`, gradients, clip and mask) or, on `image`, a vault path or a permitted `data:` URI. `style` attributes follow the CSS filter of 6.18.4. Text uses theme fonts: no `@font-face`, no external fonts. Size limit 16 KB for the block; decoded size and element count are bounded as in REQ-BLK-6.

#### 6.18.6 The chart block (`rg-chart`) and the YAML subset

```yaml
type: bar                  # bar | line | area | pie | scatter
title: Notes per month
x: { label: Month }
y: { label: Notes, min: 0 }
labels: [Jan, Feb, Mar]
series:
  - name: 2026
    values: [12, 18, 15]
```

- Keys: `type` (required), `title`, `alt` (the text alternative), `x` and `y` (`label`, `min`, `max`, `ticks`, `format`: `number`, `percent`, `date`), `labels` for the category axis, `series` (a list of `name` and `values`, or for `scatter` `points: [[x, y], ...]`), `legend` (`auto`, `top`, `bottom`, `none`), `height` (120 to 800, default 240), `stacked` (bar and area).
- Axis ticks use "nice" numbers: the step is 1, 2 or 5 times a power of ten, giving 4 to 8 ticks. Number formats follow the locale (D58).
- Colors cycle through the terminal palette tokens (REQ-VIS-5). The SVG has a `<title>` and `<desc>` from the text alternative.
- **The YAML subset** (REQ-BLK-11) is the same for `rg-chart` and `rg-query`: block mappings and sequences by two-space or deeper indentation (never tabs), flow `[a, b]` and `{k: v}`, plain, single- and double-quoted scalars, `#` comments. Scalars are string, integer, float, `true` and `false` only (no `yes` or `no`), and `null` or `~`. Dates are strings, read by the field that expects a date. It lives in `md-syntax` next to the frontmatter reader and returns line and column in every error.

#### 6.18.7 The query block (`rg-query`)

```yaml
from: tasks
where:
  status: open
  due: { before: today+7d }
  tags: { contains: work }
sort: [due, -priority]
group: due:week
limit: 100
view: tasks
```

A query is **data**: a source, a filter, an order, a grouping and a view. It has no variables, no functions, no loops and no user-defined fields (P12, D66). It is evaluated by `blocks::query` over the index; it reads nothing else.

**Keys.** `from` (required), `where`, `sort`, `group`, `limit`, `columns`, `view`, `chart`, `title`, `alt`, `empty` (text shown when nothing matches). An unknown key is an error that names the closest known key.

**Sources and fields.** Fields marked [A] may need an extension of the index; the next session checks the index before promising them.

| `from` | One row per | Fields |
|---|---|---|
| `notes` | note | `path name folder title ext modified size tags aliases props.<key> links_out links_in orphan headings open_tasks unresolved_links words`[A] |
| `tasks` | task line | `text status done open due start scheduled created done_date priority tags recurrence path name folder line heading`[A] |
| `links` | link | `source target resolved kind embed fragment broken` |
| `tags` | tag | `tag count notes` |
| `headings` | heading | `text level path` |
| `view:<name>` | row of a saved task view | the fields of `tasks`; the saved view of REQ-TASK-5 is the filter, and the block's own keys refine it |

**Predicates.** `where` is a mapping of field to condition; all conditions must hold (and). A condition is a bare value (equals) or a one-key mapping `{op: value}`: `is not in not_in contains starts_with ends_with matches lt lte gt gte between before after exists empty`. `contains` on a list tests membership; on text, a substring. Text comparison folds case and Unicode normalization (the quick switcher's folding). `matches` takes a regular expression of the index's own engine (bounded, no backtracking explosion). Combinators: `and:`, `or:` and `not:`, each taking a list of conditions (or one condition for `not`).

**Dates.** A date is an ISO date (`2026-10-29`), or `today`, `tomorrow`, `yesterday`, `now`, optionally with an offset (`today+7d`, `today-2w`, `today+1m`, `today+1y`), or `start_of_week`, `end_of_week`, `start_of_month`, `end_of_month`, `start_of_year`, `end_of_year` (the week starts per the locale, D58). The time zone is local. Dates are resolved once per evaluation from one clock reading.

**Order, grouping, aggregates.** `sort` is a list of fields, `-` for descending, stable, missing values last, text by the folded order. `group` takes one field, with a date bucket as `field:day|week|month|year`. Aggregates are exactly `count`, and `sum`, `min`, `max`, `avg` of one numeric field; they are allowed in `view: table` and `view: chart` with `group`, and in `view: count`. There is nothing else.

**Views.** `list` (default: one line per row, notes as links, tasks as text), `table` (`columns:` a list of fields or aggregates, with optional `{field: due, label: Due}`), `count` (one number), `chart` (`chart:` takes `type`, `x` and `y` as in 6.18.6; `x` is the group, `y` an aggregate), `tasks` (task rows with checkboxes). Every view that truncates says so: "Showing 200 of 1,432".

**Bounds.** `limit` defaults to 200 and is at most 5,000. Evaluation scans at most 200,000 rows and has a time budget of 250 ms on the 10,000-note fixture; past either, it returns what it has and says "partial result". Evaluation is cancelable and runs off the UI thread.

**Where it lives.** `blocks::query` parses the YAML, checks every field and type against the source, plans a scan (using index tables and, for tasks, the saved-view filter code of `tasks`), and returns a `QueryResult` of typed rows plus the truncation facts. `app-ui` draws it with native widgets: results are text and controls, not a picture.

**Interaction.** Clicking a note opens it; clicking a task or a heading opens the note at that line. In `tasks` view the checkbox toggles the task by the verified one-line edit of REQ-TASK-6, the only write a block can cause, and only on an explicit click. Everything else is read-only.

**Compatibility.** Dataview, Tasks and Obsidian `query` fences are not interpreted (A.8). There is no importer in this release.

| ID | Requirement |
|---|---|
| REQ-QRY-1 | A fenced block `rg-query` holds a query in the YAML subset (REQ-BLK-11). The keys are `from where sort group limit columns view chart title alt empty`; an unknown key is an error naming the closest known key; `from` is required. |
| REQ-QRY-2 | The sources are `notes`, `tasks`, `links`, `tags`, `headings` and `view:<name>`, with the fields of 6.18.7. A field that does not exist for the source, or a value of the wrong type for a field, is an error at the key, with the line and column. |
| REQ-QRY-3 | `where` accepts a bare value or `{op: value}` with the operators `is not in not_in contains starts_with ends_with matches lt lte gt gte between before after exists empty`, combined by `and`, `or` and `not`. Text comparison folds case and Unicode normalization. |
| REQ-QRY-4 | Date values accept ISO dates and the relative forms of 6.18.7, resolved once per evaluation in the local time zone, with the week start of the locale. |
| REQ-QRY-5 | `sort` is stable with ascending and descending keys and missing values last; `group` takes one field or a date bucket; the aggregates are `count`, `sum`, `min`, `max`, `avg` and nothing else. |
| REQ-QRY-6 | The views are `list`, `table`, `count`, `chart` and `tasks`. A truncated result says how much was shown out of how much. An empty result shows the `empty` text or a default sentence. |
| REQ-QRY-7 | `limit` defaults to 200 and cannot exceed 5,000. An evaluation that exceeds its scan or time budget returns a partial result and says so. Evaluation is cancelable and never blocks the UI thread. |
| REQ-QRY-8 | A query result is a pure function of the query text, the index version and the clock reading. The same inputs give the same rows in the same order. |
| REQ-QRY-9 | Results update when the index changes (debounced 250 ms) and when the date changes, without the user doing anything and without writing to the note. |
| REQ-QRY-10 | Clicking a row opens its note at the right place. In `tasks` view the checkbox toggles the task by the verified edit of REQ-TASK-6; no other action in a block writes. |
| REQ-QRY-11 | `from: view:<name>` uses a saved task view (REQ-TASK-5) as the filter, so the saved views panel and the query block share one engine. A missing view is an error that lists the saved views. |
| REQ-QRY-12 | A query reads only the index. It reads no note body at evaluation, no file, no network, and it cannot reach any value outside the fields of its source. |
| REQ-QRY-13 | The query parser and evaluator agree with a naive reference implementation on generated vaults and generated queries (differential test), and never panic or exceed their budgets on any input. |
| REQ-QRY-14 | Query results are exposed to assistive technology as a list or a table with roles, with the row and column counts announced. |

#### 6.18.8 Threat model and invariants

Notes arrive by sync, git, shared folders and downloads, so every block is written by someone who may not be the user. The defence is that blocks cannot *do* anything.

| Threat | Defence |
|---|---|
| Script or event handler in HTML or SVG | Allowlist sanitizer; the layout backend never receives a script, an `on*` attribute or a disallowed element (REQ-BLK-8, REQ-BLK-9) |
| Tracking or data leak through an image, link prefetch or font | No network at all; `http` images are removed; links open only on a click, with the address shown (REQ-BLK-7) |
| Reading private files | Only vault images named by a block; paths are resolved inside the vault; no `file:` scheme |
| Denial of service through a huge or hostile block | Size, depth, element and point limits; time budgets; cancellation; parsers fuzzed (REQ-BLK-6, REQ-BLK-15, REQ-QRY-7) |
| YAML tricks (anchors, aliases, tags, merge keys) | Rejected by the subset parser (REQ-BLK-11) |
| A query that changes data | There are no write operations; the one write is a user-clicked task toggle by the verified edit (REQ-QRY-10) |
| Query as a covert reader of other notes' text | Queries see index fields only, never note bodies (REQ-QRY-12) |

- **INV-BLK-1.** Recognizing, drawing, caching or printing a block never writes a file and never opens a network connection. A test hashes the vault tree and counts sockets across a session that draws every block kind.
- **INV-BLK-2.** For every input, the output of the HTML and SVG sanitizers contains only allowlisted elements, attributes, properties, values and URL schemes. A property test over generated and fuzzed input checks the output against the allowlist.
- **INV-QRY-1.** `evaluate(query, index_version, clock)` is deterministic, performs no I/O, and respects its budgets; with no budget hit, it equals the naive reference.

#### 6.18.9 Editor integration

- **`editor-core`** gets one decoration per block, in the pattern of `[TOC]`: `DecorationKind::BlockWidget(WidgetKind::Svg | Html | Chart | Query)`, with `Mermaid` already there. The `[TOC]` line, `$$` math and the `rg-*` fences all follow R3. Whether a fence is a block is decided by the registry constant in `md-syntax` (the editor core has no dependency on `blocks`).
- **The engine gap (D68).** zorite-editor 0.11 has providers for Mermaid, math, images, chips and `![[embeds]]`, and none for an arbitrary fenced block, so `rg-chart`, `rg-html`, `rg-svg`, `rg-query` and `[TOC]` cannot be drawn by it today. The remedy is a small hook: `set_block_provider(kind, |source, width, theme| -> Option<(AnyView, Pixels)>)`. It is carried as a patch against the pinned zorite-editor release, vendored under `third_party/`, and offered upstream. Returning an `AnyView` (not a bitmap) lets query results be native, interactive widgets.
- **`app-ui`** implements the provider for each kind: charts, SVG and HTML as pictures held in memory (D57); queries as native views built from `QueryResult`.
- **`editor-ui`** carries the hook through its adapter and keeps the headless accessibility description (REQ-BLK-13) for tests.

#### 6.18.10 Printing (REQ-CMD-6, REQ-BLK-14, D69)

The print pipeline is: the note's blocks and text are laid out into pages by the pagination model of `app-ui` (`paginate`, already built); each page becomes PDF content; the PDF goes to the system print dialog. Blocks are drawn at print size by the same renderers. The choice of PDF writer, `typst` or `krilla`, is a bake-off (E-PRINT) with a fixed test note (a table, code, a Mermaid diagram, a chart, an `rg-html` block, a query result). On Linux the dialog is the XDG print portal through `ashpd`, which is already in the dependency tree; Windows follows the platform plan of D48. HTML to a browser is not used (D50).

#### 6.18.11 Performance budgets and acceptance

| Budget | Value |
|---|---|
| `rg-query` on the 10,000-note fixture | cold ≤ 250 ms (p95); warm (cached) ≤ 20 ms |
| `rg-chart` with 1,000 points to SVG | ≤ 50 ms |
| `rg-html` sanitize and lay out, a typical block (2 KB) | ≤ 100 ms |
| A note with 20 blocks | opens to first paint within the budget of REQ-ED-9; blocks fill in as they finish |
| Sanitizer or parser on a 64 KB hostile input | ≤ 200 ms and no panic |

- **AC-BLK-1:** golden tests per kind: a fixture note with one block of each kind produces the expected SVG (charts, SVG) or the expected sanitized tree (HTML); text after the sanitizer matches the allowlist (INV-BLK-2).
- **AC-BLK-2:** the hostile corpus, a folder of hand-written and fuzz-found inputs (script tags, `javascript:` links, `url()` in CSS, `data:` bombs, deep nesting, YAML anchors, huge numbers, invalid UTF-8), is drawn without a panic, a write, a network call or a budget overrun.
- **AC-BLK-3:** hash the vault tree and the note before and after drawing every kind; identical (INV-BLK-1).
- **AC-BLK-4:** drawing the same block twice, and after a restart, gives the same bytes (REQ-BLK-10); a theme change redraws every block (REQ-DGM-2 pattern).
- **AC-BLK-5:** the screen-reader walkthrough (7.3) gains steps for a chart, a table result and a task result.
- **AC-QRY-1:** a query corpus (`fixtures/queries/`): each file holds a query, a vault name and the expected rows; the evaluator matches on the generated vault of `testkit`.
- **AC-QRY-2:** differential test: for random vaults and random queries from the grammar, the evaluator equals a naive reference that scans every row with plain Rust predicates (as `req_grph_1_filters_match_a_naive_reference` does for graph filters).
- **AC-QRY-3:** error corpus: every kind of mistake (unknown key, wrong type, bad date, missing `from`, deep YAML) gives one stable message with the right line and column.
- **AC-QRY-4:** task toggle from a result row changes exactly one line of exactly one note (REQ-TASK-6's test, driven from a result).
- **AC-QRY-5:** a midnight rollover with the app open refreshes a `today` query (REQ-QRY-9), tested with a fake clock.

#### 6.18.12 Work packages for the next session

The next session codes from this section, `docs/contributor/interfaces/blocks.md`, and the pending stubs (`crates/blocks/tests/acceptance_pending.rs`). It follows AGENTS.md: the agent never runs cargo (D54); the owner runs `cargo` and sends logs. Do the packages in order; each ends with its tests passing on the owner's machine before the next starts.

| WP | Work | Where | Done when |
|---|---|---|---|
| 0 | Skeleton and rules. The crate `blocks` exists empty (`crates/blocks`). Add its row to the allowed-dependency table in `scripts/check_arch.py`; confirm `scripts/gen_pending_stubs.py` maps `BLK` and `QRY` to `blocks`; add `test-vault/blocks/` notes | `scripts/`, `crates/blocks` | `check_arch.py` and `check_traceability.py` pass |
| 1 | The YAML subset: `parse_yaml(text) -> Result<Yaml, YamlError>` with line and column, the limits of REQ-BLK-11, and the block-kind registry constant `BLOCK_KINDS` and `block_kind(info) -> Option<&'static str>` | `md-syntax` | REQ-BLK-1 (recognition), REQ-BLK-11 tests; a fuzz target; the frontmatter reader reuses nothing that changes its spans |
| 2 | `rg-chart`: spec types, validation, deterministic SVG with nice ticks, palette from tokens | `blocks::chart` | REQ-BLK-10, AC-BLK-1 chart goldens |
| 3 | Sanitizers: SVG (6.18.5) and HTML (6.18.4, parser plus our CSS filter); the hostile corpus | `blocks::sanitize` | REQ-BLK-8, REQ-BLK-9, INV-BLK-2, AC-BLK-2 |
| 4 | Query front end: spec types, parser from YAML, validation of fields and types per source, date expressions, error messages with suggestions | `blocks::query::{spec,parse,dates}` | REQ-QRY-1 to REQ-QRY-4, AC-QRY-3 |
| 5 | Evaluator: a `QuerySource` trait over the index and tasks tables; adapters in `blocks` using `index` and `tasks` (and any new index accessors, added in `index` with their own tests); scan and time budgets; cancellation | `blocks::query::eval`, `index` | REQ-QRY-5, REQ-QRY-7, REQ-QRY-8, REQ-QRY-12, REQ-QRY-13, AC-QRY-1, AC-QRY-2 |
| 6 | Result model and views: list, table, count, chart (reusing WP 2), tasks; truncation facts; text alternatives | `blocks::query::result` | REQ-QRY-6, REQ-QRY-14, REQ-BLK-13 |
| 7 | Editor core: `WidgetKind::{Svg, Html, Chart, Query}`; decorations for registry fences (the `[TOC]` code in `decor.rs` is the pattern); reveal rules; no change to text | `editor-core` | REQ-BLK-2 tests, in the pattern of `req_toc_2_*` |
| 8 | Engine hook: the patch for `set_block_provider`, vendored and pinned; adapter in `editor-ui`; the block provider in `app-ui`; connection to the render service (6.10); the `[TOC]` widget through the same hook | `third_party/`, `editor-ui`, `app-ui` | REQ-BLK-3, REQ-BLK-17; the owner sees a chart, a query and a TOC in the window |
| 9 | Live results: index version subscription, 250 ms debounce, midnight refresh; click-through; task toggle through REQ-TASK-6 | `app-ui`, `blocks` | REQ-QRY-9, REQ-QRY-10, REQ-QRY-11, AC-QRY-4, AC-QRY-5 |
| 10 | HTML layout backend bake-off E-HTML: Blitz against a minimal own layout of the subset, on the same 20 sample blocks; pick, record in D67, implement behind the `HtmlRenderer` trait | `render-diagrams` | REQ-BLK-8 end to end; D67 decided |
| 11 | Insert commands and slash starters for every kind; settings (`blocks.timeout_ms`, `blocks.query.limit_default`) | `app-model`, `app-ui` | REQ-BLK-16 |
| 12 | Print bake-off E-PRINT (`typst` against `krilla`), then the pipeline and the Linux portal dialog | `app-ui` | REQ-CMD-6, REQ-BLK-14; D69 decided |
| 13 | Performance, fuzz and invariant suites; the screen-reader walkthrough steps; user guide pages for each kind | `testkit`, `docs/` | 6.18.11 budgets met; INV-BLK-1; AC-BLK-3 to AC-BLK-5 |

**Things the next session must know.**
- `render-diagrams` already has the `Renderer` trait, the caching service, `MermaidBackend` (feature `mermaid`) and fixtures in `fixtures/mermaid-official/`. Charts and sanitized SVG do not need a backend: they are our own code producing SVG text.
- `editor-core` already draws `[TOC]` as `WidgetKind::Toc` from the `TocMarker` node (`decor.rs`); that is the template for WP 7.
- The window is `crates/app-ui/src/window.rs` (feature `window`); the app writes its own per-run log to `Logs/` (`applog.rs`); every new window action should log through it.
- zorite-editor 0.11.2 exposes `set_block_mermaid_provider`, `set_embed_provider` (returns an `AnyView` and a height), image, chip and math providers; read its `API.md` on docs.rs before WP 8.
- `tasks` already has the filter, group and sort of saved views (TOML in `.regolith/views/`) and the verified one-line toggle (REQ-TASK-6). Reuse them; do not write a second task engine.
- The pending stubs fail by design (`ACCEPTANCE PENDING`); `scripts/test_summary.py` separates them from real failures.

#### 6.18.13 State after the implementation session of 2026-11-02

Written by the agent that did the work packages of 6.18.12 without running cargo (D54). Everything below is **written, not compiled** (`[U]`): the owner runs `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`, and sends the logs. Expect compile errors; they are mechanical.

| WP | State | Where |
|---|---|---|
| 0 | Done. `blocks` is in `crate-graph.toml` (dependencies: `md-syntax`, `index`, `tasks`, `render-diagrams`; used by `app-ui` and `app`), `gen_pending_stubs.py` maps `BLK` and `QRY`, the three scripts find the specification in the repository root or its parent, `test-vault/blocks/` exists | `scripts/`, `docs/contributor/` |
| 1 | Done. `parse_yaml`, `BLOCK_KINDS`, `block_kind`, `block_info`, `find_blocks`, `block_source`. The fuzz target is a seeded mutation test; a cargo-fuzz target is not written | `md-syntax` (`yaml.rs`, `registry.rs`) |
| 2 | Done. Chart goldens are compared when `crates/blocks/tests/golden/chart_bar.svg` exists; create it once with `REGOLITH_UPDATE_GOLDEN=1` and commit it | `blocks::chart` |
| 3 | Done, with D72 (own tokenizer). The hostile corpus is in the tests | `blocks::sanitize` |
| 4 | Done. Corpus: `fixtures/queries/errors/` | `blocks::query::{spec,dates,schema}` |
| 5 | Done. `QueryData` trait, `IndexData` over `&dyn Index`, `MemoryData`; D74 | `blocks::query::{data,eval}`, `index` |
| 6 | Done. Result model, views, truncation notice, text alternatives, announcements. Corpus: `fixtures/queries/` | `blocks::query::eval`, `blocks::block` |
| 7 | Done with D75. `WidgetKind::Block(kind)` for the registry's kinds | `editor-core` |
| 8 | **Not done.** The patch of zorite-editor for `set_block_provider` needs its source and a build | `third_party/`, `editor-ui`, `app-ui` |
| 9 | Logic done: `RefreshPlan`, row targets, the verified toggle driven from a result, saved views. Subscription to index versions, click-through and the checkbox in the window are not done | `blocks`; `app-ui` |
| 10 | **Not done.** The bake-off E-HTML needs a build and the 20 sample blocks rendered by two backends. D67 stays open for the layout; the sanitizer part of D67 is decided as D72 | `render-diagrams` |
| 11 | Done for commands and starters (`block_insert_commands`, `block_insert_text`, `STARTERS`). The settings `blocks.timeout_ms` and `blocks.query.limit_default` are not added to `app-model` | `app-ui`, `blocks` |
| 12 | **Not done.** The bake-off E-PRINT needs a build. `plan_print` (placement) is done and tested | `app-ui` |
| 13 | Partly done: property and hostile-corpus tests, the invariants INV-BLK-1 and INV-BLK-2, the performance guard in the tests. The benchmark runs of 6.18.11, the screen-reader steps and the user guide pages are not done | `blocks`, `docs/` |

What is left is listed in `HANDOFF.md`: each pending stub (`acceptance_pending.rs`) says what remains of its requirement.

---

## 7. Quality, testing and verification

The strategy is "make correctness checkable by the builder." Whether the builder is a person or an agent, anything that cannot be checked automatically needs a scheduled human pass (7.7).

### 7.1 Test layers

| Layer | What | Tools (suggested) |
|---|---|---|
| Unit | Pure functions: transforms, parsers, display map, recurrence math, query parsing | built-in test harness, table-driven |
| Property | Round-trip, mapping and idempotence invariants over random inputs | proptest or equivalent |
| Golden (data) | Decoration and display-map output serialized for fixed inputs | snapshot testing |
| Golden (image) | Editor and widget rendering to PNG via a software rasterizer | headless harness (7.4) |
| Integration | Vault on temp dirs, git on temp repos, watcher storms, search on fixture vaults | temp directories, bare repos |
| Fault injection | Kill or fail at each step of the save protocol and of snapshot creation | testkit |
| Fuzz | Parsers, transforms, paste converters, link rewriters | cargo-fuzz or equivalent |
| Soak | Long randomized edit sessions against a simple model oracle | testkit |
| Benchmarks | Parse, display map, layout, search, index, snapshot; scripted end-to-end scenarios | criterion plus frame-time capture |
| Manual | IME, screen readers, platforms, feel | checklists (7.7) |

### 7.2 Invariants

Each has at least one property or integration test and is also exercised by soak and fuzz runs.

| ID | Invariant |
|---|---|
| INV-RT-1 | Open then save without edits: byte-identical, and no write occurs at all (mtime untouched). |
| INV-RT-2 | Any edit sequence followed by undoing all of it yields the original bytes. |
| INV-RT-3 | A formatting command changes only its intended byte ranges (diff-bounded). |
| INV-NOWRITE | The app never writes a note the user did not edit. Operations that edit other notes (rename with links, batch tools) show exactly what will change first. |
| INV-ED-1 to 6 | Display map invariants (5.6). |
| INV-GIT-1 | Snapshots never change the index, HEAD, current branch or working tree. |
| INV-ATOMIC | A crash during save leaves the old or the new content, never a mixture. |
| INV-INDEX | After the watcher settles, the index reflects the filesystem. A rebuild yields identical results. |
| INV-HTML | Rendering never executes script or fetches network resources without consent. |
| INV-ARCH-1 | Core crates build and test with no GUI toolkit and no GPU. |
| INV-WIN-1 | A file has at most one document model per vault session; all views of it observe the same buffer version. |
| INV-WIN-2 | At most one app process per user holds a given vault open. Closing a window never discards unsaved changes without the normal prompt. |
| INV-PERF | Performance budgets hold (7.5). |

### 7.3 Fixtures and corpora

1. CommonMark and GFM specification examples (for the parse layer).
2. Obsidian syntax fixtures written from Obsidian's documentation (Appendix A).
3. Pathological markdown: deep nesting, huge tables, a 1 MB single line, 50,000 headings, unmatched delimiters, ZWJ emoji, RTL, CJK, control characters, mixed CRLF, BOM.
4. Deterministic generators for synthetic vaults of 1k, 10k and 50k notes with links, tags, tasks, images and PDFs.
5. The owner's real vault, as a private corpus that is never committed: open every note, no panics, no writes, parse within budget, round-trip identical.
6. At least two public Obsidian-style vaults (license-checked).
7. Real clipboard payloads from spreadsheet apps (6.6).
8. A Mermaid corpus (6.10) and a PDF corpus (6.8).

### 7.4 Headless rendering harness

- Render editor and widget state to PNG with a software rasterizer, so CI needs no GPU. These PNGs are test output only and are never shipped, so HC-9 does not apply to them. `[V]` writ ships a headless rasterizer used by its golden-image harness; use it as a reference design.
- Bundle test fonts for determinism. Disable subpixel anti-aliasing in goldens. Compare with a small tolerance plus a perceptual metric.
- A documented update workflow regenerates goldens; changed goldens require human review.
- The same harness lets an automated builder look at its own output.
- Synthetic input injection (keys, mouse, IME events) goes through the adapter's test hooks (5.11).

### 7.5 Performance budgets

Proposed. The owner confirms or changes them in Gate 0, which also defines the reference hardware.

**Reference environment (D37).** Primary development, bake-off and performance platform: Fedora 44 with KDE Plasma, the owner's daily driver (Fedora 44 ships Wayland as the only default session `[V]`; an X11 session may still be installable from the repositories `[U]`, and XWayland covers X11 clients either way). Windows 11 is tested in a virtual machine with GPU passthrough, so it has a real GPU. No macOS hardware is available (R22). Reference machine as reported by the owner: NVIDIA GeForce RTX 3060 Mobile with 6 GB, 32 GB of RAM, and an Intel Core i7 with integrated graphics. That is a hybrid-graphics system, so GPU adapter selection matters (REQ-PERF-1, E19). The exact CPU model and storage are to be recorded in Gate 0.

| Metric | Budget |
|---|---|
| Cold start to interactive, empty vault | at most 400 ms |
| Cold start to interactive, 10k-note vault, warm cache | at most 1.0 s |
| Open a typical note (up to 50 KB) | at most 50 ms |
| Open a 1 MB note | at most 300 ms |
| Key-to-frame latency, p99, 1 MB note | at most 16 ms |
| Scroll | 60 fps with 20 images and 10 diagrams in range |
| Search as you type, p95, 50k notes | at most 50 ms |
| Quick switcher keystroke, p95, 50k notes | at most 16 ms |
| Full index build, 10k notes | at most 60 s, UI stays responsive |
| File change to searchable | at most 1 s |
| Idle RSS, 10k-note vault, one note open | at most 150 MB. Reference point: Zorite reports about 135 MB at 10k pages and 86 MB empty on a development Mac `[V]`, author-reported |
| Idle CPU | under 1% |
| Idle CPU with a settled graph on screen | under 1% (no redraws while nothing changes) |
| Global graph, 10k notes and 50k links: first frame from cached layout | at most 500 ms `[A]` |
| Graph pan and zoom at that size | 60 fps target, 30 fps floor `[A]` |
| Additional window on an already open vault | at most 20 MB RSS `[A]` |
| "Open today's note", excluding file creation | at most 100 ms `[A]` |
| Git status refresh, 10k files | at most 300 ms |
| Autosave snapshot, 10k files, one changed | at most 500 ms |

A GPU-rendered application carries baseline overhead (drivers, glyph atlases), so "a fraction of Obsidian" is the honest claim, not "a few megabytes".

**REQ-PERF-1 `[A]`.** On a system with more than one GPU, the application selects the low-power adapter (for example the integrated GPU) by default, so a notes app does not wake a discrete GPU. A setting overrides the choice. If no suitable GPU or Vulkan driver is present, it falls back to software rendering and says so (R5). **Acceptance.** AC-PERF-1: on the reference machine, idle and typing sessions leave the discrete GPU in its low-power state, verified with the vendor's tools. AC-PERF-2: forcing the discrete GPU and forcing software rendering both work.

### 7.6 Fuzz, soak, differential

- **Fuzz:** every parser, transform, paste converter and link rewriter for crash-freedom and invariant preservation.
- **Soak:** random sequences of typing, commands, undo, redo, paste, widget edits, reloads and reveal changes against a model oracle for at least 24 hours nightly.
- **Differential:** compare block structure from the editor parser against pulldown-cmark or comrak across all corpora. Record accepted deviations in the repository; unexplained ones fail the build.

### 7.7 Manual QA matrix

| Axis | Cases |
|---|---|
| OS and display | Linux Wayland and Linux X11 (Fedora 44 KDE first); Windows 11 once it is a target (D48) |
| Scale | 100%, 150%, 200%, mixed-DPI multi-monitor |
| IME | Japanese, Chinese (Pinyin), Korean, plus a dead-key layout |
| Screen reader | Orca on Linux; NVDA or Narrator on Windows 11 once it is a target (D48) |
| Windows and vaults | Several windows on one vault and windows on different vaults; windows on monitors with different scale factors; layout restore; closing windows in every order; second launch handoff |
| Input | Keyboard-only run of every feature; touchpad and mouse; high-contrast; reduced motion |
| Feel | Typing, scrolling and selection in a long note; reveal transitions |
| Data safety | Kill the process mid-edit and mid-save; unplug a network drive; disk full |

### 7.8 Continuous integration

Formatting and lint with warnings denied; dependency license and advisory checks; unit, property, golden and integration tests on all three OSes; headless golden tests on Linux; nightly fuzz, soak and benchmarks with regression thresholds; release builds; third-party notices generation.

---

## 8. Build plan

One release. Gates are internal checkpoints that order the work. Passing a gate does not ship anything.

### 8.1 Gates

| Gate | Purpose | Exit criteria |
|---|---|---|
| **0. Foundations** | Remove uncertainty; make the work checkable | Appendix B facts re-verified. Every decision in section 10 resolved or defaulted and logged. Reference hardware and budgets fixed. Interface contracts for every crate boundary written. Repository, CI, fixtures and golden harness running. Every REQ has acceptance tests, failing. |
| **1. Kill-switch** | Prove live preview is achievable in native Rust | Validation of the provisional engine (D1, procedure in 5.12) complete with evidence archived, or the fallback D17 decided by the owner. Engine-independent crates proceed in parallel: `text-buffer`, `md-transforms`, `vault-core`, and the index-and-export tier of `md-syntax` with the Obsidian scanner. The editor-tier parser and `editor-core` follow the engine choice (D1, D3). |
| **2. Build** | Implement every feature against the frozen interfaces | All workstreams (8.2) green on their own acceptance tests. |
| **3. Integrate** | Cross-feature behavior and hardening | Rename updates links, search and snapshots together; fault-injection and fuzz suites green; performance pass; accessibility pass; platform QA. |
| **4. Dogfood** | Reality check | DOD-6 and DOD-7 met on the owner's vault; bug bash; license audit; packaging. |
| **5. Release** | | All DOD items met. |

### 8.2 Workstreams (Gate 2)

Independent streams that can run in parallel, each owning crates and tests. Interfaces are frozen at Gate 0; changes go through the decision log.

| ID | Stream | Scope |
|---|---|---|
| WS-A | Editor and widgets | Engine integration, tables, images, callouts, code, math, Mermaid, embeds, properties, toolbar behavior |
| WS-B | Vault and links | Watcher, atomic I/O, recovery, link graph, rename, properties, folder notes, daily notes and templates (6.15) |
| WS-C | Search and extraction | Index, quick switcher, exact mode, text extraction, OCR |
| WS-D | Versioning | Snapshots, checkpoints, history, sync, conflict resolver |
| WS-E | Tasks | Parser, recurrence, panel, saved views |
| WS-F | Media and PDF | Image pipeline, batch tools, image editor, SVG and draw.io, PDF viewer and annotations |
| WS-G | Shell | Panes, tabs, tree, palette, settings, themes, i18n, accessibility plumbing, packaging, vault sessions and multi-window (6.17) |
| WS-H | Graph | `graph` crate, layout, filters, local and global views, list view (6.16) |

Typical parallelism is bounded by how many streams one person can review. Start with three to five.

### 8.3 Stop-the-line conditions

Work on features stops until resolved if any of these occurs: a data-loss or corruption bug; any invariant violation found by fuzz or soak; a performance budget regression above an agreed threshold; the bake-off failing; a license problem; a divergence between this document and the code that has no decision-log entry.

### 8.4 Working agreements (humans and agents)

- Plan before coding. Write the plan, check it against the requirement IDs, then implement.
- Tests first, from the acceptance criteria. Never change a test to make it pass without recorded owner approval.
- Keep changes small enough to verify. Each change names the requirement IDs it advances.
- Use the headless harness to look at output. Do not claim a UI works without evidence (golden image, test log).
- Prefer boring, well-maintained dependencies. Every new dependency needs a license check and a reason.
- Keep a changelog of decisions. When reality contradicts this document, fix the document through the log.
- If a step goes sideways, stop and re-plan rather than patching forward.
- Appendix D has a starter for the repository context file.

### 8.5 Roadmap and next steps (status as of 2026-10-10)

Sizes are relative effort for one developer and `[A]`: S is under a day, M is a few days, L is a week or more. No calendar dates are promised. The gates in 8.1 order the work.

**Where things stand.**

| Gate 0 exit criterion (8.1) | Status |
|---|---|
| Appendix B facts re-verified | Done on 2026-10-10 for versions, licenses and accessibility. Items that need hands-on testing are listed at the top of Appendix B |
| Every decision resolved or defaulted and logged | 49 of 50. 21 DECIDED, 28 DEFAULTED, 1 OPEN: D17 (the fallback if validation of D1 fails) has no default yet. D1 to D3 are provisional. D44, D45 and D47 (fixture conventions, `index` depends on `md-syntax`) were added in 0.1.1 work, D46 (macOS dropped) D48 (Linux first, Windows 11 later) and D50 (no export, add print) are the owner's, and D49 (how `workspace` reaches the buffer) was found while writing the `workspace` contract |
| Reference hardware and budgets fixed | Partial. Hardware is recorded in 7.5; the exact CPU model and storage are missing; the budget rows marked `[A]` are not yet confirmed |
| Interface contracts for every crate boundary | Done for all 18 boundaries `[V]`: each has a compiling sketch (`src/contract.rs`) and acceptance tests. The workspace compiles on rustc 1.85 and every test fails for the intended reason: `not yet implemented` (an entry point is `todo!()`) or `ACCEPTANCE PENDING` (a stub). Prose in `docs/contributor/interfaces/`: see its README for which are written. See `HANDOFF.md` |
| Repository, CI, fixtures and golden harness running | Repository skeleton delivered (20 crates, license policy, architecture check, CI draft, not yet run on a real host `[U]`; clippy and CI itself have not been run `[U]`). Compiled, formatted (`cargo fmt --check`) and its own tests run once on rustc 1.85 on Linux `[V]`; one compile error in the vault generator was found and fixed, and the fixture digests are recorded in `fixtures/DIGESTS.txt`: fixtures F1 to F7, the vault generator (1k, 10k, 50k notes), the golden-image harness (compressed PNG, tolerance and delta E, update workflow; the deflate algorithm was checked against zlib in Python) and fault injection for the vault's disk operations (a `FileSystem` trait in `vault-core`). F5 generates PNG and SVG only (D45). Not written: the editor rasterizer with bundled test fonts (arrives with `editor-ui`), fuzzing, soak and benchmark drivers |
| Every REQ has acceptance tests, failing | Written and run once `[V]`: they fail as intended. All 158 REQ IDs have a named test: 134 are written against contracts (they fail with `not yet implemented`), 24 are stubs that fail on purpose and carry the requirement and its acceptance text; 440 acceptance tests in all (412 named after a requirement, 28 contract-level). `scripts/check_traceability.py` checks this against `docs/contributor/traceability.md` and was run, including against deliberate damage `[V]`. `scripts/gen_pending_stubs.py` regenerates the stubs. The 13 invariants and 38 acceptance checks are referred to in test names, comments and stub text, not yet covered one by one |

**Gate 0: remaining tasks, in order.**

| ID | Task | Output | Needs | Size |
|---|---|---|---|---|
| G0-1 | Repository skeleton | Delivered as the 0.1.0 archive | none | done |
| G0-2 | Install the toolchain on the reference machine and push the skeleton to the host; confirm CI runs `cargo check`, tests, the architecture check and the license check | Green CI, or a list of fixes | owner | S |
| G0-3 | Record the reference machine: exact CPU, storage, kernel, GPU driver versions | `docs/evidence/reference-machine.md` | owner | S |
| G0-4 | Fixture generator and `testkit`: F1 to F7 (5.12), seeded and reproducible | `crates/testkit`, `fixtures/` | G0-2 | M, vault generator, golden harness and fault injection written in 0.1.1 work `[U]` |
| G0-5 | Interface contracts, one per crate boundary, in dependency order: `text-buffer`, `md-syntax` (including the marker contract), `editor-core`, `vault-core`, then `index`, `vcs`, `workspace`, the rest | `docs/contributor/interfaces/` and trait sketches that compile | G0-2 | L, 18 of 18 boundaries `[V]` |
| G0-6 | Acceptance-test inventory: a traceability table from each REQ ID to a named test, and the tests written as failing. A script fails the build if any REQ ID has no test | `docs/contributor/traceability.md`, failing tests | G0-4, G0-5 | L, script verified `[V]`, 440 tests written, 439 of them run: all fail as intended `[V]` |
| G0-7 | Confirm or change the budgets marked `[A]` in 7.5 and the 20 `[A]` assumptions across the document | Updated 7.5, decision-log entries | G0-3 | S |
| G0-8 | Give D17 a default, and skim the 27 defaulted decisions | D17 defaulted; owner objections logged | owner | S |
| G0-9 | Corpus checks for D7 (PDF renderer) and D8 (OCR) on the owner's own sample files | `docs/evidence/d7-pdf/`, `docs/evidence/d8-ocr/` | owner's files | M |
| G0-10 | Gate 0 exit review and owner sign-off | Decision-log entry | all above | S |

**Gate 1: validate the engine, and build what does not depend on it.** The two tracks run in parallel.

| Track | Step | Notes | Size |
|---|---|---|---|
| A (engine) | A1 | Test host: one window, zorite-editor on the pinned GPUI snapshot, building on Fedora KDE with the system libraries it needs `[U]` | M |
| A | A2 | Stage 1 smoke test (5.12): E1 and E2 on F1 to F3, E5 with fcitx5, E6 with Orca. Include a first accessibility-tree prototype (ZG2) | M |
| A | A3 | Fix ZG1: load without rewriting `$$` forms, with a round-trip test that proves no byte changes outside the edit | S |
| A | A4 | Stage 2 vertical slice judged on F6 (E3, E4, E7 to E12), plus a costed plan for the other constructs | L |
| A | A5 | Stage 3 platform checks: E14, E15, E17, E18 (second window), E19 (iGPU, dGPU, software), then the Windows VM | M |
| A | A6 | Decision: C1 qualifies under D41, or the owner decides D17. Evidence archived | S |
| B (independent) | B1 | `text-buffer`: ropes, grapheme and word boundaries, transactions, undo | M |
| B | B2 | `vault-core` first slice: atomic writes, recovery files, file watcher, fingerprints, never writing a note the user did not edit (INV-NOWRITE) | L |
| B | B3 | `md-syntax` index-and-export tier with the Obsidian scanner (links, embeds, tags, properties, callouts, block IDs) over the corpus | L |
| B | B4 | `md-transforms`: format toggles, list and table operations as pure functions | M |

Stop-the-line (8.3) applies: if the engine fails a MUST beyond D41, feature work stops until the owner decides.

**Gate 2: order in which to start the workstreams (8.2).** Start three, then add as they finish; a stream starts when what it needs is frozen.

| Order | Stream | Starts when | Why this position |
|---|---|---|---|
| 1 | WS-B Vault and links | Gate 1 track B done | Everything depends on safe files and the link graph |
| 1 | WS-A Editor and widgets | A6 done | The product's core; the longest pole |
| 1 | WS-G Shell | Interfaces frozen | Vault sessions and multi-window (6.17) shape concurrency early |
| 2 | WS-D Versioning | `vault-core` stable | Snapshot spike already done (D6), so it is low risk |
| 2 | WS-C Search and extraction | Link graph and metadata store exist | Needs the index crate |
| 3 | WS-E Tasks | `md-syntax` and `index` | Pure logic with strong tests |
| 3 | WS-F Media and PDF | Any time after Gate 0 | Independent crates; can be filled in whenever a stream is free |
| 3 | WS-H Graph | Link graph API exists | Layout is independent; the view needs `app-ui` |

**Long poles (the work most likely to set the schedule).**

1. The editor's accessibility tree (ZG2, R3): the toolkit provides the plumbing, but text, caret and selection for hidden-syntax lines must be built and tested with real screen readers.
2. Byte-exact round trip and atomic I/O (INV-RT, INV-NOWRITE, ZG1): data loss is the one unforgivable bug.
3. The vault session and multi-window model (6.17), because it changes ownership of buffers, watchers and git across the whole application.
4. Obsidian dialect coverage: the corpus must be built from the owner's real vault.
5. Diagram and math fidelity (REQ-DGM-5), and PDF fidelity (D7).

**What is needed from the owner.**

| Item | For | When |
|---|---|---|
| A repository host (for example GitHub) so CI can run | G0-2 | Soon |
| Reference machine details (CPU model, storage) | G0-3 | Soon |
| Five to ten PDFs you would really use: one scanned, one math-heavy, one with non-English text, one large | G0-9 (D7, D8) | Before Gate 0 exit |
| A copy of part of your real vault (or permission to use a sanitized copy) | Gate 1 corpus, DOD-6 | Before Gate 1 stage 2 |
| ~~A macOS tester or hardware~~ None, and none planned: macOS is not a supported target (D46, owner, 2026-10-12) | n/a | Decided |
| The copyright holder name for license headers (the skeleton uses "the Regolith contributors" `[A]`) | Licensing | Before the first public push |

**The next steps, in order.**

1. Unpack the archive, push it to the repository host, and get CI green (G0-2). Version 0.1.1 adds code that has never been compiled (the testkit, the contracts and the acceptance tests), so the first build is also its first compile check: send back the errors, expect typos and not a redesign.
2. Send the reference machine details and the sample PDFs (G0-3, G0-9).
3. Give D17 a default and skim the defaulted decisions (G0-8).
4. Build the fixture generator and `testkit` (G0-4). Written in 0.1.1; needs its first build and `regolith-fixtures digests --write`.
5. Write the interface contracts, starting with `text-buffer` and the marker contract in `md-syntax` (G0-5). Done for all 18 in 0.1.2; what is left is the prose for each boundary, listed in `HANDOFF.md`, which is the place to continue from.
6. Write the traceability table and the failing acceptance tests (G0-6). Done for all 158 REQ IDs; 134 have real tests against contracts and 24 are stubs that wait for a toolkit, a real engine or a benchmark.
7. Run the Gate 0 exit review (G0-10).
8. Start Gate 1 track A with the zorite-editor test host and, in parallel, track B with `text-buffer` and `vault-core`.

---

## 9. Risks

| ID | Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|---|
| R1 | No candidate engine meets the live-preview bar | Medium | Critical | Bake-off first; pre-agreed fallback (D17); evidence archived |
| R2 | GPUI is pre-1.0 and the crates depend on a prerelease snapshot (`gpui-pre`) `[V]` | High | High | Pin versions; vendor if needed; isolate behind the adapter; track upstream |
| R3 | The live-preview editor must expose text, caret and selection to screen readers. GPUI's core has AccessKit integration with text and selection APIs `[V]`, but none of the surveyed editors (zorite-editor, writ, bezel-editor, twrite) implement any of it `[V]`, and gpui-component's input does not expose caret or selection `[V]`. OS adapter completeness is unverified `[U]` | Medium | High | E6 is a MUST; build a prototype accessibility tree for a concealed-syntax line in the bake-off and test it with Orca first, then NVDA in the Windows VM; budget real work |
| R4 | IME edge cases on Wayland and other platforms | Medium | High | E5 on every target; manual QA with native speakers where possible |
| R5 | Linux requires a Vulkan-capable GPU `[V]` (Zorite). The reference machine has hybrid NVIDIA and Intel graphics; adapter selection, PRIME offload and the proprietary NVIDIA driver on Wayland are the likely trouble spots `[U]` | Medium | Medium | Document requirements; E19 in the bake-off; test a software fallback path; headless CI uses software rendering |
| R6 | Parser conformance and incremental correctness | Medium | High | Differential tests; full-reparse fallback; spec suites |
| R7 | Small, single-maintainer upstream crates (writ, zorite-editor) | High | Medium | Prefer forking with full ownership; keep upstream licenses and notices; avoid deep coupling |
| R8 | Scope: editor plus 13 features in one release | High | High | Parallel workstreams, frozen interfaces, strong tests; owner accepts the schedule risk of HC-5 |
| R9 | Data loss or corruption | Low | Critical | P3, INV-NOWRITE, atomic saves, recovery, fault injection, snapshots before bulk ops |
| R10 | Git UX complexity and conflicts | Medium | Medium | "Versions" framing; hidden-ref snapshots; explicit conflict resolver; never auto-resolve |
| R11 | Image decoder licenses and build needs. HEIC (the AGPL-3.0 decoder Zorite bundles `[V]`) is out of scope (D38). The AVIF decoder is permissive in the options found, but `avif-parse` is MPL-2.0 and libdav1d needs a native build `[V]` | Low | Low | Choose the AVIF decoder in Gate 0 on license (cargo-deny allowlist, 11.1) and on build simplicity; if none fits, show AVIF as a file card and record it as a deviation from Obsidian parity |
| R12 | OCR quality and language coverage | Medium | Low | Engine trait; opt-in; clear language settings |
| R13 | Mermaid fidelity differs from the reference renderer `[V]` (Ferrite's docs say so for its own renderer) | High | Medium | Fidelity corpus; error display; source always one keystroke away |
| R14 | No mobile app | Certain | Medium | Git folder works with third-party mobile editors; stated as a non-goal |
| R15 | Third-party sync tools produce conflict copies or partial files | Medium | Medium | REQ-VLT-11; atomic saves; fingerprinting |
| R16 | Font handling: fallback, variable fonts, CJK line breaking | Medium | Medium | E11; bundled test fonts |
| R17 | Obsidian dialect drift | Low | Medium | Compat fixtures; a compat-check CLI command |
| R18 | Code signing cost and effort (Windows installer, when Windows is a target; D46, D48) | Certain | Low | Plan early; release checklist |
| R19 | CI without GPU for golden tests | Medium | Medium | Software rasterizer from day one (7.4) |
| R20 | BV-12 to BV-14 were added late. They now have drafted requirements (6.15 to 6.17) but no acceptance tests, and multi-window and graph view touch the toolkit choice | Medium | Medium | Write the acceptance tests in Gate 0. Multi-window is a bake-off MUST (E18) and shapes the session design before interfaces freeze |
| R21 | The vector-only rule (HC-9) may still be stricter than what the chosen toolkit offers for custom chrome and icons `[U]`. SVG and text rasterization at the GPU stage is allowed (D31) and PDF pages are exempt (D32) | Low | Medium | Add E17 to the bake-off; keep vector assets as the single source for everything else |
| R22 | **Closed by D46: macOS is dropped (2026-10-12).** No macOS hardware for manual QA. DOD-5 needs VoiceOver, IME and scale-factor checks on macOS, and DOD-9 needs signed and notarized builds | Certain | High | Run macOS automated tests on CI runners. Find a macOS tester or borrow hardware before Gate 3. If neither is possible, the owner decides under D19 whether macOS ships (HC-5 means the release cannot ship it half-tested) |
| R23 | zorite-editor is a single-author project that we depend on, and the work builds on a pre-1.0 GPUI snapshot (D1, ZG5) | Medium | High | Pin exact versions. Keep the editor behind the adapter boundary (`editor-core` and `editor-ui`) so the engine can be replaced. Contribute small fixes upstream. Vendor a fork if upstream stalls |
| R24 | zorite-editor has no fenced-block provider, so blocks cannot be drawn until the hook of D68 exists | Certain | High | WP 8 carries a small patch against the pinned release, vendored and offered upstream. If upstream or the patch fails, the fallback is D17(a): extend the engine in our own tree |
| R25 | The query language grows toward Dataview (expressions, functions, joins) and becomes a second programming language to secure and support | Likely | High | The grammar of 6.18.7 is closed. A new operator needs an owner decision and a differential test. The language has no expressions, variables or functions by design (D66) |
| R26 | HTML in notes is a classic attack surface; one sanitizer bug is a security bug | Possible | High | Allowlist, not blocklist; sanitizer owned by us and independent of the layout backend; fuzzing and the hostile corpus in CI; the block cannot reach the network or write even if the sanitizer fails (P12, REQ-BLK-7) |
| R27 | The HTML layout backend (Blitz) is beta and may not meet fidelity or print needs | Likely | Medium | Bake-off E-HTML before committing (WP 10); the subset is small enough for a minimal own layout as the fallback; the `HtmlRenderer` trait isolates the choice (D67) |
| R28 | Blocks make notes slow to open (many diagrams, queries) | Possible | Medium | Off-thread drawing with caching and timeouts (REQ-BLK-3); budgets in 6.18.11; blocks fill in after first paint |

---

## 10. Decision log

Status values: OPEN, DEFAULTED (default adopted until the owner decides), DECIDED. Record date and rationale when status changes.

| ID | Decision | Options | Default / recommendation | Status |
|---|---|---|---|---|
| D1 | Editor engine strategy | Adopt C1; adopt C2's architecture; extend C3; custom C4 | C1: zorite-editor on GPUI, adopted provisionally by the owner on 2026-10-10. Work starts on it. The tryout in 5.12 becomes validation of this choice, and the kill-switch stays: if C1 fails a MUST beyond the limits in D41, the owner decides D17 | DECIDED 2026-10-10 (provisional) |
| D2 | UI toolkit | GPUI plus gpui-component; winit, wgpu, Vello, Parley with custom widgets; others only if they can host the editor | GPUI plus gpui-component, following D1. Both build on the pinned `gpui-pre` snapshot (R2) | DECIDED 2026-10-10 (provisional, follows D1) |
| D3 | Editor parser | tree-sitter-md; pulldown-cmark per region; comrak | Editor tier: the `syntax` module of `zorite-markdown` that zorite-editor already uses `[V]`, extended or forked for the Obsidian dialect. Index-and-export tier: this project's own `syntax` crate, with pulldown-cmark or comrak per 5.4. The two tiers are held in agreement by the shared corpus F6 | DECIDED 2026-10-10 (provisional, follows D1) |
| D4 | Buffer crate | ropey 1.x; ropey 2.0 beta; crop | ropey 1.x unless the engine dictates. The engine dictates: zorite-editor stores text in its own `String` `[V]`. Whether the `text-buffer` crate is still needed (for example as the test oracle) was decided when interfaces were written (G0-5, 2026-10-12): the `text-buffer` crate stays, as the engine-independent buffer that md-syntax, md-transforms, rename and the test oracle need; zorite-editor's `String` is an adapter detail. At B1 it is a rope: ropey 1.x for storage and unicode-segmentation for boundaries, both permissive, both subject to the licence check first `[U]`. See `docs/contributor/interfaces/text-buffer.md` | DEFAULTED |
| D5 | Derived stores | SQLite for metadata plus Tantivy for text; SQLite FTS5 alone | SQLite plus Tantivy; FTS5-only as fallback if complexity or size bites | DEFAULTED |
| D6 | Git libraries | libgit2; gitoxide; real `git` binary | libgit2 (the `git2` crate) behind the `vcs` trait for local reads, status, diff, log and snapshots; the real `git` binary for fetch, push and merge. Both libraries passed the snapshot invariant on a 10,000-file repository (evidence in `evidence/d6-git/`) `[V]`. libgit2 wins on maturity of status, diff and checkout and on API stability; gix is pre-1.0 with fast churn (0.84 to 0.89 in weeks) and its worktree features are less complete `[U]`. Revisit gix when it reaches 1.0; the trait makes that a swap | DECIDED 2026-10-10 |
| D7 | PDF renderer | hayro; PDFium; MuPDF (AGPL) | hayro as the default behind the PDF trait: pure Rust, Apache-2.0 OR MIT, 3.1 million downloads, already used by gpui-pdf `[V]`. PDFium bindings (MIT OR Apache-2.0) stay as the high-fidelity alternative. MuPDF is not used by default because it is AGPL. D32 makes raster page output acceptable. The corpus comparison (scanned, math-heavy, CJK, large) is still to run, preferably on the owner's own PDFs, and can change this default | DEFAULTED 2026-10-10 |
| D8 | OCR engine | Tesseract, ocrs, platform engines | Release scope: Latin-script languages only (owner, 2026-10-10). Default engine: ocrs behind the `OcrEngine` trait, since it is pure Rust, permissively licensed and covers Latin script `[V]`. Its accuracy is untested, including French and German accents `[U]`. In Gate 0, run it on the owner's own sample PDFs and images; switch the default to Tesseract bindings if ocrs falls short. The HEIC and AVIF part moved to D38 | DEFAULTED |
| D9 | Application license | GPL-3.0-or-later; AGPL-3.0; permissive | GPL-3.0-or-later for the application. MIT OR Apache-2.0 for the reusable crates. A permissive crate MUST depend only on permissively licensed code; anything needing a copyleft dependency lives in the GPL layer or behind a feature flag (11.1) | DECIDED 2026-10-10 |
| D10 | Table formulas | In or out | Out (6.6) | DEFAULTED |
| D11 | Mermaid GUI editors | In or out | Out; snippet palette and good error display | DEFAULTED |
| D12 | Graph view | In or out | In, with both a global and a local (per-note) graph (BV-13, 6.16) | DECIDED 2026-10-10 |
| D13 | Config location and format | `.regolith/` TOML, tracked; caches untracked | As in 4.4 | DEFAULTED |
| D14 | PDF annotation store | Sidecar JSON with stable IDs; embedded in PDF | Sidecar JSON | DEFAULTED |
| D15 | Image size syntax | Obsidian `\|300` suffix; HTML width | Obsidian suffix | DEFAULTED |
| D16 | Accessible text for concealed syntax | Rendered text; source; hybrid | Hybrid (5.10); validate with screen-reader users | DEFAULTED |
| D17 | Fallback if validation of D1 fails | (a) extend the best candidate; (b) custom engine; (c) web-view editor pane only | No default. Next candidate in line is C2 (5.12, Order). (c) breaks HC-1 and needs explicit owner sign-off | DECIDED 2026-10-25: validated, see D59 |
| D18 | Baseline features | Confirm or strike each `[A]` in 3.1 | All of BV-1 to BV-14 are in. BV-12 to BV-14 are drafted in 6.15 to 6.17 | DECIDED 2026-10-10 |
| D19 | Target platforms | Linux (Wayland, X11), Windows 10 21H2+ and 11, macOS 11+ (arm64, x64) | All of these | DEFAULTED 2026-10-10; macOS dropped by D46; narrowed to Linux first, Windows 11 later by D48 |
| D20 | Extensibility | None; sandboxed WASM that cannot paint into notes | None in this release | DEFAULTED *Amended by D65 (2026-10-29).* |
| D21 | Line-break semantics | Obsidian-compatible (single newline shows as a break) vs CommonMark-strict | Obsidian-compatible, setting available `[U]` | DEFAULTED |
| D22 | Network policy | Remote images load on click; update check off by default | As stated | DEFAULTED |
| D23 | Git cadence | Manual checkpoints with optional daily and on-close; snapshots local-only | As stated | DEFAULTED |
| D24 | Task writer format | Emoji tokens; inline fields | Emoji tokens, for compatibility with existing vaults `[U]` | DEFAULTED |
| D25 | Editing inside embeds (`![[note]]`) | Read-only with open affordance; edit in place | Read-only | DEFAULTED |
| D26 | Callout fold chevron | Clicking edits the `+`/`-` suffix in the file; or changes view state only (stored in `state.toml`) | View state only, so reading never dirties a note. A "set default fold" command edits the file explicitly | DEFAULTED |
| D27 | Embedding saved task views inside notes | Out; or a fenced block referencing a saved view | Out (P4). Use the task panel and a dashboard instead | DEFAULTED *Amended by D65 (2026-10-29).* |
| D28 | Project name | Regolith; others | Regolith. Inspired by Obsidian. Names the app, the in-vault directory `.regolith/` and the hidden git ref namespace `refs/regolith/` | DECIDED 2026-10-10 |
| D29 | Crate naming | Short unprefixed names; `regolith-<crate>`; `regolith-markdown-<crate>` | `regolith-markdown-<crate>` for every package. Directories under `crates/` keep short names. Redundant `md-` is dropped. All 18 names were unclaimed on crates.io on 2026-10-10 `[V]`. The bare name `regolith` is taken on crates.io (v0.1.0) | DECIDED 2026-10-10 |
| D30 | Visual language | Material-style; web-style; terminal-inspired | Terminal-inspired, flat, simple and lightweight. Material Design excluded (HC-8, 6.14). UI font is proportional with terminal styling (REQ-VIS-3, confirmed). The palette, no-effects and motion rules are still `[A]` | DECIDED 2026-10-10 |
| D31 | Meaning of "vector-only" on screen | (a) No bitmap assets and no persisted bitmap caches of vector content; the toolkit may rasterize at the final GPU stage (glyph atlases, path coverage). (b) Strict: no SVG-to-texture step either | (a). Decided by the owner | DECIDED 2026-10-10 |
| D32 | PDF pages under HC-9 | (a) Vault content, so raster page output is allowed; (b) vector display wherever the renderer supports it; (c) strict vector | (a). Decided by the owner. D7 can therefore be decided on fidelity and license alone | DECIDED 2026-10-10 |
| D33 | Window and vault model | One process with shared sessions; one process per window | One process. A session per open vault; any number of windows per vault; any number of vaults; a second launch hands off to the running instance (6.17). The owner chose several windows on one vault and several vaults; this design is the recommended way to deliver it | DECIDED 2026-10-10 |
| D34 | Periodic notes scope | Daily only; daily plus weekly and monthly | Daily only, Obsidian-compatible | DECIDED 2026-10-10 |
| D35 | Daily note file creation | Create the file on open; create it on first edit | Create on first edit, so an untouched note leaves no file `[A]` | DEFAULTED |
| D36 | Template variable syntax | Obsidian-style `{{title}}`, `{{date}}`, `{{time}}` with formats; custom syntax | Obsidian-style `[U]` | DEFAULTED |
| D37 | Primary and reference platform | Linux, macOS, Windows | Fedora 44 KDE for development, the bake-off and budgets, on a machine with an NVIDIA RTX 3060 Mobile (6 GB), 32 GB RAM and an Intel i7 with integrated graphics. Windows 11 in a GPU-passthrough VM for Windows testing. macOS has no test hardware (R22) | DECIDED 2026-10-10 |
| D38 | HEIC and AVIF | Support both; AVIF only; neither | Parity with Obsidian, whose accepted image formats are avif, bmp, gif, jpeg, jpg, png, svg and webp `[V]`. AVIF is supported. HEIC is not: it appears as a file card that opens externally. If Obsidian adds HEIC, revisit. AVIF decoding options with permissive licenses exist: the `image` crate's `avif-native` feature (libdav1d bindings) or the pure-Rust `rav1d` (BSD-2-Clause) `[V]`; pick in Gate 0 | DECIDED 2026-10-10 |
| D39 | Audio and video embeds | Inline playback; file card | File card that opens externally; no media stack (owner, 2026-10-10) | DECIDED 2026-10-10 |
| D40 | Weight of the visual look in the bake-off | Hard gate; tiebreaker; not scored | Not scored (owner, 2026-10-10): the terminal-inspired look can be built on any engine. E17 stays only as a capability check that custom vector drawing is possible | DECIDED 2026-10-10 |
| D41 | Bake-off time-box and fix-cost limit | Owner sets both numbers | Defaulted to: 5 working days per candidate for stages 1 to 3 of the procedure in 5.12; a candidate with a failing MUST still qualifies if the fix is bounded at 3 weeks for any one gap and 6 weeks in total. Placeholders; revise after the first candidate shows the real pace | DEFAULTED 2026-10-10 |
| D42 | Bake-off order | All candidates in parallel; front-runner first | Front-runner first: try C1, then C2 only if C1 fails or the owner wants a comparison. Based on documentation-only priors in 5.12, so it is a cost-saving default, not a verdict | DEFAULTED 2026-10-10 |
| D43 | Snapshot storage location | Hidden ref in the user's repository; a separate shadow repository under `.regolith/` | Hidden ref (as in REQ-GIT-2). Known side effects `[V]`: `git log --all` lists snapshot commits and `git push --mirror` pushes the hidden ref. Switch to a shadow repository only if this proves a real problem | DEFAULTED 2026-10-10 |
| D44 | Fixture generator conventions | Use `rand`, `tempfile` and `image` crates; standard library only | Standard library only (2026-10-12). The testkit has its own SplitMix64 generator, PNG encoder (stored deflate blocks), temporary directory and tree digest, so a dependency update can never change a fixture, no licence check is needed, and `scripts/check_arch.py` is unaffected. The generator's first outputs are pinned by tests, and `fixtures/DIGESTS.txt` records the digest of every fixture. The block-mix percentages of 5.12 are read as shares of lines `[A]` (weights sum to 903 per thousand; blank lines, about 9%, are a result, not a target). The F6 corpus is hand-written and committed, with `.gitattributes` marking it `-text` so git never normalizes its line endings | DEFAULTED 2026-10-12 |
| D45 | F5 raster formats | Add an image-encoding dev-dependency now; generate PNG and SVG only until the decoders are chosen; ask the owner for sample images | PNG and SVG are generated; JPEG, WebP and AVIF are in the F5 manifest but not generated (`render` returns `None`) until Gate 1 chooses the decoders (D38 for AVIF). They then use the same crates in dev-dependencies, after the licence check of 11.1. Nothing downstream changes: names, sizes and delays are already fixed (2026-10-12) | DEFAULTED 2026-10-12 |
| D46 | macOS as a target | Keep macOS and find a tester; ship it untested; drop it | **Dropped (owner, 2026-10-12).** There is no macOS tester and there will not be one, so macOS is not a supported target: an untested platform is an unsupported one. Code stays portable and nothing is written that is OS-specific without need, but there is no macOS CI job, no macOS packaging (no signed or notarized dmg), no VoiceOver pass and no macOS row in the QA matrix. Supersedes the macOS part of D19 and closes R22. A macOS user can build from source at their own risk. Remaining macOS mentions in 7.7, the targets paragraph and the packaging list are superseded by this decision | DECIDED 2026-10-12 |
| D47 | `index` depends on `md-syntax` | Keep `index` to `vault-core` only and re-export `md-syntax` from it; add the edge `index` to `md-syntax` | Add the edge (2026-10-12). `index` calls `scan` and stores `LinkRef`, `LinkFragment` and `PropertyValue`; a re-export would hide a real dependency from `scripts/check_arch.py`. Found while writing the `index` contract (G0-5). Link resolution, which both `index` and `vault-core`'s rename need, is one pure function in `vault-core` (`resolve_link_among`) | DEFAULTED 2026-10-12 |
| D48 | Platform scope of the first release | Linux and Windows together; Linux first and Windows 11 later; Linux only, ever | **Linux first, Windows 11 later (owner, 2026-10-17).** The first release targets Linux (Wayland and X11), developed and tested on Fedora 44 KDE. Windows 11 is a later target and is not promised for the first release. Windows 10 is no longer a target `[A]`: the owner named Windows 11 only. Code stays portable and the Windows CI job keeps running as an early warning, but DOD-1 for the first release needs Linux only. macOS stays dropped (D46). Narrows D19; the Windows 11 VM of D37 becomes a later check, not a release gate | DECIDED 2026-10-17 |
| D49 | How `workspace` reaches the buffer | Add edges `workspace` to `text-buffer` and `editor-ui` to `text-buffer`; put the missing buffer operations on `Editor` and re-export the buffer types from `editor-core` | **Re-export and extend (2026-10-17).** `workspace` owns documents (4.5): it must write exact bytes, know whether a document is dirty and reload it from disk (REQ-VLT-5), and `editor-core` is its only way to the buffer (4.2). `editor-core` now re-exports the `text-buffer` types in its signatures and the `Editor` trait gains `to_bytes`, `is_dirty`, `mark_saved` and `reload`, with a constructor `open_editor(bytes)`. No new edge, so `scripts/check_arch.py` and the 4.2 table are unchanged. Found while writing the `workspace` contract (G0-5) | DEFAULTED 2026-10-17 |
| D50 | Export and print | An export command (HTML, PDF or Markdown copy); a print function; both; neither | **No export; a print function (owner, 2026-10-17).** Notes are already plain Markdown, so there is nothing to export. HTML pages are not wanted. PDF output is the operating system's "Print to PDF", not ours. Regolith provides a Print command (REQ-CMD-6) that prints through the system dialog. The `cli` has no `export` command and the `export` mention in section 8.2 is removed | DECIDED 2026-10-17 *Amended by D65 (2026-10-29).* |
| D51 | Smart-typing API | Smart keys as `Command` variants; a separate `Key` input API in `md-transforms`, reached through `Editor::type_key` | **Separate input API (2026-10-21).** `md-transforms` gains `Key` (`Enter`, `ShiftEnter`, `Backspace`, `Char`), `apply_key` and `apply_key_to_str`. `NotApplicable` means "no smart meaning here": the caller does the ordinary action. Off inside fenced code and while composing (R4). `Editor` gains `type_key` and `paste(payload, PasteMode, options)`; `PasteMode::Plain` never reaches `convert_paste` (REQ-XLS-3). Enter on a table's last row appends a row `[A]`; Enter in a list whose next sibling repeats the number (1. 1. 1.) keeps that style `[A]`. Found while replacing the pending stubs of REQ-TBL-2, REQ-TBL-3 and REQ-XLS-3 | DEFAULTED 2026-10-21 |
| D52 | New links that the chosen style cannot express | Refuse; write the nearest style anyway; fall back to an absolute markdown link | **Fall back (2026-10-21).** `vault-core::format_new_link` probes each candidate text with the real resolver and uses the first that resolves to the target. A wikilink has no way to name the vault root, so when a root file shares its name with a nearer file the link is written as `[name](/path.md)`. A link written is therefore always a link that resolves `[A]` (REQ-LNK-4) | DEFAULTED 2026-10-21 |
| D53 | PNG compression in `media` | Stored blocks only; fixed Huffman with LZ77; dynamic Huffman | **Fixed Huffman with LZ77 and adaptive row filters (2026-10-21).** Lossless, valid, typically a fraction of the stored size on flat and synthetic images; photographs compress little. Dynamic Huffman is a later size optimization `[A]`. JPEG, WebP and lossy encoding are still not written | DEFAULTED 2026-10-21 |
| D54 | Cargo in the agent's sandbox | Ask each time; allow in a conversation; never | **Never (owner, 2026-10-21).** The owner runs `cargo check`, `cargo test`, `cargo fmt` and `cargo deny` on their own machine and reports the results. The agent writes code by reading, and says so in every hand-off | DECIDED 2026-10-21 |
| D55 | The window build and the toolkit pins | Window code in every build; a cargo feature; a separate crate | **Opt-in `window` feature (owner approved the dependencies, 2026-10-22).** `app-ui`, `editor-ui` and `app` get a `window` feature (default off); `cargo test --workspace` stays headless (INV-ARCH-1) and the window is `cargo run -p regolith-markdown-app --features window`. Pins: `gpui-pre =0.3.9` (the earlier `=0.3.8` cannot be combined with gpui-component 0.7 and 0.8, which require `=0.3.9`), `gpui-pre-platform =0.3.9` (platform backends, features wayland, x11, font-kit, runtime_shaders), `zorite-editor 0.11`. `gpui-component` is not declared because no code uses it yet. Licences per crates.io: gpui-pre and gpui-pre-platform Apache-2.0, zorite-editor MIT, jiff MIT or Unlicense, resvg Apache-2.0 or MIT (not MPL, as first assumed); transitive licences are for `cargo deny`. The window draws only what the headless models decide. The `[TOC]` widget is decided in `editor-core` but zorite-editor has no hook to draw it, and Print has no GPUI dialog API: both are open `[A]` | DECIDED 2026-10-22 |
| D56 | Diagram and PDF backends, and what the window can draw with them | Wire everything now; wire only what zorite-editor can take | **Adapters written, window wiring deferred (2026-10-22).** `render-diagrams` has `MermaidBackend` (feature `mermaid`, mermaid-rs-renderer 0.3, MIT, no default features) and `pdf-core` has `HayroBackend` (feature `hayro`, hayro 0.6, Apache-2.0 OR MIT; 0.8 exists, 0.6 is the API that was read); the window feature turns both on. Not wired into the editor: zorite-editor's Mermaid, math and image providers take a decoded bitmap (`Arc<RenderImage>`), which needs an SVG rasterizer (resvg) and an `image` version that matches gpui, and D31 allows rasterizing only at the final GPU stage, so a host bitmap cache needs your ruling. It has no provider for `[TOC]` and none for a PDF pane. hayro renders only: its `text_layer` is `Unsupported` and outline and links are empty, so PDF search, selection and outline (REQ-PDF-1, REQ-PDF-2 acceptance) need a second source. Math has no backend (RaTeX is the candidate) | DEFAULTED 2026-10-22 |
| D57 | Decoded pictures in the window (clarifies D31) | A bitmap in memory while shown; strictly none | **A bitmap held in memory while the picture is on screen is allowed (owner, 2026-10-25).** Nothing is written to disk and the bitmap is dropped when the picture leaves the view; D31(a) already lets the toolkit rasterize at the final stage. Diagrams, math and images in the window follow from this | DECIDED 2026-10-25 |
| D58 | Languages of version 1 | English only; Latin-script languages; more | **English only: US, UK and Canadian (owner, 2026-10-25).** Locale data is hand-made in `app-model` (`locale.rs`): dates, times, numbers, month and weekday names, first weekday, plurals. Right-to-left layout, CLDR data and ICU4X wait for a second language; REQ-SET-3 and REQ-SET-4 lose their right-to-left screenshot acceptance until then | DECIDED 2026-10-25 |
| D59 | The editor engine (closes D17) | Validated; kept open; custom engine | **zorite-editor is the editor engine (owner, 2026-10-25).** D1 and D2 are confirmed and D17 is closed. The checks still to be done are the byte-exact test of the edge files after a real save, typing with an input method, and the known `$$` rewrite (ZG1), each reopening this if it fails | DECIDED 2026-10-25 |
| D60 | Autosave | Manual only; autosave on idle | **Autosave, on by default (owner, 2026-10-25, recommendation accepted):** two seconds after the last keystroke. A note that was only opened is never written. A setting comes with the settings screen | DECIDED 2026-10-25 |
| D61 | Rust version | 1.85 for everything; 1.92 | **1.92 (owner, 2026-10-25, recommendation accepted).** The window build already needs it, and newer releases of dependencies that fix advisories need 1.87 or 1.88 | DECIDED 2026-10-25 |
| D62 | Test corpora | Own files; a public library | **Public corpora with licences recorded (owner, 2026-10-25).** `fixtures/ocr-corpus` (Tesseract test images with known text, Apache-2.0), `fixtures/pdf-corpus` (PDFium test PDFs, BSD-3-Clause, plus one scanned page made here), `fixtures/mermaid-official` (official Mermaid examples only, MIT). Each folder has `SOURCES.md` with the commit | DECIDED 2026-10-25 |
| D63 | Rich blocks, scripting in notes and the print pipeline | Levels 1 to 3 of 6.18.1; HTML to a browser; typst; krilla | **Closed (owner, 2026-10-29): levels 1 and 2 in (D64 to D71), level 3 out of scope, printing by D69.** The earlier recommendation of an HTML file in a browser is withdrawn (D50) | DECIDED 2026-10-29 |
| D64 | Syntax of blocks | Any language name; a prefix; a custom marker | **Fenced code with the info string `mermaid` or `rg-<kind>` (owner, 2026-10-29).** The prefix cannot collide with a real language, so real `html` and `svg` fences stay code; non-Regolith viewers show a labelled code block. Kinds: `rg-svg`, `rg-html`, `rg-chart`, `rg-query`. The registry is closed | DECIDED 2026-10-29 |
| D65 | Scope of blocks | Levels 1 and 2 only; with scripts | **Levels 1 and 2 are in, level 3 (scripts, macros, user-defined kinds, plugins) is out of scope (owner, 2026-10-29).** This amends P4 (declarative blocks are allowed, executable content is not) and D20 (still no extensibility), and supersedes D27 for query blocks. Level 3 needs a new decision and a sandbox design first | DECIDED 2026-10-29 |
| D66 | The query language | Dataview-compatible; a new expression language; declarative YAML | **A declarative YAML language with no expressions, variables or functions (owner chose levels 1 and 2; design `[A]`).** Closed grammar of 6.18.7, evaluated over the index only, bounded, deterministic. Not Dataview-compatible; Dataview fences stay code. Growth needs an owner decision (R-risk on scope) | DEFAULTED 2026-10-29 |
| D67 | The safe HTML subset and its layout | Own parser; `ammonia`; a web view; Blitz; our own minimal layout | **Sanitize with an allowlist (candidate: `ammonia` on html5ever, plus our own CSS and URL filters), then lay out through the `HtmlRenderer` trait. The backend is chosen by bake-off E-HTML (Blitz, beta, MIT or Apache-2.0, against a minimal own layout of the subset); the sanitizer is ours and independent of it `[A]`.** No web view (P6) | DEFAULTED 2026-10-29 |
| D68 | Drawing a block inside the editor | Wait for upstream; patch zorite-editor; render outside the text | **Add a fenced-block provider hook to zorite-editor as a small patch against the pinned release, vendored under `third_party/` and offered upstream (D17(a) path) `[A]`.** The hook returns a view and a height, so query results can be native widgets | DEFAULTED 2026-10-29 |
| D69 | The print pipeline (closes D63's print part) | HTML to a browser; typst; krilla; wait for GPUI | **Note to pages (the existing pagination model) to PDF to the system print dialog; the PDF writer is chosen by bake-off E-PRINT (`typst` against `krilla`); the Linux dialog is the XDG print portal through `ashpd` `[A]`.** HTML to a browser is withdrawn (D50) | DEFAULTED 2026-10-29 |
| D70 | What a query may read | Notes' text too; the index only | **The index only: note metadata, tags, links, headings, tasks, properties; never note bodies, files or the network (REQ-QRY-12).** Full-text search stays the search panel's job | DEFAULTED 2026-10-29 |
| D71 | YAML for blocks | A YAML crate; our own strict subset | **Our own strict subset in `md-syntax`, with line and column errors (REQ-BLK-11) `[A]`.** No anchors, aliases, tags, merge keys, multiple documents; small enough to fuzz and to reason about. No new dependency | DEFAULTED 2026-10-29 |
| D72 | The tokenizer of the HTML and SVG sanitizers (narrows D67) | `ammonia` on html5ever; an own tolerant tokenizer with a canonical serializer | **An own tokenizer (`blocks::sanitize::markup`), no new dependency (agent, 2026-11-02, awaiting the owner).** A sanitizer here never passes the source on: it keeps only allowlisted parts while it builds a tree, and writes that tree in one canonical form, so a difference between this tokenizer and a browser's parser cannot let anything through. Output is idempotent and is checked again by an independent verifier (INV-BLK-2). Chosen because the agent cannot run cargo to resolve and license-check a new dependency (D54). `ammonia` remains an option for the owner; the output contract does not change | DEFAULTED 2026-11-02 |
| D73 | Query details that 6.18.7 leaves open | See 6.18.13 | **Adopted `[A]`:** on a list field (tags, aliases) a bare value, `is` and `contains` test membership and a nested tag counts under its parent; a bare YAML list is `in`; `not:` with a list means not all of them; aggregates are written `count`, `sum(field)`, `min(field)`, `max(field)`, `avg(field)` (`count()` in the `tags` source, which has a field `count`); `priority` is a number, 5 for highest to 1 for lowest, and names are accepted; `status` of a task is `open` (not done, not cancelled), `done` or `cancelled`; `line` is 1-based; a missing value is last in both sort directions and matches only `not`, `not_in`, `exists: false` and `empty: true`; dates compare by the local day, except `now`; a date bucket names its first day (`Week of 2026-10-26`, `2026-10`, `2026`); `view: chart` takes `chart: { type, x, y, title, legend, height }` where the groups are the categories and the first aggregate is the series | DEFAULTED 2026-11-02 |
| D74 | What the index gives query blocks | New accessors in `index`; a second source of rows | **Added to `index`, each with tests (agent, 2026-11-02):** `Index::version()` (rises on every update, reconcile and rebuild; part of the cache key), `Index::notes()` with `NoteInfo` (path, size, mtime, title, aliases, tags, words), `TextPattern` (the index's regex engine with a step limit, so `matches` cannot hang) and `fold_text`. Queries read nothing else (REQ-QRY-12) | DEFAULTED 2026-11-02 |
| D75 | Block widgets in the editor core | `WidgetKind::{Svg, Html, Chart, Query}`; one variant carrying the registry's kind | **One variant, `WidgetKind::Block(&'static str)` (agent, 2026-11-02).** The editor core asks the registry in `md-syntax` and does not need to know the kinds; a new kind needs no change there. `Mermaid` keeps its own variant | DEFAULTED 2026-11-02 |

---

## 11. Licensing, platforms, distribution

### 11.1 Licensing

- Decided (D9): the application is GPL-3.0-or-later; the reusable crates are MIT OR Apache-2.0. This constrains every dependency choice.
- Layering rule: a permissive crate MUST NOT depend, even optionally by default, on GPL, LGPL or AGPL code. Copyleft dependencies (for example MuPDF) belong in the GPL layer or behind an opt-in feature in an application-layer crate, never in a permissive crate.
- Default split `[D]`: `app`, `app-ui` and `editor-ui` are GPL-3.0-or-later; every other crate under `crates/` is MIT OR Apache-2.0. Confirm per crate when interface contracts are written in Gate 0.
- Enforce with `cargo-deny` using a per-crate license allowlist (`deny.toml`, Appendix D), run in CI from day one.
- Observed licenses `[V]`: gpui-component Apache-2.0; writ MIT; zorite-editor and Zorite's reusable crates MIT; Markion MIT; Zorite application GPL-3.0 or later; Inviscid GPL-3.0; HelixNotes AGPL-3.0; Zorite documents an AGPL-3.0 HEIC decoder inside its bundle.
- `[V]` The `mupdf` crate is AGPL-3.0. Any AGPL dependency forces the application's license or must be isolated behind an optional feature or separate process.
- `[V]` nucleo is MPL-2.0, a file-level copyleft. It is acceptable as a dependency of a permissive crate if its own files stay unmodified (or any changes are published under MPL-2.0), but it must be on the `cargo-deny` allowlist explicitly and listed in the third-party notices. Prefer to use it only from the `index` crate.
- Run a dependency license and advisory audit in CI from day one. Generate third-party notices at build time.
- When forking an engine, preserve its license text, copyright notices and attribution.

### 11.2 Platforms

Targets (D19, D46, D48): Linux on amd64 and arm64 with Wayland and X11, developed and tested on Fedora 44 KDE. Windows 11 follows after the first release and is not supported before then. macOS and Windows 10 are not targets. `[V]` Zorite's stated minimums are the reference for GPUI-based builds.

### 11.3 Packaging and updates

- Linux: AppImage, deb, rpm, and a Nix flake; Flatpak optional. Windows (after the first release, D48): installer and package-manager manifests.
- OS-mandated icons (HC-9, REQ-VIS-7c) are generated from one vector source at build time.
- Updates are user-initiated or opt-in (D22). No silent updates.
- Provide a headless `cli` for scripting: reindex, search, lint, round-trip check. There is no export command (D50).

---

## Appendix A: Obsidian-compatibility reference

**Status `[U]`.** Written from general knowledge of Obsidian's documented behavior and not checked against its current help pages. In Gate 0, verify each rule against Obsidian's official documentation and turn the result into fixtures (7.3). Where Obsidian's behavior and this appendix disagree, Obsidian wins for compatibility and the appendix is corrected through the decision log.

### A.1 Links and embeds

```
[[Note]]                    link by name
[[Note|Alias]]              link with display text
[[Note#Heading]]            heading target
[[Note#Heading#Sub]]        nested heading path
[[Note#^block-id]]          block target
[[#Heading]]                heading in the same note
[[folder/Note]]             path-qualified
![[Note]]                   embed note
![[Note#Heading]]           embed section
![[Note#^block-id]]         embed block
![[image.png]]              embed image
![[image.png|300]]          image with width
![[image.png|300x200]]      image with width and height
![[file.pdf#page=3]]        embed PDF page
![alt|300](path/to/img.png) markdown image with width
[text](My%20Note.md)        markdown link, URL-encoded
[text](<My Note.md>)        markdown link, angle-bracket form
```

Resolution: by filename, case-insensitive, among all notes; ambiguity prefers the nearest folder; a path in the link narrows the match; frontmatter aliases participate.

### A.2 Callouts

```
> [!note]
> Body
> [!tip]- Collapsed by default, custom title
> [!warning]+ Expanded by default, foldable
```

Common types and aliases: note, abstract (summary, tldr), info, todo, tip (hint, important), success (check, done), question (help, faq), warning (caution, attention), failure (fail, missing), danger (error), bug, example, quote (cite). Unknown types are valid and get a default style. Callouts nest.

### A.3 Tags

`#tag`, `#nested/tag`. Letters, digits, underscore, hyphen and `/` are allowed. A tag cannot be only digits. A tag must be preceded by whitespace or the start of a line, and is not recognized inside code, links, URLs or HTML. Frontmatter `tags` (list or comma-separated) are tags too.

### A.4 Inline and block extras

| Syntax | Meaning |
|---|---|
| `==text==` | Highlight |
| `%%text%%` | Comment, inline or multi-line block; hidden in reading mode |
| `^block-id` | Block ID at the end of a paragraph or list item, or on its own line after a block (tables, quotes) |
| `$x$` and `$$ ... $$` | Math. "$5 and $10" must stay literal (the GitHub and pandoc rule `[V]` writ implements this) |
| `[^1]` and `[^1]: text` | Footnote reference and definition |
| `^[text]` | Inline footnote |
| `~~text~~` | Strikethrough |

### A.5 Frontmatter and properties

YAML between `---` fences at the very start of the file. Known keys: `tags`, `aliases`, `cssclasses` (ignored). Property types: text, list, number, checkbox, date, date-time. Values may hold wikilinks in quotes. Editing a property changes only that key's lines (5.8).

### A.6 Tasks

`- [ ]`, `- [x]`, and custom statuses such as `- [/]`, `- [-]`, `- [>]`, `- [!]`. Metadata tokens and inline fields are described in 6.5.

### A.7 Line breaks

Obsidian renders a single newline inside a paragraph as a line break unless "strict line breaks" is enabled. CommonMark renders it as a space. Default here follows Obsidian, with a setting (D21).

### A.8 Plugin blocks to preserve

Fenced blocks with info strings `dataview`, `dataviewjs`, `tasks`, `query`, `excalidraw`, and similar; Templater tags like `<% ... %>`. They are shown as ordinary code with an "unsupported block" badge and are never modified or executed.

### A.9 Compatibility test checklist

Every construct above has: a parse fixture, a decoration fixture (reveal on and off), a golden image, a round-trip test, and a "contained in code or HTML so not recognized" negative test.

---

## Appendix B: Ecosystem survey (as of 2026-10-09, re-verified 2026-10-10)

Everything marked `[V]` was read, not run. The first pass (2026-10-09) read project pages. The second pass (2026-10-10) checked versions, licenses and publication dates against the crates.io registry, read LICENSE files and `Cargo.toml` files from the repositories, and downloaded and searched the published sources of `gpui-pre`, `gpui-component`, `zorite-editor`, `writ`, `bezel-editor` and `twrite-gpui`. Changes from the first pass are called out in the rows.

**Still open for the bake-off and later gates (not verifiable by reading):** all performance and memory numbers (author-reported only); whether GPUI's AccessKit adapters work on each OS; IME on Wayland under GPUI; the git snapshot invariant on gix versus libgit2 (D6); PDF fidelity (D7); OCR accuracy and HEIC decoder licensing (D8); Mermaid and math fidelity (REQ-DGM-5).

### B.1 Existing applications

| Project | Stack | License | Notes |
|---|---|---|---|
| Zorite | Rust, GPUI, SQLite | App GPL-3.0 or later; reusable crates MIT `[V]` | Logseq-style journal. Notes live in a SQLite database with markdown export, not as a folder of files. Publishes crates for the editor, markdown reader, bidi, PDF viewer (hayro), whiteboard, math editor, cursors and OS spell-check. Documents about 86 MB RSS empty and 135 MB at 10k pages. Linux needs a Vulkan-capable GPU. Built in collaboration with Claude; repo has AGENTS.md and CLAUDE.md. https://github.com/packetThrower/zorite |
| zorite-editor 0.11.1 | Rust, GPUI | MIT `[V]` | Live-preview editor: marker hiding with offset maps, heading sizes, block widgets (image, code, table, math, Mermaid), IME, undo, soft wrap, spell-check hooks, scroll compensation. https://docs.rs/zorite-editor |
| writ 0.19.3 (2026-09-28) | Rust, winit, wgpu, Vello, Parley | MIT `[V]` | Hybrid editor and library. Rope, incremental tree-sitter-md, per-line layout, segment map, virtualized layout, headless core, headless rasterizer, Obsidian callouts, tables, math, Mermaid, inline git diff. Monospace font required; ATX headings only; Rust and Bash highlighting only; 8 stars. https://github.com/wilfreddenton/writ |
| Markion | Rust, GPUI | MIT `[V]` | Source-backed "Visual Edit" mode that shows exact source for constructs it cannot render byte-exactly. pulldown-cmark. Git backup and sync, atomic writes, recovery manager, image ingestion. String buffer, not a rope. https://github.com/willmove/markion |
| Inviscid | Rust, GPUI | GPL-3.0 `[V]` | Pre-0.1. Live preview and source modes work; search, outline, file watcher, rope buffer, math and Mermaid are unchecked roadmap items. https://github.com/KiraKiraAyu/Inviscid |
| Velotype | Rust, GPUI | Apache-2.0 `[V]` | Block-tree runtime model; falls back to raw markdown when unsure; roadmap lists large-document optimization. https://github.com/manyougz/velotype |
| GPUI Notes | Rust, GPUI | MIT `[V]` | Small, Obsidian-inspired. https://github.com/TheMysticLynx/gpui-notes |
| Ferrite | Rust, egui | MIT `[V]` | Editor for markdown, JSON, YAML, TOML with split and WYSIWYG-style views; native Mermaid for 11 diagram types, with documented differences from mermaid.js. https://github.com/OlaProeis/Ferrite |
| Scribe | Rust, GTK4, libadwaita | AGPL-3.0 `[V]` | GNOME-only. Renders over a plain text buffer with text tags. https://github.com/gnacho/scribe |
| HelixNotes | Rust, Tauri 2, SvelteKit | AGPL-3.0 `[V]` | Web UI; Tantivy search. |
| Tolaria | Tauri, React, TypeScript | AGPL-3.0 `[V]` | Git-first; block-based editor. https://github.com/refactoringhq/tolaria |
| VaultCore | Tauri, Svelte, CodeMirror 6 | MIT `[V]` | CM6 live preview, Tantivy, embeddings. https://github.com/herox215/Vaultcore |
| Lokus, NslNotes | Tauri plus web UI | MIT, MIT `[V]` | https://github.com/koolninad/lokus , https://github.com/nicklargent/nslnotes |
| bezel-editor 0.2.11 (new) | Rust, GPUI | MIT `[V]` | A Notion-style block editor for GPUI over a markdown document model; updated 2026-10-09. Block-oriented, which probably does not fit byte-exact source editing `[U]`. https://github.com/crabtalk/bezel |
| twrite 0.21.0 (new) | Rust, GPUI | MIT `[V]` | A text editor engine for GPUI. `twrite-core` is headless (buffer, movement, syntax, hooks). Markdown live-preview support not assessed. https://github.com/ToonionOfficial/twrite |
| Faust (new) | Rust | MIT `[V]` | Live markdown preview for Obsidian vaults, described as having "the look of a TUI and the rendering of a GPU app". Never writes to the vault. Panes, tabs, vault index, wikilinks, tags. Very early (7 commits seen). Toolkit not checked. A visual reference for HC-8. https://github.com/nak0x/faust |
| KuNotes (new) | Rust, GPUI, GPUI Kit | no license found `[V]` | Minimal Obsidian-style vault app: live, source, split and preview modes, tabs, quick switcher, external-change sync. CommonMark features only. With no license, nothing in it can be reused. https://github.com/sofyan-rs/kunotes-gpui |
| MoraNote (new) | Rust, GPUI | MIT `[V]` | Native markdown editor for macOS and Windows with live preview, themes and export to PDF, Word, EPUB and HTML. https://github.com/MageGojo/moranote-markdown-editor |
| Flynt (new) | Rust, Dioxus, CodeMirror 6 | Business Source License 1.1 `[V]` | Vault of `.md` files with an agent sidebar and graph. Web editor and source-available, so neither native nor open source in this document's sense. https://github.com/styrene-lab/flynt |

Not surveyed this session `[U]`: Logseq, Joplin, SiYuan, Trilium, Zettlr and similar, believed to be Electron or web-based.

### B.2 Toolkits and text engines

| Item | Facts |
|---|---|
| GPUI Kit and gpui-component 0.7.1 (Apache-2.0, published 2026-10-05) `[V]` | Changed: the first pass said 0.6.x. Styled component layer over GPUI. Editor with highlighting, line numbers, folding, decorations on byte ranges, diagnostics, search and replace, LSP hooks, transaction-based undo. A display map for soft wrap and folding. Ropey, optional tree-sitter including markdown, resvg (Windows-only dependency in its manifest). Depends on `gpui-pre` pinned to exactly 0.3.8. https://github.com/longbridge/gpui-kit |
| `gpui-pre` 0.3.8 (Apache-2.0, published 2026-10-05) `[V]` | A snapshot of Zed's GPUI at commit zed@279fe07, republished because the `gpui` crate on crates.io is stuck at 0.2.2 from 2025-10-22. This is what gpui-component and the Zorite crates build on (R2). |
| GPUI accessibility `[V]` | Changed: the first pass found nothing. `gpui-pre` 0.3.8 contains an accessibility guide and a per-window accessibility module built on AccessKit 0.24. It documents text-input roles, text runs and a text-selection API. Which OS adapters are complete is not verified `[U]`. |
| gpui-component input widget `[V]` | Sets the accessible role (multiline text input for the editor), label and value, and handles value-set actions. It does not expose caret or text selection. |
| 2026 Rust GUI survey `[V]` | Slint, egui and GPUI Component rated solid for IME and accessibility; GPUI itself ships no text-input widget; iced's IME was rated problematic. Not re-read on 2026-10-10. https://blog.wybxc.cc/blog/rust-gui-survey-2026/ |
| iced 0.14.0 (2025-12-07) `[V]` | Release notes list input-method support, headless testing and text-editor improvements. https://github.com/iced-rs/iced/releases/tag/0.14.0 |
| Parley 0.12.0 and fontique 0.12.0 (both published 2026-10-09) `[V]` | Rich-text layout: shaping, line breaking, bidi, alignment, inline boxes. Ranged and tree style builders. A ready-made editor applies one style to the whole text and has a reworked document-space IME composition model. Apache-2.0 OR MIT. https://docs.rs/parley |
| Vello 0.11.0, wgpu 30.0.1, winit `[V]` | winit's stable release is 0.30.13; 0.31 is still in beta (0.31.0-beta.3, 2026-09-04). |
| Masonry and Xilem 0.4.0 `[V]` | Last crates.io release 2025-10-29. Masonry's text area wraps Parley's editor. The 2026 survey reports IME and screen-reader support with a CJK font-setting issue. https://github.com/linebender/xilem |
| Slint 1.18.1 `[V]` | License is GPL-3.0-only, a royalty-free license, or a commercial one. Rated solid for IME and accessibility in the survey. Listed as an alternative toolkit for D2; its own widget model would have to host the editor. |
| egui 0.36.2 `[V]` | MIT OR Apache-2.0. Ferrite (B.1) is built on it. |
| cosmic-text 0.19.0 `[V]` | MIT OR Apache-2.0. Shaping and layout used by iced. Inline-object support not confirmed `[U]`. |
| AccessKit 0.25.1 (2026-09-25) `[V]` | Was `[U]`. MIT OR Apache-2.0. The accessibility layer GPUI uses. |

### B.3 Libraries by concern

| Concern | Candidates | Notes |
|---|---|---|
| Rope buffer | ropey 1.6.1 (stable; writ) `[V]`; ropey 2.0.0-beta.1 (2025-08-02, still beta; gpui-component) `[V]`; crop 0.4.3 (2025-04-25, MIT) `[V]` | D4 default of ropey 1.x stands |
| Undo | `undo` 0.52.0 (2025-03-08) `[V]` | |
| Incremental markdown parse | tree-sitter-md 0.5.3 (2026-02-26, MIT) `[V]`; tree-sitter-highlight 0.27.1 `[V]` | Block tree plus per-paragraph inline trees |
| Strict markdown parse | pulldown-cmark 0.13.4 (2026-05-20, MIT) `[V]` | Options for tables, math, footnotes, strikethrough, task lists, GFM, YAML metadata, definition lists, wikilinks |
| Extended markdown parse | comrak 0.56.0 (BSD-2-Clause, 2026-10-06) `[V]` | Extensions: alerts, math, wikilinks, front matter, footnotes, underline, sub and superscript, spoiler. https://docs.rs/comrak/latest/comrak/struct.ExtensionOptions.html |
| Syntax highlighting | tree-sitter-highlight `[V]`; syntect 5.3.0 with two-face 0.5.2 `[V]` | |
| Text layout and fonts | Parley 0.12, fontique 0.12 `[V]` | |
| Rendering | Vello 0.11, wgpu 30, winit `[V]`; GPUI renderer `[V]` | |
| Full-text search | Tantivy 0.26.2 (MIT) `[V]` (HelixNotes, VaultCore); SQLite FTS5 trigram `[V]` (Zorite) | D5 |
| Fuzzy matching | nucleo 0.5.0 `[V]` | Changed: the license is MPL-2.0, not permissive, and the last release was 2024-04-02. See 11.1. |
| Git | gix 0.89.0 `[V]`; git2 0.21.0 (libgit2 1.9.7 vendored) `[V]`; the `git` binary | D6 decided: libgit2. Both passed the snapshot invariant in a spike (`evidence/d6-git/`). Both crates are MIT OR Apache-2.0; libgit2 itself is GPL-2.0 with a linking exception `[V]`. Changed: the first pass said gix 0.84. With default features off, gix 0.89 requires choosing a hash feature (`sha1` or `sha256`) `[V]`. |
| Text diff | imara-diff 0.2.0 (Apache-2.0, 2025-06-14) `[V]` | |
| File watching | notify 8.2.0 stable (9.0.0-rc.5 exists) and notify-debouncer-full 0.7.0 stable (0.8.0-rc.2 exists) `[V]` | Use the stable line. |
| Images and SVG | `image` 0.25.10 `[V]`; resvg 0.48.1 `[V]` | Changed: the first pass said resvg 0.45 and 0.46. |
| HEIC and AVIF | HEIC: out of scope (D38); Zorite bundles an AGPL-3.0 HEIC decoder `[V]`. AVIF: `image` 0.25.10 feature `avif-native` (dav1d bindings plus mp4parse) `[V]`; `rav1d` 1.1.0 (BSD-2-Clause, pure Rust) `[V]`; `avif-decode` 3.0.0 (BSD-3-Clause) `[V]`; `avif-parse` 2.1.0 (MPL-2.0) `[V]`; libdav1d's own license `[U]` | D38. Obsidian accepts avif, bmp, gif, jpeg, jpg, png, svg and webp `[V]`. https://obsidian.md/help/Files+and+folders/Accepted+file+formats |
| Math | RaTeX: `ratex-parser`, `ratex-layout`, `ratex-render`, `ratex-svg` and others at 0.1.14 (MIT, 2026-07-28), and `ratex-gpui` 0.4.1 from the Zorite repository `[V]`. The crate named plain `ratex` is a 0.0.1 stub. | KaTeX-compatible. `ratex-svg` gives vector output, which fits HC-9. https://github.com/erweixin/RaTeX |
| Mermaid | mermaid-rs-renderer 0.3.1 (23 types), ariel-rs 0.4.0 (28), rusty-mermaid 0.2.0 (25), mmdflux 2.6.1, all MIT `[V]` | Claims, unmeasured. https://github.com/1jehuang/mermaid-rs-renderer |
| PDF | hayro 0.8.0 (Apache-2.0 OR MIT) via gpui-pdf 0.6.1 `[V]`; pdfium-render 0.9.4 (MIT OR Apache-2.0, binds the PDFium library) `[V]`; mupdf crate 0.8.0 (AGPL-3.0) `[V]` | D7. D32 means raster page output is acceptable. |
| OCR | ocrs 0.13.1 (MIT OR Apache-2.0): early preview, Latin only `[V]`; Tesseract bindings `[U]`; platform engines `[U]` | https://github.com/robertknight/ocrs |
| Bidi | gpui-bidi 0.1.1 `[V]`; unicode-bidi 0.3.18 `[V]` | |
| Spell-check | os-spellcheck 0.2.1 covering NSSpellChecker and ISpellChecker `[V]`; Linux coverage `[U]` | |
| Accessibility bridge | AccessKit 0.25.1 `[V]` | Used by GPUI (B.2) |
| Clipboard | arboard 3.6.1 (2025-08-23) `[V]`; HTML clipboard reading must be verified | |
| Metadata store | rusqlite 0.40.2 (MIT) `[V]` | |
| Graph layout (6.16) | No maintained, fitting layout crate was confirmed `[U]`. Plan to implement Barnes-Hut force-directed layout in the `graph` crate. Emeraldian, a ratatui app, lists a force-directed graph `[U]`. | Check licenses before reading any code |

### B.4 Observations

1. Two independent projects (writ and zorite-editor) arrived at the same editor design: hide markers, map display to source per line, virtualize layout. That is evidence the design in section 5 is sound.
2. writ migrated from GPUI to winit, wgpu, Vello and Parley and replaced GPUI's list virtualization with its own math `[V]`. A custom stack is viable; so is the cost.
3. Finished applications found either keep notes in a database, use a web UI, or lack features in section 3.2. The combination of native UI, folder of files, live preview, git and the full feature set appears open.
4. Reuse is licensed generously (MIT and Apache-2.0) for the editor layers, but the upstreams are young and small. Plan to own whatever is forked.
5. Verified numbers for memory and performance are author-reported only. Nothing here was measured.
6. Accessibility has moved from "missing" to "available in the toolkit, absent in the editors". GPUI's core has AccessKit integration with text and selection APIs. None of zorite-editor, writ, bezel-editor or twrite contains any accessibility code (searched in the published sources `[V]`). Whichever editor wins, the project must build the editor's accessibility tree itself (E6, R3).
7. GPUI-based Obsidian-style vault apps are starting to appear (KuNotes, MoraNote, Faust). None was checked against section 3, and none appears to have the feature set. Observation 3 still holds, but there is more prior art to read, and Faust is a visual reference for the terminal-inspired direction (HC-8).
8. Pinning facts: the `gpui` crate on crates.io is a year old and everything uses `gpui-pre` snapshots (R2); ropey 2.0 has been in beta since 2025-08; notify 9 is a release candidate; winit 0.31 is in beta; Masonry and Xilem have not had a crates.io release since 2025-10-29.

---

## Appendix C: Editor bake-off scoring sheet

Copy this per run. One sheet per candidate per platform.

**Environment record:** hardware, OS and version, display server, GPU and driver, scale factor, candidate commit or version, toolkit versions, date, tester.

| ID | Criterion | Result (PASS, PARTIAL, FAIL) | Evidence (path or link) | Fix cost if not PASS | Notes |
|---|---|---|---|---|---|
| E1 | Typing latency | | | | |
| E2 | Open and scroll | | | | |
| E3 | Conceal and reveal | | | | |
| E4 | Mapping | | | | |
| E5 | IME | | | | |
| E6 | Screen reader | | | | |
| E7 | Bidi and scripts | | | | |
| E8 | Widgets (one row per widget in 5.8) | | | | |
| E9 | Async content | | | | |
| E10 | Undo | | | | |
| E11 | Proportional fonts | | | | |
| E12 | Round-trip | | | | |
| E13 | Memory | | | | |
| E14 | Platforms | | | | |
| E15 | Testability | | | | |
| E16 | Maintainability | | | | |
| E17 | Custom vector drawing (check only) | | | | |
| E18 | Multiple windows | | | | |
| E19 | Hybrid and fallback graphics | | | | |

**Summary:** MUSTs passed, MUSTs with bounded fix plans (with cost), MUSTs failed, total cost of ownership estimate, recommendation.

---

## Appendix D: Repository layout and context-file starter

```
<repo>/
  README.md
  ARCHITECTURE_AND_DESIGN.md      this document
  AGENTS.md                       context file (see below)
  DECISIONS.md                    running decision log (mirrors section 10)
  Cargo.toml                      workspace
  crates/
    text-buffer/  md-syntax/  md-transforms/  editor-core/  vault-core/
    index/  extract/  vcs/  tasks/  media/  render-diagrams/  pdf-core/
    graph/  workspace/  app-model/  editor-ui/  app-ui/  app/  cli/  testkit/
  fixtures/
    commonmark/  gfm/  obsidian/  pathological/  clipboard/  mermaid/  pdf/  vaults/
  docs/
    bakeoff/  evidence/  user/  contributor/
  deny.toml                       license and advisory policy
  .github/workflows/              CI (or the equivalent for your host)
```

**Context-file starter.** Many coding tools read a repository-root context file by name (`[V]` AGENTS.md and CLAUDE.md both appear in the surveyed repositories). Keep one file and copy or link it to whatever names your tools need.

```markdown
# Project context

Read ARCHITECTURE_AND_DESIGN.md first. It is the specification.

## Rules
1. Work from requirement IDs. Every change names the IDs it advances.
2. Write acceptance tests first. Never weaken a test to make it pass; ask the owner.
3. Core crates have no GUI or GPU dependency (INV-ARCH-1). Check before adding a dependency.
4. Never add a path that parses a note and serializes it back (P2).
5. Never write to a note the user did not edit (INV-NOWRITE).
6. Use the headless harness to look at rendering. Attach evidence to any claim that UI works.
7. A new dependency needs a license check and a reason recorded in DECISIONS.md.
8. If reality contradicts the spec, stop and record a decision before continuing.
9. Stop-the-line conditions are in section 8.3.

## Commands
(fill in: build, test, lint, golden update, benchmarks, fuzz)

## Current gate
(fill in)
```

---

## Appendix E: Glossary

| Term | Meaning |
|---|---|
| Vault | A folder of notes and attachments opened as a workspace |
| Live preview | Editing mode that renders markdown inline and reveals syntax at the caret |
| Source mode | Raw markdown with syntax highlighting |
| Reading mode | Non-editable rendered view |
| Conceal and reveal | Hiding syntax markers away from the caret and showing them at it |
| Marker | The syntax bytes of an element, such as `**`, `#` or `[[` |
| Marker contract | The parser's promise to expose marker and content ranges for every node (5.4) |
| Decoration | A styling, concealing or widget instruction attached to a byte range |
| Overlay | Decorations contributed by other subsystems (search hits, diff, diagnostics) |
| Display map | The derived mapping between buffer bytes and what is drawn (5.6) |
| Affinity | Which side of a boundary a caret position prefers when two display positions share a source offset |
| Inline box | A widget laid out inside the text flow |
| Block widget | A widget that replaces a range of lines |
| Snapshot | An autosave commit on a hidden git ref (6.4) |
| Checkpoint | A real commit on the current branch (6.4) |
| Sidecar | A small file stored next to a user file, such as PDF annotations |
| Fingerprint | Size, modification time and content hash used to detect changes |
| Gate | An internal build checkpoint (8.1); not a release |
| Bake-off | The time-boxed comparison of editor engines (5.12). The owner calls it the tryout. With D1 decided provisionally, it now validates the chosen engine |
| Golden test | A test comparing output to a stored, reviewed reference |
| TSV | Tab-separated values, the plain-text form spreadsheets put on the clipboard |
