# Views beyond notes

## Graph (`Ctrl+Alt+G`)
The graph is a first-class tab. It draws one circle per note plus ghost and attachment nodes;
pan by dragging, zoom with the buttons or the wheel, and switch between the map and the list with
the toolbar. The filter row narrows by tag and link direction; **Local** shows only the neighbours
of the open note at the chosen depth. Labels are placed so circles and text stay separated even in
a dense hub.

## PDF (`Ctrl+Alt+P` prints the open note; PDFs open from the file tree)
A PDF opens in its own tab with a dedicated toolbar:

- **Zoom out / Zoom in / Fit width** — page scale.
- **Previous page / Next page** — jump between pages; the header shows *Page N of M*.
- **Find** — opens a search box with a live match count and Previous/Next buttons.
- **Highlight** — saves a highlight over the current text selection.
- **Outline** — shows the PDF's bookmarks; a click scrolls to that page.
- **Close** — closes the tab.

Below that toolbar is a second row of edit buttons: **Delete page**, **Crop page**, **Add text**,
**Add highlight**, **Add ink**, **Add square**, **Add underline**, **Add popup**, **Delete
annotation**, **Flatten**, **Attach**, **Detach**, **Copy pages** and **Form fields**. The main
toolbar also has **Rotate page** and **Save edited copy**. Each edit works on the document in memory;
**Save edited copy** writes it to a new `-edited.pdf` file. The original PDF is never overwritten.
Form fields can be read and filled from that panel.

PDF viewing and editing require the PDFium library. If it is not available the tab says plainly
that the app is broken and why; it does not silently switch to a less capable renderer. Selecting
text on a page and pressing `Ctrl+C` copies it. Passwords and failed documents show an explanatory
message rather than a blank page.

## Attachments
Clicking a non-markdown file in the file tree opens it in its own attachment tab. Images (PNG,
JPEG, WebP, SVG) are drawn; other types offer open-with guidance. Attachments are never treated as
notes.

## Version history (`Ctrl+Alt+H`)
Every note has a history reachable from the Note menu, the Outline right-click menu and the key
above. It lists past versions with dates and summaries; selecting a version previews what changed
and **Restore** replaces the note's text in one undoable step.

## Trash (`Ctrl+Alt+R`)
Deleting a note moves it to the trash instead of destroying it. The trash tab lists each item with
its deletion time; **Restore** puts it back and **Delete forever** purges it. A configurable
retention period in Settings purges expired items automatically (default 30 days, range 1 hour to
1 year).

## Image editor
Open a PNG attachment and press **Edit image**. The editor applies real pixel operations: free rotation by ±15°,
horizontal/vertical flip, resize, a line/rectangle/ellipse/pen/highlighter/soften/pixelate/marker annotation drawn
with the mouse, and undo/redo. **Save a copy** writes a new `-edited.png` file; **Save as JPEG XL** writes a
`-edited.jxl` photograph with the edits applied. Your original is never changed.

## Photographs and JPEG XL
JPEG XL is the only format Regolith writes for photographs, in both lossy and lossless quality. JPEG files still
open and are never changed on disk; exporting a photograph as ordinary JPEG is deliberately not offered. Flat
images such as diagrams stay lossless WebP or PNG so they do not gain lossy artefacts. When you save a photograph
from the image editor, choose **Save as JPEG XL** to get a `.jxl` file; **Save a copy** of a PNG keeps that PNG's
lossless pixels.

## Extracted text (OCR)
On a PNG attachment choose **Extract text (OCR)**. Regolith reads the image with the `ocrs` engine and shows the
recognized text in its own tab. The two model files (`text-detection.rten` and `text-recognition.rten`) are not
bundled: put their paths in `settings.toml` as `ocr.detection_model` and `ocr.recognition_model`, or set
`REGOLITH_OCR_DET` / `REGOLITH_OCR_REC`. Without them the tab explains what to set.

## Canvas (`Ctrl+Alt+Shift+C`)
A whiteboard tab with free-positioned cards. **Add card** places a card in the next grid slot; drag a card to move
it. Select a card and click **Link**, then select the target card and click **Link** again to draw an arrow.
**Delete card** removes the selected card and its arrows. The board is kept while the tab is open and writes no
notes.

## Settings (`Ctrl+Alt+S`)
A full settings page with appearance (theme, accent, contrast), autosave interval, vault location,
log location and trash retention. Changes are written to `settings.toml` and survive a restart.
The Appearance strip at the top of the window stays as a shortcut.
