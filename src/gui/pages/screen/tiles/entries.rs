//! A pinned entry in its reader, and the search that pins one.
use super::super::tile::{self, Body, Room, View};
use super::super::{lookup_for_link, on_grid, tabs};
use crate::gui::pages::reader::entry::{self, EntryLink};
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::{ContentIndex, card::Destination};
use crate::screen::{ENTRY_LEAST, Found, Kind, Pin, TabKey, Tile, TileKey};
use crate::screen::{resolve, resolve_at, resolved::Resolved};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, Window,
    div,
};
use std::{rc::Rc, sync::Arc};
use uuid::Uuid;

/// The most results that the search lists.
const RESULTS: usize = 8;
pub(in crate::gui::pages::screen) const MORE_MATCH: &str =
    "More entries match. Type more to narrow the list.";
pub(in crate::gui::pages::screen) const SEARCH_HINT: &str = "Search entries to pin";
pub(in crate::gui::pages::screen) const MORE_THAN_ONE: &str = "In more than one file";

/// A search for an entry: the words, the chosen result and what the words find.
#[derive(Default)]
pub(crate) struct Search {
    /// The tab whose entry the choice replaces, and what it pinned then.
    replaces: Option<(TabKey, Kind)>,
    refused: Option<String>,
    pub(in crate::gui::pages::screen) words: String,
    chosen: Option<Uuid>,
    /// The words and the index that gave the rows.
    found: Option<(String, u64, Vec<usize>)>,
    /// The field takes the keyboard at its next draw.
    pub(in crate::gui::pages::screen) focus: bool,
}

impl Search {
    pub(in crate::gui::pages::screen) fn new(replaces: Option<(TabKey, Kind)>) -> Self {
        Self {
            replaces,
            focus: true,
            ..Self::default()
        }
    }

    pub(in crate::gui::pages::screen) fn typed(&mut self, words: &str) {
        words.clone_into(&mut self.words);
        self.chosen = None;
        self.refused = None;
    }

    fn found(&mut self, index: &ContentIndex) -> &[usize] {
        let now = index.generation();
        self.found
            .take_if(|(words, seen, _)| *words != self.words || *seen != now);
        let words = &self.words;
        let (_, _, rows) = self.found.get_or_insert_with(|| {
            let mut rows: Vec<usize> = Vec::new();
            let asked = words.trim().to_lowercase();
            if !asked.is_empty() {
                let entries = index
                    .pin_candidates(&asked)
                    .into_iter()
                    .map(|at| index.entry_of(at));
                for at in entries {
                    let id = index.items[at].entry.id;
                    if rows.iter().all(|row| index.items[*row].entry.id != id) {
                        rows.push(at);
                    }
                    if rows.len() > RESULTS {
                        break;
                    }
                }
            }
            (words.clone(), now, rows)
        });
        rows
    }

    /// The results, best first.
    pub(in crate::gui::pages::screen) fn rows(&mut self, index: &ContentIndex) -> &[usize] {
        let rows = self.found(index);
        &rows[..rows.len().min(RESULTS)]
    }

    pub(in crate::gui::pages::screen) fn more(&self) -> bool {
        self.found
            .as_ref()
            .is_some_and(|(_, _, rows)| rows.len() > RESULTS)
    }

    /// The entry that Enter takes: the chosen one, else the first.
    pub(in crate::gui::pages::screen) fn chosen(&mut self, index: &ContentIndex) -> Option<Uuid> {
        let chosen = self.chosen;
        let ids: Vec<_> = self
            .rows(index)
            .iter()
            .map(|at| index.items[*at].entry.id)
            .collect();
        chosen
            .filter(|id| ids.contains(id))
            .or(ids.first().copied())
    }

