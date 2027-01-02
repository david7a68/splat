//! The finder: creatures, saved groups and the party, and the drop of a creature on the rows.

use super::*;
use crate::design::memo::{Revision, kept};
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::screen::placement;
use crate::gui::theme::{Density, LIST_MEASURE, READER_MEASURE, TypeExt, TypeFace as _};
use crate::state_context::Slot;
use gpui::{StatefulInteractiveElement as _, px};
use splat_content::content::creature_filter::{Facet, Filter, Filtered};
use splat_content_ui::roster::RunGroup;
use splat_encounters_ui::encounters::{
    EditorFocus, Found, FoundGroups, HP_NOT_SET, ResultRow, ResultSort,
};
use std::sync::Arc;

pub(super) const FILTER: Slot<Filter> = Slot::new("creature_search_filter");
const PAGE: usize = 8;
const SEARCH: &str = "encounter-search";

#[derive(Clone, Copy, Default, PartialEq)]
enum Source {
    #[default]
    Creatures,
    Groups,
    Party,
}

#[derive(Clone)]
enum Reading {
    Result(SharedString),
    Row(String),
}

type GroupKey = (Option<Revision>, String);

#[derive(Default)]
pub(super) struct State {
    source: Source,
    /// The search of the groups or the party. The model keeps that of the creatures.
    words: String,
    pub(super) keys: kit::KeyList,
    /// The search or its list has the keyboard, so Enter adds the marked creature.
    listens: bool,
    /// Only a deliberate press replaces results in a narrow column.
    reading: Option<(Reading, gpui::FocusHandle)>,
    groups: Option<(GroupKey, Rc<FoundGroups>)>,
    group_rows: Option<gpui::ListState>,
}

impl State {
    pub(super) fn creatures(&self) -> bool {
        self.source == Source::Creatures
    }

    fn restart(&mut self) {
        self.keys.reset();
        self.reading = None;
    }
}

pub(super) fn reset(root: &mut SplatRoot) {
    select(root, Source::Creatures);
}

fn select(root: &mut SplatRoot, source: Source) {
    root.pages.encounters.finder = State {
        source,
        ..State::default()
    };
}

pub(super) fn render(
    root: &mut SplatRoot,
    roster: Roster,
    narrow: bool,
    beside: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let open = &mut root.app.encounters.open;
    let focus = open.take_focus(EditorFocus::Search);
    open.past_name |= focus;
    let state = &mut root.pages.encounters.finder;
    let widened = beside && matches!(state.reading, Some((Reading::Result(_), _)));
    let focus = focus
        || widened
            && state
                .reading
                .as_ref()
                .is_some_and(|(_, back)| back.is_focused(window) || reader_has_focus(window));
    if focus || widened {
        state.reading = None;
    }
    if !beside && state.reading.is_some() {
        return reader(root, roster, window, cx);
    }
    let group = roster == Roster::Group;
    let title = if group {
        "Add creatures"
    } else {
        "Add participants"
    };
    let new = (!group).then(|| {
        kit::Button::quiet("encounter-new-creature", "New creature…")
            .name("New creature")
            .icon(icons::ADD)
            .density(Density::Read)
            .hint("Make up a creature for this campaign, then add it")
            .on_click(page_act(cx, |page| page.new_creature()))
    });
    let title = kit::h_flex()
        .justify_between()
        .child(div().children((!narrow).then(|| section_title(title))))
        .children(new);
    let mut pane = kit::v_flex().size_full().gap(XS).child(title);
    let source = root.pages.encounters.finder.source;
    if group || source == Source::Creatures {
        if !group {
            pane = tabs(pane, source, cx);
        }
        let ctx = root.ctx.clone();
        let filter = ctx.get(FILTER).unwrap_or_default();
        let found = root.app.encounters.results(roster, &filter);
        let keys = result_keys(roster, found.rows.len());
        if keys.active(root).is_none() && !found.rows.is_empty() && !found.close_names {
            keys.suggest(root, Some(0), true);
        }
        let (offers, offered) = offers(root, group, &found, cx);
        let head = search(root, roster, (&found, &filter), focus, window, cx);
        let rows = results(root, roster, (found, filter), offered, cx);
        return pane
            .children(destination(root, cx))
            .child(head)
            .child(offers)
            .child(kit::rule())
            .child(div().flex_1().min_h_0().child(rows))
            .into_any_element();
    }
    let body = match source {
        Source::Party => party(root, focus, cx),
        _ => groups(root, focus, cx),
    };
    let body = div().flex_1().min_h_0().child(body);
    tabs(pane, source, cx).child(body).into_any_element()
}

