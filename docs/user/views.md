# Views beyond notes

## Graph (`Ctrl+Alt+G`)

The graph is a first-class tab opened from the **Graph** menu in the top row beside View (its first row reads **Open graph**, or **Close the graph** while the graph tab is showing); `Ctrl+Alt+G` opens it in the local scope of the open note. The map draws one circle per note and the links between them; attachment nodes and ghost nodes for unresolved links can be shown from the filter row. Drag the map to pan, drag a node to move and pin it, zoom with the wheel, and switch between the map and the list in the toolbar.

The toolbar's filter controls toggle orphans, attachments, unresolved links and only the open note's folder; **Filters…** opens the name and tag boxes. **Local** shows only the neighbours of the open note at the chosen depth, with controls for depth, direction and pinning; the menu's **Whole vault** row goes back to the entire vault. The menu also has **Filter by name…** and **Filter by tag…**, which open the filter row with the caret already in the named box. Hovering a note node shows a preview of its note without moving the map; clicking it opens the note. Labels are placed so they do not overlap circles or each other; in a dense hub the crowded labels are omitted rather than drawn over one another.

## PDF

A PDF opens from the file tree or from View → PDF → Open PDF… in its own tab. Its viewer and editing controls are row 2 of the fixed two-row formatting toolbar, in seven labelled groups:

- **Page**: Previous page, the editable `N / M` page box, Next page. Type a page number and press Enter to jump there.
- **Zoom**: Zoom out, the percentage readout, Zoom in, Fit width, Fit page.
- **Document**: Find, Highlight, Outline, Rotate page, Save edited copy, Close.
- **Edit page**: a direct Delete page button and a chevron for Crop page and Copy pages.
- **Markup**: a direct Add highlight button and a chevron for Add text, Add ink, Add square, Add underline and Add popup.
- **Objects**: a direct Flatten button and a chevron for Delete annotation, Attach file and Delete attachment.
- **Form**: the Form fields button.

