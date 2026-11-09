//! The adapter to `regolith-markdown-editor-engine` (D1, D2): turns the palette into its `SyntaxStyle`. Compiled only
//! with the `window` feature. The editor entity itself is created and owned by the window code, which
//! has the `Window` and `Context` it needs.

use gpui::{Hsla, rgb};
use regolith_markdown_editor_engine::SyntaxStyle;

use crate::contract::EditorPalette;

fn hsla(value: u32) -> Hsla {
    rgb(value).into()
}

/// The live-preview style for a palette. `mono_family` is the code font family.
pub fn syntax_style(p: &EditorPalette, mono_family: &str) -> SyntaxStyle {
    SyntaxStyle {
        marker: hsla(p.muted),
        code: hsla(p.text),
        code_bg: hsla(p.surface),
        link: hsla(p.link),
        tag: hsla(p.accent),
        quote: hsla(p.muted),
        alert_note: hsla(p.accent),
        alert_tip: hsla(p.accent),
        alert_important: hsla(p.accent),
        alert_warning: hsla(p.error),
        alert_caution: hsla(p.error),
        alert_icons: None,
        rule: hsla(p.border),
        mark_bg: hsla(p.surface),
        popover_bg: hsla(p.surface),
        popover_border: hsla(p.border),
        popover_fg: hsla(p.text),
        popover_hover: hsla(p.border),
        popover_divider: hsla(p.border),
        popover_danger: hsla(p.error),
        mono: gpui::font(mono_family.to_string()),
        property_icon: None,
        block_label: None,
        block_label_gen: 0,
        block_ref_count: None,
    }
}
