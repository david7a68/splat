//! The loot of an encounter or of one creature: its lines, and the picker of items and rolls.

use super::*;
use crate::gui::theme::{Density, L, XXL};
use crate::roll_table::Table;
use splat_content::content::creature_filter::{Facet, Filter};
use splat_content::content::loot::{Loot, MAX_ROLLS, SEPARATOR};
use splat_content_ui::lookup::card::Destination;
use splat_encounters_ui::loot_editor::{self, Catalogue, MAX_QTY, Mode, Reward, Search};
use std::ops::Range;
use std::sync::Arc;

const QUICK_ITEMS: usize = 6;

/// What the page shows of one list. A list has the key of its draft or of its row.
#[derive(Default)]
pub(crate) struct State {
    mode: Mode,
    search: Search,
    filter: Filter,
    page: usize,
    /// The line with its words in a text field: its place, its count and the words.
    editing: Option<(usize, u32, String)>,
    focus_line: Cell<bool>,
    /// The chosen table. A roll with results is part of the draft.
    roll: Option<Roll>,
    find_table: Option<String>,
    reason: Option<String>,
}

/// A table on its way to results that the DM can take.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Roll {
    table: String,
    times: u32,
    /// The rejected words of the count.
    wrong: Option<String>,
    results: Vec<(i64, String)>,
    /// The saved roll that the results replace, and its place.
    replace: Option<(usize, String)>,
}

/// What the DM typed or rolled and did not add yet. The draft keeps it under these names.
const LOOT: &str = "loot";
const QUANTITY: &str = "quantity";

impl State {
    pub(super) fn close(&mut self) {
        self.show(Mode::Quick);
    }

    fn show(&mut self, mode: Mode) {
        self.mode = mode;
        self.turn(0);
        self.find_table = None;
    }

    fn turn(&mut self, page: usize) {
        self.page = page;
        self.reason = None;
    }
}

#[derive(Clone)]
pub(super) struct List {
    key: String,
    name: String,
    /// The lines share one cell of a table, so a line cannot hold a `;`.
    in_cell: bool,
    page: usize,
}

impl List {
    pub(super) fn new(root: &SplatRoot, key: &str, name: &str, window: &Window) -> Self {
        let draft = root.app.encounters.open.draft.as_ref();
        let rows = window.viewport_size().height / (Density::Read.row() + S * 2.0);
        Self {
            key: key.to_owned(),
            name: name.to_owned(),
            in_cell: draft.is_none_or(|draft| draft.key.to_string() != key),
            page: (rows as usize).saturating_sub(8).max(4),
        }
    }

    fn id(&self, part: &str) -> ElementId {
        name_id(format!("loot-{part}:{}", self.key))
    }