fn tabs(pane: Div, source: Source, cx: &mut Context<SplatRoot>) -> Div {
    let all = [
        (Source::Creatures, "creatures", "Creatures"),
        (Source::Groups, "groups", "Groups"),
        (Source::Party, "party", "Party"),
    ];
    let at = all.iter().position(|(which, ..)| *which == source);
    let names = all.map(|(_, id, name)| (id, name));
    let tabs = kit::Segmented::keyed("participant", names, at.unwrap_or(0));
    let tabs = tabs.on_select(kit::on_edit(cx, move |root: &mut SplatRoot, at: &usize| {
        select(root, all[*at].0);
        root.app.encounters.ask_focus_search();
    }));
    kit::tabs::scope(pane, "participant").child(div().flex().child(tabs))
}

/// The menu that sends new rows to the roster or to a group of the encounter.
fn destination(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<Div> {
    let groups = root.app.encounters.add_destinations();
    if groups.is_empty() {
        return None;
    }
    let chosen = groups.iter().find(|(.., on)| *on);
    let name = chosen.map_or("the roster", |(_, name, _)| name);
    let button = kit::Button::secondary("add-destination-button", format!("Adding to {name}"))
        .density(Density::Read)
        .fit()
        .icon_after(icons::DOWN)
        .name("Choose where to add creatures");
    let choose = |cx: &mut Context<SplatRoot>, to: Option<Uuid>| {
        press(cx, move |root| {
            root.app.encounters.choose_destination(to);
        })
    };
    let first = kit::MenuItem::new("Starting roster")
        .checked(chosen.is_none())
        .on_click(choose(cx, None));
    let mut menu = kit::MenuButton::new("add-destination", button).item(first);
    for (id, name, on) in &groups {
        let item = kit::MenuItem::keyed(id.to_string(), name.clone());
        menu = menu.item(item.checked(*on).on_click(choose(cx, Some(*id))));
    }
    Some(kit::h_flex().child(menu))
}

fn search(
    root: &mut SplatRoot,
    roster: Roster,
    (found, filter): (&Arc<Found>, &Filter),
    focus: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let (words, sort) = (root.app.encounters.search.clone(), root.app.encounters.sort);
    let name = match roster {
        Roster::Group => "Find a creature",
        Roster::Encounter => "Find a creature or party member",
    };
    let by_name = if words.trim().is_empty() {
        "Name"
    } else {
        "Best match"
    };
    let hint = "Find a creature by name or detail…";
    let typed = |root: &mut SplatRoot, words: &str| {
        words.clone_into(&mut root.app.encounters.search);
        root.pages.encounters.finder.restart();
    };
    let mut field = kit::TextField::search_for(SEARCH, words, name, hint, cx, typed)
        .focus_selected(focus)
        .clearable("encounter-search-clear", "Clear creature search");
    // Each frame asks, or the field gets another state and loses its edits.
    let edit = field.search_edit(window, cx);
    let typing = focus || edit.focused(window, cx);
    let open = &mut root.app.encounters.open;
    // A new encounter shows while the search of the last one still has the keyboard.
    open.past_name |= typing && open.focus.is_none();
    let state = &mut root.pages.encounters.finder;
    state.listens = typing || state.keys.focused(window);
    let field = result_keys(roster, found.rows.len()).field(field, cx);
    let sorts = [ResultSort::Name, ResultSort::Cr, ResultSort::Recent];
    let at = sorts.iter().position(|other| *other == sort).unwrap_or(0);
    let sort = kit::Segmented::new("encounter-result-sort", [by_name, "CR", "Recent"], at)
        .small()
        .on_select(kit::on_edit(cx, move |root: &mut SplatRoot, at: &usize| {
            root.app.encounters.sort = sorts[*at];
            root.pages.encounters.finder.restart();
        }));
    let choices = || root.app.encounters.filter_choices(roster);
    let filter = kit::FilterBar::with_shortcuts(
        "creature-filter",
        filter,
        choices,
        &[Facet::Challenge, Facet::Type],
        window,
        cx,
    );
    let fits = root.app.encounters.rating_that_fits();
    let filter = filter
        .facts(Filtered::Creature.facets())
        .keeps_room(true)
        .fits(fits)
        .counts_help("Catalogue counts ignore search and filters.");
    let filter = filter.on_change(kit::on_edit(cx, |root: &mut SplatRoot, filter: &Filter| {
        root.ctx.set(FILTER, filter.clone());
        root.pages.encounters.finder.restart();
    }));
    let filter = div().flex_1().min_w_0().child(filter);
    let row = kit::flex_row()
        .items_start()
        .gap(S)
        .child(filter)
        .child(sort);
    kit::v_flex().flex_none().gap(XS).child(field).child(row)
}

/// What else can give the DM the creature: close names, a file to repair, another package.
fn offers(
    root: &mut SplatRoot,
    group: bool,
    found: &Found,
    cx: &mut Context<SplatRoot>,
) -> (Div, bool) {
    let ctx = root.ctx.clone();
    let repairs = root.app.encounters.duplicate_repairs(&ctx);
    let unused = match group {
        true => Vec::new(),
        false => root.app.encounters.unused_creatures(&ctx),
    };
    let offered = !repairs.is_empty() || !unused.is_empty();
    let mut block = kit::v_flex().flex_none().gap(XS);
    for (at, repair) in repairs.iter().enumerate() {
        let mut files = kit::v_flex().gap(XS);
        for (n, (copy, label, help)) in repair.files.iter().enumerate() {
            let copy = copy.clone();
            let id = name_id(format!("separate-copy:{at}:{n}"));
            let path = copy.path().to_owned();
            let button = kit::Button::secondary(id, "Separate")
                .name(label.clone())
                .density(Density::Read)
                .on_click(page_act(cx, move |page| page.separate_copy(&copy)));
            files = files.child(kit::button::file_choice(button, path, help.clone()));
        }
        let message = kit::Message::new(kit::Tone::Warning, repair.warning.clone());
        block = block.child(message.small().detail(files));
    }
    if found.close_names {
        block = block.child(kit::secondary_text(crate::matching::CLOSE_NAMES));
    }
    for (at, creature) in unused.into_iter().enumerate() {
        let (package, entry, name) = (creature.package, creature.entry, creature.name);
        let id = name_id(format!("choose-creature:{at}"));
        let button = kit::Button::quiet(id, "Choose for this campaign")
            .of_line(creature.words.clone())
            .density(Density::Read)
            .name(format!("Choose for this campaign: {name}"))
            .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                let app = &mut root.app;
                app.encounters
                    .choose_entry(&app.campaigns, package, &entry, &name);
            }));
        let words = kit::secondary_text(creature.words).min_w_0();
        let line = kit::wrapping_row().items_baseline().gap(S);
        block = block.child(line.child(words).child(button));
    }
    if !repairs.is_empty() {
        let choices = kit::scroll_column(name_id("copy-choices"), block)
            .fit()
            .on_page();
        block = kit::v_flex()
            .min_h_0()
            .max_h(gpui::relative(0.5))
            .child(choices);
    }
    (block, offered)
}

