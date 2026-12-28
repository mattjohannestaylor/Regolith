# app-model contract

Requirements: REQ-CMD-1 and 5, REQ-SET-1 to 4. Code: `crates/app-model/src/contract.rs`.
Tests: `crates/app-model/tests/acceptance.rs`.

## What it is

The application's vocabulary without a toolkit: the command registry that every surface dispatches
through, keymaps, layered settings, themes as token files, and message catalogs. No workspace
dependencies. What a command does to the text (REQ-CMD-3 and 4) is `md-transforms`; the toolbar and
menus (REQ-CMD-2) are `app-ui`. Platforms: Linux now, Windows 11 later (D48); `Mod` means Ctrl.

## Decisions `[A]`

- **Commands**: a stable dotted id (lowercase ASCII, digits, `.`, `-`, `_`), a label, a default binding
  and an enabled-when predicate over context flags. One handler per command, told which surface called.
  Disabled and unknown commands do nothing. The palette lists enabled commands only, sorted by label.
- **Keymap**: chords are canonical (`Ctrl+Alt+Shift+Super+Key`). **A chord in conflict runs neither
  command**, but the binding is still made so both sides can be seen and fixed. Unbinding is explicit
  and survives until `reset`. The cheat sheet is a Markdown table. Overrides live in
  `.regolith/hotkeys.toml`.
- **Settings**: TOML layers (defaults, user, vault); unknown keys and untouched lines and comments are
  preserved on write; a value of the wrong type is reported by `validate` and skipped when resolving.
  The known keys are `appearance.*`, `fonts.prose|code|ui` (independent) and `editor.line_length`.
- **Themes**: required color tokens, five-step scales, opaque backgrounds. D213 makes the app dark
  only: one `dark` theme of kind `HighContrast` ships, text/muted/link/error must clear 7:1 and
  accent/border/focus 3:1, and the theme carries the terminal palette tokens `cursor` and
  `ansi-0..15` (REQ-VIS-5). A token file may replace the built-in theme; a `light` file is refused
  with a reason, and unknown top-level keys, keys under a wrong table or unknown tables are a parse error rather than silently ignored. There is no mode switch and no system appearance request.
- **Catalogs**: `{name}` placeholders, `{{` and `}}` literal braces, a pseudo-locale (`en-XA`) with every
  letter accented, and right-to-left detection by primary language.

## What the tests exercise

Dispatch from every surface, ids, enabled state, palette; chord parsing, keymaps, conflicts, the cheat
sheet and the hotkeys file; defaults, precedence, preservation and validation of settings; the shipped
theme, contrast, validation, token files and the refusal of a light file; messages, the
pseudo-locale, missing translations and RTL.

## Not covered (pending)

Locale-aware dates, numbers and plurals (CLDR), the scan of the interface for hard-coded strings and the
RTL snapshot (`app-ui`).