    fn state<'a>(&self, root: &'a mut SplatRoot) -> &'a mut State {
        let rolled = root.app.encounters.typed(&self.key, ROLL).is_some();
        let lists = &mut root.pages.encounters.loot;
        lists.entry(self.key.clone()).or_insert_with(|| State {
            mode: if rolled { Mode::Tables } else { Mode::Quick },
            ..State::default()
        })
    }

    fn roll(&self, root: &mut SplatRoot) -> Option<Roll> {
        let rolled = root.app.encounters.typed(&self.key, ROLL);
        let rolled = rolled.and_then(|words| serde_json::from_str(words).ok());
        rolled.or_else(|| self.state(root).roll.clone())
    }

    fn set_roll(&self, root: &mut SplatRoot, roll: Option<Roll>) {
        let pending = roll.as_ref().filter(|roll| !roll.results.is_empty());
        let pending = pending.and_then(|roll| serde_json::to_string(roll).ok());
        self.state(root).roll = roll.filter(|_| pending.is_none());
        root.app.encounters.set_typed(&self.key, ROLL, pending);
    }

    /// How many of the typed item, or the words that the stepper rejected.
    fn quantity(&self, root: &SplatRoot) -> Result<i64, String> {
        let kept = root.app.encounters.typed(&self.key, QUANTITY);
        kept.and_then(|kept| serde_json::from_str(kept).ok())
            .unwrap_or(Ok(1))
    }

    fn typed(&self, root: &SplatRoot) -> String {
        let typed = root.app.encounters.typed(&self.key, LOOT);
        typed.unwrap_or_default().to_owned()
    }

    fn press(
        &self,
        cx: &Context<SplatRoot>,
        act: impl Fn(&mut SplatRoot, &Self) + 'static,
    ) -> Clicked {
        let list = self.clone();
        press(cx, move |root| act(root, &list))
    }

    fn set(&self, cx: &Context<SplatRoot>, act: impl Fn(&mut State) + 'static) -> Clicked {
        self.press(cx, move |root, list| act(list.state(root)))
    }

    fn form(&self, cx: &Context<SplatRoot>) -> Div {
        let list = self.clone();
        let leave = kit::on_act(cx, move |root| {
            if list.state(root).find_table.is_some() && list.roll(root).is_some() {
                list.set_table_search(root, None);
            } else {
                list.state(root).close();
            }
        });
        kit::pane_step::form(Default::default(), leave)
    }

    fn edit<V: ?Sized>(
        &self,
        cx: &Context<SplatRoot>,
        edit: impl Fn(&mut SplatRoot, &Self, &V) + 'static,
    ) -> impl Fn(&V, &mut Window, &mut gpui::App) + 'static {
        let list = self.clone();
        kit::on_edit(cx, move |root: &mut SplatRoot, value: &V| {
            edit(root, &list, value);
        })
    }

    fn set_table_search(&self, root: &mut SplatRoot, words: Option<String>) {
        let state = self.state(root);
        state.turn(0);
        state.find_table = words;
    }

    /// One step that Undo takes back.
    fn change(
        &self,
        root: &mut SplatRoot,
        words: String,
        undo: &str,
        at: Option<usize>,
        rewards: Vec<String>,
    ) -> bool {
        let page = &mut root.app.encounters;
        let changed = page.change_loot(&self.key, at, rewards, words, undo);
        if changed {
            let state = self.state(root);
            (state.editing, state.reason) = (None, None);
        }
        changed
    }

    fn remove(&self, root: &mut SplatRoot, at: usize, words: String) {
        self.change(root, words, "Undo remove loot", Some(at), Vec::new());
    }

    fn add(
        &self,
        root: &mut SplatRoot,
        rewards: Vec<String>,
        replace: Option<&(usize, String)>,
    ) -> bool {
        let lines = root.app.encounters.loot(&self.key);
        let at = replace.map(|(at, line)| {
            let same = lines.get(*at) == Some(line);
            same.then_some(*at)
                .or_else(|| lines.iter().position(|other| other == line))
        });
        if self.in_cell && rewards.iter().any(|line| line.contains(SEPARATOR)) {
            self.state(root).reason = Some(loot_editor::NO_SEPARATOR.into());
            return false;
        }
        let (words, undo) = match (at, rewards.as_slice()) {
            (Some(_), _) => ("Updated the roll.".to_owned(), "Undo change loot"),
            (None, [line]) => {
                let line = loot_editor::plain(line);
                (format!("Added “{line}” to loot."), "Undo add loot")
            }
            (None, rewards) => {
                let count = rewards.len();
                (format!("Added {count} rewards to loot."), "Undo add loot")
            }
        };
        self.change(root, words, undo, at.flatten(), rewards)
    }

    fn pager(&self, kind: &str, start: usize, len: usize, cx: &Context<SplatRoot>) -> Option<Div> {
        let end = (start + self.page).min(len);
        let turn = self.edit(cx, |root, list, at: &usize| list.state(root).turn(*at));
        let next = (end < len).then_some(end);
        (len > self.page).then(|| {
            kit::Pager::new(self.id(kind), start.checked_sub(self.page), next)
                .count(format!("{}–{end} of {len}", start + 1))
                .icons(kind, turn)
        })
    }

    fn shown(&self, start: usize, len: usize) -> Range<usize> {
        let start = start.min(len.saturating_sub(1)) / self.page * self.page;
        start..(start + self.page).min(len)
    }
}

pub(super) fn list(
    root: &mut SplatRoot,
    key: &str,
    name: &str,
    beside: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let list = List::new(root, key, name, window);
    let lines = root.app.encounters.loot(key);
    let catalogue = loot_editor::catalogue(&root.ctx);
    let mode = list.state(root).mode;
    let mut actions = kit::wrapping_row().gap(XS);
    for (part, act, to, icon, opens) in [
        (
            "generate",
            "Roll on a table",
            "for",
            icons::DICE,
            Mode::Tables,
        ),
        ("items", "Add item", "to", icons::ADD, Mode::Items),
    ] {
        let press = list.set(cx, move |state| {
            state.show(match state.mode == opens {
                true => Mode::Quick,
                false => opens,
            });
        });
        let button = kit::Button::quiet(list.id(part), format!("{act}…"))
            .icon(icon)
            .density(Density::Read)
            .selected(mode == opens)
            .name(format!("{act} {to} {name}"));
        actions = actions.child(button.on_click(press));
    }
    let title = kit::wrapping_row()
        .items_center()
        .gap(S)
        .child(kit::text::group_label("Loot", lines.len()))
        .child(actions);
    let mut body = if mode == Mode::Quick {
        kit::v_flex()
    } else {
        list.form(cx)
    }
    .gap(XS)
    .child(title);
    if !list.in_cell {
        let help = "For loot carried by one creature, edit its roster row.";
        body = body.child(kit::help(help));
    }
    for (at, line) in lines.iter().enumerate() {
        body = body.child(row(root, &list, at, line, catalogue.as_deref(), window, cx));
    }
    if beside && mode != Mode::Quick {
        return body;
    }
    let (head, pager, rows) = panel(root, &list, catalogue.as_deref(), cx);
    body.child(head).children(pager).child(rows)
}

