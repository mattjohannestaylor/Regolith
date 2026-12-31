# The window and its tabs

The Regolith window has one tab strip. Notes, the graph, PDFs, the native Mermaid, Excalidraw and draw.io editors, Bases, attachments, version history, trash and the navigation panels (including Tasks, Calendar and Todo) are **tabs**: they open in the same tab strip, switch with `Ctrl+Tab` or the tab bar, and close with `Ctrl+W` or the tab's `×`. **Settings** is the exception: it opens as a popup over the note, so the note keeps its caret and autosave.

## Opening a file that is not in a vault

A Markdown file with no `.regolith` or `.obsidian` folder above it is a **loose file**. Passing it to a running Regolith, or choosing **Open With → Regolith** in the file manager, opens it as its own editable tab: `Ctrl+S` writes the file in place, and no `.regolith` folder, vault session or recent-vault entry is made for it. Several selected files open one tab each, in the order given, with the first focused. If the file changed on disk while the tab was open, the save is refused instead of overwriting the other edit. With no Regolith instance running, the first launch opens the file's folder as the vault. [README.md](../../README.md) has the desktop-entry steps that make Open With list Regolith.

## Menus and keyboard

The menu bar has fifteen menus — File, Edit, Find, Insert, View, Graph, PDF, Mermaid, Excalidraw, draw.io, Canvas, Bases, Note, Vault and Settings — always visible at the top. The PDF, Mermaid, Excalidraw, draw.io, Canvas and Bases menus sit right of Graph and hold each format's own commands. Each format menu starts with its **Open …** and **New …** rows: PDF has **Open PDF…** and **New PDF**, Mermaid has **Open Mermaid diagram…** and **New Mermaid diagram**, Excalidraw has **Open Excalidraw drawing…** and **New Excalidraw drawing**, draw.io has **Open Draw.io drawing…** and **New draw.io drawing**, and Canvas has **Open canvas…** and **New canvas**. Each Open row opens the filtered vault picker for that filetype (Mermaid's lists both `.mermaid` and legacy `.mmd` files), and each New row creates a file of that type through its starter and opens it. The File menu starts with **New tab**, then **New note**, **New Mermaid diagram**, **New draw.io drawing**, **New Excalidraw drawing**, **New PDF**, **New JSON file** and **New text file**, then **New base**, **Insert new base**, **New folder**, **Open**, **Save** and **Save as**. Every item calls the same command as the command palette and the keyboard shortcut, so the three never drift apart. Menus close two seconds after the pointer leaves them, including open submenus. **Open** (`Ctrl+P`, File → Open) finds files by name, recently opened first; the **command palette** is `Ctrl+Shift+P`. The View menu's **Tasks view**, **Calendar view**, **Todo view** and **Frontmatter Index** rows open those main tabs, and its **Backlinks**, **Tags**, **Split right**, **Split down**, **Close split**, **Go back**, **Go forward**, **Fold all**, **Unfold all** and **Formatting bar** rows keep the non-format view commands; see [Navigation panels](panels.md). The File menu's **New base** and **Insert new base** rows, the Bases menu's **Open base…**, **New base** and **Insert new base** rows, and the file tree folder menu's **New** submenu (**New base**) cover `.base` files; see [Bases](bases.md). The File menu's **New Mermaid diagram**, **New draw.io drawing**, **New Excalidraw drawing**, **New PDF**, **New JSON file** and **New text file** rows create a collision-free `Untitled.<ext>` file beside the open note (or at the top of the vault when no note is open), refresh the file tree and open it in the matching viewer or editor; the Mermaid, draw.io, Excalidraw and PDF starters are valid documents that open ready to edit, and `.json`/`.txt` open in the editable text tab. New Mermaid diagrams use `.mermaid`; existing `.mmd` files remain readable as Mermaid tabs and save back to their own `.mmd` path. A Mermaid file opened from the file tree is titled by its own file name (for example `Sample.mermaid`) and shows its vault path above the canvas.