fn result_keys(roster: Roster, count: usize) -> kit::Keys<SplatRoot> {
    kit::Keys::new(
        count,
        PAGE,
        |root: &mut SplatRoot| &mut root.pages.encounters.finder.keys,
        move |root: &mut SplatRoot| index(root, roster),
        move |root: &mut SplatRoot, at, window, cx| {
            use kit::RowIds as _;
            let found = found(root, roster);
            let row = found.rows.get(at);
            if let Some(row) = row.filter(|row| !row.in_roster && row.unavailable.is_none()) {
                let (count, key) = (found.adds(&row), result_id(&row));
                let page = &mut root.app.encounters;
                page.add_creatures(roster, row.id, count, false);
                // `Recent` moves the row up, and the list follows the keyboard.
                if window.last_input_was_keyboard()
                    && let Some(at) = index(root, roster).row_of(&key)
                {
                    result_keys(roster, self::found(root, roster).rows.len()).set_active(root, at);
                }
                cx.notify();
            }
            true
        },
    )
    .commands(move |root: &mut SplatRoot, id| commands(root, roster, id))
    .opens_as_it_moves(count, |root, _, _, _| {
        root.pages.encounters.finder.reading = None
    })
    .no_menus()
}

fn found(root: &mut SplatRoot, roster: Roster) -> Arc<Found> {
    let filter = root.ctx.get(FILTER).unwrap_or_default();
    root.app.encounters.results(roster, &filter)
}

fn result_id(row: &ResultRow) -> SharedString {
    format!("{}:{}", row.id, row.party).into()
}

struct CreatureIds(Arc<Found>);

impl kit::RowIds<SplatRoot> for CreatureIds {
    fn id(&self, row: usize) -> Option<SharedString> {
        kit::key_list::visit(1);
        Some(result_id(&self.0.rows.get(row)?))
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        kit::key_list::visit(1);
        let (id, party) = id.split_once(':')?;
        self.0.rows.row_of(id.parse().ok()?, party.parse().ok()?)
    }
}

fn index(root: &mut SplatRoot, roster: Roster) -> Rc<CreatureIds> {
    Rc::new(CreatureIds(found(root, roster)))
}

fn commands(root: &mut SplatRoot, roster: Roster, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    use kit::RowIds as _;
    let at = index(root, roster).row_of(id);
    let found = found(root, roster);
    let Some(row) = at.and_then(|at| found.rows.get(at)) else {
        return Vec::new();
    };
    let (id, count) = (row.id, found.adds(&row));
    let add = move |separate: bool| {
        move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
            let page = &mut root.app.encounters;
            page.add_creatures(roster, id, count, separate);
            cx.notify();
        }
    };
    let mut commands = Vec::new();
    if !row.in_roster {
        let label = match count {
            1 => "Add".to_owned(),
            n => format!("Add {n}"),
        };
        commands.push(
            kit::RowCommand::menu(label.clone(), add(false)).blocked(row.unavailable.clone()),
        );
        if row.can_repeat() {
            commands.push(kit::RowCommand::menu(
                format!("{label} as a separate row"),
                add(true),
            ));
        }
    }
    let beside = kit::RowAction::Beside;
    commands.push(kit::RowCommand::keyed(
        beside,
        "Open in Lookup",
        move |root: &mut SplatRoot, _, cx| {
            root.app.peek_creature(id);
            cx.notify();
        },
    ));
    commands.extend(placement::pin_command(root, id));
    if row.unavailable.is_some() {
        commands.push(kit::RowCommand::menu(
            "Open in World",
            move |root: &mut SplatRoot, _, cx| {
                root.app.show_in_world(id);
                cx.notify();
            },
        ));
    }
    commands
}