/// The picker of the encounter's loot in the side column, while it is open.
pub(super) fn picker(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let draft = root.app.encounters.open.draft.as_ref()?;
    let key = draft.key.to_string();
    if !draft.loot_owned() {
        root.pages.encounters.loot.remove(&key);
        return None;
    }
    let list = List::new(root, &key, "the encounter", window);
    let title = match list.state(root).mode {
        Mode::Quick => return None,
        Mode::Tables => "Roll on a table",
        Mode::Items => "Add item",
    };
    let catalogue = loot_editor::catalogue(&root.ctx);
    let (head, pager, rows) = panel(root, &list, catalogue.as_deref(), cx);
    let back = kit::Button::quiet(list.id("close"), "Participants")
        .icon(icons::HISTORY_BACK)
        .name("Back to participants")
        .on_click(list.set(cx, State::close));
    let header = kit::wrapping_row()
        .items_center()
        .justify_between()
        .gap(S)
        .pb(S)
        .child(kit::text(Type::Section, colors().text, title))
        .child(back);
    let pane = kit::Pane::new(list.id("picker"))
        .flush()
        .header(header)
        .child(kit::v_flex().gap(XS).child(head).child(rows));
    let pane = pager.into_iter().fold(pane, kit::Pane::footer);
    Some(list.form(cx).size_full().child(pane).into_any_element())
}

fn with_count(line: &str, count: u32) -> String {
    match Loot::parse(line) {
        Loot::Roll { key, .. } => Loot::Roll { times: count, key }.line(),
        Loot::Text(_) => Reward::parse(line).line(count),
    }
}

fn row(
    root: &mut SplatRoot,
    list: &List,
    at: usize,
    line: &str,
    catalogue: Option<&Catalogue>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let name = format!("{} loot line {}", list.name, at + 1);
    let id = |part: &str| list.id(&format!("{part}:{at}"));
    let parsed = Loot::parse(line);
    let reward = Reward::parse(line);
    let (count, most, label) = match &parsed {
        Loot::Roll { times, key } => (*times, MAX_ROLLS, format!("Rolls on {key}, {name}")),
        Loot::Text(_) => (reward.count, MAX_QTY, format!("Quantity for {name}")),
    };
    // A count that is not finished stays with its line, not with its place.
    let what = with_count(line, 1);
    let lines = root.app.encounters.loot(&list.key);
    let same = lines.iter().take(at);
    let nth = same.filter(|line| with_count(line, 1) == what).count();
    let own = what.clone();
    let commit = list.edit(cx, move |root, list, number: &i64| {
        let page = &mut root.app.encounters;
        let mut lines = page.loot(&list.key);
        let mut mine = lines.iter_mut().filter(|line| with_count(line, 1) == own);
        if let Some(line) = mine.nth(nth) {
            *line = with_count(line, *number as u32);
            page.set_loot(&list.key, lines);
        }
    });
    let count_id = list.id(&format!("count:{nth}:{what}"));
    let stepper = kit::Stepper::new(count_id, label, i64::from(count), 1..=i64::from(most))
        .well(kit::stepper::well_for(window, 3))
        .on_enter_or_leave(commit);
    let mut row = kit::h_flex()
        .gap(S)
        .min_h(Density::Read.control())
        .child(stepper);
    let removed = loot_editor::plain(line);
    let remove = list.press(cx, move |root, list| {
        list.remove(root, at, format!("Removed {removed}."));
    });
    let field = format!("loot line {at}");
    let pending = root
        .app
        .encounters
        .typed(&list.key, &field)
        .map(str::to_owned);
    let item = pending.is_none()
        && matches!(parsed, Loot::Text(_))
        && catalogue.is_some_and(|catalogue| {
            let one = reward.line(1);
            catalogue.item(&one).is_some() || loot_editor::single_target(&one).is_some()
        });
    let editing = list
        .state(root)
        .editing
        .clone()
        .filter(|(row, count, words)| {
            *row == at && Reward::new(words).line(*count).trim() == line.trim()
        })
        .or_else(|| pending.map(|words| (at, reward.count, words)));
    let mut below = None;
    let waits = list.roll(root).is_some_and(|roll| !roll.results.is_empty());
    let waits = waits.then_some("Finish or clear the pending roll first.");
    match (&parsed, catalogue) {
        (Loot::Roll { times, key }, _) if editing.is_none() => {
            let table = catalogue.and_then(|catalogue| catalogue.table(key));
            below = catalogue.and_then(|_| match table {
                Some(table) => table.fault(),
                None => Some(no_table(key)),
            });
            let open = |now: bool, cx: &mut Context<SplatRoot>| {
                let (table, line, times) = (key.clone(), line.to_owned(), *times);
                list.press(cx, move |root, list| {
                    list.state(root).show(Mode::Tables);
                    let roll = Roll {
                        table: table.clone(),
                        times,
                        replace: Some((at, line.clone())),
                        ..Roll::default()
                    };
                    list.set_roll(root, Some(roll));
                    if now {
                        draw(root, list, None);
                    }
                })
            };
            let choose = kit::Button::quiet(id("table"), table_title(table, key))
                .fit()
                .density(Density::Read)
                .icon(icons::DICE)
                .icon_after(icons::DOWN)
                .name(format!("Table for {name}"))
                .blocked(waits)
                .on_click(open(false, cx));
            row = row.child(div().flex_1().min_w_0().child(choose));
            row = match &below {
                None => row.child(
                    kit::Button::quiet(id("now"), "Roll now")
                        .density(Density::Read)
                        .name(format!("Roll {key} now for {name}"))
                        .blocked(
                            waits.or(table
                                .is_none()
                                .then_some("Splat is reading the roll tables.")),
                        )
                        .on_click(open(true, cx)),
                ),
                Some(_) => {
                    let warning = colors().result.warning;
                    let status = kit::Status::new(icons::WARN, "Cannot roll", warning);
                    row.child(kit::status(&status))
                }
            };
        }
        (_, Some(catalogue)) if item && editing.is_none() => {
            let one = reward.line(1);
            let (count, words) = (reward.count, one.clone());
            let edit = list.set(cx, move |state| {
                state.editing = Some((at, count, words.clone()));
                state.focus_line.set(true);
            });
            let items = vec![
                kit::MenuItem::new("Edit").icon(icons::EDIT).on_click(edit),
                kit::MenuItem::new("Remove")
                    .rule_before()
                    .removal()
                    .on_click(remove),
            ];
            return row
                .child(linked(id("line"), &one, Some(catalogue), false, cx))
                .child(row_menu(id("menu"), &name, items));
        }
        _ => {
            let active = editing.is_some();
            let (_, count, words) = editing.unwrap_or_else(|| (at, reward.count, reward.line(1)));
            let change = list.edit(cx, move |root, list, words: &str| {
                let state = list.state(root);
                state.editing = Some((at, count, words.to_owned()));
                let split = list.in_cell && words.contains(SEPARATOR);
                state.reason = split.then(|| loot_editor::NO_SEPARATOR.into());
                let pending = split || words.trim().is_empty();
                let page = &mut root.app.encounters;
                let mut lines = page.loot(&list.key);
                let added = !pending && at < lines.len() && {
                    lines[at] = Reward::new(words).line(count);
                    page.set_loot(&list.key, lines)
                };
                page.type_in(&list.key, &field, (!added).then(|| words.to_owned()));
            });
            let leaving = list.clone();
            let finish = move |root: &mut SplatRoot| {
                let edited = leaving.state(root).editing.take();
                if edited.is_some_and(|(row, _, words)| row == at && words.trim().is_empty()) {
                    leaving.remove(root, at, "Removed an empty line.".to_owned());
                }
            };
            let mut field = kit::TextField::new(id("line"), words)
                .name(name.clone())
                .placeholder("What the party finds")
                .focus_selected(list.state(root).focus_line.take())
                .on_change(change)
                .on_blur(kit::on_act(cx, finish.clone()));
            if active {
                let back = if item {
                    row_menu_button(id("menu"))
                } else {
                    list.id("items")
                };
                field = field.on_escape(kit::on_window_act(cx, move |root, window, cx| {
                    finish(root);
                    kit::pane_step::request(back.clone(), window, cx);
                    cx.notify();
                }));
            }
            row = row.child(div().flex_1().min_w_0().child(field));
        }
    }
    let label = format!("Remove {name}");
    let remove = kit::IconButton::new(id("remove"), icons::REMOVE, label).on_click(remove);
    kit::v_flex()
        .child(row.child(remove))
        .children(below.map(kit::secondary_text))
}

