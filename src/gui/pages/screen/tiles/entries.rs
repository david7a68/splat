//! A pinned entry in its reader, and the search that pins one.
use super::super::tile::{self, Body, Room, View};
use super::super::{acts_on, lookup_for_link, on_grid, tabs};
use crate::design::memo::Revision;
use crate::gui::pages::{party, reader::entry, world};
use crate::gui::theme::{Density, S, SCROLL_BAR_WIDTH, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::{ContentIndex, EntryFile, card::Destination};
use crate::screen::{ENTRY, Found, Kind, Pin, TabKey, Tile, TileKey};
use crate::screen::{resolve, resolve_at, resolved::Resolved};
use gpui::{
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, Window, div,
};
use std::{cell::Cell, rc::Rc, sync::Arc};
use uuid::Uuid;

const RESULTS: usize = 8;
pub(crate) const MORE_MATCH: &str = "More entries match. Type more to narrow the list.";
pub(crate) const SEARCH_HINT: &str = "Search entries to pin";
pub(crate) const MORE_THAN_ONE: &str = "In more than one file";

enum Refusal {
    Entry(String),
    Grid(Revision, String),
}

#[derive(Default)]
enum Target {
    #[default]
    Arrange,
    Add(TileKey, Vec<crate::screen::Tab>),
    Replace(TabKey, Kind),
}

#[derive(Default)]
pub(crate) struct Search {
    target: Target,
    refused: Option<Refusal>,
    pub(crate) words: String,
    chosen: Option<EntryFile>,
    /// The choice Enter could show in full on the last draw, including after a wheel move.
    visible: Rc<Cell<Option<Uuid>>>,
    reveal: bool,
    found: Option<(String, u64, Vec<usize>)>,
    pub(crate) focus: bool,
}

impl Search {
    pub(crate) fn arrange() -> Self {
        Self::new(Target::Arrange)
    }

    fn new(target: Target) -> Self {
        Self {
            target,
            focus: true,
            ..Self::default()
        }
    }

    /// A write can read a new tab strip. Its refusal still needs a place to
    /// retry Add, but Replace must never switch to another tab.
    fn can_retry(&self, key: &TileKey, tile: &Tile, kept: Option<&str>) -> bool {
        match &self.target {
            Target::Add(owner, _) => owner == key,
            Target::Replace(tab, was) => {
                tab.tile == *key
                    && tile
                        .selected(kept)
                        .is_some_and(|held| held.id == tab.tab && held.kind == *was)
            }
            Target::Arrange => false,
        }
    }

    pub(crate) fn belongs_to(
        &self,
        key: &TileKey,
        tile: &Tile,
        kept: Option<&str>,
        revision: Revision,
    ) -> bool {
        if !self.can_retry(key, tile, kept) {
            return false;
        }
        if let Some(Refusal::Grid(at, _)) = self.refused {
            return at == revision;
        }
        !matches!(&self.target, Target::Add(_, tabs) if *tabs != tile.tabs)
    }

    fn replacing(&self) -> bool {
        matches!(self.target, Target::Replace(..))
    }

    pub(crate) fn typed(&mut self, words: &str) {
        words.clone_into(&mut self.words);
        self.chosen = None;
        self.reveal = true;
        self.refused = None;
    }

    /// A second Enter must not take another result after a refused press.
    fn refuse(&mut self, index: &ContentIndex, id: Uuid, why: Option<Refusal>) {
        if let Some(file) = self.row_file(index, id) {
            self.chosen = Some(file);
        }
        self.refused = why;
        self.reveal = true;
        self.focus = true;
    }

    pub(crate) fn check(&mut self, index: &ContentIndex, one: Found) -> bool {
        if let Err(why) = one.check(index) {
            self.refuse(index, one.id(), Some(Refusal::Entry(why)));
            return false;
        }
        true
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
                for at in index.pin_candidates(&asked) {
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

    pub(crate) fn rows(&mut self, index: &ContentIndex) -> &[usize] {
        let rows = self.found(index);
        &rows[..rows.len().min(RESULTS)]
    }

    pub(crate) fn more(&self) -> bool {
        matches!(&self.found, Some((_, _, rows)) if rows.len() > RESULTS)
    }

    fn row_file(&mut self, index: &ContentIndex, id: Uuid) -> Option<EntryFile> {
        let at = self
            .rows(index)
            .iter()
            .copied()
            .find(|&at| index.items[at].entry.id == id)?;
        index.entry_file(at)
    }

    pub(crate) fn chosen(&mut self, index: &ContentIndex) -> Option<Uuid> {
        // A new index can take the first match away. Enter must never take its neighbour.
        if self.chosen.is_none() {
            let at = *self.rows(index).first()?;
            self.chosen = index.entry_file(at);
        }
        let id = self.chosen.as_ref()?.id;
        (self.row_file(index, id) == self.chosen).then_some(id)
    }

    pub(crate) fn refusal(&self, chosen: Option<Uuid>) -> Option<kit::Message> {
        let why = if chosen.is_none()
            && let Some(file) = &self.chosen
        {
            format!(
                "{} is no longer in these results. Choose another entry.",
                file.path
            )
        } else {
            match self.refused.as_ref()? {
                Refusal::Entry(why) | Refusal::Grid(_, why) => why.clone(),
            }
        };
        Some(kit::Message::new(kit::Tone::Error, why))
    }

    /// Only the selected result carries this mark. The wheel can move it out of view
    /// without changing which entry the keyboard would take.
    pub(crate) fn mark(&mut self, id: Uuid) -> impl IntoElement + use<> {
        let visible = self.visible.clone();
        visible.set(None);
        let reveal = std::mem::take(&mut self.reveal);
        kit::on_prepaint(move |bounds, window, cx| {
            visible.set(kit::fully_visible(bounds, window).then_some(id));
            if reveal {
                kit::reveal::ask(bounds, kit::reveal::Align::Least, window, cx);
            }
        })
    }

    fn step(&mut self, index: &ContentIndex, command: kit::ListCommand) -> bool {
        let chosen = self.chosen(index);
        let rows = self.rows(index);
        let at = rows
            .iter()
            .position(|&at| Some(index.items[at].entry.id) == chosen);
        if let Some(next) = command.step(at, rows.len(), 1, false) {
            self.chosen = index.entry_file(rows[next]);
            if Some(next) != at {
                self.refused.take_if(|why| matches!(why, Refusal::Entry(_)));
            }
            self.reveal = true;
            return true;
        }
        false
    }
}

fn arrow(event: &gpui::KeyDownEvent) -> Option<kit::ListCommand> {
    kit::ListCommand::from_key(&event.keystroke, true).filter(|key| key.is_arrow())
}

/// The search of a tile, or of the dialog in Arrange.
fn search_at<'a>(
    root: &'a mut SplatRoot,
    tile: Option<&TileKey>,
    cx: &mut gpui::App,
) -> Option<&'a mut Search> {
    match tile {
        Some(key) => root.pages.screen.tile(key, cx).tabs.search.as_mut(),
        None => super::super::grid_search::current(root),
    }
}

/// The input owns the arrow keys and Enter.
pub(crate) fn field(
    root: &mut SplatRoot,
    id: impl Into<ElementId>,
    tile: Option<&TileKey>,
    take: impl Fn(&mut SplatRoot, Uuid, &mut Window, &mut Context<SplatRoot>) + 'static,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::TextField> {
    let search = search_at(root, tile, cx)?;
    let label = if search.replacing() {
        "Search for a replacement entry"
    } else {
        SEARCH_HINT
    };
    let (typed, stepped, taken) = (tile.cloned(), tile.cloned(), tile.cloned());
    let field = kit::TextField::new(id, search.words.clone())
        .search()
        .placeholder(format!("{label}…"))
        .name(label)
        .focus_selected(std::mem::take(&mut search.focus))
        .on_change(cx.listener(move |root, words: &str, _, cx| {
            if let Some(search) = search_at(root, typed.as_ref(), cx) {
                search.typed(words);
            }
            cx.notify();
        }))
        .on_enter(kit::on_window_act(cx, move |root, window, cx| {
            if let Some(index) = root.app.lookup.index()
                && let Some(search) = search_at(root, taken.as_ref(), cx)
                && let Some(entry) = search.chosen(&index)
            {
                if search.visible.get() == Some(entry) {
                    take(root, entry, window, cx);
                } else {
                    search.reveal = true;
                }
                cx.notify();
            }
        }));
    let step = cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
        if let Some(command) = arrow(event)
            && let Some(index) = root.app.lookup.index()
            && let Some(search) = search_at(root, stepped.as_ref(), cx)
            && search.step(&index, command)
        {
            cx.stop_propagation();
            cx.notify();
        }
    });
    Some(field.list_keys(step))
}

