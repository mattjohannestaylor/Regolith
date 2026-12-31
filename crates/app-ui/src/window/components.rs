//! The one component set of the window (D255): buttons, tabs, panel headers, list rows, radios,
//! checkboxes, menu rows and toolbar groups. Every interactive element is built here; callers pass
//! their content and a closure and never style a control themselves. `scripts/check_components.py`
//! fails on `on_click(`, `Role::Button`, `text_size(px(` or a hex literal anywhere else in
//! `window/`.
//!
//! Values come from `Palette` and `UiMetrics` only (D213, D254): 1 px borders everywhere, the
//! theme radius, `control_fill` for a button at rest and `toggle_fill` as the one "on" look (D366), `selection` plus a 2 px accent bar as the one
//! selected-row look.

use super::*;
use gpui::{ElementId, Stateful};

/// What a button means (D255, plan §4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    /// The filled crimson action: `accent_fill` with `on_accent` text.
    Primary,
    /// The ordinary action: a solid `control_fill`.
    Secondary,
    /// A quiet action. It has the same solid fill: a control never looks like text on the page (D366).
    Ghost,
    /// A two-state button; `ButtonState::on` chooses the look.
    Toggle,
    /// A destructive action, outlined and lettered in `error`.
    Danger,
    /// A square icon button (ghost look).
    Icon,
}

/// A button's height class: 24, 28 or 35 px at UI scale 1, 32.5 px in the top rows (a quarter over
/// the 26 px they had), and the 25 % reduced formatting-bar button height (the height follows
/// `ui_scale`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Size {
    Sm,
    Md,
    Lg,
    Bar,
    /// A button in the fixed-height, two-row formatting bar (owner, 2026-12-29: 25 % shorter bar).
    Format,
}

impl Size {
    pub(super) fn height(self) -> f32 {
        match self {
            Size::Sm => 24.0,
            Size::Md => 28.0,
            Size::Lg => 35.0,
            Size::Bar => crate::FORMAT_BUTTON_SIZE,
            Size::Format => crate::FORMAT_BAR_BUTTON_SIZE,
        }
    }

    fn pad(self) -> f32 {
        match self {
            Size::Sm => 6.0,
            Size::Md => 10.0,
            Size::Lg => 14.0,
            Size::Bar => 9.0,
            Size::Format => 7.0,
        }
    }

    fn icon(self) -> f32 {
        match self {
            Size::Sm => 15.0,
            Size::Bar => crate::FORMAT_ICON_SIZE,
            Size::Format => crate::FORMAT_BAR_ICON_SIZE,
            _ => 17.0,
        }
    }

    fn role(self) -> TypeRole {
        match self {
            Size::Bar | Size::Format => TypeRole::Bar,
            _ => TypeRole::Row,
        }
    }
}

/// The height of one row of a menu at UI scale 1.
pub(super) const MENU_ITEM_PX: f32 = 28.0;

