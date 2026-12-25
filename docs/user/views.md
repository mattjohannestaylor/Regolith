# Views beyond notes

## Graph (`Ctrl+Alt+G`)
The graph is a first-class tab opened from the **Graph** menu in the top row beside View (its first row reads **Open graph**, or **Close the graph** while the graph tab is showing); `Ctrl+Alt+G` opens it in the local scope of the open note. It draws one circle per note plus ghost and attachment nodes;
pan by dragging and zoom with the wheel, and switch between the map and the list with the toolbar.
The filter row narrows by name, tag, folder, orphans, attachments and unresolved links; **Local**
shows only the neighbours of the open note at the chosen depth, with buttons for depth, direction
and pinning, and the menu's **Whole vault** row goes back to the entire vault. The menu also has
**Filter by name…** and **Filter by tag…**, which open the filter row with the caret already in the
named box. Hovering a node shows a preview of its note without moving the map; clicking it opens
the note. Labels are placed so they do not overlap circles or each other; in a dense hub the crowded labels are omitted rather than drawn over one another.

## PDF (PDFs open from the file tree; `Ctrl+Alt+P` prints the open note)
A PDF opens in its own tab with a header and a **grouped toolbar** built like an office toolbar:
labelled buttons, a small chevron beside each group, and short dropdowns — not a separate Tools
menu.

- The header is grouped into **PAGE** (Previous page, a `N / M` page box, Next page), **ZOOM**
  (Zoom out, the percentage readout, Zoom in, Fit width, Fit page) and **DOCUMENT** (Find — a
  search box with a live match count and Previous/Next buttons — Highlight, Outline for bookmarks
  whose click scrolls to that page, Rotate page, and Save edited copy), with **Close** at the far right.
- The edit bar groups the fourteen commands. **Page** has a direct *Delete page* button and a
  chevron for *Crop page* and *Copy pages*. **Markup** has a direct *Add highlight* button and a
  chevron for *Add text*, *Add ink*, *Add square*, *Add underline* and *Add popup*. **Objects** has
  a direct *Flatten* button and a chevron for *Delete annotation*, *Attach* and *Detach*.
  *Form fields* is a direct button of its own.

Editing changes the document in memory; **Save edited copy** writes it beside the original as a new
`-edited.pdf` file, or `-edited-2.pdf`, `-edited-3.pdf` and so on when an edited copy already
exists. The original PDF is never overwritten. Selecting text on a page and pressing `Ctrl+C`
copies it.

### Form fields (D170)
Click **Form fields** to show the form editor under the toolbar. Every text field in the document
gets a row with its name, a text box and a **Set** button. Type a value and click **Set** (or press
Enter) to write it into the PDF in memory; the status line confirms the change. **Save edited
copy** then writes the filled document to a real new PDF.

PDF viewing and editing require the PDFium library. If it is not available the tab says plainly
that the app is broken and why; it does not silently switch to a less capable renderer. Passwords
and failed documents show an explanatory message rather than a blank page. Internal PDF links jump
within the document; a clicked web or email link opens in your browser or mail app (D336) —
Regolith itself still connects to nothing.

## Attachments
Clicking a non-markdown file in the file tree opens it in its own attachment tab. Images (PNG,
JPEG, WebP, SVG) are drawn; other types offer open-with guidance. Attachments are never treated as
notes.

## Notes linked from other vaults (D172)
An ordinary Markdown link to a file on disk opens that file in a **read-only linked-note tab**:

```markdown
[Friend](../family/Friend.md)
```

The path is resolved relative to the note holding the link; an absolute path or `file:` URL also
works. The active vault's session stays authoritative and nothing is written to the target. There
is no vault registry, no `[[alias:Note]]` address and no cross-vault browser. If you have old
`[[alias:Note]]` links, the opt-in tool `scripts/migrate_cross_vault_links.py` converts them to
ordinary relative links: it does a dry run by default, makes backups, and only writes when you
explicitly ask it to.

## Native diagram tabs (D161, D163–D165)
Mermaid, Excalidraw and draw.io diagrams are drawn and edited **natively** — there is no embedded
webview, and no bundled draw.io icon, stencil or template assets. Open them with
`Ctrl+Alt+Shift+V`, `Ctrl+Alt+Shift+E` and `Ctrl+Alt+Shift+X`, or from the **View** menu's Mermaid,
Excalidraw and draw.io submenus.

- **Mermaid** supports all 23 diagram kinds. A Mermaid fence in a note is drawn as a vector card;
  the native editor adds visual node and edge editing with click-to-select, property editors and
  two-way source sync (a visual edit rewrites the source, and editing the source reparses the
  diagram). Mermaid auto-spaces the layout, so diagrams are never dragged by hand. **Export SVG**
  and **Export PNG** are available.
- **Excalidraw** opens the real `gpui-excalidraw` editor as a standalone tab (D161, D179): its own
  tools, selection, undo history and hand-drawn canvas, plus **Save .excalidraw**, **Export SVG** and
  **Export PNG**. Its online Sign up action is removed from Regolith's offline build (D184). A saved
  `.excalidraw` file reopens from the vault as the same editable tab; saving writes
  back to that file and exports use its stem, while a new scene gets a fresh, collision-free name. A
  `.excalidraw` fence inside a note is still drawn as a native SVG card (D165).
- **draw.io** files open as standalone tabs drawn from their own vector data, with the same export
  controls; no draw.io icons, stencils or templates are bundled. The first page is shown, with its lines,
  arrows, colours and usual shapes; a shape Regolith does not know is a box with its label. Such a file
  is shown, not edited.