fn id(key: &TileKey, part: &str) -> ElementId {
    ElementId::Name(format!("screen-{}-{}-entries-{part}", key.grid, key.tile).into())
}

/// Where a pin opens: a party member on Party, any other entry in Lookup.
pub(crate) fn open_out(
    root: &SplatRoot,
    key: &TabKey,
    pin: &Pin,
    cx: &Context<SplatRoot>,
) -> Option<(
    &'static str,
    impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
)> {
    let Resolved::One(one) = pin.entry.resolve(&*root.app.lookup.index()?) else {
        return None;
    };
    let (entry, from) = (one.id(), key.clone());
    let member = root.app.party.member_of(entry);
    let words = match member {
        Some(_) => "Open in Party",
        None => "Open in Lookup",
    };
    let open = tile::on(key, cx, move |root, _, window, cx| match &member {
        Some((_, member)) => {
            party::open_member(root, member.clone(), cx);
        }
        None => lookup_for_link(root, &from, window, cx, |root| {
            root.app.lookup.open_id(entry)
        }),
    });
    Some((words, open))
}

/// Enter on a pin opens it where it can be changed: a tile only shows its words.
pub(super) fn open_key(
    root: &mut SplatRoot,
    key: &TabKey,
    pin: &Pin,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let Some((_, open)) = open_out(root, key, pin, cx) else {
        return false;
    };
    window.defer(cx, move |window, cx| {
        open(&gpui::ClickEvent::default(), window, cx)
    });
    true
}

