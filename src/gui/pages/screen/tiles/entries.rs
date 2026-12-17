//! A pinned entry's Reader and Lookup search. The tile container owns the tab list.
use super::super::tile::{self, Body, Room, Stamped, View};
use crate::gui::pages::reader::entry::{self, EntryLink};
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::ContentIndex;
use crate::screen::resolved::Resolved;
use crate::screen::{Found, Kind, OnTab, Pending, Pin, Reason, TabKey, Tabs, TileKey};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, Styled, Window, div,
};
use std::rc::Rc;
use std::sync::Arc;

/// The most results the `+` search lists.
const RESULTS: usize = 8;
pub(in crate::gui::pages::screen) const MORE_MATCH: &str =
    "More entries match. Type more to narrow the list.";
/// The search field's hint.
pub(in crate::gui::pages::screen) const SEARCH_HINT: &str = "Search entries to pin";

pub(in crate::gui::pages::screen) enum Purpose {
    Pin,
    Replace(Box<Pending<TabKey, ()>>),
}

#[derive(Default)]
pub(in crate::gui::pages::screen) struct Picker(Option<Stamped<Tabs, Search>>);

/// The entry picker: its search, stamped with the tabs it was opened over.
impl super::super::ViewState for Picker {}

impl Picker {
    fn search_for(&mut self, tabs: &Tabs) -> Option<&mut Search> {
        self.0.as_mut()?.get_mut(tabs)
    }

    pub(in crate::gui::pages::screen) fn close(&mut self) {
        self.0 = None;
    }
}

/// The `+` search: its own words, the chosen result by its entry, and the results for the words.
pub(in crate::gui::pages::screen) struct Search {
    purpose: Purpose,
    refused: Option<Reason>,
    pub(in crate::gui::pages::screen) words: String,
    /// The chosen result's entry: the first result while it is none or not among them.
    pub(in crate::gui::pages::screen) chosen: Option<uuid::Uuid>,
    found: Option<Results>,
    /// The field takes the keyboard at its next draw.
    pub(in crate::gui::pages::screen) focus: bool,
}

/// The results for `words` in the index of `generation`: entries, each once, best first.
struct Results {
    words: String,
    generation: u64,
    rows: Vec<usize>,
    more: bool,
}

