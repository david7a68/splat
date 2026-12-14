//! Arrange shares the tile picker's indexed results and selection keys.
//! No tile owns this dialog until the DM picks a destination.
use super::tiles::entries::{MORE_THAN_ONE, Purpose, SEARCH_HINT, Search};
use crate::gui::{SplatRoot, kit};
use crate::screen::{Kind, Pin, resolved::Resolved};
use gpui::{AnyElement, Context, InteractiveElement, ParentElement, Window, div};

pub(super) struct GridSearch {
    pub(super) tile: Option<crate::screen::TileKey>,
    search: Search,
    origin: Option<gpui::FocusHandle>,
    campaign: Option<uuid::Uuid>,
}

pub(super) fn find_for_grid(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    root.pages.screen.grid_search = Some(GridSearch {
        tile: None,
        search: Search::new(Purpose::Pin),
        origin: window.focused(cx),
        campaign: root.app.campaigns.active_id(),
    });
}

pub(super) fn close_grid_search(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(origin) = root.pages.screen.grid_search.take().and_then(|s| s.origin) {
        window.focus(&origin, cx);
    }
    cx.notify();
}

fn choose_for_grid(
    root: &mut SplatRoot,
    id: uuid::Uuid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(index) = root.app.lookup.index()
        && let Some(at) = index.position(id)
        && let Resolved::One(found) = crate::screen::resolve_at(&index, at)
    {
        if let Some(tile) = root
            .pages
            .screen
            .grid_search
            .as_ref()
            .and_then(|state| state.tile.clone())
        {
            if super::arrange::acts_on(root, window, cx, tile.grid())
                && let Some(current) = root.app.screen.tile(&tile)
            {
                let existing = current
                    .tabs()
                    .entry(&index, found)
                    .map(|tab| tile.tab_key(tab));
                close_grid_search(root, window, cx);
                if let Some(key) = existing {
                    super::tabs::choose(root, &key, window, cx);
                } else {
                    super::tabs::add(root, &tile, Kind::Entry(Pin::of(&index, found)), window, cx);
                }
            }
            return;
        }
        // Keep the query and selected result while choosing a place. Cancel returns here.
        if let Some(state) = root.pages.screen.grid_search.as_mut() {
            state.search.focus = true;
        }
        super::placement::open(root, Kind::Entry(Pin::of(&index, found)), window, cx);
    }
}

pub(super) fn grid_dialog(
    root: &mut SplatRoot,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let state = root.pages.screen.grid_search.as_mut()?;
    if state.campaign != root.app.campaigns.active_id() || root.app.page != crate::Page::Screen {
        root.pages.screen.grid_search = None;
        return None;
    }
    let entity = cx.entity().downgrade();
    let search = &mut state.search;
    let field = kit::TextField::new("arrange-entry-search", search.words.clone())
        .search()
        .placeholder(format!("{SEARCH_HINT}…"))
        .name(SEARCH_HINT)
        .focus(std::mem::take(&mut search.focus))
        .on_change(kit::on_edit(cx, |root, words: &str| {
            if let Some(state) = &mut root.pages.screen.grid_search {
                state.search.words = words.to_owned();
                state.search.chosen = None;
            }
        }))
        .on_enter(crate::gui::pages::settings::act(cx, |root, window, cx| {
            if let Some(state) = &mut root.pages.screen.grid_search
                && let Some(index) = root.app.lookup.index()
                && let Some(row) = state.search.chosen_row(&index)
            {
                let id = index.items[state.search.rows(&index)[row]].entry.id;
                choose_for_grid(root, id, window, cx);
            }
        }));
    let mut dialog = kit::Dialog::new("arrange-entry", "Pin a note or entry").child(
        div()
            .capture_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, _, cx| {
                if let Some(command) =
                    kit::ListCommand::from_key(&event.keystroke, true).filter(|cmd| cmd.is_arrow())
                    && let Some(index) = root.app.lookup.index()
                    && let Some(state) = &mut root.pages.screen.grid_search
                    && let Some(row) = state.search.chosen_row(&index)
                    && let Some(kit::ListEffect::Select(next)) = command.effect(
                        kit::ListCursor::Active(row),
                        state.search.rows(&index).len(),
                        1,
                    )
                {
                    state.search.choose(&index, next);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(field),
    );
    if let Some(index) = root.app.lookup.index() {
        let chosen = search.chosen_row(&index);
        for (i, at) in search.rows(&index).iter().enumerate() {
            let item = &index.items[*at].entry;
            let id = item.id;
            dialog = dialog.child(
                kit::Button::quiet(
                    ("arrange-entry-row", i),
                    format!("{} · {}", item.name, index.result_detail(*at)),
                )
                .line_start()
                .full_width()
                .fit()
                .plain()
                .selected(chosen == Some(i))
                .blocked(
                    (!matches!(crate::screen::resolve_at(&index, *at), Resolved::One(_)))
                        .then_some(MORE_THAN_ONE),
                )
                .on_click(
                    cx.listener(move |root, _, window, cx| choose_for_grid(root, id, window, cx)),
                ),
            );
        }
        if search.more() {
            dialog = dialog.child(kit::help(super::tiles::entries::MORE_MATCH));
        }
        if chosen.is_none() && !search.words.is_empty() {
            dialog = dialog.child(kit::secondary_text(crate::design::no_matches("entries")));
        }
    }
    Some(
        dialog
            .action(
                kit::Button::secondary("arrange-entry-cancel", "Cancel").on_click(
                    cx.listener(|root, _, window, cx| close_grid_search(root, window, cx)),
                ),
            )
            .on_escape(move |window, cx| {
                let _ = entity.update(cx, |root, cx| close_grid_search(root, window, cx));
            })
            .present(window, cx),
    )
}