fn results(
    root: &mut SplatRoot,
    roster: Roster,
    (found, filter): (Arc<Found>, Filter),
    offered: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if found.rows.is_empty() {
        if offered {
            return div().into_any_element();
        }
        let link = row::packages_link("encounter-packages".into(), cx);
        let words = &root.app.encounters.search;
        if words.trim().is_empty() {
            let title = crate::design::no_matches!(heading "creatures");
            let advice = ("Remove a filter or choose", link, ".");
            return kit::empty::with_link(icons::SEARCH, title, advice, None::<AnyElement>)
                .into_any_element();
        }
        let none = kit::NoMatches::new(SEARCH, "creatures", words).link(Some(link));
        let filtered = format!("No creatures match “{}” and the filters.", words.trim());
        return match filter.is_empty() {
            true => none.into_any_element(),
            false => none.line(filtered).into_any_element(),
        };
    }
    let rows = Arc::clone(&found);
    let draw = kit::virtual_list::visible_rows(cx, move |root, at, window, cx| {
        let row = rows.rows.get(at)?;
        let active = root.pages.encounters.finder.keys.active(rows.rows.len()) == Some(at);
        Some(result(
            root,
            roster,
            &row,
            (active, rows.unavailable, rows.adds(&row)),
            window,
            cx,
        ))
    });
    result_keys(roster, found.rows.len()).fill("encounter-results", "Results", root, draw, cx)
}

fn result(
    root: &SplatRoot,
    roster: Roster,
    row: &ResultRow,
    (active, tall, adds): (bool, bool, u64),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::list::Item {
    let c = colors();
    let listens = root.pages.encounters.finder.listens;
    let id = row.id;
    let detail = match &row.unavailable {
        Some(why) => kit::flex_row()
            .items_start()
            .gap(XS)
            .max_h(Type::Small.line_px() * 2.0)
            .overflow_hidden()
            .child(kit::icon(icons::WARN, Type::Small, c.result.warning))
            .child(
                kit::text(Type::Small, c.result.warning, why.clone())
                    .flex_1()
                    .min_w_0(),
            ),
        None => stats(row),
    };
    let key = result_id(row);
    let read = key.clone();
    let locate = move |root: &mut SplatRoot| {
        use kit::RowIds as _;
        let at = index(root, roster).row_of(&key)?;
        Some((result_keys(roster, found(root, roster).rows.len()), at))
    };
    let inspect = locate.clone();
    let name = row.choice_name();
    let link = inspect_link(
        name_id(format!("result-read:{id}")),
        row.name.clone(),
        id,
        window,
        cx,
        move |root| {
            let (keys, at) = inspect(root)?;
            keys.set_active(root, at);
            Some(Reading::Result(read.clone()))
        },
    )
    .name(name.clone());
    let source = match &row.file {
        Some(file) => Some(kit::text::file_hint(c.muted, file, "", None).min_w_0()),
        None => row.source.clone().map(|source| {
            let words = kit::secondary_text(source.clone());
            kit::target(words.min_w_0().truncate(), source)
        }),
    };
    let facts = kit::focus::cut_past_ring(kit::flex_row())
        .flex_1()
        .min_w_0()
        .items_baseline()
        // The name of the creature keeps its room.
        .child(div().flex().flex_shrink_0().max_w_full().child(link.cut()))
        .children(source);
    let page = &root.app.encounters;
    let (count, place) = page.copies(roster, row);
    let detail = kit::h_flex()
        .gap(S)
        .justify_between()
        .child(detail)
        .children(
            (count > 0 && !row.in_roster)
                .then(|| kit::secondary_text(format!("{count} in {place}")).flex_none()),
        );
    let mut more = kit::h_flex()
        .gap(S)
        .justify_between()
        .child(kit::secondary_text(row.kind()).truncate());
    let after = projection(page, roster, row, adds);
    if active && let Some(after) = &after {
        more = more.child(kit::secondary_text(format!("After add · {after}")).flex_none());
    }
    let named = counted_name(row, adds);
    let action = if row.in_roster {
        kit::h_flex().child(in_roster(place))
    } else {
        let hint = after
            .filter(|_| !active)
            .map(|after| format!("After adding {named} · {after}"));
        let button = name_id(format!("add:{id}"));
        let focus = kit::focus::own_handle(&button, window, cx);
        let add = kit::Button::row_add(button)
            .name(format!("Add {named}"))
            .key_slot("Enter", active && listens && row.unavailable.is_none())
            .focus_handle(&focus)
            .blocked(row.unavailable.clone())
            .on_click(cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
                if let Some((keys, at)) = locate(root) {
                    keys.act(root, at, window, cx);
                }
            }));
        let mut add = div().id(name_id(format!("xp:{id}"))).relative().child(add);
        if let Some(hint) = hint.map(SharedString::from) {
            if focus.is_focused(window) && window.last_input_was_keyboard() {
                add = add.child(kit::tooltip::anchored("fight-preview", hint.clone()));
            }
            add = add.with_tooltip(hint);
        }
        let world = row.unavailable.is_some().then(|| {
            kit::Button::quiet(name_id(format!("open-in-world:{id}")), "Open in World")
                .density(Density::Read)
                .on_click(app_act(cx, move |app| app.show_in_world(id)))
        });
        let many = (adds > 1).then(|| kit::secondary_text(format!("{adds} ×")));
        kit::h_flex()
            .gap(S)
            .children(many)
            .child(add)
            .children(world)
    };
    let lines = if tall { 3.0 } else { 2.0 };
    let line = kit::h_flex().gap(S).child(facts).child(action.flex_none());
    let row = kit::v_flex()
        .id(name_id(format!("result:{id}")))
        .justify_center()
        .h(Density::Read.control() + Type::Small.line_px() * lines + S)
        .child(line)
        .child(detail)
        .child(more);
    let row = if active {
        kit::target(kit::selected_look(row), "Marked creature")
    } else {
        row
    };
    kit::list::Item::custom(name, row.aria_selected(active))
}