/// The controls, the page turns and the rows. The rows differ in height: the page turns keep
/// their place over them, or under the column.
type Panel = (Div, Option<Div>, Div);

fn panel(
    root: &mut SplatRoot,
    list: &List,
    catalogue: Option<&Catalogue>,
    cx: &mut Context<SplatRoot>,
) -> Panel {
    let (head, pager, rows) = match (list.state(root).mode, catalogue) {
        (Mode::Tables, None) => only(kit::help("Reading roll tables…")),
        (Mode::Tables, Some(catalogue)) => tables(root, list, catalogue, cx),
        _ => items(root, list, catalogue, cx),
    };
    let reason = list.state(root).reason.clone();
    let reason = reason.map(kit::secondary_text);
    (head.children(reason), pager, rows)
}

fn only(words: impl IntoElement) -> Panel {
    (div().child(words), None, div())
}

// Items.

#[derive(Clone)]
struct Suggestion {
    id: String,
    line: String,
    title: String,
    detail: String,
}

/// The rows of the picker, and how many items there are in all.
fn suggestions(
    root: &mut SplatRoot,
    list: &List,
    catalogue: Option<&Catalogue>,
) -> (Vec<Suggestion>, usize) {
    let typed = list.typed(root).trim().to_owned();
    let state = list.state(root);
    let browse = state.mode == Mode::Items;
    let Some(catalogue) = catalogue.filter(|_| browse || !typed.is_empty()) else {
        return (Vec::new(), 0);
    };
    let found = state
        .search
        .find(catalogue, state.mode, &typed, &state.filter);
    let mut rows = Vec::new();
    let times = loot_editor::typed_times(&typed);
    let tables = found
        .tables
        .iter()
        .flat_map(|shown| (0..shown.len()).map_while(|at| shown.at(at)));
    for table in tables.take(loot_editor::MOST_TABLES) {
        let table = &catalogue.sources.tables[table];
        let key = table.key.clone();
        let detail = format!("{} · {}", table.dice, table.path);
        let title = match times {
            1 => key.clone(),
            _ => format!("{times} × {key}"),
        };
        rows.push(Suggestion {
            id: format!("table:{}:{key}", list.key),
            line: Loot::Roll { times, key }.line(),
            title,
            detail: table.fault().unwrap_or(detail),
        });
    }
    let total = found.items.len();
    let shown = if browse {
        list.shown(state.page, total)
    } else {
        0..total.min(QUICK_ITEMS)
    };
    for at in &found.items[shown] {
        let item = &catalogue.sources.items[*at];
        rows.push(Suggestion {
            id: format!("item:{}:{}", list.key, item.link),
            line: item.link.clone(),
            title: item.name.clone(),
            detail: item.detail.clone(),
        });
    }
    (rows, total)
}

