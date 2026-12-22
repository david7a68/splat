//! The finder: creatures, saved groups and the party, and the drop of a creature on the rows.

use super::*;
use crate::design::memo::Revision;
use crate::gui::theme::{Density, L, TypeExt, TypeFace as _};
use crate::state_context::Slot;
use gpui::{StatefulInteractiveElement as _, px};
use splat_content::content::creature_filter::Filter;
use splat_content_ui::roster::RunGroup;
use splat_encounters_ui::encounters::{Found, ResultRow, ResultSort};
use std::sync::Arc;

const FILTER: Slot<Filter> = Slot::new("creature_search_filter");
const PAGE: usize = 8;
const HP_NOT_SET: &str = "HP not set";

#[derive(Clone, Copy, Default, PartialEq)]
enum Source {
    #[default]
    Creatures,
    Groups,
    Party,
}

type GroupKey = (Option<Revision>, String);

#[derive(Default)]
pub(super) struct State {
    source: Source,
    /// The search of the groups or the party. The model keeps that of the creatures.
    words: String,
    pub(super) keys: kit::KeyList,
    index: kit::KeptIndex,
    groups: Option<(GroupKey, Arc<Vec<Arc<RunGroup>>>)>,
    group_rows: Option<gpui::ListState>,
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
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let focus = std::mem::take(&mut root.app.encounters.focus_search);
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
            .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                root.app.encounters.new_creature();
            }))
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
    window: &Window,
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
        root.pages.encounters.finder.keys.reset();
    };
    let field = kit::TextField::search_for("encounter-search", words, name, hint, cx, typed)
        .focus_selected(focus)
        .on_enter(kit::on_act(cx, move |root: &mut SplatRoot| {
            root.app.encounters.add_best_match(roster);
        }))
        .clearable("encounter-search-clear", "Clear creature search");
    let field = result_keys(roster, found.rows.len()).field(field, cx);
    let sorts = [ResultSort::Name, ResultSort::Cr, ResultSort::Recent];
    let at = sorts.iter().position(|other| *other == sort).unwrap_or(0);
    let sort = kit::Segmented::new("encounter-result-sort", [by_name, "CR", "Recent"], at)
        .small()
        .on_select(kit::on_edit(cx, move |root: &mut SplatRoot, at: &usize| {
            root.app.encounters.sort = sorts[*at];
            root.pages.encounters.finder.keys.reset();
        }));
    let choices = || root.app.encounters.filter_choices(roster);
    let filter = kit::FilterBar::new("creature-filter", filter, choices, window, cx);
    let filter = filter.on_change(kit::on_edit(cx, |root: &mut SplatRoot, filter: &Filter| {
        root.ctx.set(FILTER, filter.clone());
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
            let button = kit::Button::secondary(id, label.clone())
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    root.app.encounters.separate_copy(&root.ctx, &copy);
                }));
            let help = help.clone().map(kit::help);
            files = files.child(
                kit::v_flex()
                    .items_start()
                    .gap(XS)
                    .child(button)
                    .children(help),
            );
        }
        let message = kit::Message::new(kit::Tone::Warning, repair.warning.clone());
        block = block.child(message.small().detail(files));
    }
    if found.close_names {
        block = block.child(kit::secondary_text(crate::library::model::CLOSE_NAMES));
    }
    for (at, creature) in unused.into_iter().enumerate() {
        let (package, entry, name) = (creature.package, creature.entry, creature.name);
        let id = name_id(format!("choose-creature:{at}"));
        let button = kit::Button::quiet(id, "Choose for this campaign")
            .density(Density::Read)
            .name(format!("Choose for this campaign: {name}"))
            .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                let app = &mut root.app;
                app.encounters
                    .choose_entry(&app.campaigns, package, entry, &name);
            }));
        let words = kit::secondary_text(creature.words).min_w_0();
        let line = kit::wrapping_row().items_baseline().gap(S);
        block = block.child(line.child(words).child(button));
    }
    (block, offered)
}

fn result_keys(roster: Roster, count: usize) -> kit::Keys<SplatRoot> {
    kit::Keys::new(
        count,
        PAGE,
        |root: &mut SplatRoot| &mut root.pages.encounters.finder.keys,
        move |root: &mut SplatRoot, at, _, cx| {
            let found = found(root, roster);
            let row = found.rows.get(at);
            if let Some(row) = row.filter(|row| !row.in_roster && row.unavailable.is_none()) {
                root.app.encounters.add_creature(roster, row.id, false);
                cx.notify();
            }
        },
    )
    .rows_with_controls(
        move |root: &mut SplatRoot| index(root, roster),
        move |root: &mut SplatRoot, id| commands(root, roster, id),
    )
}