#[cfg(test)]
thread_local! {
    /// Tests only: how many times the `+` search read the index.
    pub(crate) static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Search {
    pub(in crate::gui::pages::screen) fn new(purpose: Purpose) -> Self {
        Self {
            purpose,
            refused: None,
            words: String::new(),
            chosen: None,
            found: None,
            focus: true,
        }
    }

    /// The results for the words now, read from the index once for each change of the words or
    /// the index.
    pub(in crate::gui::pages::screen) fn rows(&mut self, index: &ContentIndex) -> &[usize] {
        let generation = index.generation();
        if self
            .found
            .as_ref()
            .is_some_and(|found| found.words != self.words || found.generation != generation)
        {
            self.found = None;
        }
        let found = self.found.get_or_insert_with(|| {
            #[cfg(test)]
            SEARCHES.with(|count| count.set(count.get() + 1));
            let mut rows: Vec<usize> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let words = self.words.trim().to_lowercase();
            if !words.is_empty() {
                for at in index.pin_candidates(&words) {
                    let entry = index.entry_of(at);
                    if seen.insert(index.items[entry].entry.id) {
                        rows.push(entry);
                    }
                    if rows.len() > RESULTS {
                        break;
                    }
                }
            }
            let more = rows.len() > RESULTS;
            rows.truncate(RESULTS);
            Results {
                more,
                words: self.words.clone(),
                generation,
                rows,
            }
        });
        &found.rows
    }

    pub(in crate::gui::pages::screen) fn more(&self) -> bool {
        self.found.as_ref().is_some_and(|found| found.more)
    }

    /// The chosen result's row among the results for the words now: the row of its entry, else
    /// the first.
    pub(in crate::gui::pages::screen) fn chosen_row(
        &mut self,
        index: &ContentIndex,
    ) -> Option<usize> {
        let chosen = self.chosen;
        let rows = self.rows(index);
        let row = chosen.and_then(|id| rows.iter().position(|at| index.items[*at].entry.id == id));
        row.or((!rows.is_empty()).then_some(0))
    }

    /// Choose the result at `row` of the results now, by its entry.
    pub(in crate::gui::pages::screen) fn choose(&mut self, index: &ContentIndex, row: usize) {
        self.chosen = self
            .rows(index)
            .get(row)
            .map(|at| index.items[*at].entry.id);
    }
}

fn id(key: &TileKey, part: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{}-entries-{part}", key.grid().0, key.tile().0).into())
}

/// The entry body and its own actions, below the shared tab strip.
pub(in crate::gui::pages::screen) fn open_in_lookup(
    root: &SplatRoot,
    key: &TabKey,
    pin: &Pin,
    cx: &Context<SplatRoot>,
) -> Option<impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static> {
    let index = root.app.lookup.index()?;
    let Resolved::One(one) = pin.entry.resolve(&index) else {
        return None;
    };
    let entry = one.id();
    let from = key.clone();
    Some(tile::on(root, key, cx, move |root, _, window, cx| {
        super::super::lookup_for_link(root, &from, window, cx, |root| {
            root.app.lookup.open_id(entry);
        });
        cx.notify();
    }))
}

pub(super) fn view(
    root: &mut SplatRoot,
    pin: &Pin,
    room: &Room,
    cx: &mut Context<SplatRoot>,
) -> View {
    let index = root.app.lookup.index();
    let resolution = index.as_ref().map(|index| pin.entry.resolve(index));
    let mut actions = Vec::new();
    if !room.arranging
        && !room.compact_entry
        && let Some(open) = open_in_lookup(root, &room.key, pin, cx)
    {
        actions.push(
            kit::IconButton::new(
                id(room.key.tile_key(), "edit"),
                icons::OPEN_OUT,
                "Open in Lookup",
            )
            .on_click(open)
            .into_any_element(),
        );
    }
    let mut warning = None;
    let body = match (resolution, index.as_ref()) {
        (Some(Resolved::One(one)), Some(index)) => {
            if room.arranging {
                return View::body(Body::Content(preview(index, one.at(), room)));
            }
            let scroll = root.pages.screen.tab(&room.key, cx).body.clone();
            reader(root, index, one.at(), room, &scroll, cx)
        }
        (Some(resolved), Some(index)) => {
            let words = match resolved {
                Resolved::Many(files) => format!(
                    "More than one file has “{}”: {}. Splat shows none of them. Keep one in Library.",
                    pin.name,
                    files_named(index, &files)
                ),
                Resolved::None => format!("Splat cannot find “{}”.", pin.name),
                Resolved::One(_) => unreachable!("drawn above"),
            };
            warning = Some(SharedString::from(words.clone()));
            if room.arranging {
                return View::body(Body::Missing {
                    words: words.into(),
                    next: None,
                });
            }
            let key = room.key.clone();
            kit::v_flex()
                .items_start()
                .gap(S)
                .child(tile::missing_words(words))
                .child(kit::button::line([kit::Button::quiet(
                    id(key.tile_key(), "replace-missing"),
                    "Replace entry",
                )
                .on_click(tile::on(
                    root,
                    &room.key,
                    cx,
                    move |root, _, _, cx| {
                        open_replacement(root, &key, cx);
                        cx.notify();
                    },
                ))]))
                .into_any_element()
        }
        _ => kit::h_flex()
            .gap(S)
            .child(kit::icon(icons::BUSY, Type::Body, colors().connection.busy))
            .child(kit::text(Type::Body, colors().muted, "Reading content…"))
            .into_any_element(),
    };
    View {
        actions,
        warning,
        body: Body::Fills(body),
    }
}

/// A pin and the entry open in Lookup use the same facts and note words.
pub(super) fn preview(index: &ContentIndex, at: usize, room: &Room) -> AnyElement {
    let item = &index.items[index.entry_of(at)];
    let mut column = kit::v_flex().w_full().gap(XS);
    if let Some(crate::lookup::card::Card::Object(card)) = index.card(&index.result_destination(at))
    {
        column = column.child(kit::text::one_line(
            Type::Strong,
            colors().text,
            card.name.clone(),
        ));
        if let Some(spell) = &card.spell {
            return column
                .child(kit::spell::facts(spell, |_| None))
                .child(room.preview(&spell.description))
                .into_any_element();
        }
        if !card.facts().is_empty() {
            let facts = card
                .facts()
                .iter()
                .map(|(label, value)| format!("{label} {value}"))
                .collect::<Vec<_>>()
                .join(" · ");
            column = column.child(kit::secondary_text(facts));
        }
    }
    column
        .child(room.preview(&item.entry.body))
        .into_any_element()
}

fn search_of<'a>(
    root: &'a mut SplatRoot,
    tile: &TileKey,
    cx: &mut gpui::App,
) -> Option<&'a mut Search> {
    let tabs = root.app.screen.tile(tile)?.tabs();
    let picker = &mut root.pages.screen.tile(tile, cx).tabs.search;
    picker.search_for(tabs)
}

