//! Headless captures of every note page and every window surface (D213, D242).
//!
//! The functions live beside the view because they open it and drive its own methods; moving them
//! out of `window.rs` keeps the UI file focused and the capture rig in one place.

use super::*;

/// One page of the vault as the window drew it: the PNG written, and how many different colours the frame held. A frame
/// with one colour did not draw.
#[cfg(feature = "screenshots")]
#[derive(Debug)]
pub struct PageShot {
    /// The PNG file written.
    pub path: std::path::PathBuf,
    /// The number of different colours in the frame.
    pub colours: usize,
    /// The blocks and `[TOC]` cards the page has.
    pub cards: usize,
    /// How many of them had their output when the frame was drawn.
    pub cards_ready: usize,
    /// The cards the last frame asked for, as `kind@width`, sorted.
    pub card_list: Vec<String>,
    /// The mean brightness of the frame, 0 (black) to 255 (white): a dark window is far below a light one.
    pub average_luma: u8,
}

/// Copy a vault folder for a capture: every file and folder except the top-level `.regolith`.
#[cfg(feature = "screenshots")]
fn copy_vault(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    fn walk(from: &std::path::Path, to: &std::path::Path, top: bool) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let name = entry.file_name();
            if top && name == ".regolith" {
                continue;
            }
            let (src, dst) = (entry.path(), to.join(&name));
            if entry.file_type()?.is_dir() {
                walk(&src, &dst, false)?;
            } else {
                std::fs::copy(&src, &dst)?;
            }
        }
        Ok(())
    }
    walk(from, to, true)
}

/// Every note of the vault, as vault-relative paths with `/` separators. Hidden folders (such as `.regolith`) are skipped.
#[cfg(feature = "screenshots")]
fn collect_notes(
    root: &std::path::Path,
    dir: &std::path::Path,
    found: &mut Vec<String>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_notes(root, &path, found)?;
        } else if path.extension().is_some_and(|e| e == "md")
            && let Ok(rel) = path.strip_prefix(root)
        {
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            found.push(parts.join("/"));
        }
    }
    Ok(())
}

/// Open each note of the vault in a headless window, draw it and write the frame as a PNG into `out_dir`, one file
/// per note (the `/` in its path becomes `__`). No display is needed: the frames are drawn offscreen by the headless
/// renderer. The state folder is a temporary one, so the user's settings and session files are not touched.
#[cfg(feature = "screenshots")]
pub fn capture_vault_pages(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
) -> Result<Vec<PageShot>, String> {
    capture_vault_pages_with(vault_root, out_dir, &[])
}

/// [`capture_vault_pages`] of only the notes named in `only` (their paths in the vault, such as
/// `blocks/Queries.md`) unless it is empty. D213 makes every frame dark, written as
/// `<note>.dark.png`.
#[cfg(feature = "screenshots")]
pub fn capture_vault_pages_with(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
    only: &[&str],
) -> Result<Vec<PageShot>, String> {
    capture_inner(vault_root, out_dir, only, 1280., 720., true, false)
}

/// The note pages at an explicit window size, for the 1920x1080 review (item 9).
#[cfg(feature = "screenshots")]
pub fn capture_vault_pages_at(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
    only: &[&str],
    width: f32,
    height: f32,
) -> Result<Vec<PageShot>, String> {
    capture_inner(vault_root, out_dir, only, width, height, true, false)
}

/// Every window surface that is not a note page: editor, Settings, the Graph, History, Trash,
/// Templates, Properties, Canvas, an attachment, Backlinks, a PDF, an open menu, the command
/// palette and the Mermaid editor. Drawn without input, so a surface can be reviewed at a size the
/// XTEST coordinates cannot reach.
#[cfg(feature = "screenshots")]
pub fn capture_surfaces_at(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
    width: f32,
    height: f32,
) -> Result<Vec<PageShot>, String> {
    capture_inner(vault_root, out_dir, &[], width, height, false, true)
}

/// Where the capture scratch copy goes: `$REGOLITH_TMP` when set and non-empty (rule 12, as in
/// `regolith-markdown-testkit::tempdir::scratch_root`), otherwise the system temp directory.
/// This is feature-gated library code, so it cannot use the testkit dev-dependency and carries
/// the small copy itself.
#[cfg(feature = "screenshots")]
fn scratch_root() -> std::path::PathBuf {
    match std::env::var_os("REGOLITH_TMP") {
        Some(dir) if !dir.is_empty() => std::path::PathBuf::from(dir),
        _ => std::env::temp_dir(),
    }
}