/// Add a suggested line, or the typed words.
pub(super) fn submit(root: &mut SplatRoot, list: &List, picked: Option<String>) {
    let typed = list.typed(root).trim().to_owned();
    let Ok(count) = list.quantity(root) else {
        return;
    };
    let state = list.state(root);
    if picked.is_none() && loot_editor::too_many(&typed) {
        state.reason = Some(format!("One line rolls at most {MAX_ROLLS} times."));
        return;
    }
    let line = picked.unwrap_or(typed);
    if line.is_empty() {
        return;
    }
    let roll = matches!(Loot::parse(&line), Loot::Roll { .. });
    if roll && count > 1 {
        state.reason = Some("Set quantity to 1 before adding a roll.".into());
        return;
    }
    if list.add(root, vec![Reward::new(&line).line(count as u32)], None) {
        root.app.encounters.set_typed(&list.key, LOOT, None);
        root.app.encounters.set_typed(&list.key, QUANTITY, None);
        list.state(root).turn(0);
    }
}

fn items(
    root: &mut SplatRoot,
    list: &List,
    catalogue: Option<&Catalogue>,
    cx: &mut Context<SplatRoot>,
) -> Panel {
    let (rows, total) = suggestions(root, list, catalogue);
    let typed = list.typed(root);
    let quantity = list.quantity(root);
    let (quantity, wrong) = (*quantity.as_ref().unwrap_or(&1), quantity.err());
    let state = list.state(root);
    let (browse, page) = (state.mode == Mode::Items, state.page);
    let owner = list.id(&format!("choices:{page}:{typed}"));
    let ids: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();
    let active = active_choice(root, &owner, &ids, browse);
    let field = kit::TextField::new(list.id("add"), typed.clone())
        .search()
        .name(format!("Add loot to {}", list.name))
        .clearable(list.id("clear-description"), "Clear item")
        .placeholder("Find or describe an item")
        .on_change(list.edit(cx, |root, list, words: &str| {
            let typed = (!words.is_empty()).then(|| words.to_owned());
            root.app.encounters.type_in(&list.key, LOOT, typed);
            list.state(root).turn(0);
        }));
    let (target, lines) = (list.clone(), rows.clone());
    let pick = move |root: &mut SplatRoot, at: Option<usize>| {
        let line = at.map(|at| lines[at].line.clone());
        if line.is_none() && target.state(root).mode == Mode::Items {
            let why = "Choose an item or use Add as text.";
            target.state(root).reason = Some(why.into());
            return;
        }
        submit(root, &target, line);
    };
    let field = picker_keys(field, owner, ids, browse, pick, cx);
    let filter = catalogue
        .filter(|_| browse)
        .map(|catalogue| rarity(root, list, catalogue, cx));
    let mut block = kit::v_flex().gap(XS).child(
        kit::h_flex()
            .gap(S)
            .child(div().flex_1().min_w_0().child(field))
            .children(filter),
    );
    let blocked = wrong.as_ref().map(|_| "Correct the count first.");
    if browse || quantity > 1 || wrong.is_some() || !typed.trim().is_empty() {
        let review = list.edit(cx, |root, list, number: &Result<i64, String>| {
            let kept = (*number != Ok(1)).then(|| serde_json::to_string(number).ok());
            let page = &mut root.app.encounters;
            page.type_in(&list.key, QUANTITY, kept.flatten());
        });
        let (id, most) = (list.id("quantity"), i64::from(MAX_QTY));
        let stepper = kit::Stepper::new(id, "loot quantity", quantity, 1..=most)
            .well(XXL + L + S)
            .review(wrong.as_deref(), review);
        let empty = typed.trim().is_empty();
        let manual = kit::Button::quiet(list.id("manual"), "Add as text")
            .blocked(blocked.or(empty.then_some("Type a description first.")))
            .on_click(list.press(cx, |root, list| submit(root, list, None)));
        let line = kit::wrapping_row()
            .gap(S)
            .child(kit::secondary_text("Quantity"));
        block = block.child(line.child(stepper).child(manual));
        if browse && rows.is_empty() {
            block = block.child(kit::help(crate::design::no_matches!(
                "items",
                "Choose Add as text to use your description."
            )));
        }
    }
    let shown = list.shown(page, total);
    let pager = list.pager("items", shown.start, total, cx);
    let pager = pager.filter(|_| browse);
    let mut list_rows = kit::v_flex().gap(XS);
    let tables = rows
        .iter()
        .take_while(|row| row.id.starts_with("table:"))
        .count();
    for (at, suggestion) in rows.iter().enumerate() {
        if at == 0 && tables > 0 {
            list_rows = list_rows.child(kit::text::group_label("Roll tables", 0));
        }
        if at == tables {
            let count = if browse { total } else { 0 };
            list_rows = list_rows.child(kit::text::group_label("Items", count));
        }
        let title = if at < tables {
            kit::body_text(suggestion.title.clone())
        } else {
            let id = name_id(format!("loot-read:{}", suggestion.id));
            linked(id, &suggestion.line, catalogue, false, cx)
        };
        let words = kit::v_flex()
            .min_w_0()
            .flex_1()
            .child(title)
            .child(kit::secondary_text(suggestion.detail.clone()).truncate());
        let line = suggestion.line.clone();
        let add = kit::Button::row_add(name_id(format!("loot-suggest-{}", suggestion.id)))
            .name(format!("Add {} to loot", suggestion.title))
            .blocked(blocked)
            .selected(active == Some(at))
            .on_click(list.press(cx, move |root, list| submit(root, list, Some(line.clone()))));
        let mark = choice_mark(root, active == Some(at));
        list_rows = list_rows.child(kit::h_flex().gap(S).children(mark).child(words).child(add));
    }
    (block, pager, list_rows)
}