    /// Move the choice with an arrow key. True when the key was one.
    pub(in crate::gui::pages::screen) fn step(
        &mut self,
        index: &ContentIndex,
        key: &gpui::Keystroke,
    ) -> bool {
        let chosen = self.chosen(index);
        let ids: Vec<_> = self
            .rows(index)
            .iter()
            .map(|at| index.items[*at].entry.id)
            .collect();
        let command = kit::ListCommand::from_key(key, true).filter(|key| key.is_arrow());
        let at = ids.iter().position(|id| Some(*id) == chosen);
        if let Some((command, at)) = command.zip(at)
            && let Some(kit::ListEffect::Select(next)) =
                command.effect(kit::ListCursor::Active(at), ids.len(), 1)
        {
            self.chosen = Some(ids[next]);
            return true;
        }
        false
    }
}

fn id(key: &TileKey, part: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{}-entries-{part}", key.grid, key.tile).into())
}

pub(in crate::gui::pages::screen) fn open_in_lookup(
    root: &SplatRoot,
    key: &TabKey,
    pin: &Pin,
    cx: &Context<SplatRoot>,
) -> Option<impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static> {
    let Resolved::One(one) = pin.entry.resolve(&*root.app.lookup.index()?) else {
        return None;
    };
    let (entry, from) = (one.id(), key.clone());
    Some(tile::on(key, cx, move |root, _, window, cx| {
        lookup_for_link(root, &from, window, cx, |root| {
            root.app.lookup.open_id(entry)
        });
    }))
}

pub(super) fn view(
    root: &mut SplatRoot,
    pin: &Pin,
    room: &Room,
    cx: &mut Context<SplatRoot>,
) -> View {
    let key = &room.key;
    let Some(index) = root.app.lookup.index() else {
        let busy = kit::icon(icons::BUSY, Type::Body, colors().connection.busy);
        let words = kit::text(Type::Body, colors().muted, "Reading content…");
        let row = kit::h_flex().gap(S).child(busy).child(words);
        return View::body(Body::Fills(row.into_any_element()));
    };
    let words = match pin.entry.resolve(&index) {
        Resolved::One(one) if room.arranging => {
            return View::body(Body::Content(preview(&index, one.at(), room)));
        }
        Resolved::One(one) => {
            let open = open_in_lookup(root, key, pin, cx).filter(|_| !room.compact_entry);
            let open = open.map(|open| {
                let id = id(&key.tile, "edit");
                let button = kit::IconButton::new(id, icons::OPEN_OUT, "Open in Lookup");
                button.on_click(open).into_any_element()
            });
            return View {
                actions: open.into_iter().collect(),
                ..View::body(Body::Fills(reader(root, &index, one.at(), room, cx)))
            };
        }
        Resolved::Many(files) => {
            let names = files.iter().map(|file| {
                let path = file.path(&index);
                path.rsplit('/').next().unwrap_or(path)
            });
            let names = splat_campaign::and_list(&names.collect::<Vec<_>>());
            format!(
                "More than one file has “{}”: {names}. Splat shows none of them. Keep one in Library.",
                pin.name
            )
        }
        Resolved::None => format!("Splat cannot find “{}”.", pin.name),
    };
    if room.arranging {
        return View::missing(words, None);
    }
    let (replaced, was) = (key.clone(), Kind::Entry(pin.clone()));
    let replace = kit::Button::quiet(id(&key.tile, "replace-missing"), "Replace entry");
    let replace = replace.on_click(tile::on(key, cx, move |root, _, _, cx| {
        let search = Search::new(Some((replaced.clone(), was.clone())));
        root.pages.screen.tile(&replaced.tile, cx).tabs.search = Some(search);
    }));
    let column = kit::v_flex()
        .items_start()
        .gap(S)
        .child(div().min_w_0().child(kit::body_text(words.clone())))
        .child(kit::button::line([replace]));
    View {
        warning: Some(words),
        ..View::body(Body::Fills(column.into_any_element()))
    }
}

