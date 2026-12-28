# Views beyond notes

## Graph (`Ctrl+Alt+G`)

The graph is a first-class tab opened from the **Graph** menu in the top row beside View (its first row reads **Open graph**, or **Close the graph** while the graph tab is showing); `Ctrl+Alt+G` opens it in the local scope of the open note. The map draws one circle per note and the links between them; attachment nodes and ghost nodes for unresolved links can be shown from the filter row. Drag the map to pan, drag a node to move and pin it, zoom with the wheel, and switch between the map and the list in the toolbar.

The toolbar's filter controls toggle orphans, attachments, unresolved links and only the open note's folder; **Filters…** opens the name and tag boxes. **Local** shows only the neighbours of the open note at the chosen depth, with controls for depth, direction and pinning; the menu's **Whole vault** row goes back to the entire vault. The menu also has **Filter by name…** and **Filter by tag…**, which open the filter row with the caret already in the named box. Hovering a note node shows a preview of its note without moving the map; clicking it opens the note. Labels are placed so they do not overlap circles or each other; in a dense hub the crowded labels are omitted rather than drawn over one another.

## PDF

A PDF opens from the file tree or from View → PDF → Open PDF… in its own tab with a header and a grouped toolbar built like an office toolbar: labelled buttons, a small chevron beside each group, and short dropdowns — not a separate Tools menu. `Ctrl+Alt+P` prints the open note or PDF (see [Blocks](blocks.md#printing) for notes).

- The header is grouped into **PAGE** (Previous page, a `N / M` page box, Next page), **ZOOM** (Zoom out, the percentage readout, Zoom in, Fit width, Fit page) and **DOCUMENT** (Find — a search box with a live match count and Previous/Next buttons — Highlight, an Outline of bookmarks that jump to their page, Rotate page, and Save edited copy), with **Close** at the far right.
- The edit bar groups the fourteen commands. **Edit page** has a direct **Delete page** button and a chevron for **Crop page** and **Copy pages**. **Markup** has a direct **Add highlight** button and a chevron for **Add text**, **Add ink**, **Add square**, **Add underline** and **Add popup**. **Objects** has a direct **Flatten** button and a chevron for **Delete annotation**, **Attach file** and **Delete attachment**. **Form** has the **Form fields** button.

Editing changes the document in memory; **Save edited copy** writes it beside the original as a new `-edited.pdf` file, or `-edited-2.pdf`, `-edited-3.pdf` and so on when an edited copy already exists. The original PDF is never overwritten. Selecting text on a page and pressing `Ctrl+C` copies it.

### Form fields

Click **Form fields** to show the form editor under the toolbar. Every form field in the document gets a row with its name, a text box and a **Set** button; checkbox fields show `true` or `false`. Type a value and click **Set** (or press Enter) to write it into the PDF in memory; the status line confirms the change. **Save edited copy** then writes the filled document to a real new PDF.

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

Mermaid, Excalidraw and draw.io diagrams are drawn and edited **natively** — there is no embedded webview, and no bundled draw.io icon, stencil or template assets. Open them with `Ctrl+Alt+Shift+V`, `Ctrl+Alt+Shift+E` and `Ctrl+Alt+Shift+X`, or from the **View** menu's Mermaid, Excalidraw and draw.io submenus.

- **Mermaid** supports all 23 diagram kinds. A Mermaid fence in a note is drawn as a vector card; the native editor draws the diagram and keeps a source box in two-way sync (a visual edit rewrites the source, and editing the source reparses the diagram). Visual node and edge edits — adding and deleting nodes, adding edges, renaming nodes and changing direction — are available on flowcharts; Mermaid lays out the rest itself, so diagrams are never dragged by hand. **Export SVG** and **Export PNG** are available.
- **Excalidraw** opens the real `gpui-excalidraw` editor as a standalone tab: its own tools, selection, undo history and hand-drawn canvas, plus **Save .excalidraw**, **Export SVG** and **Export PNG**. Its online Sign up action is removed from Regolith's offline build. A saved `.excalidraw` file reopens from the vault as the same editable tab; saving writes back to that file and exports use its stem, while a new scene gets a fresh, collision-free name. A `.excalidraw` fence inside a note is still drawn as a native SVG card.
- **draw.io** files open as standalone tabs drawn from their own vector data, with **Export SVG** and **Export PNG** controls; no draw.io icons, stencils or templates are bundled. The first page is shown, with its lines, arrows, colours and usual shapes; a shape Regolith does not know is a box with its label. Such a file is shown, not edited.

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
