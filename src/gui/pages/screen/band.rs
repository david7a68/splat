//! The band at the page's bottom edge, drawn outside the grid's scroll so it never scrolls: the
//! shown grid's name in muted `Small`; at the centre one dot for each grid (none with one grid),
//! the shown grid's in the text colour; hover or keyboard focus on a dot shows that grid's
//! preview above it. `Arrange` comes at its right end with Arrange mode.
use crate::gui::theme::TypeFace;
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::{self, Grid, ShownGrid};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    Window, div, prelude::*, px,
};

/// The preferred width of a grid preview, before fitting its titles and the available room.
const PREVIEW_WIDTH: Pixels = px(192.0);

/// The band.
pub(super) fn render(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    grid_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let band = kit::h_flex()
        .gap(S)
        .flex_none()
        .h(Density::Read.row())
        .border_t(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline);
    if root.pages.screen.mode.last().arranging() {
        let (left, right, split) = super::arrange::band(root, shown, grid_width, window, cx);
        // The grid tabs' scope is the band only: a tile's own tabs keep Ctrl+Tab.
        let band = kit::tabs::scope(band, "screen-grid-tabs");
        return if split {
            band.flex_col()
                .items_start()
                .gap_0()
                .h(Density::Read.row() * 2.0)
                .child(left)
                .child(right)
        } else {
            band.child(div().flex_1().min_w_0().child(left))
                .child(right)
        }
        .into_any_element();
    }
    let mut dots = kit::h_flex().flex_none();
    if shown.grids.len() > 1 && theme::MIN_TARGET * (shown.grids.len() as f32) < grid_width / 3.0 {
        while root.pages.screen.dots.len() < shown.grids.len() {
            root.pages
                .screen
                .dots
                .push(cx.focus_handle().tab_stop(true));
        }
        for at in 0..shown.grids.len() {
            dots = dots.child(dot(
                root,
                shown,
                at,
                grid_width.max(px(screen::MIN_GRID_WIDTH)),
                window,
                cx,
            ));
        }
    }
    let name = grid_name(shown, cx);
    let empty = shown.grid.tiles().is_empty();
    let compact = grid_width < px(screen::MIN_GRID_WIDTH);
    let grid = shown.grid_key();
    let show_scene = !shown.grid.tiles().iter().any(|tile| {
        super::selected_on(root, &shown.grid.id, tile)
            .is_some_and(|selected| matches!(selected.tab().kind(), screen::Kind::CurrentScene))
    });
    let actions = kit::h_flex()
        .gap(S)
        .justify_end()
        .when(compact, |end| end.flex_none())
        .when(!compact, |end| end.flex_1().min_w_0())
        .when(!compact && !root.app.encounters.has_run(), |end| {
            end.children(crate::gui::live_rolls::latest(&root.app.party.reader, cx))
        })
        .when(show_scene, |end| {
            end.child(
                kit::Button::quiet("screen-show-scene", "Show scene")
                    .density(Density::Read)
                    .hint("Show Current scene in this grid")
                    .on_click(cx.listener(move |root, _, window, cx| {
                        reveal_scene(root, &grid, window, cx);
                        cx.notify();
                    })),
            )
        })
        .when(!empty, |end| end.child(super::arrange::arrange_button(cx)));
    band.child(div().flex_1().min_w_0().child(name))
        .child(dots)
        .when(compact && shown.grids.len() == 1, |band| {
            band.child(kit::secondary_text("Alt+wheel pans"))
        })
        .child(actions)
        .into_any_element()
}

/// Select an existing reader, even when hidden behind another tab. Only an explicit
/// request on a grid without a reader adds one. Recheck the grid at the press.
fn reveal_scene(
    root: &mut SplatRoot,
    grid: &screen::GridKey,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if !super::tile::plays_on(root, window, cx, grid.grid()) {
        return;
    }
    let Some(screen::View::Grid(shown)) = super::view(root) else {
        return;
    };
    if shown.grid_key() != *grid {
        return;
    }
    for (key, tile) in shown.tiles() {
        if let Some(scene) = tile
            .tabs()
            .as_slice()
            .iter()
            .find(|tab| matches!(tab.kind(), screen::Kind::CurrentScene))
        {
            if super::tabs::choose(root, &key.tab_key(scene), window, cx) {
                root.pages.screen.grid(grid.grid()).reveal = Some(tile.id.clone());
            }
            return;
        }
    }
    if let Some(id) =
        super::arrange::add_to_free_space(root, grid, Some(screen::Kind::CurrentScene))
        && let Some(screen::View::Grid(now)) = super::view(root)
        && let Some(key) = now.tile_key(&id)
    {
        let focus = root.pages.screen.tile(&key, cx).focus.clone();
        window.focus(&focus, cx);
    }
}

