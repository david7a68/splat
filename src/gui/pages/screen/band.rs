//! The band under the grid: the grids' names, and the page's own buttons.
use crate::gui::theme::{self, Density, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{self, Kind, ShownGrid};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div,
    prelude::*, px,
};

const PREVIEW_WIDTH: Pixels = px(192.0);

pub(super) fn render(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    grid_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let row = Density::Read.row();
    let band = kit::h_flex()
        .gap(S)
        .flex_none()
        .h(row)
        .border_t(theme::HAIRLINE_WIDTH)
        .border_color(colors().hairline);
    let start = || div().flex_1().min_w_0();
    if root.pages.screen.arranging {
        let (left, right, split) = super::arrange::band(root, shown, grid_width, window, cx);
        let band = kit::tabs::scope(band, "screen-grid-tabs");
        let band = match split {
            true => band
                .flex_col()
                .items_start()
                .gap_0()
                .h(row * 2.0)
                .child(left)
                .child(right),
            false => band.child(start().child(left)).child(right),
        };
        return band.into_any_element();
    }
    let least = px(screen::MIN_GRID_WIDTH);
    let compact = grid_width < least;
    let names = shown.grids.iter().map(|(_, name)| {
        (kit::measure::width(window, Type::Small, name) + S * 2.).max(theme::MIN_TARGET)
    });
    let names = names.fold(px(0.), |all, width| all + width);
    let name = if shown.grids.len() > 1 && names <= grid_width / 3.0 {
        while root.pages.screen.dots.len() < shown.grids.len() {
            root.pages
                .screen
                .dots
                .push(cx.focus_handle().tab_stop(true));
        }
        let mut dots = kit::h_flex().flex_none();
        for at in 0..shown.grids.len() {
            dots = dots.child(dot(root, shown, at, grid_width.max(least), window, cx));
        }
        dots.into_any_element()
    } else {
        grid_name(shown, false, cx)
    };
    let rolls = (!compact && !root.app.encounters.has_run())
        .then(|| crate::gui::live_rolls::latest(&root.app.party.reader, cx));
    let actions = kit::h_flex()
        .gap(S)
        .justify_end()
        .map(|end| {
            if compact {
                end.flex_none()
            } else {
                end.flex_1().min_w_0()
            }
        })
        .children(rolls.flatten())
        .children(current_section(root, shown, cx))
        .child(super::arrange::arrange_button(
            root.app.screen.temporary(),
            cx,
        ));
    let band = band.child(start().child(name)).child(actions);
    if !compact {
        return band.into_any_element();
    }
    let scroll = &root.pages.screen.grid(&shown.grid.id).scroll;
    let (offset, most) = (scroll.offset().x, scroll.max_offset().x);
    let direction = match (offset < px(0.), -offset < most) {
        (true, false) => "←",
        (true, true) => "↔",
        _ => "→",
    };
    let words = format!("{direction}  Alt+Shift+wheel · Alt+Page Up / Page Down");
    let hint = kit::secondary_text(words);
    kit::v_flex()
        .flex_none()
        .child(hint)
        .child(band)
        .into_any_element()
}