/// What a button shows.
#[derive(Clone, Debug)]
pub(super) enum Content {
    Label(String),
    Icon(&'static str),
    IconLabel(&'static str, String),
}

impl Content {
    fn accessible(&self) -> String {
        match self {
            Content::Label(text) | Content::IconLabel(_, text) => text.clone(),
            Content::Icon(name) => name.to_string(),
        }
    }
}

/// A button's state: disabled, on (toggles), a row action (muted icon), and its tooltip.
#[derive(Clone, Debug, Default)]
pub(super) struct ButtonState {
    pub(super) disabled: bool,
    pub(super) on: bool,
    pub(super) row_action: bool,
    pub(super) tooltip: Option<String>,
}

impl ButtonState {
    pub(super) fn on(on: bool) -> Self {
        ButtonState {
            on,
            ..Default::default()
        }
    }

    pub(super) fn disabled(disabled: bool) -> Self {
        ButtonState {
            disabled,
            ..Default::default()
        }
    }

    pub(super) fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tooltip = Some(tip.into());
        self
    }
}

/// The colours of one variant in one state: fill, border, text, hover fill,
/// hover border, pressed fill.
struct Look {
    fill: u32,
    border: u32,
    text: u32,
    hover: u32,
    hover_border: u32,
    pressed: u32,
}

fn look(p: &Palette, variant: Variant, state: &ButtonState) -> Look {
    let plain = Look {
        // D366: a button is a solid block, and its 1 px outline stays visible against both the fill
        // and the surface behind it (border_strong is the control outline token, D254).
        fill: p.control_fill,
        border: p.border_strong,
        text: if state.row_action { p.muted } else { p.text },
        hover: p.control_hover,
        hover_border: p.border_strong,
        pressed: p.control_pressed,
    };
    match variant {
        Variant::Primary => Look {
            fill: p.accent_fill,
            border: p.accent,
            text: p.on_accent,
            hover: mix(p.accent_fill, p.accent, 0.25),
            hover_border: p.accent,
            pressed: mix(p.accent_fill, p.background, 0.2),
        },
        Variant::Toggle if state.on => Look {
            fill: p.toggle_fill,
            border: p.accent,
            text: p.on_accent,
            hover: mix(p.toggle_fill, p.accent, 0.25),
            hover_border: p.accent,
            pressed: mix(p.toggle_fill, p.background, 0.25),
        },
        Variant::Danger => Look {
            fill: mix(p.surface, p.error, 0.12),
            border: p.error,
            text: p.error,
            hover: mix(p.surface, p.error, 0.2),
            hover_border: p.error,
            pressed: p.surface,
        },
        Variant::Secondary | Variant::Ghost | Variant::Toggle | Variant::Icon => plain,
    }
}

/// A press handler that needs where the press went down (a tab's drag start).
pub(super) type OnPress = Rc<dyn Fn(&mut RootView, gpui::Point<Pixels>)>;
/// A click handler that needs the click event itself.
pub(super) type OnClickEvent =
    Rc<dyn Fn(&mut RootView, &ClickEvent, &mut Window, &mut Context<RootView>)>;

/// A click handler for a component: the view, the window and the view's context.
pub(super) type OnClick = Rc<dyn Fn(&mut RootView, &mut Window, &mut Context<RootView>)>;

/// `RootView::clickable` without the view, for content built while part of the view is borrowed
/// (the PDF pane's outline and annotation rows).
pub(super) fn click_region(
    id: impl Into<ElementId>,
    on_click: OnClick,
    cx: &mut Context<RootView>,
    focus_style: impl FnOnce(gpui::StyleRefinement) -> gpui::StyleRefinement,
) -> Stateful<Div> {
    div()
        .id(id)
        .tab_index(0)
        // Keep the previous focus on a pointer click: only keyboard Tab moves the ring, so a
        // toolbar button does not steal the editor's focus or its context-scoped keys (D139).
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .focus_visible(focus_style)
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            on_click(this, window, cx);
        }))
}

/// The visible keyboard focus ring (D358): a 2 px cream ring inside the control's bounds plus
/// the focus colour on its border, so a tabbed control is distinguishable on every surface
/// without changing layout. Applied through GPUI's `focus_visible`, which only paints while the
/// last input was the keyboard (a mouse click does not leave a ring behind).
pub(super) fn focus_ring_style(
    focus: u32,
    unit: f32,
) -> impl FnOnce(gpui::StyleRefinement) -> gpui::StyleRefinement {
    move |style| {
        style.border_color(rgb(focus)).shadow(vec![
            gpui::BoxShadow::new(px(0.), px(0.), rgb(focus).into())
                .spread_radius(px(2. * unit))
                .inset(),
        ])
    }
}

/// Wrap a closure as a component click handler.
pub(super) fn act(
    f: impl Fn(&mut RootView, &mut Window, &mut Context<RootView>) + 'static,
) -> OnClick {
    Rc::new(f)
}

impl RootView {
    fn focus_ring(&self) -> impl FnOnce(gpui::StyleRefinement) -> gpui::StyleRefinement {
        focus_ring_style(self.palette.focus, self.metrics.ui_scale)
    }

