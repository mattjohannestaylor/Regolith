# editor-ui contract

Requirements: REQ-ED-4, 7, 8, 9 and 10, the parts that need no window. Code:
`crates/editor-ui/src/contract.rs`. Tests: `crates/editor-ui/tests/acceptance.rs`.

## What it is

The layer a toolkit paints from, on top of `editor-core` (its only workspace dependency). Gate 0 fixes
what is not drawing, so it can be tested: the accessibility tree a screen reader reads, the IME
composition session, which text may be spell-checked, and which font role text uses. Painting,
scrolling, widgets and the toolkit bridge wait for the Gate 1 smoke test (D1).

## Decisions `[A]`

- **Accessibility tree**: one line per display line with the text that is **shown** (markers hidden,
  substitutions used, an inline widget as U+FFFC) and a role (paragraph, heading level, quote, callout,
  code). Positions are a line and a count of Unicode scalar values. The caret is the head of the primary
  selection; Reading mode is read-only.
- **IME**: the preedit is kept in the session and drawn by the toolkit; it is **not in the buffer**, not
  dirty, and not in the undo history. A commit replaces the selection (or inserts) as **one undo step**
  with `Origin::Command`, caret after it. Cancel changes nothing. An empty preedit ends the composition.
  Reveal state is frozen while composing (`set_composition`, R4).
- **IME in the GPUI window (D239)**: GPUI has no out-of-buffer preedit. It delivers marked text through
  `EntityInputHandler::replace_and_mark_text_in_range`, and the live engine keeps that marked text in its
  own buffer. The host seam still holds the rules above: the preedit is never queued for `take_edits`, so
  the session's text is not dirty, autosave writes the text from before the composition, and undo never
  sees it; the commit is the one edit that replaces the marked range. The engine freezes reveal at the
  caret and selection that started the composition, so moving the IME caret inside the preedit reveals no
  hidden markers. `ImeSession` remains the model for a host whose toolkit draws the preedit itself; the
  two differ only in where the preedit lives, and the engine test
  `ime_preedit_is_marked_text_outside_the_host_edits` checks the window-side contract.
- **Spell-check**: the operating system's service is a `SpellChecker`; only prose is sent. Code, URLs and
  link destinations, frontmatter, math, HTML and wikilink targets are skipped; link text and a wikilink
  alias are checked. Results are ranges into the source.
- **Fonts**: code is monospace, everything else prose; interface chrome is chosen by the caller.

## What the tests exercise

The tree in live preview, source and reading modes, characters versus bytes; a preedit that leaves the
buffer alone, a commit that is one undo step, replacing a selection, cancelling; spell ranges around
code, links, frontmatter, math and wikilinks; font roles.

## Not covered (pending)

Real IME and bidirectional shaping, emoji and CJK rendering, screen-reader plumbing, performance budgets
(REQ-ED-9) and the operating system's spelling service.
