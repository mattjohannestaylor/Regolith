# The window and its tabs

The Regolith window is a single GPUI window. Everything is a **tab**: notes, the graph, PDFs,
attachments, version history, settings, trash and the navigation panels all open in the same tab
strip, switch with `Ctrl+Tab`/the tab bar, and close with `Ctrl+W` or the tab's `×`.

## Menus and keyboard
The menu bar (File, Edit, View, Note, Vault, Settings) is always visible at the top. Every item in
it calls the same command as the command palette and the keyboard shortcut, so the three never
drift apart. The command palette (`Ctrl+P`) searches every command.

| Action | Key |
|---|---|
| Command palette | `Ctrl+P` |
| New tab / close tab | `Ctrl+T` / `Ctrl+W` |
| Split right / down | `Ctrl+\` / `Ctrl+Shift+\` |
| Switch pane | `Ctrl+Alt+\` |
| Graph | `Ctrl+Alt+G` |
| History | `Ctrl+Alt+H` |
| Backlinks / Tags / Tasks | `Ctrl+Alt+K` / `Ctrl+Alt+L` / `Ctrl+Alt+J` |
| Templates | `Ctrl+Alt+E` |
| Properties | `Ctrl+Alt+Y` |
| Settings | `Ctrl+Alt+S` |
| Trash | `Ctrl+Alt+R` |
| New vault / close vault | `Ctrl+Shift+N` / `Ctrl+Alt+Q` |

On macOS substitute `Cmd` where the menu shows it; macOS is not an officially supported platform.

## Splitting the page
Use **View → Split right** or **View → Split down** (or the keys above) to show two views at once.
`Ctrl+Alt+\` moves focus between panes. **View → Close split** or the *Close split* button in the
pane header closes the split.

## Editing
Notes open in live preview: plain markdown on the left and its rendered form in place. The
formatting bar offers bold, italic, strikethrough, code, links, headings, lists, task, quote,
callout, code block and divider; each applies to the selection and can be undone. Autosave runs on
the interval set in Settings (default 2 seconds). Renaming is available from the Note menu and from
the Outline's right-click menu (function keys are not captured reliably on every window system).
