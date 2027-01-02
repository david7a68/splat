//! The band under the grid: the grids' names, and the page's own buttons.
use super::tiles::current;
use crate::gui::theme::{self, Density, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{self, Rect, ShownGrid};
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
        .relative()
        .child(kit::results::keep_tools_clear())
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
        let dots = &mut root.pages.screen.dots;
        while dots.len() < shown.grids.len() {
            dots.push(cx.focus_handle().tab_stop(true));
        }
        let mut dots = kit::h_flex().flex_none();
        for at in 0..shown.grids.len() {
            dots = dots.child(dot(root, shown, at, grid_width.max(least), window, cx));
        }
        dots.into_any_element()
    } else {
        grid_name(root, shown, window, cx)
    };
    let rolls = (!compact && !root.app.encounters.has_run())
        .then(|| crate::gui::live_rolls::latest(&root.app.party.reader, cx));
    let actions = kit::h_flex().gap(S).justify_end();
    let actions = match compact {
        true => actions.flex_none(),
        false => actions.flex_1().min_w_0(),
    };
    let actions = actions
        .children(rolls.flatten())
        .children(current_section(root, shown, cx))
        .child(super::arrange::arrange_button(root, cx));
    band.child(start().child(name))
        .child(actions)
        .into_any_element()
}

/// The way to the section of play behind another tab. A grid without the tile has no offer.
fn current_section(
    root: &SplatRoot,
    shown: &ShownGrid,
    cx: &Context<SplatRoot>,
) -> Option<kit::Button> {
    let (tab, front) = current::tab(root, shown)?;
    let show = super::on_grid(cx, &shown.grid.id, false, move |root, window, cx| {
        // The button goes, so the tile takes the keyboard.
        if current::reveal(root, &tab, window, cx) {
            super::tabs::focus(root, &tab.tile, window, cx);
        }
    });
    let button = kit::Button::quiet("screen-show-section", "Show current section");
    (!front).then(|| button.density(Density::Read).on_click(show))
}

/// One name for all: that of the grid shown, with its menu.
pub(super) fn grid_name(
    root: &SplatRoot,
    shown: &ShownGrid,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let label = shown.label();
    let trigger = kit::Button::quiet("screen-grid-picker-button", label.to_owned())
        .fit()
        .icon_after(icons::DOWN)
        .density(Density::Read);
    if shown.grids.len() == 1 {
        let id = ElementId::Name(format!("screen-grid-commands-{}", shown.grid.id).into());
        let trigger = trigger.small().name(format!("grid “{label}”"));
        let mut menu = kit::MenuButton::new(id.clone(), trigger);
        if menu.is_open(window, cx) {
            let commands = super::grids::commands(root, shown, shown.at, cx);
            menu = commands.into_iter().fold(menu, kit::MenuButton::item);
        }
        let name = kit::button::toolbar(menu).min_w_0();
        return kit::menu::row_shortcuts(name, id).into_any_element();
    }
    let mut menu = kit::MenuButton::new("screen-grid-picker", trigger.name("Switch grid"));
    for (at, (id, name)) in shown.grids.iter().enumerate() {
        let (id, campaign) = (id.clone(), shown.campaign);
        let item = kit::MenuItem::keyed(id.clone(), name.clone()).checked(at == shown.at);
        let show = kit::clicked(cx, move |root| super::show_grid(root, campaign, &id));
        menu = menu.item(item.on_click(show));
    }
    let name = kit::button::toolbar(menu).min_w_0();
    super::grids::with_menu(name, shown, shown.at, window, cx).into_any_element()
}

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
    let button = super::grids::with_menu(button, shown, at, window, cx);
    let slot = div().min_w(theme::MIN_TARGET).h(Density::Read.control());
    let button = kit::target(slot.flex_none().child(button.h_full()), name);
    let pointed = match window.last_input_was_keyboard() {
        true => focus.is_focused(window),
        false => root.pages.screen.hovered_dot == Some(at),
    };
    // The preview and the menu of a name stand at the same place.
    let pointed = pointed && !kit::menu::any_open(window, cx);
    let screen = root.app.screen.displayed().ok().filter(|_| pointed);
    let Some(grid) = screen.and_then(|screen| screen.grids.get(at)) else {
        return button.into_any_element();
    };
    let id = ElementId::Name(format!("screen-preview-{at}").into());
    let preview = preview(root, grid, label, grid_width, window, cx);
    kit::layer::attach(div().child(button), &id, false, preview).into_any_element()
}

fn preview(
    root: &SplatRoot,
    grid: &screen::Grid,
    label: String,
    grid_width: Pixels,
    window: &Window,
    cx: &gpui::App,
) -> impl FnOnce(Pixels, Pixels) -> AnyElement + use<> {
    let titles = super::destinations(root, grid);
    let tiles = grid.reading_order().into_iter();
    let tiles = tiles.map(|tile| (tile.id.clone(), tile.place));
    let rows = super::fit_rows(root, grid, window, cx).px();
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
            let least = px(rect.width.min(rect.height) * scale);
            let title = (least >= line).then(|| titles[&id].to_string());
            let title = title.map(|title| kit::text::one_line(Type::Small, c.muted, title));
            let place = Rect {
                x: rect.x * scale,
                y: rect.y * scale,
                width: rect.width * scale,
                height: rect.height * scale,
            };
            let tile = super::boxed(place)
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