/// The first facts and words of an entry, for Arrange.
pub(super) fn preview(index: &ContentIndex, at: usize, room: &Room) -> AnyElement {
    let item = &index.items[index.entry_of(at)];
    let mut column = kit::v_flex().w_full().gap(XS);
    if let Some(crate::lookup::card::Card::Object(card)) = index.card(&index.result_destination(at))
    {
        let name = kit::text::one_line(Type::Strong, colors().text, card.name.clone());
        column = column.child(name);
        if let Some(spell) = &card.spell {
            let facts = kit::spell::facts(spell, |_| None);
            let words = room.preview(&spell.description);
            return column.child(facts).child(words).into_any_element();
        }
        let facts = card.facts();
        let facts: Vec<_> = facts
            .iter()
            .map(|(label, value)| format!("{label} {value}"))
            .collect();
        if !facts.is_empty() {
            column = column.child(kit::secondary_text(facts.join(" · ")));
        }
    }
    column
        .child(room.preview(&item.entry.body))
        .into_any_element()
}

/// Open the search in the place of a tile's tabs.
pub(in crate::gui::pages::screen) fn open_search(
    root: &mut SplatRoot,
    key: &TileKey,
    cx: &mut gpui::App,
) {
    let Some(tile) = root.app.screen.tile(key) else {
        return;
    };
    if let Some(why) = tabs::too_small(tile, ENTRY_LEAST) {
        root.app
            .screen
            .acts
            .refuse(format!("{why} Resize the tile first."));
        return;
    }
    let search = &mut root.pages.screen.tile(key, cx).tabs.search;
    match search {
        Some(search) if search.replaces.is_none() => search.focus = true,
        _ => *search = Some(Search::new(None)),
    }
}

/// The search's field, and its results over the body.
pub(in crate::gui::pages::screen) fn picker(
    root: &mut SplatRoot,
    key: &TileKey,
    cx: &mut Context<SplatRoot>,
) -> Option<(AnyElement, Option<AnyElement>)> {
    let search = root.pages.screen.tile(key, cx).tabs.search.as_mut()?;
    let label = match search.replaces {
        None => SEARCH_HINT,
        Some(_) => "Search for a replacement entry",
    };
    let on = |act: fn(&mut SplatRoot, &TileKey, &mut Window, &mut gpui::App)| {
        let target = key.clone();
        let act = on_grid(cx, &key.grid, false, move |root, window, cx| {
            act(root, &target, window, cx);
        });
        move |window: &mut Window, cx: &mut gpui::App| act(&(), window, cx)
    };
    let (typed, keys) = (key.clone(), key.clone());
    let field = kit::TextField::new(id(key, "search"), search.words.clone())
        .search()
        .tight()
        .placeholder(format!("{label}…"))
        .name(label)
        .focus_selected(std::mem::take(&mut search.focus))
        .on_change(cx.listener(move |root, words: &str, _, cx| {
            if let Some(search) = &mut root.pages.screen.tile(&typed, cx).tabs.search {
                search.typed(words);
            }
            cx.notify();
        }))
        .on_enter(on(|root, key, window, cx| {
            if let Some(index) = root.app.lookup.index()
                && let Some(search) = &mut root.pages.screen.tile(key, cx).tabs.search
                && let Some(entry) = search.chosen(&index)
            {
                take(root, key, entry, window, cx);
            }
        }))
        .on_escape(on(close));
    let step = cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
        if let Some(index) = root.app.lookup.index()
            && let Some(search) = &mut root.pages.screen.tile(&keys, cx).tabs.search
            && search.step(&index, &event.keystroke)
        {
            cx.stop_propagation();
            cx.notify();
        }
    });
    let cancel = on(close);
    let cancel = kit::Button::quiet(id(key, "cancel-search"), "Cancel")
        .density(Density::Read)
        .on_click(move |_, window, cx| cancel(window, cx));
    let line = kit::h_flex()
        .capture_key_down(step)
        .h(Density::Read.row())
        .child(div().flex_1().min_w_0().child(field))
        .child(cancel);
    Some((line.into_any_element(), results(root, key, cx)))
}