| Action | Key |
|---|---|
| Open | `Ctrl+P` |
| Command palette | `Ctrl+Shift+P` |
| Find in Vault (Find menu) | `Ctrl+Shift+F` |
| Find in note / next match / previous match | `Ctrl+F` / `Ctrl+G` / `Ctrl+Shift+G` |
| New tab / close tab / reopen closed tab | `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` |
| Split right / down | `Ctrl+\` / `Ctrl+Shift+\` |
| Switch pane / close split | `Ctrl+Alt+\` / `Ctrl+Alt+X` |
| New window / new vault | `Ctrl+Shift+N` / `Ctrl+Alt+Shift+N` |
| Move tab to new window / next window | `Ctrl+Alt+N` / `Ctrl+Alt+W` |
| Open vault here / in a new window | `Ctrl+O` / `Ctrl+Shift+O` |
| Close vault | `Ctrl+Alt+Q` |
| Save | `Ctrl+S` |
| Print | `Ctrl+Alt+P` |
| Local graph | `Ctrl+Alt+G` |
| History | `Ctrl+Alt+H` |
| Backlinks / Tags / Tasks | `Ctrl+Alt+K` / `Ctrl+Alt+L` / `Ctrl+Alt+J` |
| Calendar / Todo | `Ctrl+Alt+Shift+J` / `Ctrl+Alt+Shift+K` |
| Templates | `Ctrl+Alt+E` |
| Properties | `Ctrl+Alt+Y` |
| Frontmatter Index / Canvas | `Ctrl+Alt+Shift+B` / `Ctrl+Alt+Shift+C` |
| Settings | `Ctrl+Alt+S` |
| Trash | `Ctrl+Alt+R` |
| Move note to trash | `Ctrl+Alt+Del` |
| New / weekly / monthly note | `Ctrl+Alt+D` / `Ctrl+Alt+Shift+D` / `Ctrl+Alt+Shift+M` |
| Mermaid / Excalidraw / draw.io editor | `Ctrl+Alt+Shift+V` / `Ctrl+Alt+Shift+E` / `Ctrl+Alt+Shift+X` |
| Formula editor | `Ctrl+Alt+F` |
| Formatting bar / slash menu | `Ctrl+Alt+B` / `Ctrl+Alt+I` |
| Find in PDF / copy PDF selection | `Ctrl+F` / `Ctrl+C` |
| Cycle editor mode | `Ctrl+Alt+M` |
| Callout collapsed / open | `Ctrl+Alt+C` / `Ctrl+Alt+O` |
| Rename note (Edit menu, file tree right-click, Outline right-click, or this key) | `F2` |

Some bindings also have a `Cmd` variant; the table shows the Linux/Windows chord. macOS is not supported.

## Splitting the page

Use **View → Split right** or **View → Split down** (or the keys above) to show two views at once. Drag the divider between the two panes to give one of them more room. `Ctrl+Alt+\` moves focus between panes. **View → Close split** or `Ctrl+Alt+X` closes the split.

## Resizing the side panes

The Files pane on the left and the Outline pane on the right can each be widened or narrowed: drag the thin line on the pane's inner edge. Double-click that line to put the pane back to its default 260 px. A pane is never narrower than 160 px or wider than 480 px, and never takes more than 35 % of the window. The arrows in each pane's header collapse it to a narrow rail with its own reopen button; the pane comes back at the width it had, and the Outline keeps the tab it was showing and its H1–H6 maximum heading level. Widths and collapsed panes are saved per window, so they survive a restart; the Outline's maximum heading level is saved in the user's `settings.toml`. Both side panes can be open at once and each may take up to 35 % of the window, so on a narrow window the centre view can be quite narrow; collapse a pane with its header arrow to reclaim the width. In a narrow window the top row wraps its right-hand icon controls to a second line instead of overlapping the menus.

The first button in the header of the Files pane sets the order of the files: **Sort A to Z**, **Sort Z to A** or **Newest first**, which puts the file changed last at the top of its folder. Folders always stand before files. The order is kept for the next start.

Right-clicking a folder in the Files pane opens its menu: **New note**, **New**, **New folder here** and **Close all folders**, plus **Rename or move**, **Copy path** and **Move folder to trash** for a folder inside the vault. The **New** submenu holds every standalone filetype — **New base**, **New Mermaid diagram**, **New draw.io drawing**, **New Excalidraw drawing**, **New canvas**, **New PDF**, **New JSON file** and **New text file** — and creates the chosen file inside the clicked folder using the same starters and views as the File menu. **New canvas** there asks for the board name with the clicked folder in the hint and creates the `.canvas` file in that folder, while the Canvas menu's **New canvas** creates it at the vault root. There is no separate **New base** row in the folder menu. Right-clicking a file keeps its own rows, including **New note**, **New base** and **New folder here**, beside its open, rename, make-a-copy, copy-path, copy-link and trash actions.

## Switching vaults

The button at the foot of the Files pane names the open vault. A click lists the vaults you have used, with the open one marked; choose one to switch to it. Below them are **Open folder as vault…**, **Create new vault…** and **Manage vaults…**.

## What Regolith changes in your vault

Only what you tell it to. Opening, reading, searching and closing a vault write nothing but Regolith's own `.regolith` folder. Typing changes the note you type in and no other. A rename lists the notes whose links it would update and waits for a second Enter. Deleted notes go to the trash and stay there until you empty it or a retention limit set in Settings removes them.

## Editing

Notes open in live preview: markdown is rendered in place and its source markers appear while you edit the element or section that uses them. An inline construct (bold, italic, strikethrough, highlight, inline code, links, math) shows its delimiters while the caret is inside that construct. Headings, list and task markers, and blockquote `>` markers show on the line being edited. A fenced code block shows both fences while the caret is anywhere inside it; a table, frontmatter block, or callout/blockquote section shows its full raw Markdown while editing inside it, and a display math block shows its `$$` source when the caret enters it. A horizontal rule is drawn as a divider until you click it or move the caret onto its line, when its `---` source shows for editing. Leaving a construct or block returns it to its rendered form; revealing source never changes the note's text unless you type. `Ctrl+Alt+M` cycles live preview, source and reading mode; reading mode is read-only.

The formatting bar is a fixed-height, two-row bar at the top of the page. It is one ordered flow of controls wrapped across the two rows: the shared universal groups come first under **History** and **Text** — Undo, Redo, Clear formatting, Bold, Italic, Strikethrough, Underline, Highlight, Code, Inline math, Link, Wiki link, Image and Footnote — then a vertical divider, then the active tab's per-mode groups. On a note those universal buttons apply to the selection and can be undone. On the PDF, Mermaid, Excalidraw, Base, draw.io and Canvas tabs they stay at the start of the flow: Undo and Redo act on that tab's own history where it has one (Mermaid, Excalidraw, Base, draw.io and Canvas; PDF has none), and the text-formatting buttons are disabled with a tooltip that says why. After the divider, a note has the **Heading**, **Lists**, **Blocks**, **Insert** and **Table** groups, where **Insert** inserts an inline Mermaid, draw.io or Excalidraw starter, embeds a new or picked PDF, canvas or any other vault file, and the **Table** buttons stay grey until the caret is in a table; a PDF, Mermaid, Excalidraw, Base, draw.io or Canvas tab has its own controls (described in [Views beyond notes](views.md) and [Bases](bases.md)). The flow wraps into the two rows at a balanced control count, so both rows have nearly the same number of controls and every control on a row gets the same share of the window width; when the wrap falls inside a group, that group is split across the end of the first row and the start of the second and its label is shown on both parts, without changing the order. The rows fill a wider window with wider controls. On a narrow tab, whole per-mode groups move in order to the `»` menu at the right end of the last row; the universal **History** and **Text** groups never move, and the bar never collapses to one line. While Find or Replace is open on the active note or loose file, its toolbar takes over the second row across the full width of the window on one line: the find box, match count, **Previous** and **Next**, the **Case**, **Whole word**, **Regex** and **Wrap** toggles, the replace box with **Replace** and **Replace all** when Replace is open, and the close `×` at the far right. The first wrapped row stays in place, and closing Find restores the second wrapped row. On notes `Ctrl+Alt+B` or View → Formatting bar shows or hides the bar, and reading mode hides it, except that an open Find/Replace still shows its full-width row on its own while the rest of the bar is hidden; the PDF, diagram, Base, draw.io and Canvas tabs always show their bar. The floating card editor on a canvas keeps its own compact single-line formatting row with its own overflow menu.

**File → Save as** sits directly under **Save** and has no default shortcut. It opens an inline path bar over the active tab; Enter saves, Esc cancels, and a refusal stays inline while the bar remains open. A vault-relative path creates a new file inside the open vault; notes and loose text tabs also accept an absolute path outside the vault as a loose file, and when no vault is open a relative path is beside the current loose file. An omitted extension keeps the current one. Save as writes the current content, including unsaved edits, and the active tab follows the new file; it never overwrites an existing target, so a taken name is refused. Vault notes, loose `.txt`/`.json` text tabs, Bases, Mermaid, Excalidraw and draw.io diagrams, canvas boards, PDFs and attachments can all be saved this way; PDF highlights are copied with the PDF and attachments are copied byte for byte.

The **Insert** menu has the **Insert block** slash picker, text-block submenus **Headings**, **Lists**, **Blocks** and **Table**, a **Dates** submenu, an **Image** submenu, per-filetype submenus **PDF**, **Mermaid**, **draw.io**, **Excalidraw** and **Canvas**, and a direct **Insert any file of the vault…** row. **Dates** inserts the current **Day** (`YYYY-MM-DD`), **Month** (`YYYY-MM`) or **Year** (`YYYY`) at the caret. **Image** offers an existing-image picker that embeds a vault image at the caret and the Markdown **Image** formatting command. Each filetype submenu offers an **Insert new** row and an **Insert existing** row: existing opens the filtered vault file picker and inserts an embed at the caret; new inserts an inline Mermaid, draw.io or Excalidraw starter block, or creates a collision-free blank PDF or `.canvas` board beside the active note and inserts its embed. Undo and Redo live in the Edit menu and on the formatting bar.

The top row's right-hand group is four square icon buttons: **Autosave** (a circular clock arrow), **Instant save** (a lightning bolt), **Save** (a floppy disk) and the folder button that opens the vault switcher; the active note's name is in the tab strip and the window title, not repeated on the top row. Hovering a save icon shows its tooltip: **Save** writes at once and is greyed with the reason when the open tab has nothing to save, and the two save switches show their on/off state with Autosave's interval. **File → Save as** writes a new copy under another name and leaves the current file untouched. **Instant save** (on by default) writes one second after the last change. **Autosave** writes after the interval chosen in Settings (5 minutes unless you change it) once the keyboard rests. The two switches are mutually exclusive, and with both off nothing is written on a timer — leaving a tab or closing the window still writes a dirty note. Renaming is available from the Edit menu, the file tree's right-click menu, the Outline's right-click menu and `F2` (function keys are not captured reliably on every window system). Local file links open normally; web and email links you click open in your browser or mail app — Regolith itself still connects to nothing.

Vault locations are local-only. Open/New Vault, command-line launch, recent-vault restore and second-launch handoff refuse UNC shares, mapped network drives and Windows reparse points before scanning or writing. Choosing a folder in the picker is not a network-access exception; only an explicit Git `fetch` or `push` may contact a remote.

If Git configuration or repository layout violates the offline policy, Regolith disables Git for that session and shows why version history is unavailable. Note editing, undo, saving, layout and recovery continue; retrying a disabled history read does not emit repeated errors or pretend the history is empty.
