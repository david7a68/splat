//! The band at the page's bottom edge, drawn outside the grid's scroll so it never scrolls: the
//! names switch grids, with a preview on hover or focus. Where they would wrap, show the
//! same chooser as Arrange. The mode switch stays on the right.
use crate::gui::theme::TypeFace;
use crate::gui::theme::{self, Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::{self, Grid, ShownGrid};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
    prelude::*, px,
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
    let names_width = shown.grids.iter().fold(px(0.), |width, (_, name)| {
        width + (kit::measure::width(window, Type::Small, name) + S * 2.).max(theme::MIN_TARGET)
    });
    let name = if shown.grids.len() > 1 && names_width <= grid_width / 3.0 {
        let mut dots = kit::h_flex().flex_none();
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
        dots.into_any_element()
    } else {
        grid_name(shown, cx)
    };

    let compact = grid_width < px(screen::MIN_GRID_WIDTH);
    let grid = shown.grid_key();
    let revision = root.app.screen.revision();
    let show_scene = !shown.grid.tiles().iter().any(|tile| {
        super::selected_on(root, &shown.grid.id, tile)
            .is_some_and(|selected| matches!(selected.tab().kind(), screen::Kind::CurrentScene))
    });
    let show_scene = show_scene && super::super::sessions::planner::has_current_section(root);
    let reader_exists = shown.grid.tiles().iter().any(|tile| {
        tile.tabs()
            .as_slice()
            .iter()
            .any(|tab| matches!(tab.kind(), screen::Kind::CurrentScene))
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
                kit::Button::quiet(
                    "screen-show-scene",
                    if reader_exists {
                        "Show current section"
                    } else {
                        "Add Current section tile"
                    },
                )
                .density(Density::Read)
                .on_click(cx.listener(move |root, _, window, cx| {
                    if root.app.screen.revision() == revision {
                        reveal_scene(root, &grid, window, cx);
                    }
                    cx.notify();
                })),
            )
        })
        .child(super::arrange::arrange_button(
            root.app.screen.temporary(),
            cx,
        ));
    band.child(div().flex_1().min_w_0().child(name))
        .when(compact && grid_width >= theme::MIN_TARGET * 20., |band| {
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
    if !super::tile::plays_on(root, window, cx, grid.grid())
        || !super::super::sessions::planner::has_current_section(root)
    {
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
            .icon_after(crate::gui::icons::DOWN)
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

/// One named target per grid with its preview on hover and focus.
fn dot(
    root: &SplatRoot,
    shown: &ShownGrid,
    at: usize,
    grid_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let focus = &root.pages.screen.dots[at];
    let (grid_id, grid_name) = shown.grids[at].clone();
    let name = format!("Show grid “{grid_name}”");
    let id = ElementId::Name(format!("screen-dot-{at}").into());
    let campaign = shown.campaign;
    let button = kit::tabs::segment(
        id,
        &grid_name.clone().into(),
        at == shown.at,
        (Type::Small, Type::Small),
    )
    .aria_label(name.clone())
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
    let button = kit::focus::tab_stop(button, focus, kit::focus::Ring::Border, window, cx);
    let button = kit::target(
        div()
            .min_w(theme::MIN_TARGET)
            .h(Density::Read.control())
            .flex_none()
            .child(button.h_full()),
        name,
    );
    // Focus can stay on a grid while the pointer moves to another.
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
