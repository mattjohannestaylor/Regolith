# The window and its tabs

The Regolith window has one tab strip. Notes, the graph, PDFs, attachments, version history, trash and the navigation panels are **tabs**: they open in the same tab strip, switch with `Ctrl+Tab` or the tab bar, and close with `Ctrl+W` or the tab's `×`. **Settings** is the exception: it opens as a popup over the note, so the note keeps its caret and autosave.

## Opening a file that is not in a vault

A Markdown file with no `.regolith` or `.obsidian` folder above it is a **loose file**. Passing it to a running Regolith, or choosing **Open With → Regolith** in the file manager, opens it as its own editable tab: `Ctrl+S` writes the file in place, and no `.regolith` folder, vault session or recent-vault entry is made for it. Several selected files open one tab each, in the order given, with the first focused. If the file changed on disk while the tab was open, the save is refused instead of overwriting the other edit. With no Regolith instance running, the first launch opens the file's folder as the vault. [README.md](../../README.md) has the desktop-entry steps that make Open With list Regolith.

## Menus and keyboard

The menu bar has nine menus — File, Edit, Find, Insert, View, Graph, Note, Vault and Settings — always visible at the top. Every item calls the same command as the command palette and the keyboard shortcut, so the three never drift apart. Menus close two seconds after the pointer leaves them, including open submenus. **Quick Switcher** (`Ctrl+P`, File → Open note) finds notes by name, recently opened first; the **command palette** is `Ctrl+Shift+P`.

| Action | Key |
|---|---|
| Quick Switcher | `Ctrl+P` |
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

The Files pane on the left and the Outline pane on the right can each be widened or narrowed: drag the thin line on the pane's inner edge. Double-click that line to put the pane back to its default 260 px. A pane is never narrower than 160 px or wider than 480 px, and never takes more than 35 % of the window. The arrows in each pane's header collapse it to a narrow rail with its own reopen button; the pane comes back at the width it had, and the Outline keeps the tab it was showing. Widths and collapsed panes are saved per window, so they survive a restart. Both side panes can be open at once and each may take up to 35 % of the window, so on a narrow window the centre view can be quite narrow; collapse a pane with its header arrow to reclaim the width. In a narrow window the top row wraps its right-hand controls to a second line, and the long file path elides instead of overlapping them.

The first button in the header of the Files pane sets the order of the files: **Sort A to Z**, **Sort Z to A** or **Newest first**, which puts the file changed last at the top of its folder. Folders always stand before files. The order is kept for the next start.

## Switching vaults

The button at the foot of the Files pane names the open vault. A click lists the vaults you have used, with the open one marked; choose one to switch to it. Below them are **Open folder as vault…**, **Create new vault…** and **Manage vaults…**.

## What Regolith changes in your vault

Only what you tell it to. Opening, reading, searching and closing a vault write nothing but Regolith's own `.regolith` folder. Typing changes the note you type in and no other. A rename lists the notes whose links it would update and waits for a second Enter. Deleted notes go to the trash and stay there until you empty it or a retention limit set in Settings removes them.

## Editing

Notes open in live preview: markdown is rendered in place, with its markers shown around the caret. `Ctrl+Alt+M` cycles live preview, source and reading mode; reading mode is read-only. The formatting bar fills the width of the window with labelled groups: History, Text, Heading, Lists, Blocks, Insert and Table. Each button applies to the selection and can be undone. **Insert** adds a PDF, a Mermaid, Excalidraw or draw.io diagram, a canvas or any other file of the vault. The **Table** buttons are grey until the caret is in a table. What does not fit in a narrow window is under the button at the right end.

The top row has **Save** and two save switches. **Save** writes at once. **Instant save** (on by default) writes one second after the last change. **Autosave** writes after the interval chosen in Settings (5 minutes unless you change it) once the keyboard rests. The two switches are mutually exclusive, and with both off nothing is written on a timer — leaving a tab or closing the window still writes a dirty note. Renaming is available from the Edit menu, the file tree's right-click menu, the Outline's right-click menu and `F2` (function keys are not captured reliably on every window system). Local file links open normally; web and email links you click open in your browser or mail app — Regolith itself still connects to nothing.

Vault locations are local-only. Open/New Vault, command-line launch, recent-vault restore and second-launch handoff refuse UNC shares, mapped network drives and Windows reparse points before scanning or writing. Choosing a folder in the picker is not a network-access exception; only an explicit Git `fetch` or `push` may contact a remote.

If Git configuration or repository layout violates the offline policy, Regolith disables Git for that session and shows why version history is unavailable. Note editing, undo, saving, layout and recovery continue; retrying a disabled history read does not emit repeated errors or pretend the history is empty.
