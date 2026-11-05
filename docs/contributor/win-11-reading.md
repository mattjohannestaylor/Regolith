# REQ-WIN-11: focus, IME, accessibility and scale factor (reading, 0.2.47)

Read against the requirement text (per-window focus, IME context, accessibility tree and scale factor, one UI thread)
and the window code. Verdicts use the words in the reading-verdicts key.

| Part | Verdict | Basis |
|---|---|---|
| Per-window focus | holds, untested | Each window is one `RootView` with its own `FocusHandle` (`focus: cx.focus_handle()`). The app opens exactly one window (`run_window` makes one `open_window` call), so "per window" is not yet exercised. Multi-window is a gap: WIN11-GAP-2. |
| IME context | holds by construction, untested | The editor is the window's text input (`EntityInputHandler`, vendored editor). gpui delivers IME to the focused input of the window. The editor's composition path is guarded for read-only (patch 3). Not run on a machine with an IME. |
| Accessibility tree | partly implemented | Block cards carry a role and an `aria_label` from their text alternative. The new PDF pane buttons and graph filter buttons carry `aria_label` from the catalog (0.2.47). The editor's text, caret and selection are not in the tree: ED-8-GAP-1 and ZG2. |
| Scale factor | partly implemented (0.2.47) | PDF pages are rasterised at `window.scale_factor()` and drawn at logical size (`set_device_scale`), with a test. Diagram and math pictures are not rasterised per scale: WIN11-GAP-1. gpui scales text and layout itself. |
| One UI thread and event loop | holds by construction | gpui runs windows on the main thread. Background work (layout, drawings, index) returns through `cx.background_executor` and `cx.notify`. Confirmed by reading the spawn sites, not by a test. |

## Gaps logged

- **WIN11-GAP-1:** diagram, math and image pictures are not rasterised at the window's scale factor.
- **WIN11-GAP-2:** the app opens one window. A second window, with its own focus, IME and scale, is not built.
  REQ-WIN-1 (sessions shared by windows) depends on it.

## For the owner's bake-off (E18)

- Two monitors with different scales: drag the window between them, and check the PDF pages stay sharp.
- An IME (Japanese or Chinese) typing into a note: composition shows, commits once, and undo removes it in one step.
- A screen reader (Orca on the reference machine): the PDF buttons and the graph filter buttons are announced by label.
  The editor's text is not expected to be read yet (ED-8-GAP-1).
