//! The search for an entry to pin in Arrange.
use super::acts_on;
use super::tabs::Destination;
use super::tiles::entries::{self, MORE_MATCH, MORE_THAN_ONE, Search};
use crate::gui::{SplatRoot, kit};
use crate::screen::{Kind, Pin, resolve_at, resolved::Resolved};
use gpui::{AnyElement, Context, ParentElement, Window};

pub(super) struct GridSearch {
    dest: Destination,
    pub(super) search: Search,
    origin: Option<gpui::FocusHandle>,
}

pub(super) fn open(root: &mut SplatRoot, dest: Destination, window: &Window, cx: &gpui::App) {
    let (search, origin) = (Search::new(None), kit::pane_step::holder(window, cx));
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
    if let Some(state) = &mut root.pages.screen.grid_search
        && let Some(index) = root.app.lookup.index()
        && let Some(at) = index.position(id)
        && let Resolved::One(found) = resolve_at(&index, at)
    {
        if !state.search.check(&index, found) {
            cx.notify();
            return;
        }
        let result = match state.dest.clone() {
            Destination::NewTile(grid, at) => {
                let entry = Kind::Entry(Pin::of(&index, found));
                super::placement::add(root, &grid, Some(entry), at, window, cx).map(Some)
            }
            Destination::Tile(key, _) => entries::pin(root, &key, &index, found, window, cx),
        };
        if let Some(tile) = entries::finish_pin(root, None, &index, id, result, cx) {
            close(root, window, cx);
            super::arrange::focus(root, &tile, window, cx);
        }
        cx.notify();
    }
}

/// A write can read a new layout before the next draw. Only a dialog that can
/// still open on its destination can show the refusal.
pub(super) fn current(root: &mut SplatRoot) -> Option<&mut Search> {
    let grid = match &root.pages.screen.grid_search.as_ref()?.dest {
        Destination::Tile(key, _) => root.app.screen.tile(key).map(|_| key.grid.clone()),
        Destination::NewTile(grid, _) => Some(grid.clone()),
    };
    if !grid.is_some_and(|grid| acts_on(root, &grid, true)) {
        root.pages.screen.grid_search = None;
        return None;
    }
    Some(&mut root.pages.screen.grid_search.as_mut()?.search)
}

pub(super) fn dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    const SEARCH: &str = "arrange-entry-search";
    let field = entries::field(root, SEARCH, None, choose, cx)?;
    let search = &mut root.pages.screen.grid_search.as_mut()?.search;
    let mut dialog = kit::Dialog::new("arrange-entry", "Pin a note or entry").child(field);
    if let Some(index) = root.app.lookup.index() {
        let chosen = search.chosen(&index);
        dialog = dialog.children(search.refusal(chosen));
        let mut mark = chosen.map(|id| search.mark(id));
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
            let row = match mark.take_if(|_| chosen == Some(id)) {
                Some(mark) => row.mark(mark),
                None => row,
            };
            dialog = dialog.child(row);
        }
        if search.more() {
            dialog = dialog.child(kit::help(MORE_MATCH));
        }
        if search.rows(&index).is_empty() && !search.words.is_empty() {
            dialog = dialog.child(kit::NoMatches::new(SEARCH, "entries", &search.words));
        }
    }
    let cancel = kit::Button::secondary("arrange-entry-cancel", "Cancel")
        .on_click(cx.listener(|root, _, window, cx| close(root, window, cx)));
    let dialog = dialog.action(cancel);
    let close = kit::on_window_act(cx, close);
    Some(dialog.on_escape(close).present(window, cx))
}