fn found(root: &mut SplatRoot, roster: Roster) -> Arc<Found> {
    let filter = root.ctx.get(FILTER).unwrap_or_default();
    root.app.encounters.results(roster, &filter)
}

fn index(root: &mut SplatRoot, roster: Roster) -> Rc<kit::RowIndex> {
    let found = found(root, roster);
    let id = |row: &ResultRow| Some(format!("{}:{}", row.id, row.party).into());
    let index = &mut root.pages.encounters.finder.index;
    index.of(&found, |found| found.rows.iter().map(id).collect())
}

fn commands(root: &mut SplatRoot, roster: Roster, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    use kit::RowIds as _;
    let at = index(root, roster).row_of(id);
    let found = found(root, roster);
    let Some(row) = at.and_then(|at| found.rows.get(at)) else {
        return Vec::new();
    };
    let id = row.id;
    let add = move |separate: bool| {
        move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
            root.app.encounters.add_creature(roster, id, separate);
            cx.notify();
        }
    };
    let mut commands = Vec::new();
    if !row.in_roster {
        commands.push(kit::RowCommand::menu("Add", add(false)).blocked(row.unavailable.clone()));
        if row.can_repeat {
            commands.push(kit::RowCommand::menu("Add as a separate row", add(true)));
        }
    }
    let beside = kit::RowAction::Beside;
    commands.push(kit::RowCommand::keyed(
        beside,
        "Open in Lookup",
        move |root: &mut SplatRoot, _, cx| {
            root.app.encounters.peek = Some(id);
            cx.notify();
        },
    ));
    if row.unavailable.is_some() {
        commands.push(kit::RowCommand::menu(
            "Open in World",
            move |root: &mut SplatRoot, _, cx| {
                root.ctx.set(crate::requests::REVEAL_ENCOUNTER_NPC, id);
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
        let words = if filter.is_empty() {
            concat!(
                crate::design::no_matches!(advice),
                " Check the spelling or choose"
            )
        } else {
            concat!(
                crate::design::no_matches!(advice),
                " Remove a filter or choose"
            )
        };
        let title = crate::design::no_matches!(heading "creatures");
        let link = row::packages_link("encounter-packages".into(), cx);
        let advice = (words, link, ".");
        let empty = kit::empty::with_link(icons::SEARCH, title, advice, None::<AnyElement>);
        return kit::target(empty, title).into_any_element();
    }
    let rows = Arc::clone(&found);
    let draw = kit::virtual_list::visible_rows(cx, move |root, at, window, cx| {
        let row = rows.rows.get(at)?;
        Some(result(root, roster, row, rows.unavailable, window, cx))
    });
    result_keys(roster, found.rows.len()).fill("encounter-results", "Results", root, draw, cx)
}

fn result(
    root: &SplatRoot,
    roster: Roster,
    row: &ResultRow,
    tall: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let id = row.id;
    let detail = match &row.unavailable {
        Some(why) => kit::flex_row()
            .items_start()
            .gap(XS)
            .max_h(Type::Small.line_px() * 2.0)
            .overflow_hidden()
            .child(small_icon(icons::WARN, c.result.warning))
            .child(
                kit::text(Type::Small, c.result.warning, why.clone())
                    .flex_1()
                    .min_w_0(),
            ),
        None => stats(row),
    };
    let link = creature_link(
        name_id(format!("result-read:{id}")),
        row.name.clone(),
        id,
        cx,
    );
    let source = row.source.clone().map(|source| {
        let words = kit::secondary_text(source.clone()).ml(XS);
        kit::target(words.flex_none().whitespace_nowrap(), source)
    });
    let facts = kit::v_flex().flex_1().min_w_0().child(
        kit::flex_row()
            .items_baseline()
            .overflow_hidden()
            .child(div().flex().min_w_0().child(link.cut()))
            .children(source),
    );
    let action = if row.in_roster {
        kit::h_flex().child(in_roster())
    } else {
        let page = &root.app.encounters;
        let after = page
            .fight_after(id)
            .filter(|_| roster == Roster::Encounter && !row.party);
        let hint = after.map(|after| format!("After adding {} · {after}", row.name));
        let button = name_id(format!("add:{id}"));
        let focus = kit::focus::own_handle(&button, window, cx);
        let add = kit::Button::row_add(button)
            .name(format!("Add {}", row.name))
            .focus_handle(&focus)
            .blocked(row.unavailable.clone())
            .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                root.app.encounters.add_creature(roster, id, false);
            }));
        // Beside the button, clear of the rows around it.
        let mut add = div().id(name_id(format!("xp:{id}"))).relative().child(add);
        if let Some(hint) = hint.map(SharedString::from) {
            if focus.is_focused(window) && window.last_input_was_keyboard() {
                add = add.child(kit::tooltip::anchored("fight-preview", hint.clone()));
            }
            let place = Rc::new(Cell::default());
            let measured = Rc::clone(&place);
            add = add
                .child(kit::on_prepaint(move |bounds, _, _| measured.set(bounds)))
                .tooltip(move |_, cx| kit::tooltip::beside(place.get(), hint.clone(), cx));
        }
        let world = row.unavailable.is_some().then(|| {
            kit::Button::quiet(name_id(format!("open-in-world:{id}")), "Open in World")
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    root.ctx.set(crate::requests::REVEAL_ENCOUNTER_NPC, id);
                }))
        });
        kit::h_flex().gap(S).child(add).children(world)
    };
    let extra = if tall { Type::Small.line_px() } else { px(0.0) };
    div()
        .id(name_id(format!("result:{id}")))
        .flex()
        .items_center()
        .gap(L)
        .h(Density::Scan.row() + S + extra)
        .child(facts.child(detail))
        .child(action.flex_none())
        .into_any_element()
}