#[cfg(feature = "screenshots")]
fn capture_inner(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
    only: &[&str],
    width: f32,
    height: f32,
    pages: bool,
    surfaces: bool,
) -> Result<Vec<PageShot>, String> {
    let vault_root = regolith_markdown_vault_core::validate_vault_root(vault_root)
        .map_err(|e| format!("cannot use the vault root: {e}"))?;
    let mut notes = Vec::new();
    if pages {
        collect_notes(&vault_root, &vault_root, &mut notes)
            .map_err(|e| format!("cannot list the vault: {e}"))?;
        notes.sort();
        if !only.is_empty() {
            notes.retain(|n| only.contains(&n.as_str()));
            if notes.len() != only.len() {
                return Err(format!(
                    "not every note of {only:?} is in the vault: found {notes:?}"
                ));
            }
        }
    }
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("cannot create {}: {e}", out_dir.display()))?;

    let scratch = scratch_root().join(format!("regolith-screenshots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch)
        .map_err(|e| format!("cannot create {}: {e}", scratch.display()))?;
    // The capture opens a copy of the vault, without its `.regolith` folder: opening a vault writes its layout
    // there, and a fixture vault in the repository must neither be changed by a capture nor decide the next one
    // (a saved layout from an earlier run restored other tabs).
    let copy = scratch.join("vault");
    copy_vault(&vault_root, &copy).map_err(|e| format!("cannot copy the vault: {e}"))?;
    let vault_root = copy;
    // D268: the turn-on card is answered for a capture. A screenshot is a picture of a surface, not
    // a first launch, and a card over every capture would change every reference image.
    let history = vault_root.join(".regolith");
    std::fs::create_dir_all(&history)
        .map_err(|e| format!("cannot create {}: {e}", history.display()))?;
    std::fs::write(
        history.join("history.toml"),
        "asked = true\ndeclined = true\nlast_thinned_secs = 0\n",
    )
    .map_err(|e| format!("cannot write the history answer: {e}"))?;
    let log = Arc::new(AppLog::open(&scratch).map_err(|e| format!("cannot open the log: {e}"))?);
    let options = LaunchOptions {
        log_dir: Some(scratch.clone()),
        vault_root: Some(vault_root.clone()),
        open_note: None,
        open_notes: Vec::new(),
        // D213: captures are always dark; the launch flag has no other appearance to choose.
        dark: true,
        force_dark: true,
        // The developer's saved theme file must not decide what a capture looks like (D137).
        theme_override: Some(ThemeMode::Dark),
    };
    let workspace = new_workspace(WorkspaceOptions {
        state_dir: scratch.join("state"),
        clock: Arc::new(SystemClock),
        device: "screenshots".to_string(),
    })
    .map_err(|e| format!("the workspace did not start: {e:?}"))?;
    let ws: SharedWorkspace = Rc::new(RefCell::new(workspace));
    let opened = ws.borrow_mut().open_vault(&vault_root, &session_options());
    let layouts: LayoutMap = Rc::new(RefCell::new(std::collections::BTreeMap::new()));
    let windows: WindowRegistry = Rc::new(RefCell::new(std::collections::HashMap::new()));
    let shared = Shared {
        ws: ws.clone(),
        opened,
        restore: None,
        layouts: layouts.clone(),
        windows: windows.clone(),
    };

    let mut headless = gpui::HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let root_window = headless
        .update(move |cx| {
            // D232: the window's Settings group and header are GPUI Kit components now, so the
            // headless capture must initialise the same layers the application does before a
            // window opens (D161); `RootView::new` then maps Regolith's palette into the kit theme.
            gpui_kit::init(cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(width), px(height)),
                    })),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| RootView::new(options, shared, log, window, cx)),
            )
        })
        .map_err(|e| format!("the window did not open: {e:#}"))?;
    let handle: gpui::AnyWindowHandle = root_window.into();

    // One frame. `update_window`, not `WindowHandle::update`: the latter leases the root view for the whole closure,
    // and drawing renders that same view, which panics ("cannot update RootView while it is already being updated").
    // `update_window` hands over the window without leasing the root.
    let draw = |headless: &mut gpui::HeadlessAppContext| -> Result<regolith_markdown_media::Raster, String> {
        let image = headless
            .update(|cx| {
                cx.update_window(handle, |_root_view, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })
            })
            .map_err(|e| format!("cannot draw: {e:#}"))?
            .map_err(|e| format!("cannot draw: {e:#}"))?;
        Ok(regolith_markdown_media::Raster {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    };
    // What the running window does every 50 ms: make the views of new blocks and move finished drawings into them.
    // Returns the drawings still going and the cards the last frame asked for.
    struct Tally {
        pending: usize,
        cards: usize,
        ready: usize,
        list: Vec<String>,
    }
    let tick = |headless: &mut gpui::HeadlessAppContext| -> Result<Tally, String> {
        headless
            .update(|cx| {
                root_window.update(cx, |root, _window, cx| {
                    root.tick_blocks(cx);
                    let views = root.blocks.borrow();
                    let (cards, ready) = views.card_counts();
                    Tally {
                        pending: views.pending(),
                        cards,
                        ready,
                        list: views.card_list(),
                    }
                })
            })
            .map_err(|e| format!("cannot update the blocks: {e:#}"))
    };

    let mut shots = Vec::new();
    for note in &notes {
        let vault_path = VaultPath::new(note).map_err(|e| format!("cannot use {note}: {e:?}"))?;
        headless
            .update(|cx| {
                root_window.update(cx, |root, _window, cx| root.open_note(&vault_path, cx))
            })
            .map_err(|e| format!("cannot open {note}: {e:#}"))?;
        // The first frame is the one the editor asks for the page's blocks in.
        let mut raster = draw(&mut headless).map_err(|e| format!("{note}: {e}"))?;
        let mut tally = tick(&mut headless)?;
        if tally.cards > 0 {
            // The blocks are drawn on worker threads, and gpui decodes their pictures on its executor. Wait for the
            // first (a block that takes too long reports its error at the drawing timeout), then draw twice with the
            // executor run in between: the first frame asks for the pictures, the second shows them. A frame may ask
            // for a block the earlier ones did not (another width), so go round again until nothing is pending.
            for _round in 0..3 {
                let mut waited = 0;
                while tally.pending > 0 && waited < 200 {
                    std::thread::sleep(Duration::from_millis(25));
                    waited += 1;
                    tally = tick(&mut headless)?;
                }
                headless.run_until_parked();
                draw(&mut headless).map_err(|e| format!("{note}: {e}"))?;
                headless.run_until_parked();
                raster = draw(&mut headless).map_err(|e| format!("{note}: {e}"))?;
                tally = tick(&mut headless)?;
                if tally.pending == 0 && tally.ready == tally.cards {
                    break;
                }
            }
        }
        let colours = raster
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len();
        let suffix = ".dark";
        let path = out_dir.join(format!("{}{suffix}.png", note.replace('/', "__")));
        let average_luma = {
            let pixels = raster.rgba.as_chunks::<4>().0;
            let count = pixels.len().max(1) as u64;
            let sum: u64 = pixels
                .iter()
                .map(|p| (u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])) / 3)
                .sum();
            (sum / count) as u8
        };
        let png = regolith_markdown_media::encode_png(&raster);
        std::fs::write(&path, png).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        shots.push(PageShot {
            path,
            colours,
            cards: tally.cards,
            cards_ready: tally.ready,
            card_list: tally.list,
            average_luma,
        });
    }
    if surfaces {
        let open_note = |headless: &mut gpui::HeadlessAppContext,
                         note: &str|
         -> Result<(), String> {
            let path = VaultPath::new(note).map_err(|e| format!("cannot use {note}: {e:?}"))?;
            headless
                .update(|cx| root_window.update(cx, |root, _window, cx| root.open_note(&path, cx)))
                .map_err(|e| format!("cannot open {note}: {e:#}"))
        };
        let mut write_surface =
            |name: &str, raster: regolith_markdown_media::Raster| -> Result<(), String> {
                let colours = raster
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len();
                let pixels = raster.rgba.as_chunks::<4>().0;
                let count = pixels.len().max(1) as u64;
                let sum: u64 = pixels
                    .iter()
                    .map(|p| (u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])) / 3)
                    .sum();
                let average_luma = (sum / count) as u8;
                let path = out_dir.join(format!("surface-{name}.dark.png"));
                let png = regolith_markdown_media::encode_png(&raster);
                std::fs::write(&path, png)
                    .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                shots.push(PageShot {
                    path,
                    colours,
                    cards: 0,
                    cards_ready: 0,
                    card_list: Vec::new(),
                    average_luma,
                });
                Ok(())
            };
        for surface in [
            "editor",
            "settings",
            "graph",
            "history",
            "trash",
            "templates",
            "properties",
            "canvas",
            "attachment",
            "backlinks",
            "pdf",
            "menu",
            "palette",
            "diagram",
            "start",
        ] {
            // Each surface is shown alone: close the previous surface's menu, context menu,
            // PDF dropdown and text box first.
            headless
                .update(|cx| {
                    root_window.update(cx, |root, _window, cx| {
                        root.open_menu = None;
                        root.open_submenu = None;
                        root.pdf_tool_menu = None;
                        root.context_menu = None;
                        root.close_overlay(cx);
                    })
                })
                .map_err(|e| format!("cannot reset the window: {e:#}"))?;
            let result = match surface {
                "editor" => open_note(&mut headless, "Welcome.md"),
                "settings" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_settings(window, cx);
                        })
                    })
                    .map_err(|e| format!("cannot open settings: {e:#}")),
                "graph" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_graph(window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open the graph: {e:#}"))
                }),
                "history" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_history_tab(window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open history: {e:#}"))
                }),
                "trash" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_trash_tab(window, cx);
                        })
                    })
                    .map_err(|e| format!("cannot open trash: {e:#}")),
                "templates" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_templates_tab(window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open templates: {e:#}"))
                }),
                "properties" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                let _ = window;
                                root.set_sidebar_tab(super::sidebar::SidebarTab::Properties, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open properties: {e:#}"))
                }),
                "canvas" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_canvas_tab(window, cx);
                        })
                    })
                    .map_err(|e| format!("cannot open the canvas: {e:#}")),
                "start" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            while let Some(id) = root
                                .tabs
                                .tabs()
                                .iter()
                                .find(|tab| tab.payload.view != TabView::Start)
                                .map(|tab| tab.id)
                            {
                                root.close_tab(id, window, cx);
                            }
                        })
                    })
                    .map_err(|e| format!("cannot show the start surface: {e:#}")),
                "attachment" => {
                    let path = VaultPath::new("attachments/diagram.svg")
                        .map_err(|e| format!("cannot use the attachment: {e:?}"))?;
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                root.open_attachment(&path, window, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open the attachment: {e:#}"))
                }
                "backlinks" => open_note(&mut headless, "Welcome.md").and_then(|()| {
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, window, cx| {
                                let _ = window;
                                root.set_sidebar_tab(super::sidebar::SidebarTab::Backlinks, cx);
                            })
                        })
                        .map_err(|e| format!("cannot open backlinks: {e:#}"))
                }),
                "pdf" => {
                    let path = VaultPath::new("attachments/sample.pdf")
                        .map_err(|e| format!("cannot use the sample PDF: {e:?}"))?;
                    headless
                        .update(|cx| {
                            root_window.update(cx, |root, _window, cx| root.open_pdf(&path, cx))
                        })
                        .map_err(|e| format!("cannot open the sample PDF: {e:#}"))
                }
                "menu" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, _window, cx| {
                            root.open_menu = Some(MenuId::View);
                            cx.notify();
                        })
                    })
                    .map_err(|e| format!("cannot open the menu: {e:#}")),
                "palette" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_overlay(OverlayKind::Palette, window, cx);
                        })
                    })
                    .map_err(|e| format!("cannot open the palette: {e:#}")),
                "diagram" => headless
                    .update(|cx| {
                        root_window.update(cx, |root, window, cx| {
                            root.open_diagram_tab(
                                DiagramDoc::Mermaid,
                                "graph TD\n  A[Start] --> B[Finish]\n".to_string(),
                                None,
                                window,
                                cx,
                            );
                        })
                    })
                    .map_err(|e| format!("cannot open the diagram: {e:#}")),
                other => Err(format!("unknown surface {other}")),
            };
            result?;
            // Each surface gets the tab strip a user would have: only the surface itself. Without
            // this the captures accumulate one tab per surface, the tab strip outgrows the window and
            // pushes the centred content off-centre (caught in the 1920x1080 review).
            headless
                .update(|cx| {
                    root_window.update(cx, |root, window, cx| {
                        let keep = root.tabs.active().map(|tab| tab.id);
                        let extra: Vec<TabId> = root
                            .tabs
                            .tabs()
                            .iter()
                            .map(|tab| tab.id)
                            .filter(|id| Some(*id) != keep)
                            .collect();
                        for id in extra {
                            root.close_tab(id, window, cx);
                        }
                    })
                })
                .map_err(|e| format!("cannot trim the tab strip: {e:#}"))?;
            headless.run_until_parked();
            let raster = draw(&mut headless)?;
            write_surface(surface, raster)?;
        }
        drop(write_surface);
    }
    Ok(shots)
}
