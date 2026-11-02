# Query corpus (AC-QRY-1, AC-QRY-3)

`*.query`: a header (`vault: sample`, `expect:` and one expected row id per line), a line `---`, then the
query. The vault `sample` is the fixed six-note, six-task vault of `crates/blocks/tests/acceptance.rs`;
the clock is Thursday 2026-10-29 at noon UTC with weeks starting on Monday. A row id is the note path for
a note, `path:line` (line from 0) for a task, and the first cell for a grouped table.

`errors/*.err`: a first line `error: LINE:COL: MESSAGE`, `---`, then a query that must fail. The message
in the file is a prefix of the real message. The messages are part of the interface: a change to one is a
change to this corpus, on purpose.