pub(in crate::gui::pages::screen) fn open_search(
    root: &mut SplatRoot,
    tile: &TileKey,
    cx: &mut gpui::App,
) {
    let Some(data) = root.app.screen.tile(tile) else {
        return;
    };
    if let Some(reason) = super::super::tabs::size_block(data, crate::screen::ENTRY_LEAST) {
        if let Some(tab) = super::super::current_tab(root, tile) {
            use crate::design::results::{FailedAct, Recovery, Refusal};
            root.app.screen.refused(
                &tab,
                Refusal::new(
                    FailedAct::EntrySearchNotOpened,
                    reason,
                    Recovery::ResizeTile,
                ),
            );
        }
        return;
    }
    let tabs = data.tabs().clone();
    if let Some(tab) = super::super::current_tab(root, tile) {
        root.app.screen.end_tab_refusal(&tab);
    }
    let picker = &mut root.pages.screen.tile(tile, cx).tabs.search;
    match picker.search_for(&tabs) {
        Some(search) if matches!(search.purpose, Purpose::Pin) => search.focus = true,
        _ => picker.0 = Some(Stamped::new(tabs, Search::new(Purpose::Pin))),
    }
}

fn open_replacement(root: &mut SplatRoot, key: &TabKey, cx: &mut Context<SplatRoot>) {
    let Some(pending) = root.app.screen.pending(key.clone(), |tab| {
        matches!(tab.kind(), Kind::Entry(_)).then_some(())
    }) else {
        return;
    };
    let Some(tile) = root.app.screen.tile(key.tile_key()) else {
        return;
    };
    let tabs = tile.tabs().clone();
    let search = Search::new(Purpose::Replace(Box::new(pending)));
    root.pages.screen.tile(key.tile_key(), cx).tabs.search.0 = Some(Stamped::new(tabs, search));
}

pub(in crate::gui::pages::screen) fn picker(
    root: &mut SplatRoot,
    key: &TileKey,
    cx: &mut Context<SplatRoot>,
) -> Option<(AnyElement, Option<AnyElement>)> {
    let tabs = root.app.screen.tile(key)?.tabs();
    let state = &mut root.pages.screen.tile(key, cx).tabs;
    let search = state.search.search_for(tabs)?;
    let line = search_line(search, key, cx);
    let results = root
        .app
        .lookup
        .index()
        .map(|index| results(search, &state.search_rows, &index, tabs, key, cx));
    Some((line, results))
}

/// The `+` search's field, in the tabs' place.
fn search_line(search: &mut Search, tile: &TileKey, cx: &mut Context<SplatRoot>) -> AnyElement {
    let focus = std::mem::take(&mut search.focus);
    let words = search.words.clone();
    let label = match search.purpose {
        Purpose::Pin => SEARCH_HINT,
        Purpose::Replace(_) => "Search for a replacement entry",
    };
    let (change, enter, escape, keys) = (tile.clone(), tile.clone(), tile.clone(), tile.clone());
    let cancel = tile.clone();
    let field = kit::TextField::new(id(tile, "search"), words)
        .search()
        .tight()
        .placeholder(format!("{label}…"))
        .name(label)
        .focus_selected(focus)
        .on_change(tile::on_tile(tile, cx, move |root, words: &str, _, cx| {
            if let Some(search) = search_of(root, &change, cx) {
                search.words = words.to_owned();
                search.chosen = None;
                search.refused = None;
            }
            cx.notify();
        }))
        .on_enter(tile::on_tile_act(tile, cx, move |root, window, cx| {
            pin_chosen(root, &enter, window, cx);
            cx.notify();
        }))
        .on_escape(tile::on_tile_act(tile, cx, move |root, window, cx| {
            close_search(root, &escape, window, cx);
            cx.notify();
        }));
    div()
        .capture_key_down(tile::on_tile(
            tile,
            cx,
            move |root, event: &gpui::KeyDownEvent, _, cx| {
                let Some(command) =
                    kit::ListCommand::from_key(&event.keystroke, true).filter(|key| key.is_arrow())
                else {
                    return;
                };
                let Some(index) = root.app.lookup.index() else {
                    return;
                };
                if let Some(search) = search_of(root, &keys, cx)
                    && let Some(row) = search.chosen_row(&index)
                    && let Some(kit::ListEffect::Select(next)) =
                        command.effect(kit::ListCursor::Active(row), search.rows(&index).len(), 1)
                {
                    search.choose(&index, next);
                    root.pages
                        .screen
                        .tile(&keys, cx)
                        .tabs
                        .search_rows
                        .scroll_to_item(next, gpui::ScrollStrategy::Nearest);
                    cx.stop_propagation();
                    cx.notify();
                }
            },
        ))
        .h(Density::Read.row())
        .flex()
        .items_center()
        .child(div().flex_1().min_w_0().child(field))
        .child(
            kit::Button::quiet(id(tile, "cancel-search"), "Cancel")
                .density(Density::Read)
                .on_click(tile::on_tile(tile, cx, move |root, _, window, cx| {
                    close_search(root, &cancel, window, cx);
                    cx.notify();
                })),
        )
        .into_any_element()
}