    /// A button (D255, plan §4.1). Every variant has a 1 px border; the height comes from the
    /// size; a disabled button is drawn at 40% and its click only logs `click ignored disabled`.
    #[allow(clippy::too_many_arguments)] // a component takes its content, look and handler
    pub(super) fn button(
        &self,
        id: impl Into<ElementId>,
        content: Content,
        variant: Variant,
        size: Size,
        state: ButtonState,
        on_click: OnClick,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let id: ElementId = id.into();
        let name = id.to_string();
        let colours = look(&p, variant, &state);
        // SET-5: a button grows with the UI scale, so its label still fits.
        let h = size.height() * self.metrics.ui_scale;
        let square = matches!(content, Content::Icon(_));
        let mut el = div()
            .id(id)
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .focus_visible(self.focus_ring())
            .role(Role::Button)
            // An icon alone is read out as its tooltip, not as the drawing's name.
            .aria_label(match (&content, &state.tooltip) {
                (Content::Icon(_), Some(tip)) => tip.clone(),
                _ => content.accessible(),
            })
            .h(px(h))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(self.metrics.space(1))
            .border_1()
            .rounded(self.metrics.radius())
            .border_color(rgb(colours.border))
            .bg(rgb(colours.fill))
            .text_size(size.role().size(&self.metrics))
            .text_color(rgb(colours.text))
            .whitespace_nowrap();
        el = if square {
            el.w(px(h))
        } else {
            el.px(px(size.pad() * self.metrics.ui_scale))
        };
        if state.disabled {
            el = el.opacity(0.4).tab_stop(false);
        } else {
            let (hover, hover_border, pressed) =
                (colours.hover, colours.hover_border, colours.pressed);
            el = el
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(hover)).border_color(rgb(hover_border)))
                .active(move |s| s.bg(rgb(pressed)));
        }
        if let Some(text) = state.tooltip.clone() {
            let (hover, tip) = self.help_tip(&name, text, p);
            el = el.on_hover(hover).tooltip(tip);
        }
        let disabled = state.disabled;
        el = el.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            // A button inside a row (a row action) must not also open the row.
            cx.stop_propagation();
            if disabled {
                this.log
                    .event("click", &format!("click ignored disabled {name}"));
                return;
            }
            on_click(this, window, cx);
        }));
        match content {
            Content::Label(text) => el.child(text),
            Content::Icon(icon) => el.child(icon_element(
                icon,
                colours.text,
                size.icon() * self.metrics.ui_scale,
            )),
            Content::IconLabel(icon, text) => el
                .child(icon_element(
                    icon,
                    colours.text,
                    size.icon() * self.metrics.ui_scale,
                ))
                .child(text),
        }
    }

    /// A button that fills its flex slot: used by the dynamic per-mode controls so every control
    /// shares the row width equally and the row fills the bar. The rest of [`Self::button`] is
    /// unchanged.
    #[allow(clippy::too_many_arguments)] // the same component API as `button`
    pub(super) fn fill_button(
        &self,
        id: impl Into<ElementId>,
        content: Content,
        variant: Variant,
        size: Size,
        state: ButtonState,
        on_click: OnClick,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.button(id, content, variant, size, state, on_click, cx)
            .flex_1()
            .min_w(px(0.))
            .overflow_hidden()
            .into_any_element()
    }

    /// A panel header (D255, plan §4.3): [`HEADER_PX`] high on the solid `chrome` ground, the title in
    /// PanelTitle, a subtle bottom line, and its icon actions on the right.
    pub(super) fn panel_header(&self, title: &str, actions: Vec<AnyElement>) -> Div {
        let p = self.palette;
        div()
            .h(px(HEADER_PX * self.metrics.ui_scale))
            .flex_none()
            .px(self.metrics.space(2))
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(0))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .bg(rgb(p.chrome))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(TypeRole::PanelTitle.size(&self.metrics))
                    .font_weight(TypeRole::PanelTitle.weight(&self.metrics))
                    .text_color(rgb(p.text))
                    .child(title.to_uppercase()),
            )
            .children(actions)
    }

    /// The base of every list row (D255, plan §4.4): 30 px for one line at UI scale 1, 44 px for two, hover
    /// fill, and the one selected look (`selection` fill with a 2 px accent bar on the left). The
    /// caller adds the row's content; a click runs `on_open`.
    pub(super) fn list_row(
        &self,
        id: impl Into<ElementId>,
        two_lines: bool,
        selected: bool,
        on_open: OnClick,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let id: ElementId = id.into();
        div()
            .id(id)
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .focus_visible(self.focus_ring())
            .h(px(if two_lines {
                44. * self.metrics.ui_scale
            } else {
                30. * self.metrics.ui_scale
            }))
            .flex_none()
            .px(self.metrics.space(2))
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(2))
            .border_l_2()
            .border_color(if selected {
                rgb(p.accent)
            } else {
                alpha(p.accent, 0)
            })
            .when(selected, |row| row.bg(rgb(p.selection)))
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(p.hover_fill)))
            .text_size(TypeRole::Row.size(&self.metrics))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                on_open(this, window, cx);
            }))
    }

    /// A row's two lines: the primary text and, below it, a caption (plan §4.4).
    pub(super) fn row_text(&self, primary: String, secondary: Option<String>) -> Div {
        let p = self.palette;
        div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .child(
                div()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(rgb(p.text))
                    .child(primary),
            )
            .children(secondary.map(|s| {
                div()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(s)
            }))
    }

    /// [`Self::row_text`] for something finished: struck through and quiet.
    pub(super) fn done_text(&self, primary: String, secondary: String) -> Div {
        let p = self.palette;
        let line = |text: String| {
            div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(text)
        };
        div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .text_color(rgb(p.muted))
            .child(line(primary).line_through())
            .child(line(secondary).text_size(TypeRole::Caption.size(&self.metrics)))
    }

    /// A one-line box that narrows a list or the graph.
    pub(super) fn filter_box(&self, input: &Entity<TextBox>, cx: &App) -> Div {
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        div()
            .w(px(220. * unit))
            .h(px(28. * unit))
            .px(px(6. * unit))
            .py(px(3. * unit))
            .border_1()
            .border_color(rgb(p.border))
            .text_size(TypeRole::Row.size(&self.metrics))
            .line_height(px(20. * unit))
            .track_focus(&input.read(cx).focus_handle(cx))
            .focus(|s| s.border_color(rgb(p.focus)))
            .child(input.clone())
    }

    /// A radio or checkbox row (D255, plan §4.5): a 14 px box with a strong 1 px outline, visible
    /// when off; a radio's on state is an 8 px accent dot, a checkbox's a filled box with a check.
    /// The whole row is the hit area.
    #[allow(clippy::too_many_arguments)] // a component takes its content, look and handler
    pub(super) fn choice_row(
        &self,
        id: impl Into<ElementId>,
        label: String,
        on: bool,
        radio: bool,
        tooltip: Option<String>,
        on_click: OnClick,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let id: ElementId = id.into();
        let name = id.to_string();
        let unit = self.metrics.ui_scale;
        let mut mark = div()
            .w(px(14. * unit))
            .h(px(14. * unit))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .border_1();
        mark = if radio {
            mark.rounded_full()
                .border_color(rgb(p.border_strong))
                .when(on, |m| {
                    m.child(
                        div()
                            .w(px(8. * unit))
                            .h(px(8. * unit))
                            .rounded_full()
                            .bg(rgb(p.accent)),
                    )
                })
        } else if on {
            mark.rounded(self.metrics.radius())
                .border_color(rgb(p.accent))
                .bg(rgb(p.accent_fill))
                .child(icon_element("check", p.on_accent, 12.0 * unit))
        } else {
            mark.rounded(self.metrics.radius())
                .border_color(rgb(p.border_strong))
        };
        let mut row = div()
            .id(id)
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .focus_visible(self.focus_ring())
            .role(if radio {
                Role::RadioButton
            } else {
                Role::CheckBox
            })
            .aria_label(label.clone())
            .aria_selected(on)
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(2))
            .py(self.metrics.space(1))
            .cursor_pointer()
            .text_size(TypeRole::Row.size(&self.metrics))
            .child(mark)
            .child(div().whitespace_nowrap().child(label));
        if let Some(text) = tooltip {
            let (hover, tip) = self.help_tip(&name, text, p);
            row = row.on_hover(hover).tooltip(tip);
        }
        row.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            on_click(this, window, cx);
        }))
    }

    /// A toolbar group of a page's own bar (the image editor, PDF, the graph): `Md` buttons.
    pub(super) fn toolbar_group(
        &self,
        label: &str,
        buttons: Vec<AnyElement>,
        separator: bool,
    ) -> Div {
        self.sized_group(
            label,
            buttons,
            separator,
            Size::Md.height(),
            TypeRole::ToolbarLabel,
        )
    }

    /// A toolbar group (D255, plan §4.7): its label centred over the run, a 2 px gap between the
    /// buttons. `separator` draws the 1 px subtle line before it; `button` is the height of the buttons
    /// and `label_role` the size of the label.
    pub(super) fn sized_group(
        &self,
        label: &str,
        buttons: Vec<AnyElement>,
        separator: bool,
        button: f32,
        label_role: TypeRole,
    ) -> Div {
        let p = self.palette;
        // The label's box is its own type size: a fixed 12 px box clipped the label as soon as
        // either scale factor grew the ToolbarLabel text.
        let label_size = label_role.size(&self.metrics);
        let group = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(self.metrics.space(0))
            .child(
                div()
                    .h(label_size)
                    .line_height(label_size)
                    .text_size(label_size)
                    .font_weight(label_role.weight(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(label.to_uppercase()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(self.metrics.space(0))
                    .children(buttons),
            );
        if separator {
            div()
                .flex()
                .flex_row()
                .items_end()
                .child(
                    div()
                        .mx(self.metrics.space(2))
                        .w(px(1.))
                        .h(px(button * self.metrics.ui_scale))
                        .bg(rgb(p.border_subtle)),
                )
                .child(group)
        } else {
            group
        }
    }

    fn compact_group_inner(&self, label: &str, buttons: Vec<AnyElement>, stretch: bool) -> Div {
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        // The group-label line is scaled by the same 25 % reduction as the bar height (owner,
        // 2026-12-29), so the label still fits in the reduced row.
        let label_size = TypeRole::BarLabel.size(&self.metrics) * crate::FORMAT_BAR_SCALE;
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(crate::FORMAT_BAR_GROUP_GAP * unit))
            .child(
                div()
                    .h(label_size)
                    .line_height(label_size)
                    .text_size(label_size)
                    .font_weight(TypeRole::BarLabel.weight(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(label.to_uppercase()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(crate::FORMAT_GAP * unit))
                    .when(stretch, |row| row.w_full())
                    .children(buttons),
            )
    }

    /// A group of the wrapped formatting bar: the reduced label line, then its buttons with a fixed
    /// width from the contract layout. `separator` draws the subtle line before the group; the row
    /// renderer places group dividers itself so it can distinguish the strong universal/mode
    /// divider. A split group repeats its label on both parts.
    pub(super) fn format_group(
        &self,
        label: &str,
        buttons: Vec<AnyElement>,
        separator: bool,
        button: f32,
    ) -> Div {
        let group = self.compact_group_inner(label, buttons, false);
        if separator {
            div()
                .flex()
                .flex_row()
                .items_end()
                .child(
                    div()
                        .mx(self.metrics.space(2))
                        .w(px(1.))
                        .h(px(button * self.metrics.ui_scale))
                        .bg(rgb(self.palette.border_subtle)),
                )
                .child(group)
        } else {
            group
        }
    }

    /// A dynamic per-mode group segment in the wrapped flow. Its controls stretch to fill their
    /// flex slots and the group grows in proportion to `grow` (its control count), so every control
    /// shares the row width alongside fixed-width universal controls and the row fills the bar. A
    /// group split across the row break renders once per part with the same label.
    pub(super) fn format_group_stretched(
        &self,
        label: &str,
        buttons: Vec<AnyElement>,
        grow: f32,
    ) -> Div {
        self.compact_group_inner(label, buttons, true)
            .flex_1()
            .flex_grow(grow)
            .min_w(px(0.))
    }

    /// A menu separator (plan §4.6): a 1 px subtle line with 4 px above and below.
    pub(super) fn menu_separator(&self) -> Div {
        div()
            .my(self.metrics.space(1))
            .h(px(1.))
            .bg(rgb(self.palette.border_subtle))
    }

    /// A menu section caption (plan §4.6), PanelTitle style.
    pub(super) fn menu_caption(&self, text: &str) -> Div {
        div()
            .px(px(10. * self.metrics.ui_scale))
            .pt(self.metrics.space(0))
            .text_size(TypeRole::PanelTitle.size(&self.metrics))
            .font_weight(TypeRole::PanelTitle.weight(&self.metrics))
            .text_color(rgb(self.palette.muted))
            .child(text.to_uppercase())
    }

    /// A menu row (plan §4.6): 28 px at UI scale 1, the label on the left, the shortcut hint as a caption on the
    /// right; hover fill; disabled at 40% and only logged.
    #[allow(clippy::too_many_arguments)] // a component takes its content, look and handler
    pub(super) fn menu_row(
        &self,
        id: impl Into<ElementId>,
        label: String,
        hint: Option<String>,
        danger: bool,
        disabled: bool,
        check: Option<bool>,
        on_click: OnClick,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let id: ElementId = id.into();
        let name = id.to_string();
        div()
            .id(id)
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .focus_visible(self.focus_ring())
            .when(disabled, |row| row.tab_stop(false))
            .role(Role::MenuItem)
            .aria_label(label.clone())
            .h(px(MENU_ITEM_PX * self.metrics.ui_scale))
            .px(px(10. * self.metrics.ui_scale))
            .flex()
            .flex_row()
            .items_center()
            .gap(self.metrics.space(3))
            .text_size(TypeRole::Row.size(&self.metrics))
            .text_color(rgb(if danger { p.error } else { p.text }))
            .when(disabled, |row| row.opacity(0.4))
            .when(!disabled, |row| {
                row.cursor_pointer().hover(move |h| h.bg(rgb(p.hover_fill)))
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if disabled {
                    this.log
                        .event("click", &format!("click ignored disabled {name}"));
                    return;
                }
                on_click(this, window, cx);
            }))
            // A toggle row carries its check slot inside the clickable row, so clicking the
            // gutter left of the label toggles the option too (D357).
            .children(check.map(|checked| {
                div()
                    .w(px(18. * self.metrics.ui_scale))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .when(checked, |slot| {
                        slot.child(icon_element(
                            "check",
                            p.accent,
                            12.0 * self.metrics.ui_scale,
                        ))
                    })
            }))
            // The label takes what is left and elides; the hint keeps its width, so a long label
            // (or a long greyed-reason hint) cannot push the other out of the row.
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label),
            )
            .children(hint.map(|h| {
                div()
                    .flex_none()
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .whitespace_nowrap()
                    .child(h)
            }))
    }

    /// A plain clickable region that is not a button (a tree row, a map node, a tab title): the
    /// caller builds onto it; the component set still owns the click, so the ban on `on_click(`
    /// outside this file holds and the control inventory reads the id at the call site.
    pub(super) fn clickable(
        &self,
        id: impl Into<ElementId>,
        on_click: OnClick,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .focus_visible(self.focus_ring())
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                on_click(this, window, cx);
            }))
    }

    /// A fold triangle for a tree or outline row: a bare 16 px chevron in `muted`, a button to a
    /// screen reader, with its expanded state.
    pub(super) fn disclosure(
        &self,
        id: impl Into<ElementId>,
        expanded: bool,
        visible: bool,
        label: String,
        on_click: OnClick,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let glyph = if expanded {
            "chevron-down"
        } else {
            "chevron-right"
        };
        div()
            .id(id)
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .focus_visible(self.focus_ring())
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(expanded)
            .w(px(22. * self.metrics.ui_scale))
            .h(px(22. * self.metrics.ui_scale))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .rounded(self.metrics.radius())
            .hover(move |s| s.bg(rgb(p.hover_fill)))
            .when(visible, |d| {
                d.child(icon_element(glyph, p.muted, 16.0 * self.metrics.ui_scale))
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }))
    }

    /// The one selected-row look on a row that is not a `list_row` (a tree or outline line):
    /// `selection` fill and a 2 px accent bar on the left; others keep the bar's space.
    pub(super) fn selected_look(&self, row: Div, selected: bool) -> Div {
        let p = self.palette;
        row.border_l_2()
            .border_color(if selected {
                rgb(p.accent)
            } else {
                alpha(p.accent, 0)
            })
            .when(selected, |r| r.bg(rgb(p.selection)))
            .hover(move |s| s.bg(rgb(p.hover_fill)))
    }

    /// A tab (D255, plan §4.2): as high as its strip, at most 240 px wide at UI scale 1, with the title elided,
    /// in Row role. Active in the focused pane: the page's own ground and a 2 px accent bar on top, so it
    /// joins the page under it. Active in the other pane: the same with a neutral bar and muted text.
    /// Inactive: the strip's solid ground, a subtle separator on the right, muted text.
    /// A dirty tab shows a dot in place of its close button until hovered. `label` is the
    /// accessible name; `shown` is what is drawn, so a heading can be upper-cased on screen
    /// without changing what a screen reader (or a test) reads.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tab_item(
        &self,
        index: usize,
        title_id: &'static str,
        label: String,
        shown: String,
        active: bool,
        focused_pane: bool,
        dirty: bool,
        select: OnClick,
        close: Option<OnClick>,
        press: Option<OnPress>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let group: SharedString = format!("{title_id}-group-{index}").into();
        let mut title = self
            .clickable((title_id, index), select, cx)
            .role(Role::Tab)
            .aria_label(label.clone())
            .aria_selected(active)
            .h_full()
            .flex()
            .items_center()
            .pl(px(10. * self.metrics.ui_scale))
            .pr(px(if close.is_some() {
                2. * self.metrics.ui_scale
            } else {
                10. * self.metrics.ui_scale
            }))
            .min_w(px(0.))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .cursor_pointer()
            .child(shown);
        if let Some(press) = press {
            title = title.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _window, _cx| {
                    press(this, ev.position);
                }),
            );
        }
        let mut el = div()
            .id((SharedString::from(format!("{title_id}-tab")), index))
            .group(group.clone())
            .relative()
            .h_full()
            .max_w(px(240. * self.metrics.ui_scale))
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .text_size(TypeRole::Row.size(&self.metrics))
            .text_color(rgb(if active && focused_pane {
                p.text
            } else {
                p.muted
            }))
            .child(title);
        el = if active {
            el.bg(rgb(p.background))
                .border_l_1()
                .border_r_1()
                .border_color(rgb(p.border_subtle))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(rgb(if focused_pane {
                            p.accent
                        } else {
                            p.border_strong
                        })),
                )
        } else {
            el.border_r_1()
                .border_color(rgb(p.border_subtle))
                .hover(move |s| s.bg(rgb(p.hover_fill)))
        };
        if let Some(close) = close {
            let close_button = self
                .button(
                    ("tab-close", index),
                    Content::Icon("close"),
                    Variant::Icon,
                    Size::Sm,
                    ButtonState {
                        row_action: true,
                        ..Default::default()
                    }
                    .tip(self.msg("tab.close")),
                    close,
                    cx,
                )
                .opacity(if active && !dirty { 1.0 } else { 0.0 })
                .group_hover(group.clone(), |s| s.opacity(1.0));
            let unit = self.metrics.ui_scale;
            let mut slot = div()
                .relative()
                .w(px(24. * unit))
                .h(px(24. * unit))
                .mr(self.metrics.space(1))
                .flex_none()
                .child(close_button);
            if dirty {
                slot = slot.child(
                    div()
                        .absolute()
                        .top(px(8.5 * unit))
                        .left(px(8.5 * unit))
                        .w(px(7. * unit))
                        .h(px(7. * unit))
                        .rounded_full()
                        .bg(rgb(p.text))
                        .group_hover(group, |s| s.opacity(0.0)),
                );
            }
            el = el.child(slot);
        }
        el
    }

    /// A tab strip (plan §4.2): [`TAB_BAR_PX`] high, the solid `chrome` ground, a subtle line along the
    /// bottom, tabs as high as the strip, then the new-tab button and, in a split, Close split at the right end.
    pub(super) fn tab_strip(&self, id: &'static str, tabs: Vec<AnyElement>) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(id)
            .role(Role::TabList)
            .h(px(TAB_BAR_PX * self.metrics.ui_scale))
            .flex_none()
            .flex()
            .flex_row()
            .items_stretch()
            .pr(self.metrics.space(2))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .bg(rgb(p.chrome))
            .overflow_hidden()
            .children(tabs)
    }

    /// `clickable`, for a region whose click needs the event itself (modifiers, where the press
    /// went down and came up), such as a graph node that tells a click from the end of a drag.
    pub(super) fn clickable_event(
        &self,
        id: impl Into<ElementId>,
        on_click: OnClickEvent,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .focus_visible(self.focus_ring())
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                on_click(this, ev, window, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_keeps_a_visible_outlined_border_at_rest_and_on_hover() {
        let theme = regolith_markdown_app_model::builtin_themes().remove(0);
        let p = super::super::state::palette_of(&theme);
        assert_ne!(
            p.border_strong, p.control_fill,
            "the control outline must read against the fill"
        );
        for variant in [
            Variant::Secondary,
            Variant::Ghost,
            Variant::Icon,
            Variant::Toggle,
        ] {
            let rest = look(&p, variant, &ButtonState::default());
            assert_eq!(rest.border, p.border_strong, "{variant:?} rest border");
            assert_eq!(
                rest.hover_border, p.border_strong,
                "{variant:?} hover border"
            );
        }
        let selected = look(
            &p,
            Variant::Toggle,
            &ButtonState {
                on: true,
                ..ButtonState::default()
            },
        );
        assert_eq!(selected.border, p.accent);
        assert_eq!(selected.hover_border, p.accent);
        let primary = look(&p, Variant::Primary, &ButtonState::default());
        assert_eq!(primary.border, p.accent);
        let danger = look(&p, Variant::Danger, &ButtonState::default());
        assert_eq!(danger.border, p.error);
        assert_eq!(danger.hover_border, p.error);
    }
}