fn counted_name(row: &ResultRow, adds: u64) -> String {
    match adds {
        1 => row.choice_name(),
        adds => format!("{adds} {}", row.choice_name()),
    }
}

fn projection(page: &Encounters, roster: Roster, row: &ResultRow, adds: u64) -> Option<String> {
    if roster != Roster::Encounter || row.party || row.in_roster || row.unavailable.is_some() {
        return None;
    }
    page.fight_after(row.id, adds)
}

fn in_roster(place: &str) -> AnyElement {
    let status = kit::Status::new(icons::OK, format!("In {place}"), colors().muted);
    kit::status(&status).into_any_element()
}

/// CR, XP, HP and AC in columns, then what an NPC is.
pub(super) fn stats(row: &ResultRow) -> Div {
    let warning = || {
        let status = kit::Status::new(icons::WARN, HP_NOT_SET, colors().result.warning);
        kit::status(&status)
    };
    let mut parts: Vec<&str> = row.detail.split(" · ").collect();
    let npc = (row.detail.starts_with("NPC · as ") && parts.len() >= 2)
        .then(|| parts.drain(..2).collect::<Vec<_>>().join(" · "));
    let mut line = kit::flex_row()
        .items_baseline()
        .ty(Type::Small)
        .text_color(colors().muted)
        .whitespace_nowrap()
        .min_w_0()
        .overflow_hidden();
    for (prefix, least) in [("CR ", 49.0), ("XP ", 64.0), ("HP ", 49.0), ("AC ", 41.0)] {
        // The warning has its icon before the words.
        let is = |part: &str, prefix: &str| {
            part.starts_with(prefix) || (prefix == "HP " && part.ends_with(HP_NOT_SET))
        };
        let known = |part: &&str| ["XP ", "HP ", "AC "].iter().any(|other| is(part, other));
        let mut found = parts.iter().copied().find(|part| is(part, prefix));
        if prefix == "CR " {
            found = found.or_else(|| parts.iter().copied().find(|part| !known(part)));
        }
        let cell = div().min_w(px(least)).flex_none();
        line = line.child(match found {
            Some(part) if part.ends_with(HP_NOT_SET) => cell.pr(S).child(warning()),
            Some(part) => {
                let words = div().pr(S).child(part.to_owned());
                #[cfg(test)]
                let words = kit::shown_text(words, part);
                cell.child(words)
            }
            None => cell,
        });
    }
    line.children(npc.map(|npc| kit::target(div().ml(XS).child(npc.clone()), npc)))
}

fn inspect_link(
    id: ElementId,
    name: String,
    creature: Uuid,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
    choose: impl Fn(&mut SplatRoot) -> Option<Reading> + 'static,
) -> kit::Link {
    let back = kit::focus::own_handle(&(id.clone(), "back").into(), window, cx);
    let to = kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(creature));
    kit::Link::object(id, name, to).on_click(cx.listener(
        move |root, _: &gpui::ClickEvent, window, cx| {
            let Some(reading) = choose(root) else { return };
            window.focus(&back, cx);
            root.pages.encounters.finder.reading = Some((reading, back.clone()));
            root.pages
                .encounters
                .loot
                .values_mut()
                .for_each(loot::State::close);
            root.app.encounters.pane = NarrowPane::Add;
            cx.notify();
        },
    ))
}