/// The `+` search's results, as a list on a raised layer over the body (`tile::picker`): a
/// press on one pins it; a result pinned already says so at its row's end.
fn results(
    search: &mut Search,
    scroll: &gpui::UniformListScrollHandle,
    index: &Arc<ContentIndex>,
    tabs: &Tabs,
    tile: &TileKey,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let chosen = search.chosen_row(index);
    let empty = search.words.trim().is_empty();
    let refused = search.refused.clone();
    let replacing = matches!(search.purpose, Purpose::Replace(_));
    let rows = search.rows(index).to_vec();
    let more = search.more();
    if empty {
        return div().into_any_element();
    }
    // A raised layer (`kit::menu::raised`): F6 waits while it shows, so the keyboard stays in
    // the search and its Escape still closes it.
    let layer = kit::menu::raised()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .p(XS)
        .occlude()
        .children(
            refused
                .as_ref()
                .map(|why| super::super::settings::refusal(why, "tab")),
        );
    if rows.is_empty() {
        return kit::surface::raised(layer.child(kit::text(
            Type::Body,
            c.muted,
            crate::design::no_matches("entries"),
        )))
        .into_any_element();
    }
    // What a press on each row does: pin it, show its tab, or nothing (the reason at its end).
    let states: Vec<Row> = rows
        .iter()
        .map(|at| Row::for_entry(index, tabs, index.items[*at].entry.id, replacing))
        .collect();
    let height = Density::Scan.row();
    let count = rows.len();
    let (index, key) = (index.clone(), tile.clone());
    let list = tile::picker(
        scroll,
        tile,
        count,
        height,
        chosen,
        move |_, row, _, _| {
            let item = &index.items[rows[row]];
            let (name, entry) = (item.entry.name.clone(), item.entry.id);
            let detail = index.result_detail(rows[row]);
            let key = key.clone();
            let status = match states[row] {
                Row::Free(_) => None,
                Row::Pinned(_) => Some("Pinned"),
                Row::Blocked(why) => Some(why),
            };
            tile::RowContent {
                name: match status {
                    Some(words) => format!("{name} · {detail} · {words}"),
                    None => format!("{name} · {detail}"),
                },
                hover: None,
                content: kit::flex_row()
                    .items_baseline()
                    .gap(S)
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(kit::text::one_line(Type::Body, c.text, name))
                    .child(div().flex_1().min_w_0().child(kit::text::one_line(
                        Type::Small,
                        c.muted,
                        detail,
                    )))
                    .children(status.map(|words| kit::secondary_text(words).flex_none()))
                    .into_any_element(),
                act: Rc::new(move |root, window, cx| {
                    pin_entry(root, &key, entry, window, cx);
                    cx.notify();
                }),
                button: None,
                asides: Vec::new(),
                menu: None,
            }
        },
        cx,
    );
    // Its rows lie on the raised surface (`kit::surface`).
    kit::surface::raised(
        layer
            .child(div().h(height * count as f32).child(list))
            .children(more.then(|| kit::help(MORE_MATCH))),
    )
    .into_any_element()
}

/// A result row's state: what a press on it does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    /// It pins the entry.
    Free(Found),
    /// It shows the entry's tab.
    Pinned(Found),
    /// The search stays open and the row says why.
    Blocked(&'static str),
}

impl Row {
    fn for_entry(index: &ContentIndex, tabs: &Tabs, id: uuid::Uuid, replacing: bool) -> Self {
        match crate::screen::resolve(index, &splat_content::content::Reference::Id(id)) {
            Resolved::One(one) if tabs.entry(index, one).is_none() => Self::Free(one),
            Resolved::One(_) if replacing => Self::Blocked("Already pinned here"),
            Resolved::One(one) => Self::Pinned(one),
            Resolved::Many(_) => Self::Blocked(MORE_THAN_ONE),
            Resolved::None => Self::Blocked("Entry no longer available"),
        }
    }
}