fn in_roster() -> AnyElement {
    let status = kit::Status::new(icons::OK, "In roster", colors().muted);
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
        let known = |part: &&str| {
            ["XP ", "HP ", "AC "]
                .iter()
                .any(|other| part.starts_with(other))
        };
        let mut found = parts.iter().copied().find(|part| part.starts_with(prefix));
        if prefix == "CR " {
            found = found.or_else(|| parts.iter().copied().find(|part| !known(part)));
        }
        let cell = div().min_w(px(least)).flex_none();
        line = line.child(match found {
            Some(part) if row.hp_missing && part.contains(HP_NOT_SET) => cell.child(warning()),
            Some(part) => {
                let words = div().pr(S).child(part.to_owned());
                #[cfg(test)]
                let words = kit::shown_text(words, part);
                cell.child(words)
            }
            None => cell,
        });
    }
    let unsaid = row.hp_missing && !row.detail.contains(HP_NOT_SET);
    line.children(unsaid.then(warning))
        .children(npc.map(|npc| kit::target(div().ml(XS).child(npc.clone()), npc)))
}

pub(super) fn creature_link(
    id: ElementId,
    name: String,
    creature: Uuid,
    cx: &mut Context<SplatRoot>,
) -> kit::Link {
    let to = kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(creature));
    let peek = kit::clicked(cx, move |root: &mut SplatRoot| {
        root.app.encounters.peek = Some(creature);
    });
    kit::Link::object(id, name, to).on_click(peek)
}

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

fn other_keys(count: usize, add: impl Fn(&mut SplatRoot, usize) + 'static) -> kit::Keys<SplatRoot> {
    kit::Keys::new(
        count,
        PAGE,
        |root: &mut SplatRoot| &mut root.pages.encounters.finder.keys,
        move |root: &mut SplatRoot, at, _, cx| {
            add(root, at);
            cx.notify();
        },
    )
}

fn nothing(words: &str, none: &'static str, things: &str) -> gpui::Div {
    match words.trim() {
        "" => kit::secondary_text(none),
        _ => kit::secondary_text(crate::design::no_matches(things)),
    }
}

