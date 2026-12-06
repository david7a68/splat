//! The band at the page's bottom edge, drawn outside the grid's scroll so it never scrolls: the
//! shown grid's name in muted `Small`; at the centre one dot for each grid (none with one grid),
//! the shown grid's in the text colour; hover or keyboard focus on a dot shows that grid's
//! preview above it. `Arrange` comes at its right end with Arrange mode.
use crate::gui::theme::{self, Density, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::ShownGrid;
use crate::screen::{self, Grid};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    Window, div, prelude::*, px,
};

/// The preview's outline width.
const PREVIEW_WIDTH: f32 = 192.0;

/// The band.
pub(super) fn render(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    grid_width: Pixels,
    stacked: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let band = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .flex_none()
        .h(Density::Read.row())
        .border_t(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline);
    if root.pages.screen.mode.last().arranging() {
        let (left, right) = super::arrange::band(root, shown, window, cx);
        // The grid tabs' scope is the band only: a tile's own tabs keep Ctrl+Tab.
        return kit::tabs::scope(band, "screen-grid-tabs")
            .child(div().flex_1().min_w_0().child(left))
            .child(right)
            .into_any_element();
    }
    let mut dots = div().flex().flex_row().items_center().flex_none();
    if shown.grids.len() > 1 && theme::MIN_TARGET * (shown.grids.len() as f32) < grid_width / 3.0 {
        while root.pages.screen.dots.len() < shown.grids.len() {
            root.pages
                .screen
                .dots
                .push(cx.focus_handle().tab_stop(true));
        }
        let row_height = screen::settings(&root.app.screen_kept).row_height.px();
        for at in 0..shown.grids.len() {
            dots = dots.child(dot(root, shown, at, grid_width, row_height, window, cx));
        }
    }
    let name = if shown.grids.len() > 1 {
        let trigger = kit::Button::quiet("screen-grid-picker-button", shown.grid.name.clone())
            .line_start()
            .fit()
            .name("Switch grid")
            .icon_after(crate::gui::icons::EXPAND)
            .density(Density::Read);
        let mut menu = kit::MenuButton::new("screen-grid-picker", trigger);
        for (at, (id, name)) in shown.grids.iter().enumerate() {
            let (id, campaign) = (id.clone(), shown.campaign);
            menu = menu.item(
                kit::MenuItem::keyed(id.0.clone(), name.clone())
                    .checked(at == shown.at)
                    .on_click(cx.listener(move |root, _, _, cx| {
                        super::show_grid(root, campaign, &id);
                        cx.notify();
                    })),
            );
        }
        menu.into_any_element()
    } else {
        kit::text::one_line(Type::Small, c.muted, shown.grid.name.clone()).into_any_element()
    };
    band.child(div().flex_1().min_w_0().child(name))
        .child(dots)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap(S)
                // A blocked `Arrange` says why without a hover, whole: the end takes its width, and
                // the dots give up the centre.
                .when(stacked, |end| {
                    end.flex_none()
                        .child(div().min_w_0().child(kit::text::one_line(
                            Type::Small,
                            c.muted,
                            super::arrange::stacked_reason(root, window, cx),
                        )))
                })
                .child(div().flex_none().child(super::arrange::arrange_button(
                    stacked.then(|| super::arrange::stacked_reason(root, window, cx)),
                    cx,
                ))),
        )
        .into_any_element()
}

/// Grid `at`'s dot: a 24 px target that shows the grid, with its preview on hover and focus.
#[allow(clippy::too_many_arguments)]
fn dot(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    at: usize,
    grid_width: Pixels,
    row_height: f32,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let focus = root.pages.screen.dots[at].clone();
    let (grid_id, grid_name) = shown.grids[at].clone();
    let name = format!("Show grid “{grid_name}”");
    let id = ElementId::Name(format!("screen-dot-{at}").into());
    let campaign = shown.campaign;
    let button = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::RADIUS_CONTROL)
        .border(theme::FOCUS_WIDTH)
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .role(gpui::Role::Button)
        .aria_label(name.clone())
        .aria_selected(at == shown.at)
        .child(
            div()
                .size(S)
                .rounded_full()
                .bg(if at == shown.at { c.text } else { c.faint }),
        )
        .on_hover(cx.listener(move |root, hovered: &bool, _, cx| {
            let state = &mut root.pages.screen;
            if *hovered {
                state.hovered_dot = Some(at);
            } else if state.hovered_dot == Some(at) {
                state.hovered_dot = None;
            }
            cx.notify();
        }))
        .on_click(cx.listener(move |root, _, _, cx| {
            super::show_grid(root, campaign, &grid_id);
            cx.notify();
        }));
    let button = kit::focus::tab_stop(button, &focus, kit::focus::Ring::Edge, window, cx);
    // The 24 px target is the dot's whole box, its focus ring inside it.
    let button = kit::target(
        div()
            .size(theme::MIN_TARGET)
            .flex_none()
            .child(button.size_full()),
        name,
    );
    let previewing = root.pages.screen.hovered_dot == Some(at) || focus.is_focused(window);
    if !previewing {
        return button.into_any_element();
    }
    // Only the grid previewed is read, from the DM screen as read: no copy of the others.
    let Some(grid) = root
        .app
        .screen
        .screen()
        .ok()
        .and_then(|screen| screen.grids().get(at))
    else {
        return button.into_any_element();
    };
    let preview = preview(grid, grid_width, row_height);
    kit::layer::attach(
        div().child(button),
        &ElementId::Name(format!("screen-preview-{at}").into()),
        false,
        move |_, _| preview,
    )
    .into_any_element()
}

/// A grid's preview: its name in `Strong` and its outline, one hairline box for each tile at its
/// place, `PREVIEW_WIDTH` wide. A row is at least one `Small` line and its padding high, so every
/// box holds its tile's title in `Small` (cut with `…` in a narrow box). It draws no tile content.
fn preview(grid: &Grid, grid_width: Pixels, row_height: f32) -> AnyElement {
    let c = colors();
    let scale = PREVIEW_WIDTH / f32::from(grid_width).max(PREVIEW_WIDTH);
    let line = f32::from(Type::Small.line());
    let (laid, height) = screen::lay(
        grid.reading_order()
            .into_iter()
            .map(|tile| (tile, tile.place))
            .collect(),
        PREVIEW_WIDTH,
        (row_height * scale).max(line + f32::from(theme::HAIRLINE_WIDTH) * 2.0),
        f32::from(L) * scale,
        false,
    );
    let mut outline = div()
        .relative()
        .w(px(PREVIEW_WIDTH))
        .h(px(height.max(line)));
    for (tile, rect) in &laid {
        let title = tile.title().to_string();
        outline = outline.child(
            div()
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                .px(XS)
                .border(theme::HAIRLINE_WIDTH)
                .border_color(c.muted)
                .overflow_hidden()
                .child(kit::text::one_line(Type::Small, c.muted, title)),
        );
    }
    let layer = div()
        .flex()
        .flex_col()
        .gap(XS)
        .p(S)
        .bg(c.raised)
        .border(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .rounded(theme::RADIUS_LAYER)
        .child(kit::text::one_line(Type::Strong, c.text, grid.name.clone()))
        .child(outline);
    kit::target(layer, format!("preview {}", grid.name)).into_any_element()
}