pub(super) fn row_link(
    id: ElementId,
    name: String,
    creature: Uuid,
    key: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::Link {
    let key = key.to_owned();
    inspect_link(id, name, creature, window, cx, move |_| {
        Some(Reading::Row(key.clone()))
    })
}

const READER: &str = "CreatureReader";

fn reader_has_focus(window: &Window) -> bool {
    kit::field::in_context(READER, window)
}

fn back_to_results(root: &mut SplatRoot) {
    root.pages.encounters.finder.reading = None;
    root.app.encounters.ask_focus_search();
}

/// The mark is resolved only when drawing. A run of arrow keys builds one reader.
pub(super) fn reader(
    root: &mut SplatRoot,
    roster: Roster,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use kit::RowIds as _;
    let reading = root
        .pages
        .encounters
        .finder
        .reading
        .as_ref()
        .map(|(which, _)| which.clone());
    let (stat, row, adds) = match reading {
        Some(Reading::Row(key)) => (root.app.encounters.row_stat(&key), None, 1),
        reading => {
            let found = found(root, roster);
            let at = match reading {
                Some(Reading::Result(key)) => index(root, roster).row_of(&key),
                _ => result_keys(roster, found.rows.len()).active(root),
            };
            let row = at.and_then(|at| found.rows.get(at));
            let adds = row.as_ref().map_or(1, |row| found.adds(row));
            let stat = row
                .as_ref()
                .map(|row| (row.stat_id(), row.file.as_deref().map(str::to_owned)));
            (stat, row, adds)
        }
    };
    let row = row.as_ref();
    let reading = root.pages.encounters.finder.reading.as_ref();
    let mut head = kit::h_flex().justify_between().gap(S);
    if let Some((_, focus)) = reading {
        head = head.child(
            kit::Button::quiet("finder-back", "Results")
                .icon(icons::HISTORY_BACK)
                .focus_handle(focus)
                .on_click(press(cx, back_to_results)),
        );
        if let Some(row) = row.filter(|row| !row.in_roster) {
            let id = row.id;
            let add = kit::Button::row_add("finder-add")
                .name(format!("Add {} from stat block", counted_name(row, adds)))
                .blocked(row.unavailable.clone())
                .on_click(page_act(cx, move |page| {
                    page.add_creatures(roster, id, adds, false)
                }));
            let many = (adds > 1).then(|| kit::secondary_text(format!("{adds} ×")));
            head = head.child(kit::h_flex().gap(XS).children(many).child(add));
        }
    }
    let body = if let Some(index) = kit::markdown::link_index_of(cx)
        && let Some(at) = stat.as_ref().and_then(|(id, _)| index.position(*id))
    {
        use crate::gui::pages::reader::entry;
        let item = &index.items[at];
        let id = item.entry.id;
        let name = row.map_or(&item.entry.name, |row| &row.name);
        let title = kit::v_flex().flex_1().min_w_0();
        let file = stat.and_then(|(_, file)| file);
        let subtitle = entry::lookup_subtitle(item, None, file.as_deref());
        let title = title.child(entry::name_line(name, file));
        let title = kit::flex_row()
            .items_start()
            .max_w(READER_MEASURE)
            .child(title.child(subtitle))
            .children(entry::art_beside(&item.entry, cx));
        let title = kit::target(div().child(title), format!("Stat block for {name}"));
        let file = crate::lookup::NoteFile::of(&item.entry);
        let key = |part| (part, id.as_u128() as u64);
        let scroll =
            window.use_keyed_state(key("finder-scroll"), cx, |_, _| gpui::ScrollHandle::new());
        let follow = kit::on_edit(
            cx,
            |root: &mut SplatRoot, to: &crate::lookup::card::Destination| {
                root.app.lookup.open_destination(to);
                root.ctx.request_repaint();
            },
        );
        let view = entry::EntryView::of_item(key("finder-entry"), index, at, None)
            .on_note(follow)
            .jump_in(scroll.read(cx));
        let body = kit::v_flex()
            .relative()
            .child(kit::markdown::select::entry(key("finder-body"), Some(file)))
            .child(title)
            .child(view)
            .child(kit::markdown::select::end());
        kit::Pane::new(key("finder-reader"))
            .scroll_ruled(scroll.read(cx))
            .child(body)
            .into_any_element()
    } else {
        let words = match (stat, reading) {
            (None, None) => "Choose a creature to see its stat block.",
            (None, Some(_)) => "This creature is no longer in the list.",
            _ => "This stat block is not available.",
        };
        kit::secondary_text(words).into_any_element()
    };
    let pane = if let Some((_, back)) = reading {
        kit::pane_step::home(back.clone(), window, cx);
        let context = gpui::KeyContext::parse(READER).unwrap();
        let mut pane = kit::pane_step::form(context, kit::on_act(cx, back_to_results)).child(head);
        if let Some(after) = row.and_then(|row| projection(&root.app.encounters, roster, row, adds))
        {
            pane = pane.child(kit::secondary_text(format!("After add · {after}")).pb(XS));
        }
        pane
    } else {
        kit::v_flex()
    };
    pane.size_full()
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

pub(super) fn creature_link(
    id: ElementId,
    name: String,
    creature: Uuid,
    cx: &mut Context<SplatRoot>,
) -> kit::Link {
    let to = kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(creature));
    let peek = app_act(cx, move |app| app.peek_creature(creature));
    kit::Link::object(id, name, to).on_click(peek)
}

/// The name of a search is its id too.
const FIND_MEMBER: &str = "Find a party member";
const FIND_GROUP: &str = "Find a group";

fn other_search(
    root: &SplatRoot,
    name: &'static str,
    keys: &kit::Keys<SplatRoot>,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let words = root.pages.encounters.finder.words.clone();
    let typed = |root: &mut SplatRoot, words: &str| {
        let state = &mut root.pages.encounters.finder;
        words.clone_into(&mut state.words);
        state.keys.reset();
        state.group_rows = None;
    };
    let field = kit::TextField::search_for(name, words, name, format!("{name}…"), cx, typed);
    keys.field(field.focus_selected(focus), cx)
}

fn other_keys(
    count: usize,
    index: Rc<impl kit::RowIds<SplatRoot> + 'static>,
    add: impl Fn(&mut SplatRoot, usize) + 'static,
) -> kit::Keys<SplatRoot> {
    kit::Keys::new(
        count,
        PAGE,
        |root: &mut SplatRoot| &mut root.pages.encounters.finder.keys,
        move |_| Rc::clone(&index),
        move |root: &mut SplatRoot, at, _, cx| {
            add(root, at);
            cx.notify();
            true
        },
    )
}

fn party(root: &mut SplatRoot, focus: bool, cx: &mut Context<SplatRoot>) -> Div {
    let words = root.pages.encounters.finder.words.clone();
    let rows = Arc::new(root.app.encounters.party_choices(&words));
    let picked = Arc::clone(&rows);
    let ids = rows.iter().map(|row| Some(row.id.to_string().into()));
    let index = Rc::new(kit::RowIndex::new(ids));
    let keys = other_keys(rows.len(), index, move |root, at| {
        if let Some(row) = picked.get(at).filter(|row| row.unavailable.is_none()) {
            root.app.encounters.set_party_member(row.id, true);
        }
    });
    let all = match root.app.encounters.add_party_blocked() {
        None => {
            let status = kit::Status::new(icons::OK, "Party in roster", colors().muted);
            kit::v_flex().child(kit::status(&status))
        }
        Some(blocked) => {
            let add = kit::Button::secondary("encounter-add-party", "Add party")
                .icon(icons::PARTY)
                .blocked(blocked)
                .on_click(page_act(cx, |page| page.add_party()));
            let add = div().flex().child(add);
            kit::v_flex()
                .gap(S)
                .child(add)
                .children(blocked.map(kit::help))
        }
    };
    let panel = kit::v_flex()
        .size_full()
        .gap(S)
        .child(other_search(root, FIND_MEMBER, &keys, focus, cx))
        .child(kit::help(splat_encounters_ui::encounters::PARTY_SOURCE))
        .child(all);
    if rows.is_empty() {
        // Add party already says how to make the first character.
        return if words.trim().is_empty() {
            panel
        } else {
            panel.child(kit::NoMatches::new(FIND_MEMBER, "party members", &words))
        };
    }
    let draw = kit::virtual_list::visible_rows(cx, move |_, at, _, cx| {
        let row = rows.get(at)?;
        let (id, name) = (row.id, row.choice_name());
        let set = |cx: &mut Context<SplatRoot>, here: bool| {
            press(cx, move |root| {
                root.app.encounters.set_party_member(id, here);
            })
        };
        let action = if row.in_roster {
            let words = format!("Remove {name} from roster");
            let remove = kit::IconButton::new(("participant-remove", at), icons::REMOVE, words);
            let remove = remove.on_click(set(cx, false));
            kit::h_flex()
                .gap(XS)
                .child(in_roster("roster"))
                .child(remove)
        } else {
            let add = kit::Button::row_add(("participant-add", at))
                .name(format!("Add {name}"))
                .hint(row.detail.clone())
                .blocked(row.unavailable.clone())
                .on_click(set(cx, true));
            kit::h_flex().child(add)
        };
        let detail = row.unavailable.as_ref().unwrap_or(&row.detail);
        let words = kit::list::two_lines(
            kit::body_text(name.clone()).truncate(),
            kit::secondary_text(detail.clone()).truncate(),
        );
        let line = kit::list::with_actions(words, action)
            .id("party-choice")
            .py(XS);
        Some(kit::list::Item::custom(name, line))
    });
    let list = keys.fill(
        "participant-results",
        "Matching party members",
        root,
        draw,
        cx,
    );
    panel.child(div().flex_1().min_h_0().child(list))
}

impl kit::RowIds<SplatRoot> for FoundGroups {
    fn id(&self, row: usize) -> Option<SharedString> {
        Some(self.get(row)?.id.to_string().into())
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        self.position(id.parse().ok()?)
    }
}

fn groups(root: &mut SplatRoot, focus: bool, cx: &mut Context<SplatRoot>) -> Div {
    let words = root.pages.encounters.finder.words.clone();
    let key = (root.app.encounters.plan_revision(), words.clone());
    let app = &root.app.encounters;
    let find = |(_, words): &GroupKey| Rc::new(app.find_groups(words));
    let found = kept(&mut root.pages.encounters.finder.groups, key, find).clone();
    let picked = Rc::clone(&found);
    let count = found.len();
    let keys = other_keys(count, Rc::clone(&found), move |root, at| {
        if let Some(group) = picked.get(at) {
            root.app.encounters.add_saved_group(group);
        }
    });
    let help = "Only the starting roster counts toward XP.";
    let panel = kit::v_flex()
        .size_full()
        .gap(S)
        .child(other_search(root, FIND_GROUP, &keys, focus, cx))
        .child(kit::help(help));
    if found.is_empty() {
        let none = "No shared groups yet. Make one in Encounters → Groups.";
        return if words.trim().is_empty() {
            panel.child(kit::secondary_text(none))
        } else {
            panel.child(kit::NoMatches::new(FIND_GROUP, "groups", &words))
        };
    }
    let state = root
        .pages
        .encounters
        .finder
        .group_rows
        .get_or_insert_with(|| gpui::ListState::new(count, gpui::ListAlignment::Top, px(240.0)));
    if state.item_count() != count {
        state.reset(count);
    }
    let state = state.clone();
    let entity = cx.entity();
    let draw = move |at: usize, _: &mut Window, app: &mut gpui::App| {
        let group = found.get(at).expect("a row of these matches");
        let row = |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| saved(root, at, group, cx);
        entity.update(app, row)
    };
    let list = keys.measured(
        "participant-results",
        "Matching groups",
        root,
        &state,
        draw,
        cx,
    );
    panel.child(div().flex_1().min_h_0().child(list))
}

fn saved(
    root: &SplatRoot,
    at: usize,
    group: &Arc<RunGroup>,
    cx: &mut Context<SplatRoot>,
) -> kit::list::Item {
    let name = root.app.encounters.group_label(group);
    let blocked = root.app.encounters.saved_group_blocked(group);
    let (adding, copying) = (Arc::clone(group), Arc::clone(group));
    let add = kit::Button::row_add(("participant-add", at))
        .name(format!("Add {name}"))
        .blocked(blocked.clone())
        .on_click(page_act(cx, move |page| page.add_saved_group(&adding)));
    let faulty = group.problem.is_some() || !group.warnings.is_empty();
    let later = kit::Button::quiet(("participant-later", at), "Keep as a later wave")
        .density(Density::Read)
        .name(format!("Keep {name} as a later wave"))
        .hint("Copy this group so it can join during play.")
        .blocked(faulty.then_some("Repair the group before copying it."))
        .on_click(page_act(cx, move |page| {
            page.start_owned_group(Some(&copying))
        }));
    let title = kit::wrapping_row()
        .gap_x(S)
        .max_w(LIST_MEASURE)
        .child(kit::body_text(name.clone()).min_w_0().max_w_full())
        .child(kit::h_flex().gap(XS).child(add).child(later));
    let warnings = group.warnings.iter();
    let row = kit::v_flex()
        .id("group-choice")
        .py(XS)
        .child(title)
        .child(kit::secondary_text(
            blocked.unwrap_or_else(|| root.app.encounters.group_after(group)),
        ))
        .child(kit::secondary_text(group.member_summary()))
        .children(warnings.map(|warning| kit::secondary_text(warning.text.clone())));
    kit::list::Item::custom(name, row)
}

/// `pane` takes a creature that the DM drags from Lookup or Library.
pub(super) fn drop_target(
    id: &'static str,
    roster: Roster,
    pane: impl IntoElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let page = cx.entity().downgrade();
    let place = kit::target(div().id(id).size_full().child(pane), format!("id:{id}"));
    let accepts = move |entry: &kit::drag::Entry, cx: &gpui::App| {
        let root = page.upgrade()?;
        let root = root.read(cx);
        root.app.encounters.drop_adds(roster, entry).ok()?;
        add_to::count(root, add_to::From::Lookup, entry.id).ok()?;
        Some(kit::drag::Mark::Into)
    };
    let drop = cx.listener(
        move |root: &mut SplatRoot, entry: &kit::drag::Entry, _, cx| {
            add_to::drop_entry(root, roster, entry);
            cx.notify();
        },
    );
    kit::drag::target_with_feedback(place, accepts, drop).into_any_element()
}