Diagrams stay vector: SVG is never rasterized for a photograph output or silently converted.

## Version history (`Ctrl+Alt+H`)
Every note has a history reachable from the Note menu, the Outline right-click menu and the key
above. It lists past versions grouped by day, with the time and the version's summary; selecting a
version previews what changed and **Restore this version** replaces the note's text in one undoable step.
**Show recent saves** adds the automatic saves (and **Pin this version** keeps a selected one), and **Timeline** draws the same versions on one
vertical axis with a day band and a tick per version; hovering a tick names the notes that version
changed. The timeline reads the repository and changes nothing.

## Trash (`Ctrl+Alt+R`)
Deleting a note moves it to the trash instead of destroying it. When the computer stopped in the middle
of a save, the text of that save appears here a day later as “(unfinished save)”, unless the note already has it. The trash tab lists each item with
its deletion time; **Restore** puts it back and **Delete forever** purges it. Notes stay in the
trash until you empty it. Settings, Vault can set a limit from 1 hour to 1 year instead, after which
older items are removed for good.

## Image editor
Open a PNG attachment and press **Edit image**. The editor applies real pixel operations: free
rotation by ±15°, horizontal/vertical flip, annotation with a line, rectangle, ellipse, pen,
highlighter, soften, pixelate and marker tool drawn with the mouse, typed **Text** labels, and
undo/redo. Choose **Text**, type the label in the box that appears, then click the image to place it;
click the label again to select it, drag it to move it, and use **Text +**, **Text -**, **White text**
and **Yellow text** to restyle it. **Save a copy** writes a new `-edited.png` file; **Save as JPEG XL**
writes a `-edited.jxl` photograph with the edits applied. **Replace original** overwrites the opened
file after taking a vault snapshot, so the previous pixels stay in history; **Save a copy** never
touches the original.

Saved images are **never destructively resized**: an image on disk keeps its full resolution no
matter how large it is drawn, and batch compression does not shrink its pixel dimensions. Only
display and thumbnail copies may be smaller.

## Photographs and JPEG XL (D173)
JPEG XL is the only format Regolith writes for photographs, in both lossy and lossless quality.
JPEG files still open and are decoded normally; exporting a photograph as ordinary JPEG is
deliberately not offered. Flat images such as diagrams stay lossless WebP or PNG so they do not
gain lossy artefacts, and SVG/vector images are never rasterized for photo output. When you save a
photograph from the image editor, choose **Save as JPEG XL** to get a `.jxl` file; **Save a copy**
of a PNG keeps that PNG's lossless pixels.

## Extracted text (OCR)
On a PNG attachment choose **Extract text (OCR)**. Regolith reads the image with the `ocrs` engine
and shows the recognized text in its own tab. The two model files (`text-detection.onnx` and
`text-recognition.onnx`) are not bundled: they always live in `Data/Models` inside the install
folder (the debug build's data root is `$XDG_STATE_HOME/regolith`, so its folder is
`$XDG_STATE_HOME/regolith/Models`). `scripts/fetch_ocr_models.py` installs them there for a
development checkout; copy them into `Data/Models` for a tarball install. There is no selectable
models folder in Settings; `REGOLITH_OCR_DET` and `REGOLITH_OCR_REC` override the folder for the
headless harnesses. Without them the tab explains where to put the models.

## Canvas (`Ctrl+Alt+Shift+C`)
A `.canvas` file (JSON Canvas 1.0) clicked in the file tree opens as a canvas tab titled by its file stem, showing the board's text cards, file cards, link cards and groups plus the connections between them; the board is the user's own file, so it saves the way a note does (the Save button, `Ctrl+S`/`Cmd+S`, File → Save, and the Autosave or Instant save setting alike, whichever is switched on in Settings), the tab shows the same unsaved dot and the status bar the same Saved/Unsaved/Save failed state as a note's, a save refuses to overwrite a board another program changed on disk and says so instead, and a board with no file of its own is never written. Undo and redo are the board's own and belong to its tab, so `Ctrl+Z`/`Cmd+Z`, `Ctrl+Shift+Z`/`Cmd+Shift+Z` and Insert → History → Undo/Redo (the palette's Undo/Redo rows too) undo the add, move, link or delete on the board in front of you and leave the note in the next tab alone. **Canvas** in the View menu (or `Ctrl+Alt+Shift+C`) still opens an unsaved whiteboard tab, whose cards live only while that tab is open: **Add text card** places a text card in the next grid slot, dragging a card moves it, **Connect** connects the selected card to the next one selected, and **Delete card** removes the selected card and its arrows. Undo and redo for the board are in the Insert → History and undo submenu.

## Settings (`Ctrl+Alt+S`)
A popup over the note, with one page per section: Appearance, Editor, Vault, Version history and
Help. The rail on the left switches pages; Up and Down walk them; Esc, the close button or a click
on the dimmed backdrop closes the popup. Appearance holds the one dark theme (load a token file or
restore the built-in), the note font, the text thickness (400, 500 or 700; 500 is the default) and the
text/UI scaling; Editor the autosave interval; Vault
its location, the log location and the trash retention; Version history its on/off switch, the
repository choice (Create here or Don't use git), the version and save switches and their timing.
D213 removed the light/high-contrast switch and the per-colour controls: the app is dark only.
Changes are written to `Data/settings.toml` inside the install folder and survive a restart. The Settings menu lists the
five pages, and each row opens its page.