fn rarity(
    root: &mut SplatRoot,
    list: &List,
    catalogue: &Catalogue,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let filter = list.state(root).filter.clone();
    let count = filter.count();
    let label = match count {
        0 => "Rarity".to_owned(),
        count => format!("Rarity ({count})"),
    };
    let button = kit::Button::quiet(list.id("rarity-open"), label)
        .name("Filter loot by rarity")
        .icon_after(icons::DOWN)
        .selected(count > 0);
    let mut menu = kit::MenuButton::new(list.id("rarity"), button);
    if count > 0 {
        let clear = list.set(cx, |state| {
            state.filter = Filter::default();
            state.turn(0);
        });
        menu = menu.item(kit::MenuItem::new("Clear rarity").on_click(clear));
    }
    let Some(options) = catalogue.choices.get(&Facet::Rarity) else {
        let none = "No items have a rarity.";
        return menu.item(kit::MenuItem::new(none).blocked(Some(none)));
    };
    for (rarity, count) in options {
        let value = rarity.clone();
        let toggle = list.set(cx, move |state| {
            state.filter.toggle(Facet::Rarity, &value);
            state.turn(0);
        });
        let item = kit::MenuItem::new(format!("{rarity} ({count})"))
            .checked(filter.is_chosen(Facet::Rarity, rarity));
        menu = menu.item(item.on_click(toggle));
    }
    menu
}

// Rolls.

fn no_table(key: &str) -> String {
    format!("No roll table has the key “{key}”.")
}

fn table_title(table: Option<&Table>, key: &str) -> String {
    table.map_or_else(|| key.to_owned(), |table| format!("{key} · {}", table.dice))
}

fn rolled(root: &SplatRoot, key: &str, count: usize) -> Result<Vec<(i64, String)>, String> {
    let catalogue = loot_editor::catalogue(&root.ctx);
    let table = catalogue.as_ref().and_then(|c| c.table(key));
    loot_editor::draw(&root.ctx, table.ok_or_else(|| no_table(key))?, count as u32)
}

/// Roll again: all the results, or the one at `at`.
fn draw(root: &mut SplatRoot, list: &List, at: Option<usize>) {
    let Some(mut roll) = list.roll(root) else {
        return;
    };
    let count = at.map_or(roll.times as usize, |_| 1);
    match (rolled(root, &roll.table, count), at) {
        (Ok(mut new), Some(at)) => roll.results[at] = new.remove(0),
        (Ok(new), None) => roll.results = new,
        (Err(why), _) => list.state(root).reason = Some(why),
    }
    list.set_roll(root, Some(roll));
}

/// Put the results in the list, or the roll itself for play.
fn accept(root: &mut SplatRoot, list: &List, later: bool) {
    let Some(mut roll) = list.roll(root) else {
        return;
    };
    let lines = root.app.encounters.loot(&list.key);
    let gone = |(_, line): &mut (usize, String)| !lines.contains(line);
    if roll.replace.take_if(gone).is_some() {
        list.set_roll(root, Some(roll));
        list.state(root).reason = Some("The loot changed. Review the roll as new loot.".into());
        return;
    }
    let rewards: Vec<_> = if later {
        let (times, key) = (roll.times, roll.table.clone());
        vec![Loot::Roll { times, key }.line()]
    } else {
        let rolled = roll.results.iter().take(roll.times as usize);
        rolled.map(|(_, line)| line.clone()).collect()
    };
    let bad =
        |line: &String| line.trim().is_empty() || matches!(Loot::parse(line), Loot::Roll { .. });
    if !later && rewards.iter().any(bad) {
        let why = "A result is empty or names another roll. Add it by hand.";
        list.state(root).reason = Some(why.into());
        return;
    }
    if list.add(root, rewards, roll.replace.as_ref()) {
        roll.results.clear();
        roll.replace = None;
        list.set_roll(root, Some(roll));
    }
}