/// The reason at the end of a result that more than one file has.
pub(in crate::gui::pages::screen) const MORE_THAN_ONE: &str = "In more than one file";

/// The files' names, for a message: `A.md and B.md`, `A.md, B.md and C.md`.
fn files_named(index: &ContentIndex, files: &[Found]) -> String {
    let names: Vec<&str> = files
        .iter()
        .map(|file| {
            let path = file.path(index);
            path.rsplit('/').next().unwrap_or(path)
        })
        .collect();
    splat_campaign::and_list(&names)
}

/// Enter in the search: pin the chosen result (by its entry), as a press on it does.
fn pin_chosen(root: &mut SplatRoot, tile: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let chosen = search_of(root, tile, cx).and_then(|search| {
        let row = search.chosen_row(&index)?;
        search
            .rows(&index)
            .get(row)
            .map(|at| index.items[*at].entry.id)
    });
    if let Some(entry) = chosen {
        pin_entry(root, tile, entry, window, cx);
    }
}

/// Pin the entry `entry` (by its id, as the index may change before the press lands) as the last
/// tab and show it, or show it when it is pinned already. A refusal keeps the words and focus.
fn pin_entry(
    root: &mut SplatRoot,
    tile: &TileKey,
    entry: uuid::Uuid,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some(data) = root.app.screen.tile(tile) else {
        return;
    };
    let tabs = data.tabs();
    let Some(search) = root
        .pages
        .screen
        .tile(tile, cx)
        .tabs
        .search
        .search_for(tabs)
    else {
        return;
    };
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let replacing = matches!(search.purpose, Purpose::Replace(_));
    let one = match Row::for_entry(&index, tabs, entry, replacing) {
        Row::Blocked(_) => {
            search.focus = true;
            // A second Enter must never pin a different match. Keep the reason on
            // this row until the DM moves or changes the search.
            if let Some(row) = search
                .rows(&index)
                .iter()
                .position(|&at| index.items[at].entry.id == entry)
            {
                search.choose(&index, row);
            }
            return;
        }
        Row::Free(one) | Row::Pinned(one) => one,
    };
    match &mut search.purpose {
        Purpose::Pin => {
            close_search(root, tile, window, cx);
            pin(root, tile, &index, one, window, cx);
        }
        Purpose::Replace(pending) => {
            match root
                .app
                .screen
                .commit_pending(pending, OnTab::ReplaceEntry(Pin::of(&index, one)))
            {
                Ok(_) => close_search(root, tile, window, cx),
                Err(reason) => search.refused = Some(reason),
            }
        }
    }
}

/// Escape while `tile` holds the keyboard with its `+` search open: the search closes, before
/// the shell's Escape closes another panel. True when it took the key.
pub(in crate::gui::pages::screen) fn take_escape(
    root: &mut SplatRoot,
    tile: &TileKey,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    let held = root
        .pages
        .screen
        .tile(tile, cx)
        .focus
        .contains_focused(window, cx);
    if !held || search_of(root, tile, cx).is_none() {
        return false;
    }
    close_search(root, tile, window, cx);
    true
}

/// The search closes (Enter, a result, Escape) and the tile takes the keyboard back, so its
/// keys (Alt+N, Ctrl+Tab) work on.
fn close_search(root: &mut SplatRoot, tile: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let state = root.pages.screen.tile(tile, cx);
    state.tabs.search.close();
    let focus = state.focus.clone();
    window.focus(&focus, cx);
}

fn pin(
    root: &mut SplatRoot,
    key: &TileKey,
    index: &ContentIndex,
    one: Found,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some(tile) = root.app.screen.tile(key) else {
        return;
    };
    if let Some(tab) = tile.tabs().entry(index, one) {
        super::super::tabs::choose(root, &key.tab_key(tab), window, cx);
    } else {
        super::super::tabs::add(root, key, Kind::Entry(Pin::of(index, one)), window, cx);
    }
}

/// A link in the shown entry that names an entry: each kind the Reader gives. Web links and
/// dice keep the Reader's own acts.
enum Named {
    /// A related, feature or spell link: its entry by id.
    Entry(EntryLink),
    /// Where a note link goes, as the reader that showed it found it (`kit::markdown::OnNote`).
    Note(crate::lookup::card::Destination),
    /// A bold name's words.
    Bold(String),
}