/// Show or add the tile of the current section when the grid hides it.
fn current_section(
    root: &mut SplatRoot,
    shown: &ShownGrid,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Button> {
    let is_reader = |kind: &Kind| *kind == Kind::CurrentScene;
    let visible = shown.tiles().into_iter().any(|(key, tile)| {
        super::selected(root, &key, tile).is_some_and(|tab| is_reader(&tab.kind))
    });
    if visible || !super::super::sessions::planner::has_current_section(root) {
        return None;
    }
    let (tab, grid) = (shown.first_tab(is_reader), shown.grid.id.clone());
    let label = match tab {
        Some(_) => "Show current section",
        None => "Add Current section tile",
    };
    let act = super::on_grid(
        cx,
        &shown.grid.id,
        false,
        move |root, window, cx| match &tab {
            Some(tab) => {
                if super::tabs::choose(root, tab, window, cx) {
                    root.pages.screen.grid(&grid).reveal = Some(tab.tile.tile.clone());
                }
            }
            None => {
                let kind = Some(Kind::CurrentScene);
                let added = super::arrange::add_to_free_space(root, &grid, kind);
                if let Some(key) = super::taken(root, added) {
                    super::arrange::focus(root, &key, window, cx);
                }
            }
        },
    );
    let button = kit::Button::quiet("screen-show-scene", label);
    Some(button.density(Density::Read).on_click(act))
}

/// The menu of the grids, or the name of the only one.
pub(super) fn grid_name(
    shown: &ShownGrid,
    arranging: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let label = shown.label().to_owned();
    if shown.grids.len() == 1 {
        return kit::text::one_line(Type::Small, colors().muted, label).into_any_element();
    }
    let trigger = kit::Button::quiet("screen-grid-picker-button", label)
        .fit()
        .name("Switch grid")
        .icon_after(icons::DOWN)
        .density(Density::Read);
    let mut menu = kit::MenuButton::new("screen-grid-picker", trigger);
    if arranging {
        menu = menu.undo_in(super::page_scope());
    }
    for (at, (id, name)) in shown.grids.iter().enumerate() {
        let (id, campaign) = (id.clone(), shown.campaign);
        let item = kit::MenuItem::keyed(id.clone(), name.clone()).checked(at == shown.at);
        let show = kit::clicked(cx, move |root| super::show_grid(root, campaign, &id));
        menu = menu.item(item.on_click(show));
    }
    kit::button::toolbar(menu).min_w_0().into_any_element()
}

/// One grid's name, with a small picture of the grid while the DM points at it.
fn dot(
    root: &SplatRoot,
    shown: &ShownGrid,
    at: usize,
    grid_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let focus = &root.pages.screen.dots[at];
    let (grid, label) = shown.grids[at].clone();
    let name = format!("Show grid “{label}”");
    let id = ElementId::Name(format!("screen-dot-{at}").into());
    let sizes = (Type::Small, Type::Small);
    let campaign = shown.campaign;
    let button = kit::tabs::segment(id, &label.clone().into(), at == shown.at, sizes)
        .aria_label(name.clone())
        .on_hover(kit::on_edit(cx, move |root, hovered: &bool| {
            let now = &mut root.pages.screen.hovered_dot;
            match hovered {
                true => *now = Some(at),
                false => drop(now.take_if(|now| *now == at)),
            }
        }))
        .on_click(kit::clicked(cx, move |root| {
            super::show_grid(root, campaign, &grid)
        }));
    let button = kit::focus::tab_stop(button, focus, kit::focus::Ring::Border, window, cx);
    let button = div()
        .min_w(theme::MIN_TARGET)
        .h(Density::Read.control())
        .flex_none()
        .child(button.h_full());
    let button = kit::target(button, name);
    let pointed = match window.last_input_was_keyboard() {
        true => focus.is_focused(window),
        false => root.pages.screen.hovered_dot == Some(at),
    };
    let screen = root.app.screen.displayed().ok().filter(|_| pointed);
    let Some(grid) = screen.and_then(|screen| screen.grids.get(at)) else {
        return button.into_any_element();
    };
    let id = ElementId::Name(format!("screen-preview-{at}").into());
    let preview = preview(root, grid, label, grid_width, window);
    kit::layer::attach(div().child(button), &id, false, preview).into_any_element()
}

fn preview(
    root: &SplatRoot,
    grid: &screen::Grid,
    label: String,
    grid_width: Pixels,
    window: &Window,
) -> impl FnOnce(Pixels, Pixels) -> AnyElement + use<> {
    let titles = super::destinations(root, grid);
    let tiles = grid
        .reading_order()
        .into_iter()
        .map(|tile| (tile.id.clone(), tile.place));
    let rows = super::fit_rows(root, Some(grid), window).px();
    let (tiles, height) = super::tile_layout(tiles.collect(), grid_width, rows, false);
    let line = Type::Small.line_px() + theme::HAIRLINE_WIDTH * 2.0;
    let lines = tiles.iter().map(|(_, rect)| line / px(rect.height));
    let scale = lines.fold(PREVIEW_WIDTH / grid_width, f32::max);
    move |widest, tallest| {
        let c = colors();
        let inset = (S + theme::HAIRLINE_WIDTH) * 2.0;
        let room = tallest - inset - Type::Strong.line_px() - XS;
        let scale = scale
            .min((widest - inset) / grid_width)
            .min(room / px(height.max(1.0)))
            .max(0.0);
        let width = grid_width * scale;
        let boxes = tiles.into_iter().map(|(id, rect)| {
            let (w, h) = (px(rect.width * scale), px(rect.height * scale));
            let title = (h >= line && w >= line).then(|| titles[&id].to_string());
            let title = title.map(|title| kit::text::one_line(Type::Small, c.muted, title));
            let tile = div()
                .absolute()
                .left(px(rect.x * scale))
                .top(px(rect.y * scale))
                .w(w)
                .h(h)
                .border(theme::HAIRLINE_WIDTH)
                .border_color(c.muted)
                .overflow_hidden()
                .children(title.map(|title| div().px(XS).child(title)));
            kit::target(tile, format!("preview tile {id}"))
        });
        let layer = kit::v_flex()
            .w((width.max(PREVIEW_WIDTH) + inset).min(widest))
            .gap(XS)
            .p(S)
            .bg(c.raised)
            .border(theme::HAIRLINE_WIDTH)
            .border_color(c.hairline)
            .rounded(theme::RADIUS_LAYER)
            .child(kit::text::one_line(Type::Strong, c.text, label.clone()))
            .child(
                div()
                    .relative()
                    .w(width)
                    .h(px(height * scale))
                    .children(boxes),
            );
        kit::target(layer, format!("preview {label}")).into_any_element()
    }
}