fn tables(
    root: &mut SplatRoot,
    list: &List,
    catalogue: &Catalogue,
    cx: &mut Context<SplatRoot>,
) -> Panel {
    let finding = list.state(root).find_table.is_some();
    let Some(roll) = list.roll(root).filter(|_| !finding) else {
        if catalogue.sources.tables.is_empty() {
            return only(kit::help(loot_editor::NO_TABLES));
        }
        return find_table(root, list, catalogue, cx);
    };
    let page = list.state(root).page;
    let (key, times, wrong, replaces) =
        (roll.table, roll.times, roll.wrong, roll.replace.is_some());
    let results = roll.results.into_iter().take(times as usize);
    let results: Vec<_> = results.collect();
    let table = catalogue.table(&key);
    let choose = kit::Button::secondary(list.id("change-table"), table_title(table, &key))
        .name("Choose a different roll table")
        .icon_after(icons::DOWN)
        .fit()
        .on_click(list.press(cx, |root, list| {
            list.set_table_search(root, Some(String::new()));
        }));
    let clear = (!results.is_empty() || replaces || wrong.is_some()).then(|| {
        let clear = list.press(cx, |root, list| {
            list.set_roll(root, None);
            list.state(root).turn(0);
        });
        kit::Button::quiet(list.id("clear"), "Clear roll").on_click(clear)
    });
    let top = kit::h_flex().gap(S).child(choose).children(clear);
    let panel = kit::v_flex().gap(XS).child(top);
    let Some(table) = table else {
        return only(panel.child(kit::secondary_text(no_table(&key))));
    };
    let panel = panel.child(kit::secondary_text(table.path.clone()));
    if let Some(why) = table.fault() {
        return only(panel.child(kit::secondary_text(why)));
    }
    let review = list.edit(cx, |root, list, number: &Result<i64, String>| {
        let Some(mut roll) = list.roll(root) else {
            return;
        };
        roll.wrong = number.as_ref().err().cloned();
        roll.times = number.as_ref().map_or(roll.times, |number| *number as u32);
        // A count that is typed passes through smaller ones: the results past it stay for it.
        let missing = (roll.times as usize).saturating_sub(roll.results.len());
        if missing > 0 && !roll.results.is_empty() {
            match rolled(root, &roll.table, missing) {
                Ok(new) => roll.results.extend(new),
                Err(why) => list.state(root).reason = Some(why),
            }
        }
        list.set_roll(root, Some(roll));
    });
    let blocked = wrong.as_ref().map(|_| "Correct the count first.");
    let most = i64::from(MAX_ROLLS);
    let stepper = kit::Stepper::new(list.id("times"), "loot rolls", times.into(), 1..=most)
        .review(wrong.as_deref(), review);
    let roll_again = |at: Option<usize>, cx: &mut Context<SplatRoot>| {
        list.press(cx, move |root, list| draw(root, list, at))
    };
    let take = |later: bool, cx: &mut Context<SplatRoot>| {
        list.press(cx, move |root, list| accept(root, list, later))
    };
    let again = match results.is_empty() {
        true => "Roll now",
        false => "Reroll all",
    };
    let (save, take_now) = match replaces {
        true => ("Update roll", "Replace roll"),
        false => ("Save rolls for play", "Add to loot"),
    };
    let buttons = [
        kit::Button::secondary(list.id("roll"), again)
            .icon(icons::DICE)
            .blocked(blocked)
            .on_click(roll_again(None, cx)),
        kit::Button::quiet(list.id("later"), save)
            .blocked(blocked)
            .on_click(take(true, cx)),
    ];
    let mut panel = panel.child(
        kit::wrapping_row()
            .gap(S)
            .child(kit::secondary_text("Rolls"))
            .child(stepper)
            .child(kit::button::inline_line(buttons)),
    );
    if !results.is_empty() {
        let title = kit::text::group_label("Results", results.len());
        panel = panel.child(kit::rule()).child(title);
        for (at, (value, line)) in results.iter().enumerate() {
            let id = list.id(&format!("reroll:{at}"));
            let again = kit::IconButton::new(id, icons::DICE, format!("Reroll result {}", at + 1))
                .blocked(blocked)
                .on_click(roll_again(Some(at), cx));
            let id = list.id(&format!("preview:{at}"));
            let value = kit::secondary_text(value.to_string()).w(XXL + L);
            let line = linked(id, line, Some(catalogue), false, cx);
            panel = panel.child(kit::h_flex().gap(S).child(value).child(line).child(again));
        }
        let accept = kit::Button::secondary(list.id("accept"), take_now)
            .blocked(blocked)
            .on_click(take(false, cx));
        panel = panel.child(kit::h_flex().child(accept));
    }
    let shown = list.shown(page, table.rows.len());
    panel = panel
        .child(kit::rule())
        .child(kit::text::group_label("Table", table.rows.len()));
    let mut outcomes = kit::v_flex().gap(XS);
    let pager = list.pager("outcomes", shown.start, table.rows.len(), cx);
    for at in shown {
        let row = &table.rows[at];
        let span = match row.min == row.max {
            true => row.min.to_string(),
            false => format!("{}–{}", row.min, row.max),
        };
        let words = table.markup.get(at).unwrap_or(&row.text);
        let id = list.id(&format!("outcome:{at}"));
        let words = linked(id, words, Some(catalogue), false, cx);
        let span = kit::secondary_text(span).w(XXL + L);
        outcomes = outcomes.child(kit::h_flex().gap(S).child(span).child(words));
    }
    (panel, pager, outcomes)
}