/// A press on a link that names an entry, in the entry of `tile`: with Ctrl (`pin_it`) it
/// pins that entry here (one named by no single entry opens Lookup on it); else it opens in
/// Lookup, as a press in any reader does.
fn follow_named(
    root: &mut SplatRoot,
    tile: &TabKey,
    named: Named,
    pin_it: bool,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    // With Ctrl: the entry the link names, the one way the reader made it a link, resolved; a
    // pin only of an entry that one file gives.
    if pin_it {
        let found = match &named {
            Named::Entry(link) => link.place_in(&index),
            Named::Note(to) => match to {
                crate::lookup::card::Destination::Object { id, path, .. } => index.place(*id, path),
                _ => None,
            },
            Named::Bold(words) => match index.resolve_link(words, None) {
                crate::world::Go::Item(at, _) => Some(at),
                crate::world::Go::Many(..)
                | crate::world::Go::Missing(_)
                | crate::world::Go::Timeline(_)
                | crate::world::Go::Reload(_)
                | crate::world::Go::Join(_)
                | crate::world::Go::Own(_) => None,
            },
        };
        if let Some(at) = found
            && let Resolved::One(one) = crate::screen::resolve_at(&index, at)
        {
            pin(root, tile.tile_key(), &index, one, window, cx);
            return;
        }
    }
    // Else Lookup's own route for each kind, as a press in any reader: a note link with its
    // heading, a bold name by its words.
    super::super::lookup_for_link(root, tile, window, cx, |root| match named {
        Named::Entry(link) => {
            if let Some(at) = link.place_in(&index) {
                root.app
                    .lookup
                    .open_id(index.items[index.entry_of(at)].entry.id);
            }
        }
        Named::Note(to) => {
            root.app.lookup.open_destination(&to);
            root.ctx.request_repaint();
        }
        Named::Bold(words) => root.app.lookup.open_words(&words),
    });
}

/// The shown entry, read only: the Reader with its live parts. A plain press on a link opens it
/// in Lookup; Ctrl with the press pins it here.
fn reader(
    root: &mut SplatRoot,
    index: &Arc<ContentIndex>,
    at: usize,
    room: &Room,
    scroll: &ScrollHandle,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let tile = &room.key;
    // A note link by where it goes, as the reader of its words found it; a bold name by its
    // words. Ctrl with the press pins the entry here.
    let follow: crate::gui::pages::reader::entry::OnNote = {
        let followed = tile.clone();
        Rc::new(tile::on(
            root,
            tile,
            cx,
            move |root: &mut SplatRoot, to: &crate::lookup::card::Destination, window, cx| {
                let pin_it = window.modifiers().control;
                follow_named(root, &followed, Named::Note(to.clone()), pin_it, window, cx);
                cx.notify();
            },
        ))
    };
    let bold: crate::gui::pages::reader::entry::OnNamed = {
        let followed = tile.clone();
        Rc::new(tile::on(
            root,
            tile,
            cx,
            move |root: &mut SplatRoot, words: &str, window, cx| {
                let pin_it = window.modifiers().control;
                follow_named(
                    root,
                    &followed,
                    Named::Bold(words.to_owned()),
                    pin_it,
                    window,
                    cx,
                );
                cx.notify();
            },
        ))
    };
    let on_open = tile.clone();
    let open = tile::on(
        root,
        tile,
        cx,
        move |root: &mut SplatRoot, link: &EntryLink, window, cx| {
            let pin_it = window.modifiers().control;
            follow_named(
                root,
                &on_open,
                Named::Entry(link.clone()),
                pin_it,
                window,
                cx,
            );
            cx.notify();
        },
    );
    let view = entry::pinned(
        &tile.element_name(),
        index.clone(),
        at,
        (scroll, &root.pages.screen.tab(tile, cx).find),
        Rc::new(open),
        follow,
        bold,
    );
    div()
        .relative()
        .size_full()
        .min_h_0()
        .child(kit::scroll::scroll_column_with(
            ElementId::Name(format!("screen-{}-reader", tile.element_name()).into()),
            scroll,
            div()
                .pr(S)
                .children(room.compact_entry.then(|| {
                    kit::text(
                        Type::Name,
                        colors().text,
                        index.items[at].entry.name.clone(),
                    )
                    .mb(XS)
                }))
                .child(view),
        ))
        .child(kit::scroll::foot_rule(scroll))
        .into_any_element()
}
