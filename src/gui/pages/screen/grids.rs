//! The commands of a grid. Its name opens them in Play and in Arrange, and `⋯` in Arrange has them too.
use super::settings::{self, Field};
use super::{on_grid, taken};
use crate::gui::{SplatRoot, kit};
use crate::screen::ShownGrid;
use gpui::{App, Context, ElementId, Window, prelude::*};

fn show(root: &mut SplatRoot, grid: &str) {
    if let Some(campaign) = root.app.campaigns.active_id() {
        super::show_grid(root, campaign, grid);
    }
}

/// The form is of the grid that shows, so the page goes to it.
pub(super) fn rename(
    root: &mut SplatRoot,
    grid: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.screen.temporary() {
        root.app.screen.acts.refuse(super::ARRANGE_WAITS.to_owned());
        return;
    }
    show(root, grid);
    settings::open(root, Field::Name(grid.to_owned()), false, window, cx);
}

fn copy(root: &mut SplatRoot, grid: &str, _: &mut Window, _: &mut Context<SplatRoot>) {
    let copy = root.app.screen.copy_grid(grid);
    if let Some(copy) = taken(root, copy) {
        show(root, &copy);
    }
}

fn earlier(root: &mut SplatRoot, grid: &str, _: &mut Window, _: &mut Context<SplatRoot>) {
    let moved = root.app.screen.move_grid(grid, false);
    taken(root, moved);
}

fn later(root: &mut SplatRoot, grid: &str, _: &mut Window, _: &mut Context<SplatRoot>) {
    let moved = root.app.screen.move_grid(grid, true);
    taken(root, moved);
}

fn remove(root: &mut SplatRoot, grid: &str, _: &mut Window, _: &mut Context<SplatRoot>) {
    let removed = root.app.screen.remove_grid(grid);
    taken(root, removed);
}

type Act = fn(&mut SplatRoot, &str, &mut Window, &mut Context<SplatRoot>);

/// The commands of the grid at `at` in the row of names.
pub(super) fn commands(
    root: &SplatRoot,
    shown: &ShownGrid,
    at: usize,
    cx: &Context<SplatRoot>,
) -> Vec<kit::MenuItem> {
    let waits = root.app.screen.temporary().then_some(super::ARRANGE_WAITS);
    let count = shown.grids.len();
    let last = (count == 1).then_some("A DM screen has at least one grid.");
    let end = |there: bool| there.then_some("The grid is at this end.");
    let item = |words: &'static str, why: Option<&'static str>, act: Act| {
        let grid = shown.grids[at].0.clone();
        let arranging = root.pages.screen.arranging;
        let act = on_grid(cx, &shown.grid.id, arranging, move |root, window, cx| {
            act(root, &grid, window, cx);
        });
        kit::MenuItem::new(words)
            .blocked(waits.or(why))
            .on_click(act)
    };
    let named = item("Rename…", None, rename);
    vec![
        match at == shown.at {
            true => named.key("F2"),
            false => named,
        },
        item("Duplicate grid", None, copy),
        item("Move left", end(at == 0), earlier),
        item("Move right", end(at + 1 == count), later),
        item("Remove grid", last, remove).removal(),
    ]
}

/// The commands for a menu that opens now, for the grid that had this place in the last frame.
pub(super) fn when_opened(
    shown: &ShownGrid,
    cx: &Context<SplatRoot>,
) -> impl Fn(usize, &mut Window, &mut App) -> Vec<kit::MenuItem> + 'static {
    let ids: Vec<_> = shown.grids.iter().map(|(id, _)| id.clone()).collect();
    let entity = cx.entity().downgrade();
    move |at, _, cx| {
        let made = entity.update(cx, |root, cx| {
            let shown = super::shown(root)?;
            let at = shown.grids.iter().position(|(id, _)| *id == ids[at])?;
            Some(commands(root, &shown, at, cx))
        });
        made.ok().flatten().unwrap_or_default()
    }
}

/// The name of the grid at `at`, with its menu.
pub(super) fn with_menu<E: InteractiveElement + ParentElement + Styled>(
    name: E,
    shown: &ShownGrid,
    at: usize,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> E {
    let make = when_opened(shown, cx);
    let menu = ElementId::Name(format!("screen-grid-menu-{}", shown.grids[at].0).into());
    let make = move |window: &mut Window, cx: &mut App| make(at, window, cx);
    kit::menu::name_menu(name, menu, make, window, cx)
}