/// In Play, and when the grid tabs would wrap in Arrange.
pub(super) fn grid_name(shown: &ShownGrid, cx: &mut Context<SplatRoot>) -> AnyElement {
    if shown.grids.len() > 1 {
        let trigger = kit::Button::quiet("screen-grid-picker-button", shown.label().to_owned())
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
                    .on_click(kit::clicked(cx, move |root| {
                        super::show_grid(root, campaign, &id);
                    })),
            );
        }
        menu.into_any_element()
    } else {
        kit::text::one_line(Type::Small, colors().muted, shown.label().to_owned())
            .into_any_element()
    }
}

/// Grid `at`'s dot: a 24 px target that shows the grid, with its preview on hover and focus.
fn dot(
    root: &SplatRoot,
    shown: &ShownGrid,
    at: usize,
    grid_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let focus = &root.pages.screen.dots[at];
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
        .on_hover(kit::on_edit(cx, move |root, hovered: &bool| {
            let state = &mut root.pages.screen;
            if *hovered {
                state.hovered_dot = Some(at);
            } else if state.hovered_dot == Some(at) {
                state.hovered_dot = None;
            }
        }))
        .on_click(kit::clicked(cx, move |root| {
            super::show_grid(root, campaign, &grid_id);
        }));
    let button = kit::focus::tab_stop(button, focus, kit::focus::Ring::Edge, window, cx);
    // The 24 px target is the dot's whole box, its focus ring inside it.
    let button = kit::target(
        div()
            .size(theme::MIN_TARGET)
            .flex_none()
            .child(button.size_full()),
        name,
    );
    // A dot can keep focus while the pointer moves over another dot.
    let previewing = if window.last_input_was_keyboard() {
        focus.is_focused(window)
    } else {
        root.pages.screen.hovered_dot == Some(at)
    };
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
    kit::layer::attach(
        div().child(button),
        &ElementId::Name(format!("screen-preview-{at}").into()),
        false,
        preview(root, grid, grid_name, grid_width),
    )
    .into_any_element()
}

/// Scale the whole grid together. Grow the outline for short tiles only as far as
/// the layer allows, then leave out titles that cannot fit a whole line.
fn preview(
    root: &SplatRoot,
    grid: &Grid,
    label: String,
    grid_width: Pixels,
) -> impl FnOnce(Pixels, Pixels) -> AnyElement + use<> {
    let titles = super::destinations(root, grid);
    let (tiles, height) = super::tile_layout(
        grid.reading_order()
            .into_iter()
            .map(|tile| (tile.id.clone(), tile.place))
            .collect(),
        grid_width,
        screen::settings(&root.app.screen_kept).row_height.px(),
        false,
    );
    let line = Type::Small.line_px() + theme::HAIRLINE_WIDTH * 2.0;
    let scale = tiles
        .iter()
        .fold(PREVIEW_WIDTH / grid_width, |scale, (_, rect)| {
            scale.max(line / px(rect.height))
        });
    move |widest, tallest| {
        let c = colors();
        let inset = (S + theme::HAIRLINE_WIDTH) * 2.0;
        let available = tallest - inset - Type::Strong.line_px() - XS;
        let scale = scale
            .min((widest - inset) / grid_width)
            .min(available / px(height.max(1.0)))
            .max(0.0);
        let width = grid_width * scale;
        let mut outline = div().relative().w(width).h(px(height * scale));
        for (id, rect) in tiles {
            let w = px(rect.width * scale);
            let h = px(rect.height * scale);
            let tile = div()
                .absolute()
                .left(px(rect.x * scale))
                .top(px(rect.y * scale))
                .w(w)
                .h(h)
                .border(theme::HAIRLINE_WIDTH)
                .border_color(c.muted)
                .overflow_hidden()
                .when(h >= line && w >= line, |tile| {
                    tile.px(XS).child(kit::text::one_line(
                        Type::Small,
                        c.muted,
                        titles[&id].to_string(),
                    ))
                });
            outline = outline.child(kit::target(tile, format!("preview tile {}", id.0)));
        }
        let layer = kit::v_flex()
            .w((width.max(PREVIEW_WIDTH) + inset).min(widest))
            .gap(XS)
            .p(S)
            .bg(c.raised)
            .border(theme::HAIRLINE_WIDTH)
            .border_color(c.hairline)
            .rounded(theme::RADIUS_LAYER)
            .child(kit::text::one_line(Type::Strong, c.text, label.clone()))
            .child(outline);
        kit::target(layer, format!("preview {label}")).into_any_element()
    }
}