There is no separate per-pane PDF header or edit bar. Row 1 keeps the shared Undo/Redo and text-formatting controls with the unavailable reasons. `Ctrl+Alt+P` prints the open note or PDF (see [Blocks](blocks.md#printing) for notes); `Ctrl+F` opens the PDF's Find bar.

Find opens a strip under the toolbar with the search box, the live match count and Previous/Next buttons; matches are drawn on the pages. Outline toggles the right-hand panel listing the PDF's bookmarks (click one to jump to its page) and the saved highlights with their **Remove highlight** action. Highlight turns the current text selection into a highlight annotation kept in `Board.pdf.annotations.json` beside a PDF named `Board.pdf`, and drawn on the page; the PDF file itself is not changed by that action. Rotate page, Delete page, Crop page, Copy pages, the Markup tools, Flatten, Attach file, Delete attachment and form field values change the document in memory. **Save edited copy** writes that edited PDF beside the original as a new `-edited.pdf` file, or `-edited-2.pdf`, `-edited-3.pdf` and so on when an edited copy already exists. The original PDF is never overwritten. Selecting text on a page and pressing `Ctrl+C` copies it.

### Form fields

Click **Form fields** to open the form panel under the toolbar. Every form field in the document gets a row with its name, a text box and a **Set** button; checkbox fields show `true` or `false`. Type a value and click **Set** (or press Enter) to write it into the PDF in memory; the status line confirms the change. **Save edited copy** then writes the filled document to a real new PDF.

PDF viewing and editing require the PDFium library. If it is not available the tab says plainly that the app is broken and why; it does not silently switch to a less capable renderer. Passwords and failed documents show an explanatory message rather than a blank page. Internal PDF links jump within the document; a clicked web or email link opens in your browser or mail app — Regolith itself still connects to nothing.

## Attachments

Clicking a non-markdown file in the file tree opens it in its own attachment tab. PNG, JPEG, WebP and SVG images are drawn; other types show their kind and size. Every attachment has **Open with default app** and **Reveal in file manager** buttons. PNG attachments also offer **Edit image** and **Extract text (OCR)**, described below.

## Notes linked from other vaults

An ordinary Markdown link to a file on disk opens that file in a **read-only linked-note tab**:

```markdown
[Friend](../family/Friend.md)
```

The path is resolved relative to the note holding the link; an absolute path or `file:` URL also works. The active vault's session stays authoritative and nothing is written to the target. There is no vault registry, no `[[alias:Note]]` address and no cross-vault browser. If you have old `[[alias:Note]]` links, the opt-in tool `scripts/migrate_cross_vault_links.py` converts them to ordinary relative links: it does a dry run by default, makes backups, and only writes when you explicitly ask it to with `--apply`.

## Native diagram tabs

Mermaid, Excalidraw and draw.io diagrams are drawn and edited **natively** — there is no embedded webview, and no bundled draw.io icon, stencil or template assets. Open them with `Ctrl+Alt+Shift+V`, `Ctrl+Alt+Shift+E` and `Ctrl+Alt+Shift+X`, or from the **View** menu's Mermaid, Excalidraw and draw.io submenus. Each opens as a standalone tab; its diagram controls live in row 2 of the fixed formatting toolbar (and in the matching View submenu), with the drawing or editor filling the pane below.

- **Mermaid** supports all 23 diagram kinds. A Mermaid fence in a note is drawn as a vector card; the native editor draws the diagram and keeps a source box in two-way sync (a visual edit rewrites the source, and typing in the source reparses the diagram live). **Edit source** opens the source box, and **Apply source** re-applies its text. The toolbar shows only the actions the active diagram kind supports, and the Mermaid menu greys unsupported rows with the reason. When the active kind or source has syntax the visual editor does not handle — such as some titles, Gantt settings, composites or other source-only features — the editor lists it in a `Source only:` banner below the drawing and list; a Flowchart with unsupported syntax stays source-edited and the editor keeps drawing the last valid diagram. Visual editing is available for flowcharts, class diagrams (classes, members, annotations, relations), state diagrams (states, descriptions, transitions, notes, kinds), ER diagrams (entities, attributes, relations), requirement diagrams, mindmaps, sequence diagrams (participants, messages, notes, autonumber), pie, quadrant and XY charts, Gantt charts, timelines, journeys, GitGraphs, Sankey flows, packet fields, Kanban boards, architecture diagrams, radar curves and axes, treemaps and ZenUML's flat message list; C4 and block diagrams remain source-edited with a live preview. A selectable list of the diagram's items sits under the canvas, and **Properties** opens a one-field property box for the selected item (the label field when its form has one, otherwise the first field); **Apply** (or **Rename** for a Flowchart node) writes that field, and editing other fields or several fields at once stays in the source box. Each diagram tab has its own undo/redo history (`Ctrl+Z`/`Ctrl+Shift+Z` and the row-1 Undo/Redo buttons), its own source and property boxes, and its own selection; switching tabs never leaks one diagram's state into another. While the source has a syntax error the last valid drawing stays visible as a marked stale preview, and visual edits and export are refused until the source is fixed. `.mmd` files open from the file tree as Mermaid tabs and Save (or `Ctrl+S`) writes them back as `.mmd`, keeping the existing on-disk-change copy behaviour (a `.mmd` tab has no Save toolbar button of its own; use Save or `Ctrl+S`). Mermaid lays out the drawings itself, so diagrams are never dragged by hand. **Export SVG** and **Export PNG** are available.
- **Excalidraw** opens the real `gpui-excalidraw` editor as a standalone tab: its own tools, selection, undo history and hand-drawn canvas. Its row-2 controls are **Save .excalidraw**, **Export SVG** and **Export PNG**. Its online Sign up action is removed from Regolith's offline build. A saved `.excalidraw` file reopens from the vault as the same editable tab; saving writes back to that file and exports use its stem, while a new scene gets a fresh, collision-free name. A `.excalidraw` fence inside a note is still drawn as a native SVG card.
- **draw.io** opens `.drawio`, `.drawio.svg` and SVG or XML files containing a draw.io document as an editable tab from the file tree or a link; View → draw.io → Open Draw.io drawing… lists the vault's `.drawio` files, and the same submenu's draw.io row opens a new example drawing. No draw.io icons, stencils or templates are bundled; a shape Regolith does not know draws as a labelled box and keeps its original data. See [Editing a draw.io file](#editing-a-drawio-file) below.

### Editing a draw.io file

The tab's second toolbar row holds four groups: **File** (Export SVG, Export PNG, Save), **Edit** (Add shape, Add edge, Delete, Group, Ungroup, Bring to front, Send to back, Edit style), **View** (Zoom out, Zoom in, Fit) and **Pages** (Add page, Rename page, Delete page, Duplicate page, followed by a tab for each page). The **Pages** tabs switch the visible page and reset the current selection. Deleting a page with content asks for confirmation; the last page cannot be deleted. Pages cannot be reordered, and page groups are preserved but not edited.

The strip above the board is the shape palette: click a shape to add it at the centre of the view on the active layer. **Layers** lists the active page's layers; click one to make it active (new shapes and edges go there), and use **Add layer**, **Rename layer**, **Delete layer** (the last layer cannot be deleted), **Show/hide layer** and **Move selection to layer**. The **Inspector** strip shows the selected item's kind, layer, absolute bounds and stored geometry, with buttons to edit X, Y, W and H. For a shape it also edits the label, fill, stroke, stroke width, opacity, rotation, font size, font colour and rounded; for an edge it shows source and target and edits edge style, start/end arrows, entry/exit X and Y ports and dashed, with buttons to add, delete or clear waypoints and disconnect either end. Wrapper metadata is preserved and its count is shown, but its values are not edited in the inspector. `Ctrl+E` (Cmd+E) opens the raw style field, and `F2` or Enter opens the label editor for the selected cell.

On the board, click selects a cell, Shift-click adds or removes a cell from the selection, and dragging a selected shape moves the selection. The bottom-right handle of a single selected shape resizes it; dragging on empty space draws a selection marquee (Shift adds to the selection). Dragging from a connection handle on a selected shape draws an edge to another shape (or to empty space as a free endpoint), and the **Add edge** button connects two selected shapes, connects one selected shape to a free point, or adds a free edge. When an edge is selected, drag its endpoint to reattach it to another shape or detach it to a free point, and drag a waypoint to move it. Double-click a shape or edge to edit its label. Arrow keys nudge the selection by 1 px (Shift 10 px), Delete removes it, and Escape cancels a gesture or an open editor. Middle-button drag and scrolling pan; the wheel with Ctrl (Cmd) held, or `Ctrl+=` / `Ctrl+-`, zooms, and `Ctrl+0` fits the page to the window.

Saving writes the file back in its original format — `.drawio`, compressed pages and embedded-SVG wrappers included — refuses to overwrite a file changed on disk, and keeps the tab dirty on a failed or refused save. A pathless example drawing gets a collision-free `.drawio` beside the vault root on save. Export SVG and Export PNG write the active page beside the original file without changing it. `.drawio.png` is not opened as an editable draw.io drawing; it is treated as an ordinary attachment.

Diagrams stay vector: SVG is never rasterized for a photograph output or silently converted.

## Version history (`Ctrl+Alt+H`)

With version history on, every note has a history reachable from the Note menu, the Outline right-click menu and the key above. It lists past versions grouped by day, with the time and the version's summary; selecting a version previews that version, and **Show changes** marks what Restore would add or remove. **Restore this version** replaces the note's text in one undoable step. **Show recent saves** adds the automatic saves, and **Pin this version** records a version now. **Timeline** draws the same versions on one vertical axis with a day band and a tick per version; hovering a tick names the notes changed between that version and the one before it. The timeline reads the repository and changes nothing.

## Trash (`Ctrl+Alt+R`)

Deleting a note moves it to the trash instead of destroying it. When the computer stopped in the middle of a save, the text of that save appears here a day later as “(unfinished save)”, unless the note already has it. The trash tab lists each item with its deletion time; **Restore** puts it back and **Delete forever** purges it. Notes stay in the trash until you empty it. Settings → Vault can set a retention limit from 1 hour to 1 year instead, after which older items are removed for good.

## Image editor

Open a PNG attachment and press **Edit image**. The editor applies real pixel operations: rotation in ±15° steps, horizontal/vertical flip, half/double size, annotation with a line, rectangle, ellipse, pen, highlighter, soften, pixelate and numbered marker tools drawn with the mouse, typed **Text** labels, and undo/redo. Choose **Text**, type the label in the box that appears, then click the image to place it; click the label again to select it, drag it to move it, and use **Larger text**, **Smaller text**, **White text** and **Yellow text** to restyle it. **Save a copy** writes a new `-edited.png` file; **Save as JPEG XL** writes a `-edited.jxl` photograph with the edits applied. **Replace original** overwrites the opened file in its own format and first puts the old picture in the trash as `<name> before edit`, so it can be restored even with version history off; **Save a copy** never touches the original.

Regolith never resizes a saved image on its own: an image on disk keeps its full resolution unless you use the editor's **Half size** or **Double size**, and batch compression does not shrink its pixel dimensions. Only display and thumbnail copies are made smaller automatically.

## Photographs and JPEG XL

JPEG XL is the only format Regolith writes for photographs, and exporting a photograph as ordinary JPEG is deliberately not offered. In the image editor, **Save as JPEG XL** writes a visually lossless `.jxl` file and **Save a copy** of a PNG keeps its lossless pixels. JPEG files still open and are decoded normally. Flat images such as diagrams stay lossless WebP or PNG so they do not gain lossy artefacts, and SVG/vector images are never rasterized for photo output.

## Extracted text (OCR)

On a PNG attachment choose **Extract text (OCR)**. Regolith reads the image with the `ocrs` engine and shows the recognized text in its own tab. The two model files (`text-detection.onnx` and `text-recognition.onnx`) are not bundled: they always live in `Data/Models` inside the install folder (the debug build's data root is `$XDG_STATE_HOME/regolith`, so its folder is `$XDG_STATE_HOME/regolith/Models`). `scripts/fetch_ocr_models.py` installs them there for a development checkout; copy them into `Data/Models` beside the app for a tarball or AppImage install. There is no selectable models folder in Settings; `REGOLITH_OCR_DET` and `REGOLITH_OCR_REC` are developer overrides that hold full paths to the two model files for the headless harnesses. Without them the tab explains where to put the models.

## Canvas (`Ctrl+Alt+Shift+C`)

A `.canvas` file (JSON Canvas 1.0) clicked in the file tree opens as a canvas tab titled by its file stem, showing the board's text cards, file cards, link cards and groups plus the connections between them. The board is your own file and saves like a note: the Save button, `Ctrl+S`/`Cmd+S`, File → Save and the Autosave or Instant save setting all apply; the tab shows the same unsaved dot and the status bar the same Saved/Unsaved/Save failed state as a note's. A save refuses to overwrite a board another program changed on disk and says so, and a board with no file of its own is never written. Undo and redo are the board's own and belong to its tab, so `Ctrl+Z`/`Cmd+Z`, `Ctrl+Shift+Z`/`Cmd+Shift+Z`, Insert → History → Undo/Redo and the palette's Undo/Redo rows act on the board in front of you and leave a note in the next tab alone.

**Canvas** in the View menu (or `Ctrl+Alt+Shift+C`) asks for a board name and creates a new `.canvas` file at the vault root. The toolbar adds text and file cards, connects and deletes cards, and zooms or fits the board. The Canvas submenu also adds link cards and groups, sets node colours and z-order, manages group backgrounds, and exports a PNG. Drag a card to move it, drag its corner handle to resize it, and drag a file from the file tree onto a board to add a file card. Double-click a text card to edit its text, a group to edit its label, an edge to edit its label, a file card to open its file, and a link card to open an http, https or mailto address.

## Settings (`Ctrl+Alt+S`, also `Ctrl+,`)

A popup over the note, with one page per section: Appearance, Editor, Vault, Version history and Help. The rail on the left switches pages; Up and Down walk them; Esc, the close button or a click on the dimmed backdrop closes the popup.

- **Appearance**: the dark theme (load a theme file or restore the built-in), the note font, the text thickness (400, 500 or 700; 500 is the default) and the text and UI scaling.
- **Editor**: the autosave interval and spelling.
- **Vault**: its path and actions (open another vault, reveal in file manager, remove from recents), the log location, trash retention, and the folders for daily notes, templates and added files.
- **Version history**: the on/off switch, the repository choice (Create here or Don't use git), the automatic version and save switches, tying git history to saving, and their timing and retention.
- **Help**: shortcuts and guidance.

There is no light or separate high-contrast mode and no per-colour controls: the app is dark only. Most settings are written to `Data/settings.toml` inside the install folder and survive a restart; the Vault page's folder settings are saved in the vault's `.regolith/settings.toml` so they travel with the vault. The Settings menu lists the five pages, and each row opens its page.
