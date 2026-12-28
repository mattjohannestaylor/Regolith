# Screen-reader walkthrough: blocks (7.3, AC-BLK-5, REQ-BLK-13, REQ-QRY-14)

Run with a screen reader on the owner's machine (Orca on Fedora, KDE). Each step says what to do and what
must be heard. A step that fails is a bug against the requirement named in its heading. Record the result and
the reader's version in the table below.

Preparation: open the vault in `test_vaults/test_vault_primary/blocks/`, which holds one note with a chart, a query showing a table,
a query showing tasks, and an `rg-html` block with a removed script (the badge).

## Step 1: a chart (REQ-BLK-13)

1. Move the caret to the note that holds the chart, and move down to the chart with the arrow keys.
2. Expected: the reader announces an image whose name is the chart's text alternative, for example
   "Chart: bar, 1 series, 3 points", followed by its title. It does not read the bars or the numbers one by one.
3. The chart's values are in the text alternative only when the chart declares `alt:`. Check that the note's
   `alt:` text is what is read.

## Step 2: a table result (REQ-QRY-14)

1. Move down to the query block that shows a table.
2. Expected: the reader announces a table, with its row and column counts ("table, 4 rows, 3 columns" or the
   wording of the platform), and moves by cell with the table keys.
3. Expected: column headings are announced with each cell.
4. The reader must not announce the block as a picture. A table announced as an image is a failure.

## Step 3: a task result (REQ-QRY-14, REQ-QRY-10)

1. Move down to the query block that lists tasks.
2. Expected: a list whose items are announced as tasks, each with its state ("checkbox, not checked" or
   "checked"), its text and its due date when it has one.
3. Move to the first task checkbox and press Space.
4. Expected: the reader announces the new state. The note's line changes and no other line does
   (REQ-TASK-6); the check is made in the test, this step confirms that the announcement matches it.

## Step 4: the removal badge (REQ-BLK-8)

1. Move to the `rg-html` block.
2. Expected: the block is announced, then its badge: "Removed 1 item: 1 element" (or the count in the test note).
3. The removed script's text must not be read.

## Step 5: a drawing in progress (REQ-BLK-3)

1. Insert a new `rg-query` block with a slow query (the timeout setting `blocks.timeout_ms` set to 100 for the test).
2. Expected: a placeholder announced as "Drawing…", then the result or the timeout message. The reader must not
   lose focus when the result arrives.

## Record

| Step | Reader and version | Result | Notes |
|---|---|---|---|
| 1 | | | |
| 2 | | | |
| 3 | | | |
| 4 | | | |
| 5 | | | |