fn results(root: &mut SplatRoot, key: &TileKey, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let index = root.app.lookup.index()?;
    let tile = root.app.screen.tile(key)?;
    let search = root.pages.screen.tile(key, cx).tabs.search.as_mut()?;
    if search.words.trim().is_empty() {
        return None;
    }
    let c = colors();
    let chosen = search.chosen(&index);
    let refused = search
        .refused
        .clone()
        .map(|why| kit::Message::new(kit::Tone::Error, why));
    let layer = kit::menu::raised()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .p(XS)
        .occlude();
    let mut layer = layer.children(refused);
    let rows = search.rows(&index).to_vec();
    if rows.is_empty() {
        layer = layer.child(kit::text(
            Type::Body,
            c.muted,
            crate::design::no_matches("entries"),
        ));
    }
    for (at, item) in rows.into_iter().enumerate() {
        let entry = &index.items[item].entry;
        let detail = index.result_detail(item);
        let status = match row_of(&index, tile, entry.id, search.replaces.is_some()) {
            Row::Free(_) => None,
            Row::Pinned(_) => Some("Pinned"),
            Row::Blocked(why) => Some(why),
        };
        let name = [Some(&*entry.name), Some(&*detail), status];
        let name = name.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let words = kit::flex_row()
            .items_baseline()
            .gap(S)
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .child(kit::text::one_line(Type::Body, c.text, entry.name.clone()))
            .child(div().flex_1().min_w_0().child(kit::text::one_line(
                Type::Small,
                c.muted,
                detail,
            )))
            .children(status.map(|words| kit::secondary_text(words).flex_none()));
        let (target, id) = (key.clone(), entry.id);
        let press = on_grid(cx, &key.grid, false, move |root, window, cx| {
            take(root, &target, id, window, cx);
        });
        let id = format!("screen-row-press-{}-{}-{at}", key.grid, key.tile);
        let row = kit::Row::new(ElementId::Name(id.into()), name)
            .selected(chosen == Some(entry.id))
            .height(Density::Scan.row())
            .on_click(press)
            .child(words);
        layer = layer.child(row);
    }
    let layer = layer.children(search.more().then(|| kit::help(MORE_MATCH)));
    Some(kit::surface::raised(layer).into_any_element())
}

/// What a press on a result does: pin it, show its tab, or nothing.
enum Row {
    Free(Found),
    Pinned(Found),
    Blocked(&'static str),
}

fn row_of(index: &ContentIndex, tile: &Tile, id: Uuid, replacing: bool) -> Row {
    match resolve(index, &splat_content::content::Reference::Id(id)) {
        Resolved::One(one) if tile.entry(index, one).is_none() => Row::Free(one),
        Resolved::One(_) if replacing => Row::Blocked("Already pinned here"),
        Resolved::One(one) => Row::Pinned(one),
        Resolved::Many(_) => Row::Blocked(MORE_THAN_ONE),
        Resolved::None => Row::Blocked("Entry no longer available"),
    }
}

/// Pin the result, or put it in the place of the entry that is gone.
fn take(root: &mut SplatRoot, key: &TileKey, id: Uuid, window: &mut Window, cx: &mut gpui::App) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let Some(tile) = root.app.screen.tile(key) else {
        return;
    };
    let Some(search) = &mut root.pages.screen.tile(key, cx).tabs.search else {
        return;
    };
    let one = match row_of(&index, tile, id, search.replaces.is_some()) {
        Row::Blocked(_) => {
            // A second Enter must not take another result.
            search.chosen = Some(id);
            search.focus = true;
            return;
        }
        Row::Free(one) | Row::Pinned(one) => one,
    };
    match search.replaces.clone() {
        None => {
            close(root, key, window, cx);
            pin(root, key, &index, one, window, cx);
        }
        Some((tab, was)) => {
            let entry = Kind::Entry(Pin::of(&index, one));
            match root.app.screen.set_kind(&tab, &was, entry) {
                Ok(()) => close(root, key, window, cx),
                Err(why) => search.refused = Some(why),
            }
        }
    }
}