pub(super) fn view(room: &mut Room, pin: &Pin) -> View {
    let key = &room.key;
    let Some(index) = room.root.app.lookup.index() else {
        let row = kit::reading("Reading content…");
        return View::body(Body::Fills(row.into_any_element()));
    };
    let words = match pin.entry.resolve(&index) {
        Resolved::One(one) if room.arranging => {
            // The title of the tile, or its tab, is the name.
            return View::body(Body::Content(preview(&index, one.at(), false, room)));
        }
        Resolved::One(one) => {
            let open = open_out(room.root, key, pin, room.cx);
            let open = open.filter(|_| !room.compact_entry);
            let open = open.map(|(words, open)| {
                let id = id(&key.tile, "edit");
                let button = kit::IconButton::new(id, icons::OPEN_OUT, words);
                button.on_click(open).into_any_element()
            });
            return View {
                actions: open.into_iter().collect(),
                ..View::body(Body::Fills(reader(room, &index, one.at())))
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
    let replace = replace.on_click(room.on(move |root, _, _, cx| {
        let search = Search::new(Target::Replace(replaced.clone(), was.clone()));
        root.pages.screen.tile(&replaced.tile, cx).tabs.search = Some(search);
    }));
    let column = kit::v_flex().items_start().gap(S);
    let column = column.child(div().min_w_0().child(kit::body_text(words.clone())));
    let column = column
        .child(kit::button::flush_line([replace]))
        .into_any_element();
    View::body(Body::Fills(column)).warned(words)
}

pub(super) fn preview(index: &ContentIndex, at: usize, named: bool, room: &Room) -> AnyElement {
    let item = &index.items[at];
    let mut column = kit::v_flex().w_full().gap(XS);
    if let Some(crate::lookup::card::Card::Object(card)) = index.card(&index.object_at(at, None)) {
        if named {
            let title = crate::library::presentation::list_subtitle(
                &card.name,
                item.creature_file.as_deref(),
            );
            let name = kit::text::one_line(Type::Strong, colors().text, title);
            column = column.child(name);
        }
        if let Some(facts) = party::member_preview(room.root, item.entry.id) {
            return column
                .child(kit::secondary_text("Summary"))
                .children(facts.into_iter().map(kit::secondary_text))
                .into_any_element();
        }
        if let Some(spell) = &card.spell {
            let facts = kit::spell::facts(spell);
            let words = room.preview(&spell.description);
            return column.child(facts).child(words).into_any_element();
        }
        let facts = card.facts();
        let facts = facts
            .iter()
            .map(|(label, value)| format!("{label} {value}"));
        let kind = (item.entry.kind == "item").then(|| card.kind.clone());
        let facts: Vec<_> = kind.into_iter().chain(facts).collect();
        if !facts.is_empty() {
            if item.entry.kind == "creature" {
                // The source text can repeat every fact of the stat block.
                let summary = format!("Summary · {}", facts.join(" · "));
                return column
                    .child(kit::secondary_text(summary))
                    .into_any_element();
            }
            column = column.child(kit::secondary_text(facts.join(" · ")));
        }
    }
    column
        .child(room.preview(&item.entry.body))
        .into_any_element()
}

pub(crate) fn open_search(root: &mut SplatRoot, key: &TileKey, cx: &mut gpui::App) {
    let Some(tile) = root.app.screen.tile(key) else {
        return;
    };
    if let Some(why) = tabs::too_small(tile, ENTRY.least) {
        let why = format!("{why} Resize the tile first.");
        root.app.screen.acts.refuse(why);
        return;
    }
    let search = &mut root.pages.screen.tile(key, cx).tabs.search;
    match search {
        Some(search) if !search.replacing() => search.focus = true,
        _ => *search = Some(Search::new(Target::Add(key.clone(), tile.tabs.clone()))),
    }
}

pub(crate) fn picker(
    root: &mut SplatRoot,
    key: &TileKey,
    width: Pixels,
    focused: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (taken, closed) = (key.clone(), key.clone());
    let take = move |root: &mut SplatRoot, id, window: &mut Window, cx: &mut Context<SplatRoot>| {
        if acts_on(root, &taken.grid, false) {
            self::take(root, &taken, id, window, cx);
        }
    };
    let field = field(root, id(key, "search"), Some(key), take, cx)?;
    let close = on_grid(cx, &key.grid, false, move |root, window, cx| {
        close(root, &closed, window, cx);
    });
    let close = Rc::new(close);
    let escaped = close.clone();
    let field = field
        .tight()
        .on_escape(move |window, cx| escaped(&(), window, cx));
    let cancel = kit::Button::quiet(id(key, "cancel-search"), "Cancel")
        .density(Density::Read)
        .on_click(move |_, window, cx| close(&(), window, cx));
    let line = kit::h_flex()
        // An unused arrow here would focus a row in the tile behind the search.
        .on_key_down(|event, _, cx| {
            if arrow(event).is_some() {
                cx.stop_propagation();
            }
        })
        .h(Density::Read.row())
        .child(div().flex_1().min_w_0().child(field))
        .child(cancel);
    let Some(layer) = kit::layer::suggestions(focused, width + SCROLL_BAR_WIDTH, window, cx) else {
        search_at(root, Some(key), cx)?.reveal = true;
        return Some(line.into_any_element());
    };
    let Some(results) = results(root, key, cx) else {
        return Some(line.into_any_element());
    };
    Some(
        layer
            .attach(line, &id(key, "results"), results)
            .into_any_element(),
    )
}

fn results(
    root: &mut SplatRoot,
    key: &TileKey,
    cx: &mut Context<SplatRoot>,
) -> Option<impl FnOnce(Div) -> Div + use<>> {
    let index = root.app.lookup.index()?;
    let tile = root.app.screen.tile(key)?;
    let search = root.pages.screen.tile(key, cx).tabs.search.as_mut()?;
    if search.words.trim().is_empty() {
        return None;
    }
    let c = colors();
    let chosen = search.chosen(&index);
    let refused = search
        .refusal(chosen)
        .map(|message| div().flex_none().child(message));
    let mut matches = kit::v_flex();
    let rows = search.rows(&index).to_vec();
    if rows.is_empty() {
        let none = kit::NoMatches::new(id(key, "search"), "entries", &search.words);
        matches = matches.child(none);
    }
    for item in rows {
        let entry = &index.items[item].entry;
        let detail = index.result_detail(item);
        let status = match row_of(&index, tile, entry.id, search.replacing()) {
            Row::Free(_) => None,
            Row::Pinned(_) => Some("Pinned"),
            Row::Blocked(why) => Some(why),
        };
        let name = [Some(&*entry.name), Some(&*detail), status];
        let name = name.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let rating = crate::library::presentation::creature_subtitle_fact(entry);
        // A rating already tells the reader this is a creature. Use the space for its name.
        let detail = match &rating {
            Some(cr) if detail == format!("Creature · {cr}") => String::new(),
            Some(cr) => detail.replacen(&format!(" · {cr}"), "", 1),
            None => detail,
        };
        let words = kit::flex_row().items_baseline().gap(S).w_full().min_w_0();
        let words = words
            .overflow_hidden()
            .child(kit::text::one_line(Type::Body, c.text, entry.name.clone()))
            .children(rating.map(|cr| kit::secondary_text(cr).flex_none()));
        let status = status.map(|words| kit::secondary_text(words).flex_none());
        let (words, height) = match &index.items[item].creature_file {
            Some(file) => (
                kit::v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(words.children(status))
                    .child(kit::text::file_hint(c.muted, file, "", None)),
                Type::Body.line_px() + Type::Small.line_px() + XS,
            ),
            None => (
                words
                    .child(kit::text::one_line(Type::Small, c.muted, detail).flex_1())
                    .children(status),
                Density::Scan.row(),
            ),
        };
        let (target, id) = (key.clone(), entry.id);
        let press = on_grid(cx, &key.grid, false, move |root, window, cx| {
            take(root, &target, id, window, cx);
        });
        let id = format!("screen-found-{}-{}", key.tile, entry.path);
        let selected = chosen == Some(entry.id);
        let row = kit::Row::new(ElementId::Name(id.into()), name)
            .selected(selected)
            .height(height)
            .on_click(press)
            .children(selected.then(|| search.mark(entry.id)))
            .child(words);
        matches = matches.child(row);
    }
    let list = kit::scroll_column(id(key, "matches"), matches).fit();
    let hint = search
        .more()
        .then(|| kit::help(MORE_MATCH).p(S).flex_none());
    Some(move |layer: Div| {
        layer
            .flex()
            .flex_col()
            .children(refused)
            .child(list)
            .children(hint)
    })
}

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

fn take(root: &mut SplatRoot, key: &TileKey, id: Uuid, window: &mut Window, cx: &mut gpui::App) {
    let (Some(index), Some(tile), Some(search)) = (
        root.app.lookup.index(),
        root.app.screen.tile(key),
        &mut root.pages.screen.tile(key, cx).tabs.search,
    ) else {
        return;
    };
    let one = match row_of(&index, tile, id, search.replacing()) {
        Row::Blocked(_) => {
            search.refuse(&index, id, None);
            return;
        }
        Row::Free(one) | Row::Pinned(one) => one,
    };
    if !search.check(&index, one) {
        return;
    }
    let result = match &search.target {
        Target::Arrange => return,
        Target::Add(..) => pin(root, key, &index, one, window, cx),
        Target::Replace(tab, was) => {
            let tab = tab.clone();
            let was = was.clone();
            let entry = Kind::Entry(Pin::of(&index, one));
            root.app
                .screen
                .set_kind(&tab, &was, entry)
                .map(|()| Some(tab.tile))
        }
    };
    if finish_pin(root, Some(key), &index, id, result, cx).is_some() {
        close(root, key, window, cx);
    }
}

/// A refused write belongs to the search that submitted it. Keep the selected file for retry.
pub(crate) fn finish_pin(
    root: &mut SplatRoot,
    search: Option<&TileKey>,
    index: &ContentIndex,
    id: Uuid,
    result: Result<Option<TileKey>, String>,
    cx: &mut gpui::App,
) -> Option<TileKey> {
    match result {
        Ok(tile) => tile,
        Err(why) => {
            let screen = &root.app.screen;
            if let Some(key) = search {
                let kept = root
                    .app
                    .campaigns
                    .active_id()
                    .and_then(|campaign| root.app.screen_kept.tab(campaign, key));
                let active = root
                    .pages
                    .screen
                    .tile_if(key)
                    .and_then(|tile| tile.tabs.search.as_ref());
                if !active
                    .zip(screen.tile(key))
                    .is_some_and(|(search, tile)| search.can_retry(key, tile, kept))
                {
                    super::super::refuse(root, why);
                    return None;
                }
            }
            let revision = screen.revision();
            if let Some(search) = search_at(root, search, cx) {
                search.refuse(index, id, Some(Refusal::Grid(revision, why)));
            } else {
                super::super::refuse(root, why);
            }
            None
        }
    }
}

pub(crate) fn pin(
    root: &mut SplatRoot,
    key: &TileKey,
    index: &ContentIndex,
    one: Found,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Result<Option<TileKey>, String> {
    let tile = root.app.screen.tile(key);
    let tab = tile
        .and_then(|tile| tile.entry(index, one))
        .map(|tab| key.with(&tab.id));
    match tab {
        Some(tab) => Ok(tabs::choose(root, &tab, window, cx).then_some(tab.tile)),
        None => tabs::add(root, key, Kind::Entry(Pin::of(index, one)), window, cx),
    }
}

pub(crate) fn take_escape(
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

#[derive(Clone)]
enum Named {
    Note(Destination),
    Bold(String),
}

fn follow(root: &mut SplatRoot, key: &TabKey, to: Named, window: &mut Window, cx: &mut gpui::App) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let found = match &to {
        Named::Note(Destination::Object { id, path, .. }) => index.at_file(*id, path),
        Named::Note(_) => None,
        Named::Bold(words) => match index.resolve_link(words, None) {
            crate::world::Go::Item(at, _) => Some(at),
            _ => None,
        },
    };
    if window.modifiers().control
        && let Some(Resolved::One(one)) = found.map(|at| resolve_at(&index, at))
    {
        let pinned = one
            .check(&index)
            .and_then(|()| pin(root, &key.tile, &index, one, window, cx));
        super::super::taken(root, pinned);
        return;
    }
    lookup_for_link(root, key, window, cx, |root| match to {
        Named::Note(to) => {
            root.app.lookup.open_destination(&to);
            root.ctx.request_repaint();
        }
        Named::Bold(words) => root.app.lookup.open_words(&words),
    });
}

fn reader(room: &mut Room, index: &Arc<ContentIndex>, at: usize) -> AnyElement {
    let key = room.key.clone();
    let (notes, names) = (key.clone(), key.clone());
    let note = room.on(move |root, to: &Destination, window, cx| {
        follow(root, &notes, Named::Note(to.clone()), window, cx);
    });
    let bold = room.on(move |root, words: &str, window, cx| {
        follow(root, &names, Named::Bold(words.to_owned()), window, cx);
    });
    let name = key.element_name();
    let state = room.state();
    let (scroll, find) = (state.body.clone(), state.find.clone());
    let from = (&scroll, &find);
    let (note, bold): (entry::OnNote, entry::OnNamed) = (Rc::new(note), Rc::new(bold));
    let place = party::sheet::Host::Reader {
        key: format!("pin-{name}").into(),
        find: find.clone(),
        open: note.clone(),
    };
    let (id, width) = (index.items[at].entry.id, room.content_width() - S);
    let member = party::shown_member(room.root, id, &place, width, room.cx);
    let item = &index.items[at];
    let world = item.entry.kind == "world" || item.is_world_note();
    let title = room.compact_entry.then(|| {
        let name = item.name_with_file();
        let title = kit::text(Type::Name, colors().text, name).mb(XS);
        kit::find::searched((world || member.is_some()).then_some(&find), title)
    });
    let facts = world.then(|| {
        let reader = &room.root.app.lookup.reader;
        let open = |to| -> world::Handler<gpui::ClickEvent> {
            let note = note.clone();
            Box::new(move |_, window, cx| note(&to, window, cx))
        };
        let facts = world::reader::plain_values(&format!("pin-{name}"), item, index, reader, open);
        kit::find::searched(Some(&find), facts)
    });
    let view = if world && crate::world::has_no_words(&item.entry.body) {
        let none = kit::text(Type::Body, colors().muted, "Nothing written yet.");
        let write = crate::world::edit::editable_text(item, index).then(|| {
            room.link("write-here", "Write here", move |root, window, cx| {
                lookup_for_link(root, &key, window, cx, |root| {
                    root.app.lookup.open_id(id);
                    root.app.lookup.reader.focus_text = Some(crate::world::TextFocus::Note(id));
                });
            })
        });
        let column = kit::v_flex().items_start().pt(S).child(none);
        column.children(write).into_any_element()
    } else {
        let encounters = &mut room.root.app.encounters;
        let roster = encounters.roster_words(&item.entry, item.revision());
        let about = (member, roster, room.prose_size());
        entry::pinned(&name, index.clone(), at, from, note.clone(), bold, about)
    };
    let id = ElementId::Name(format!("screen-{name}-reader").into());
    let words = div().pr(S).children(title).children(facts).child(view);
    div()
        .relative()
        .size_full()
        .min_h_0()
        .child(kit::scroll_column(id, words).tracked(&scroll).ruled(true))
        .into_any_element()
}