fn choose(root: &mut SplatRoot, list: &List, key: &str) {
    let mut roll = list.roll(root).unwrap_or(Roll {
        times: 1,
        ..Roll::default()
    });
    if roll.table != key {
        key.clone_into(&mut roll.table);
        roll.results.clear();
    }
    list.set_roll(root, Some(roll));
    list.set_table_search(root, None);
}

fn find_table(
    root: &mut SplatRoot,
    list: &List,
    catalogue: &Catalogue,
    cx: &mut Context<SplatRoot>,
) -> Panel {
    let state = list.state(root);
    let words = state.find_table.clone().unwrap_or_default();
    let found = state
        .search
        .find(catalogue, Mode::Tables, &words, &Filter::default());
    let found = found.tables.expect("a search of tables");
    let shown = list.shown(state.page, found.len());
    let cancel = list.roll(root).is_some().then(|| {
        let cancel = list.set(cx, |state| state.find_table = None);
        let button = kit::Button::quiet(list.id("cancel-table"), "Cancel").on_click(cancel);
        kit::button::line([button])
    });
    let rows: Vec<_> = shown
        .clone()
        .filter_map(|at| catalogue.sources.tables.get(found.at(at)?))
        .collect();
    let owner = list.id(&format!("table-choice:{}:{words}", shown.start));
    let ids: Vec<_> = rows.iter().map(|table| table.key.clone()).collect();
    let active = active_choice(root, &owner, &ids, true);
    let search = list.id("find-table");
    let none = rows
        .is_empty()
        .then(|| kit::NoMatches::new(search.clone(), "tables", &words));
    let field = kit::TextField::new(search, words)
        .search()
        .name("Find a roll table")
        .placeholder("Find a roll table…")
        .clearable(list.id("clear-table"), "Clear table search")
        .on_change(list.edit(cx, |root, list, words: &str| {
            list.set_table_search(root, Some(words.to_owned()));
        }));
    let (target, keys) = (list.clone(), ids.clone());
    let pick = move |root: &mut SplatRoot, at: Option<usize>| {
        if let Some(at) = at {
            choose(root, &target, &keys[at]);
        }
    };
    let field = picker_keys(field, owner, ids, true, pick, cx);
    let panel = kit::v_flex().gap(XS).children(cancel).child(field);
    let panel = panel.children(none);
    let mut choices = kit::v_flex().gap(XS);
    for (at, table) in rows.into_iter().enumerate() {
        let key = table.key.clone();
        let label = format!("{key} · {} · {}", table.dice, table.path);
        let button = kit::Button::quiet(list.id(&format!("choice:{key}")), label)
            .name(format!("Choose {key}"))
            .density(Density::Read)
            .fit()
            .selected(active == Some(at))
            .on_click(list.press(cx, move |root, list| choose(root, list, &key)));
        let mark = choice_mark(root, active == Some(at));
        choices = choices.child(kit::button::line([button]).children(mark));
    }
    let pager = list.pager("tables", shown.start, found.len(), cx);
    (panel, pager, choices)
}

// A reward as text, or as a link to its item.

pub(in crate::gui::pages) fn reward(id: ElementId, line: &str, cx: &mut Context<SplatRoot>) -> Div {
    given(id, line, false, cx)
}

/// A reward with its count, for a list of what a fight gave.
pub(super) fn counted(id: ElementId, line: &str, cx: &mut Context<SplatRoot>) -> Div {
    given(id, line, true, cx)
}

fn given(id: ElementId, line: &str, counted: bool, cx: &mut Context<SplatRoot>) -> Div {
    let host = cx.try_global::<kit::markdown::Host>();
    let catalogue: Option<Arc<Catalogue>> = host.and_then(|host| loot_editor::catalogue(&host.0));
    linked(id, line, catalogue.as_deref(), counted, cx)
}

fn linked(
    id: ElementId,
    line: &str,
    catalogue: Option<&Catalogue>,
    counted: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let item = catalogue.and_then(|catalogue| catalogue.item(line));
    let target = loot_editor::single_target(item.map_or(line, |item| &item.link));
    let label = target
        .and_then(|_| loot_editor::shown(line))
        .unwrap_or(line);
    let count = counted
        .then(|| Reward::parse(line).ledger_label())
        .flatten();
    let label = count.unwrap_or_else(|| label.to_owned());
    let row = kit::h_flex().gap(S).flex_1().min_w_0();
    let index = kit::markdown::link_index_of(cx);
    let to = target
        .zip(index)
        .map(|(target, index)| index.note_link(target, None));
    let Some(to @ Destination::Object { .. }) = to else {
        return row.child(kit::body_text(label));
    };
    let link = kit::Link::object(id, label.clone(), Some(to.clone()))
        .name(format!("Open {label} in Lookup"))
        .wrap()
        .on_click(app_act(cx, move |app| app.lookup.open_destination(&to)));
    let own = splat_content_ui::library::BUILTIN_NAME;
    let source = item.filter(|item| item.source != own);
    let source = source.map(|item| kit::secondary_text(item.source.clone()).truncate());
    row.child(div().min_w_0().child(link)).children(source)
}