/// Show the entry's tab, or pin it as the last one.
pub(in crate::gui::pages::screen) fn pin(
    root: &mut SplatRoot,
    key: &TileKey,
    index: &ContentIndex,
    one: Found,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let tile = root.app.screen.tile(key);
    match tile
        .and_then(|tile| tile.entry(index, one))
        .map(|tab| key.with(&tab.id))
    {
        Some(tab) => drop(tabs::choose(root, &tab, window, cx)),
        None => tabs::add(root, key, Kind::Entry(Pin::of(index, one)), window, cx),
    }
}

/// Escape in a tile closes its search.
pub(in crate::gui::pages::screen) fn take_escape(
    root: &mut SplatRoot,
    key: &TileKey,
    window: &mut Window,
    cx: &mut gpui::App,
) -> bool {
    let state = root.pages.screen.tile(key, cx);
    let takes = state.tabs.search.is_some() && state.focus.contains_focused(window, cx);
    if takes {
        close(root, key, window, cx);
    }
    takes
}

fn close(root: &mut SplatRoot, key: &TileKey, window: &mut Window, cx: &mut gpui::App) {
    let state = root.pages.screen.tile(key, cx);
    state.tabs.search = None;
    let focus = state.focus.clone();
    window.focus(&focus, cx);
}

/// What a link in the shown entry names.
#[derive(Clone)]
enum Named {
    Entry(EntryLink),
    Note(Destination),
    Bold(String),
}

/// Open the link in Lookup. With Ctrl, pin its entry in the tile when one file gives it.
fn follow(root: &mut SplatRoot, key: &TabKey, to: Named, window: &mut Window, cx: &mut gpui::App) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let found = match &to {
        Named::Entry(link) => link.place_in(&index),
        Named::Note(Destination::Object { id, path, .. }) => index.place(*id, path),
        Named::Note(_) => None,
        Named::Bold(words) => match index.resolve_link(words, None) {
            crate::world::Go::Item(at, _) => Some(at),
            _ => None,
        },
    };
    if window.modifiers().control
        && let Some(Resolved::One(one)) = found.map(|at| resolve_at(&index, at))
    {
        pin(root, &key.tile, &index, one, window, cx);
        return;
    }
    lookup_for_link(root, key, window, cx, |root| match to {
        Named::Entry(_) => {
            if let Some(at) = found {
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

fn reader(
    root: &mut SplatRoot,
    index: &Arc<ContentIndex>,
    at: usize,
    room: &Room,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let key = &room.key;
    let (links, notes, names) = (key.clone(), key.clone(), key.clone());
    let link = tile::on(key, cx, move |root, link: &EntryLink, window, cx| {
        follow(root, &links, Named::Entry(link.clone()), window, cx);
    });
    let note = tile::on(key, cx, move |root, to: &Destination, window, cx| {
        follow(root, &notes, Named::Note(to.clone()), window, cx);
    });
    let bold = tile::on(key, cx, move |root, words: &str, window, cx| {
        follow(root, &names, Named::Bold(words.to_owned()), window, cx);
    });
    let name = key.element_name();
    let state = root.pages.screen.tab(key, cx);
    let scroll = state.body.clone();
    let from = (&scroll, &state.find);
    let (link, note, bold) = (Rc::new(link), Rc::new(note), Rc::new(bold));
    let view = entry::pinned(&name, index.clone(), at, from, link, note, bold);
    let title = room.compact_entry.then(|| {
        let name = index.items[at].entry.name.clone();
        kit::text(Type::Name, colors().text, name).mb(XS)
    });
    let id = ElementId::Name(format!("screen-{name}-reader").into());
    let words = div().pr(S).children(title).child(view);
    div()
        .relative()
        .size_full()
        .min_h_0()
        .child(kit::scroll::scroll_column_with(id, &scroll, words))
        .child(kit::scroll::foot_rule(&scroll))
        .into_any_element()
}
