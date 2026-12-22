//! The search for an entry to pin in Arrange.
use super::acts_on;
use super::tabs::Destination;
use super::tiles::entries::{self, MORE_MATCH, MORE_THAN_ONE, SEARCH_HINT, Search};
use crate::gui::{SplatRoot, kit};
use crate::screen::{Kind, Pin, resolve_at, resolved::Resolved};
use gpui::{AnyElement, Context, InteractiveElement, ParentElement, Window, div};

pub(super) struct GridSearch {
    dest: Destination,
    search: Search,
    origin: Option<gpui::FocusHandle>,
}

pub(super) fn open(root: &mut SplatRoot, dest: Destination, window: &Window, cx: &gpui::App) {
    let (search, origin) = (Search::new(None), window.focused(cx));
    root.pages.screen.grid_search = Some(GridSearch {
        dest,
        search,
        origin,
    });
}

fn close(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if let Some(origin) = root.pages.screen.grid_search.take().and_then(|s| s.origin) {
        window.focus(&origin, cx);
    }
    cx.notify();
}

fn choose(root: &mut SplatRoot, id: uuid::Uuid, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if let Some(dest) = root
        .pages
        .screen
        .grid_search
        .as_ref()
        .map(|state| state.dest.clone())
        && let Some(index) = root.app.lookup.index()
        && let Some(at) = index.position(id)
        && let Resolved::One(found) = resolve_at(&index, at)
    {
        close(root, window, cx);
        match dest {
            Destination::NewTile(grid) => {
                let entry = Kind::Entry(Pin::of(&index, found));
                super::arrange::add(root, &grid, Some(entry), window, cx);
            }
            Destination::Tile(key, _) => entries::pin(root, &key, &index, found, window, cx),
        }
    }
}

pub(super) fn dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let grid = match &root.pages.screen.grid_search.as_ref()?.dest {
        Destination::Tile(key, _) => root.app.screen.tile(key).map(|_| key.grid.clone()),
        Destination::NewTile(grid) => Some(grid.clone()),
    };
    if !grid.is_some_and(|grid| acts_on(root, &grid, true)) {
        root.pages.screen.grid_search = None;
        return None;
    }
    let search = &mut root.pages.screen.grid_search.as_mut()?.search;
    let field = kit::TextField::new("arrange-entry-search", search.words.clone())
        .search()
        .placeholder(format!("{SEARCH_HINT}…"))
        .name(SEARCH_HINT)
        .focus(std::mem::take(&mut search.focus))
        .on_change(kit::on_edit(cx, |root, words: &str| {
            if let Some(state) = &mut root.pages.screen.grid_search {
                state.search.typed(words);
            }
        }))
        .on_enter(kit::on_window_act(cx, |root, window, cx| {
            if let Some(state) = &mut root.pages.screen.grid_search
                && let Some(index) = root.app.lookup.index()
                && let Some(id) = state.search.chosen(&index)
            {
                choose(root, id, window, cx);
            }
        }));
    let keys = cx.listener(|root, event: &gpui::KeyDownEvent, _, cx| {
        if let Some(index) = root.app.lookup.index()
            && let Some(state) = &mut root.pages.screen.grid_search
            && state.search.step(&index, &event.keystroke)
        {
            cx.stop_propagation();
            cx.notify();
        }
    });
    let field = div().capture_key_down(keys).child(field);
    let mut dialog = kit::Dialog::new("arrange-entry", "Pin a note or entry").child(field);
    if let Some(index) = root.app.lookup.index() {
        let chosen = search.chosen(&index);
        for (i, at) in search.rows(&index).iter().enumerate() {
            let entry = &index.items[*at].entry;
            let id = entry.id;
            let single = matches!(resolve_at(&index, *at), Resolved::One(_));
            let words = format!("{} · {}", entry.name, index.result_detail(*at));
            let row = kit::Button::quiet(("arrange-entry-row", i), words)
                .full_width()
                .fit()
                .selected(chosen == Some(id))
                .blocked((!single).then_some(MORE_THAN_ONE))
                .on_click(cx.listener(move |root, _, window, cx| choose(root, id, window, cx)));
            dialog = dialog.child(row);
        }
        if search.more() {
            dialog = dialog.child(kit::help(MORE_MATCH));
        }
        if chosen.is_none() && !search.words.is_empty() {
            dialog = dialog.child(kit::secondary_text(crate::design::no_matches("entries")));
        }
    }
    let cancel = kit::Button::secondary("arrange-entry-cancel", "Cancel")
        .on_click(cx.listener(|root, _, window, cx| close(root, window, cx)));
    let dialog = dialog
        .action(cancel)
        .on_escape(kit::on_window_act(cx, close));
    Some(dialog.present(window, cx))
}
