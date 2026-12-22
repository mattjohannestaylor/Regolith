//! Formulas in a note, drawn (REQ-DGM-4, D360): the engine asks for the picture of `$…$` and `$$…$$` while it lays
//! the text out, and shows the source until there is one.
//!
//! The answer comes from a store shared by every editor of the window; what is missing is noted there and drawn by the
//! next tick on a background thread, as for the pictures of a note (`window/editor_image.rs`). A formula that cannot
//! be drawn keeps its source on the page, and the log says why. The pictures depend on the text color and on how many
//! pixels a letter has; when either changes they are all made again.

use std::collections::HashSet;

use regolith_markdown_editor_engine::MathPicture;
use regolith_markdown_media::Raster;
use regolith_markdown_render_diagrams::{
    MATH_EM, MathBackend, Renderer, Theme, rasterize_for_display,
};

use super::editor_image::render_image_from_raster;
use super::embed::EmbedHost;
use super::*;

/// A formula reads as large as the text around it a little above the text's size (KaTeX uses 1.21).
const MATH_SCALE: f32 = 1.15;
/// How many formulas are kept. Beyond it all are dropped and the ones on screen are made again.
const MATH_KEPT: usize = 4000;
/// How many formulas one background job draws, so the first ones of a long note appear at once.
const MATH_BATCH: usize = 24;

/// The TeX source and whether it stands in a line of text.
type MathKey = (String, bool);

/// The formulas of a window. `None` in `drawn` is one that cannot be drawn.
#[derive(Default)]
pub(super) struct MathStore {
    drawn: HashMap<MathKey, Option<MathPicture>>,
    asked: HashSet<MathKey>,
    pending: Vec<MathKey>,
    hosts: Vec<EmbedHost>,
}

/// What every picture in the store was made for: the text color and the pixels per layout unit, in hundredths.
pub(super) type MathLook = (u32, u32);

/// `0xRRGGBB` as `#rrggbb`.
pub(super) fn css(color: u32) -> String {
    let [_, r, g, b] = color.to_be_bytes();
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn draw(key: &MathKey, look: MathLook) -> Result<(Raster, f32, f32, Option<f32>), String> {
    let theme = Theme {
        id: css(look.0),
        foreground: css(look.0),
        // A formula is drawn on nothing; the backend does not read this.
        background: String::new(),
    };
    let formula = MathBackend
        .render_math(&key.0, !key.1, &theme)
        .map_err(|e| match e.line.zip(e.column) {
            Some((line, column)) => format!("{} (line {line}, column {column})", e.message),
            None => e.message,
        })?;
    let raster = rasterize_for_display(&formula, look.1 as f32 / 100.)?;
    Ok((raster, formula.width, formula.height, formula.baseline))
}

impl RootView {
    /// Let `editor` show formulas. It captures only the shared store, never the editor or the window.
    pub(super) fn install_math_provider(
        &self,
        editor: &Entity<EditorState>,
        host: EmbedHost,
        cx: &mut Context<Self>,
    ) {
        let store = self.math.clone();
        editor.update(cx, |ed, _| {
            ed.set_block_math_em(MATH_EM);
            ed.set_block_math_provider(move |tex, inline| {
                let mut store = store.borrow_mut();
                let key = (tex.to_string(), inline);
                if let Some(drawn) = store.drawn.get(&key) {
                    return drawn.clone();
                }
                if !store.hosts.contains(&host) {
                    store.hosts.push(host.clone());
                }
                if store.asked.insert(key.clone()) {
                    store.pending.push(key);
                }
                None
            });
        });
    }

    fn math_look(&self) -> MathLook {
        // Twice the pixels the text needs: a heading's formula is larger, and a halved picture is still sharp.
        let size = f32::from(TypeRole::Editor.size(&self.metrics)) / MATH_EM;
        let density = (2. * self.device_scale * size * MATH_SCALE).clamp(1., 8.);
        (self.palette.text, (density * 100.).round() as u32)
    }

    /// Forget every formula, and the memory its picture has on the graphics card.
    fn clear_math(&mut self, cx: &mut Context<Self>) {
        let old = std::mem::take(&mut *self.math.borrow_mut());
        for picture in old.drawn.into_values().flatten() {
            cx.drop_image(picture.image, None);
        }
        self.notify_embed_hosts(&old.hosts, cx);
    }

    /// Draw what the editors asked for. Runs on the block tick.
    pub(super) fn tick_math(&mut self, cx: &mut Context<Self>) {
        let look = self.math_look();
        if self.math_look != Some(look) || self.math.borrow().drawn.len() > MATH_KEPT {
            if self.math_look.is_some() {
                self.clear_math(cx);
            }
            self.math_look = Some(look);
        }
        let mut pending = std::mem::take(&mut self.math.borrow_mut().pending);
        while !pending.is_empty() {
            let rest = pending.split_off(pending.len().min(MATH_BATCH));
            let batch = std::mem::replace(&mut pending, rest);
            let job = cx.background_executor().spawn(async move {
                batch
                    .into_iter()
                    .map(|key| {
                        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            draw(&key, look)
                        }))
                        .unwrap_or_else(|_| Err("the drawing stopped".into()));
                        (key, drawn)
                    })
                    .collect::<Vec<_>>()
            });
            cx.spawn(async move |this, cx| {
                let done = job.await;
                let _ = this.update(cx, |this, cx| this.math_landed(done, look, cx));
            })
            .detach();
        }
    }

    #[allow(clippy::type_complexity)]
    fn math_landed(
        &mut self,
        done: Vec<(MathKey, Result<(Raster, f32, f32, Option<f32>), String>)>,
        look: MathLook,
        cx: &mut Context<Self>,
    ) {
        if self.math_look != Some(look) {
            return; // made for the look before this one; the editors ask again
        }
        let mut ready = 0;
        for (key, drawn) in done {
            let picture = match drawn {
                Ok((raster, width, height, baseline)) => {
                    render_image_from_raster(&raster).map(|image| MathPicture {
                        image,
                        width: width * MATH_SCALE,
                        height: height * MATH_SCALE,
                        baseline: baseline.map(|b| b * MATH_SCALE),
                    })
                }
                Err(reason) => {
                    let start: String = key.0.chars().take(60).collect();
                    self.log
                        .event("math", &format!("not drawn {start:?}: {reason}"));
                    None
                }
            };
            ready += usize::from(picture.is_some());
            self.math.borrow_mut().drawn.insert(key, picture);
        }
        if ready > 0 {
            self.log.event("math", &format!("drawn {ready} formulas"));
        }
        let hosts = self.math.borrow().hosts.clone();
        self.notify_embed_hosts(&hosts, cx);
    }
}