fn party(root: &mut SplatRoot, focus: bool, cx: &mut Context<SplatRoot>) -> Div {
    let words = root.pages.encounters.finder.words.clone();
    let rows = Arc::new(root.app.encounters.party_choices(&words));
    let picked = Arc::clone(&rows);
    let keys = other_keys(rows.len(), move |root, at| {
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
                .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                    root.app.encounters.add_party();
                }));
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
        .child(other_search(root, "Find a party member", &keys, focus, cx))
        .child(kit::help(splat_encounters_ui::encounters::PARTY_SOURCE))
        .child(all);
    if rows.is_empty() {
        let none = "No party members yet. Add a character in Party.";
        return panel.child(nothing(&words, none, "party members"));
    }
    let draw = kit::virtual_list::visible_rows(cx, move |_, at, _, cx| {
        let row = rows.get(at)?;
        let (id, name) = (row.id, &row.name);
        let set = |cx: &mut Context<SplatRoot>, here: bool| {
            press(cx, move |root| {
                root.app.encounters.set_party_member(id, here);
            })
        };
        let action = if row.in_roster {
            let words = format!("Remove {name} from roster");
            let remove = kit::IconButton::new(("participant-remove", at), icons::REMOVE, words);
            let remove = remove.on_click(set(cx, false));
            kit::h_flex().gap(XS).child(in_roster()).child(remove)
        } else {
            let add = kit::Button::row_add(("participant-add", at))
                .name(format!("Add {name}"))
                .hint(row.detail.clone())
                .blocked(row.unavailable.clone())
                .on_click(set(cx, true));
            kit::h_flex().child(add)
        };
        let detail = row.unavailable.as_ref().unwrap_or(&row.detail);
        let words = kit::v_flex()
            .flex_1()
            .min_w_0()
            .child(kit::body_text(name.clone()).truncate())
            .child(kit::secondary_text(detail.clone()).truncate());
        Some(
            kit::h_flex()
                .gap(S)
                .py(XS)
                .child(words)
                .child(action.flex_none()),
        )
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

fn groups(root: &mut SplatRoot, focus: bool, cx: &mut Context<SplatRoot>) -> Div {
    let words = root.pages.encounters.finder.words.clone();
    let key = (root.app.encounters.plan_revision(), words.clone());
    let kept = &mut root.pages.encounters.finder.groups;
    let (key, found) = kept
        .take()
        .filter(|(old, _)| *old == key)
        .unwrap_or_else(|| {
            let found = root.app.encounters.find_groups(&words);
            (key, Arc::new(found))
        });
    *kept = Some((key, Arc::clone(&found)));
    let picked = Arc::clone(&found);
    let count = found.len();
    let keys = other_keys(count, move |root, at| {
        if let Some(group) = picked.get(at) {
            root.app.encounters.add_saved_group(group);
        }
    });
    let help = "Add puts available members in the starting roster. For later copies the group for this encounter without changing starting XP.";
    let panel = kit::v_flex()
        .size_full()
        .gap(S)
        .child(other_search(root, "Find a group", &keys, focus, cx))
        .child(kit::help(help));
    if found.is_empty() {
        let none = "No shared groups yet. Make one in Encounters → Groups.";
        return panel.child(nothing(&words, none, "groups"));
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
        let group = Arc::clone(&found[at]);
        let row = |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| saved(root, at, &group, cx);
        entity.update(app, row).into_any_element()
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

fn saved(root: &SplatRoot, at: usize, group: &Arc<RunGroup>, cx: &mut Context<SplatRoot>) -> Div {
    let name = &group.name;
    let after = root.app.encounters.group_after(group);
    let (adding, copying) = (Arc::clone(group), Arc::clone(group));
    let add = kit::Button::row_add(("participant-add", at))
        .name(format!("Add {name}"))
        .blocked(group.problem.clone())
        .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            root.app.encounters.add_saved_group(&adding);
        }));
    let faulty = group.problem.is_some() || !group.warnings.is_empty();
    let later = kit::Button::quiet(("participant-later", at), "For later")
        .density(Density::Read)
        .name(format!("Copy {name} for later"))
        .hint("Copy this group so it can join during play.")
        .blocked(faulty.then_some("Repair the group before copying it."))
        .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            root.app.encounters.start_owned_group(Some(&copying));
        }));
    let title = kit::wrapping_row()
        .gap_x(S)
        .justify_between()
        .child(kit::body_text(name.clone()))
        .child(kit::h_flex().gap(XS).child(add).child(later));
    let warnings = group.warnings.iter();
    kit::v_flex()
        .py(XS)
        .child(title)
        .child(kit::secondary_text(group.problem.clone().unwrap_or(after)))
        .child(kit::secondary_text(group.member_summary()))
        .children(warnings.map(|warning| kit::secondary_text(warning.text.clone())))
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
        let adds = root.read(cx).app.encounters.drop_adds(roster, entry);
        adds.is_ok().then_some(kit::drag::Mark::Into)
    };
    let drop = cx.listener(
        move |root: &mut SplatRoot, entry: &kit::drag::Entry, _, cx| {
            root.app.encounters.add_dropped(roster, entry);
            cx.notify();
        },
    );
    kit::drag::target_with_feedback(place, accepts, drop).into_any_element()
}
