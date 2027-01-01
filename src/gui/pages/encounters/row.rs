//! The rows of a roster and of a group's members, and the form of the open one.

use super::*;
use crate::design::reader::human_label;
use crate::gui::theme::{Density, FORM_WIDTH, HAIRLINE_WIDTH, ICON_SLOT, L};
use gpui::{prelude::FluentBuilder, px};
use splat_content::content::list_formats::is_condition;
use splat_content::content::overrides::{Change, MAX_NAME, Overrides, one_condition};
use splat_content_ui::roster::change_preview;
use splat_encounters_ui::encounters::{
    CreatureField, Fact, Fault, RowLine, RowMove, RowRepair, STATS, Stat, Table,
};

const LABEL_WIDTH: Pixels = px(120.0);
const STAT_WELL: Pixels = px(56.0);

pub(super) fn labelled(words: &'static str, field: impl IntoElement) -> Div {
    let label = div().w(LABEL_WIDTH).flex_none();
    let label = label.child(kit::secondary_text(words));
    kit::wrapping_row().gap(S).child(label).child(field)
}

fn inline(words: &'static str, field: impl IntoElement) -> Div {
    kit::wrapping_row()
        .gap(S)
        .child(kit::secondary_text(words))
        .child(field)
}

fn wrong(words: impl Into<SharedString>) -> kit::Message {
    kit::Message::new(kit::Tone::Error, words).small()
}

fn act(
    key: &str,
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut Encounters, &str) + 'static,
) -> Clicked {
    let key = key.to_owned();
    press(cx, move |root| act(&mut root.app.encounters, &key))
}

/// A row on its way to another place in its table.
#[derive(Clone)]
struct Dragged {
    table: Table,
    party: bool,
    key: String,
    at: usize,
}

pub(super) fn lines(root: &SplatRoot, table: Table) -> Vec<RowLine> {
    match table {
        Table::Roster => {
            let active = root.app.campaigns.active_campaign();
            let linked = active.is_some_and(|active| active.dndbeyond_campaign_id.is_some());
            let live = linked.then_some(&root.app.party);
            root.app.encounters.roster_lines(&root.ctx, live)
        }
        Table::Group(id) => root.app.encounters.member_lines(&root.ctx, id),
    }
}

fn close_changes(root: &mut SplatRoot) {
    root.app.encounters.open.expanded = None;
}

fn toggle(root: &mut SplatRoot, key: &str, field: &'static str) {
    let page = &mut root.app.encounters;
    page.toggle_row(key);
    let state = &mut root.pages.encounters;
    state.focus = None;
    if page.open.expanded.is_some() && page.typed(key, "effect").is_some() {
        state.focus = Some((key.to_owned(), "effect"));
        return;
    }
    if page.open.expanded.is_some() {
        state.focus = Some((key.to_owned(), field));
    }
    state.reveal = Some(key.to_owned());
}

/// Open the form of a row, whatever is open now.
pub(super) fn open(root: &mut SplatRoot, key: &str) {
    root.app.encounters.pane = NarrowPane::Roster;
    root.app.encounters.open.expanded = None;
    if root.app.encounters.typed(key, "count").is_some() {
        root.pages.encounters.focus = Some((key.to_owned(), "count"));
        root.pages.encounters.reveal = Some(key.to_owned());
    } else {
        toggle(root, key, "review");
    }
}

fn fact((words, color, bloodied): &Fact) -> Div {
    if *bloodied {
        let color = colors().hp.bloodied;
        let status = kit::Status::new(icons::BLOODIED, words.clone(), color);
        return div().child(kit::status(&status));
    }
    kit::text(Type::Small, crate::gui::theme::color(*color), words.clone())
}

/// A fact with its sign before it.
fn marked(glyph: &'static str, color: gpui::Hsla, fact: impl IntoElement) -> Div {
    let sign = kit::icon(glyph, Type::Small, color).flex_none().mr(XS);
    kit::h_flex().min_w_0().child(sign).child(fact)
}

pub(super) fn row(
    root: &mut SplatRoot,
    table: Table,
    line: &RowLine,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let key = &line.key;
    let id = |part: &str| name_id(format!("roster-{part}:{key}"));
    let press = |cx: &mut Context<SplatRoot>| {
        let key = key.clone();
        super::press(cx, move |root| toggle(root, &key, "name"))
    };
    let replace = line.gone.as_ref().filter(|gone| gone.repair.is_none());
    let editable = line.creature.is_some() || replace.is_some();
    let open = editable && root.app.encounters.open.expanded.as_deref() == Some(key.as_str());
    let needs_cr = line.needs_cr && table == Table::Roster;

    let choice = line.choice_name();
    let changed = line.changed.as_ref().filter(|_| !open);
    let mut detail: Vec<_> = line.facts.iter().map(fact).collect();
    if let Some(gone) = &line.gone {
        let tone = if gone.error {
            kit::Tone::Error
        } else {
            kit::Tone::Warning
        };
        let (icon, color) = tone.parts_in(c.result);
        let words = kit::text(Type::Small, color, gone.words.clone()).min_w_0();
        detail.push(marked(icon, color, words));
    }
    if needs_cr {
        let link = kit::Link::new(id("set-cr"), "Set CR")
            .small()
            .name(format!("Set the CR of {choice}"))
            .on_click(act(key, cx, |page, key| {
                page.make_it_yours(key, CreatureField::Cr)
            }));
        let color = c.result.warning;
        let words = kit::text(Type::Small, color, "XP not known");
        detail.extend([marked(icons::WARN, color, words), div().child(link)]);
    }
    if let Some(changed) = changed {
        let link = kit::Link::new(id("change"), changed.clone())
            .name(format!("{choice} · {changed}"))
            .small()
            .wrap();
        detail.push(marked(icons::CHANGED, c.muted, link.on_click(press(cx))));
    }
    let detail = kit::fact::dotted_facts(detail);
    // Leave room for the row number that distinguishes two copies.
    let title = if open && line.gone.is_none() && line.owner == line.name {
        format!("Changes for {}", line.name)
    } else if line.file.is_some() && line.owner != line.name {
        format!("Row {} · {}", at + 1, line.name)
    } else {
        line.title()
    };
    let drag = Dragged {
        table,
        party: table == Table::Roster && line.party,
        key: key.clone(),
        at,
    };
    let name = match line.creature {
        Some(creature) => {
            let link = if root.app.encounters.creature_form().is_some() {
                finder::creature_link(id("read"), title.clone(), creature, cx)
            } else {
                finder::row_link(id("read"), title.clone(), creature, key, window, cx)
            };
            let label = if open {
                format!("Changes for {choice}")
            } else {
                choice.clone()
            };
            let name = kit::flex_row().child(link.name(label).cut());
            match &line.file {
                Some(file) => kit::text::file_hint(c.muted, file, "", Some(name)),
                None => name,
            }
            .into_any_element()
        }
        None => kit::text::one_line(Type::Strong, c.text, title.clone()).into_any_element(),
    };
    let text = kit::v_flex()
        .id(id("drag"))
        .flex_1()
        .min_w_0()
        .child(name)
        .child(detail);
    let ghost = kit::drag::Ghost::new(icons::DRAG, title);
    let text = kit::drag::source(text, Some((drag.clone(), ghost)));
    let text = kit::target(text, format!("Drag row {}", at + 1));

    let rejected = root.app.encounters.typed(key, "count");
    let stepper = (line.count_limit > 1 || rejected.is_some()).then(|| {
        let focus = root
            .pages
            .encounters
            .focus
            .take_if(|(row, field)| row == key && *field == "count");
        let most = line.count_limit;
        let change = on_row(key, cx, |page, key, count| page.set_count(key, count));
        let name = format!("How many of {choice}");
        let count = kit::Stepper::new(id("count"), name, line.count as i64, 1..=most as i64)
            .well(kit::stepper::well_for(window, 3))
            .focus_selected(focus.is_some())
            .review(rejected, change);
        if open {
            count.on_escape(kit::on_act(cx, close_changes))
        } else {
            count
        }
    });

    let edit = if replace.is_some() {
        "Replace…"
    } else {
        "Edit"
    };
    let handle = kit::focus::own_handle(&id("edit"), window, cx);
    let page = &mut root.app.encounters;
    if page.row_focus.take_if(|focus| focus == key).is_some() {
        window.focus(&handle, cx);
        root.pages.encounters.reveal = Some(key.clone());
    }
    let action = match line.gone.as_ref().and_then(|gone| gone.repair.clone()) {
        Some(RowRepair::World(note)) => kit::Button::quiet(id("repair"), "Open in World")
            .track(&handle)
            .on_click(app_act(cx, move |app| app.show_in_world(note))),
        Some(RowRepair::Library(path)) => {
            let repair = crate::requests::LibraryRepair::file(path);
            kit::Button::quiet(id("repair"), "Open in Library")
                .track(&handle)
                .on_click(app_act(cx, move |app| app.repair(repair.clone())))
        }
        None => {
            let act = edit.trim_end_matches('…');
            let (label, name) = match open {
                true => ("Done", "Done with changes".to_owned()),
                false => (edit, format!("{act} {choice}")),
            };
            kit::Button::quiet(id("edit"), label)
                .name(name)
                .track(&handle)
                .blocked(line.fault.as_deref().filter(|_| !editable))
                .hint("Alt+Up or Alt+Down moves this row.")
                .on_click(press(cx))
        }
    };
    let action = action.density(Density::Read);

    let mut items = Vec::new();
    if let Some(creature) = line.creature {
        let peek = app_act(cx, move |app| app.peek_creature(creature));
        items.push(kit::MenuItem::new("Open in Lookup").on_click(peek));
    }
    for (up, to) in [(true, RowMove::Up), (false, RowMove::Down)] {
        let edge = root.app.encounters.move_target(table, at, &to).is_none();
        let step = act(key, cx, move |page, key| page.move_row(key, &to));
        items.push(kit::key_list::move_at_edge(up, edge).on_click(step));
    }
    if kit::menu::is_open(&id("menu"), window, cx) {
        for (person, name, why) in root.app.encounters.world_links(table, key) {
            let link = act(key, cx, move |page, key| {
                page.link_person(table, key, person)
            });
            let item = kit::MenuItem::keyed(person.to_string(), format!("Link to {name} in World"));
            items.push(item.blocked(why).on_click(link));
        }
    }
    if line.can_repeat {
        let blocked = root.app.encounters.copy_row_blocked(key);
        if line.count > 1 {
            let source = key.clone();
            let split = super::press(cx, move |root| {
                if let Some(key) = root.app.encounters.change_one(&source) {
                    toggle(root, &key, "name");
                }
            });
            items.push(
                kit::MenuItem::new("Change one")
                    .blocked(blocked.clone())
                    .on_click(split),
            );
        }
        let copy = act(key, cx, |page, key| page.duplicate_row(key));
        items.push(
            kit::MenuItem::new("Duplicate")
                .blocked(blocked)
                .on_click(copy),
        );
    }
    if let Some(own) = line.own.filter(|_| table == Table::Roster) {
        let words = if own {
            "Edit creature"
        } else {
            "Make it yours"
        };
        let make = act(key, cx, |page, key| {
            page.make_it_yours(key, CreatureField::Hp)
        });
        items.push(kit::MenuItem::new(words).on_click(make));
    }
    let remove = act(key, cx, |page, key| page.remove_row(key));
    items.push(
        kit::MenuItem::new("Remove")
            .rule_before()
            .removal()
            .on_click(remove),
    );

    let facts = kit::h_flex()
        .items_start()
        .flex_1()
        .min_w_0()
        .gap(S)
        .children(stepper.map(|count| div().flex_none().pt(XS).child(count)))
        .child(text);
    let mut block = if open {
        kit::pane_step::form(Default::default(), kit::on_act(cx, close_changes))
    } else {
        kit::v_flex()
    }
    .child(
        kit::h_flex()
            .gap(S)
            .min_h(Density::Scan.row())
            .pb(XS)
            .child(kit::target(facts, format!("Facts of row {}", at + 1)))
            .child(div().flex_none().child(action))
            .child(row_menu(id("menu"), &choice, items)),
    )
    .children(line.fault.clone().map(wrong));
    if open {
        block = if let Some(gone) = replace {
            block.child(replacement(root, table, key, gone.check_packages, cx))
        } else {
            block.child(form(root, table, line, window, cx))
        };
        block = block.child(kit::rule());
    }
    let page = &mut root.app.encounters;
    let added = page.row_added.take_if(|added| added == key).is_some();
    let state = &mut root.pages.encounters;
    if added {
        let adds = state.marked.as_ref().map_or(0, |(_, adds)| *adds);
        state.marked = Some((key.clone(), adds + 1));
        kit::refresh_next_frame(window);
    }
    let marked = state.marked.as_ref().is_some_and(|(row, _)| row == key);
    let tint = if marked { 0.11 * state.tint } else { 0.0 };
    let block = block.when(tint > 0.0, |row| {
        row.bg(colors().result.success.opacity(tint))
    });
    let shown = added || state.reveal.take_if(|reveal| reveal == key).is_some();
    let block = place(block.id(id("drop")), drag, cx);
    kit::reveal::revealed(block, shown.then_some(Align::Least))
}

/// Once in each frame: a tint shows which row the last add made or counted up.
pub(super) fn follow_mark(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let state = &mut root.pages.encounters;
    let id = name_id(format!("roster-added:{:?}", state.editor));
    state.tint = kit::motion::tint(id, &state.marked, |_| 1.0, window, cx);
}

/// The row as a drop target, with the keys that move it.
fn place(
    block: gpui::Stateful<Div>,
    row: Dragged,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let (key, table, at) = (row.key.clone(), row.table, row.at);
    let accepts =
        move |drag: &Dragged| drag.table == table && drag.party == row.party && drag.at != at;
    let block = kit::drag::target_with_feedback(
        block,
        move |drag: &Dragged, _| {
            accepts(drag).then_some(match drag.at < at {
                true => kit::drag::Mark::After,
                false => kit::drag::Mark::Before,
            })
        },
        cx.listener(move |root: &mut SplatRoot, drag: &Dragged, _, cx| {
            if accepts(drag) {
                let onto = RowMove::Onto(key.clone());
                root.app.encounters.move_row(&drag.key, &onto);
                cx.notify();
            }
        }),
    );
    let keys = move |root: &mut SplatRoot,
                     event: &gpui::KeyDownEvent,
                     window: &mut Window,
                     cx: &mut Context<SplatRoot>| {
        if kit::menu::any_open(window, cx) {
            return;
        }
        let Some(up) = kit::key_list::move_up(event, cx) else {
            return;
        };
        let to = if up { RowMove::Up } else { RowMove::Down };
        let page = &mut root.app.encounters;
        let edge = page.move_target(table, at, &to).is_none();
        match kit::key_list::move_blocked(up, edge) {
            Some(why) => page.open.row_acts.refuse(why),
            None => page.move_row(&row.key, &to),
        }
        cx.stop_propagation();
        cx.notify();
    };
    block.capture_key_down(cx.listener(keys))
}

// The form of an open row.

fn form(
    root: &mut SplatRoot,
    table: Table,
    line: &RowLine,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let key = &line.key;
    let page = &root.app.encounters;
    let (Some(row), Some(now)) = (page.row(key).cloned(), page.changing(key)) else {
        return div();
    };
    let focus = &mut root.pages.encounters.focus;
    let focus = focus.take_if(|(row, _)| row == key).map(|(_, field)| field);
    let id = |part: &str| name_id(format!("changes-{part}:{key}"));
    let mut column = kit::v_flex().gap(XS).pb(S);
    let mut common = kit::wrapping_row().gap(S).items_start();
    let mut more = kit::v_flex().gap(XS);
    let values = match &now.values {
        Ok(values) => values,
        Err(error) => {
            let repair = "Repair it in Library → Made for this campaign.";
            return column.child(wrong(format!("{error} {repair}")));
        }
    };
    let changed = values.side.as_deref();
    let base_side = row.edits_base_side();
    let (part, field, label) = match base_side {
        true => ("roster-side", "side", "Side"),
        false => ("changes-side", "changed side", "Changed side"),
    };
    let ids = format!("{part}:{key}");
    let side = changed.unwrap_or(&now.base.side);
    let choice = (ids.clone(), key.as_str(), field, label);
    let (choice, typing) = side_choice(root, choice, side, Encounters::set_side, cx);
    let same = changed.map(|_| {
        let words = match table {
            Table::Roster => "Use row side",
            Table::Group(_) => "Use group side",
        };
        kit::Button::quiet(id("same-side"), words)
            .density(Density::Read)
            .on_click(act(key, cx, |page, key| {
                page.type_in(key, "changed side", None);
                page.change(key, |values| values.side = None);
            }))
    });
    let hostile = (base_side || changed.is_some()).then(|| hostility(root, ids, table, side, cx));
    common = common.child(
        kit::v_flex()
            .when(typing, |column| column.w_full())
            .child(inline("Side", choice).children(same))
            .children(hostile.flatten()),
    );
    if table == Table::Roster {
        let group = row.extra.get("initiative_group");
        let group = group.and_then(|group| group.as_str()).unwrap_or_default();
        let group = kit::TextField::new(name_id(format!("roster-group:{key}")), group.to_owned())
            .name("Initiative group (optional)")
            .placeholder("Optional")
            .width(LABEL_WIDTH)
            .on_change(on_row(key, cx, |page, key, words| {
                page.set_initiative_group(key, words);
            }));
        more = more
            .child(labelled("Initiative group", group))
            .child(starting(root, key, cx));
    }
    let typed = page.typed(key, "name").map(str::to_owned);
    let name = typed
        .clone()
        .or_else(|| values.name.clone())
        .unwrap_or_default();
    let hint = now.base.name.clone();
    let rename = on_row(key, cx, |page, key, words| page.rename_row(key, words));
    column = column
        .child(text_row(
            id("Display name"),
            "Display name",
            name,
            hint,
            matches!(focus, Some("name" | "review")),
            rename,
        ))
        .children(typed.map(|_| {
            wrong(format!(
                "Shorten the display name to {MAX_NAME} characters or fewer."
            ))
        }));
    let mut faulty = false;
    for stat in &STATS {
        if stat.key == "max_hp" && now.linked && values.max_hp.is_none() {
            continue;
        }
        let (drawn, fault) = stat_row(
            root,
            key,
            stat,
            values,
            &now.base,
            focus == Some(stat.key),
            cx,
        );
        faulty |= fault;
        if stat.key == "max_hp" {
            common = common.child(drawn);
        } else {
            more = more.child(drawn);
        }
    }
    if let Some(error) = now.wrong.as_ref().filter(|_| !faulty) {
        column = column.child(wrong(error.clone()));
    }
    if !now.linked || !values.conditions.is_empty() {
        let focus = focus == Some("effect");
        let starting = values.starting_conditions(&now.base);
        let level = starting
            .iter()
            .find_map(|name| splat_content::combat::exhaustion(name));
        more = more.child(conditions(root, key, &values.conditions, level, focus, cx));
    }
    let note = values.note.clone().unwrap_or_default();
    let hint = "Why this creature differs";
    let write = on_row(key, cx, |page, key, words: &str| {
        let note = (!words.trim().is_empty()).then(|| words.to_owned());
        page.change(key, |values| values.note = note);
    });
    let note_id = id("Note");
    more = more.child(text_row(note_id, "Note", note, hint.into(), false, write));
    let mut heading = String::from("More changes");
    if let Some(words) = &line.changed {
        heading.push_str(" · ");
        heading.push_str(words);
    }
    // Open on a new fault, but let the DM fold it again while the heading says what is wrong.
    enum Fold {
        Folded(Vec<String>),
        Open,
    }
    let shown = window.use_keyed_state(id("show-more"), cx, |_, _| Fold::Folded(Vec::new()));
    let problems = line.problems.clone();
    if let Fold::Folded(known) = shown.read(cx) {
        if matches!(focus, Some("review" | "effect"))
            || problems.iter().any(|problem| !known.contains(problem))
        {
            shown.update(cx, |state, _| *state = Fold::Open);
        } else if known != &problems {
            shown.update(cx, |state, _| *state = Fold::Folded(problems.clone()));
        }
    }
    let expanded = matches!(shown.read(cx), Fold::Open);
    if expanded {
        let owner = match line.count {
            1 => line.choice_name(),
            count => format!("{} (each of {count})", line.choice_name()),
        };
        let loot = loot::list(root, key, &owner, false, window, cx);
        more = more.child(div().max_w(FORM_WIDTH + px(160.0)).pt(S).child(loot));
    }
    let title = kit::text(Type::Strong, colors().text, heading.clone())
        .min_w_0()
        .flex_1();
    let extra = kit::FoldHeading::new(id("more"), heading, expanded)
        .child(title)
        .on_toggle(move |to, window, cx| {
            shown.update(cx, |state, _| {
                *state = if *to {
                    Fold::Open
                } else {
                    Fold::Folded(problems.clone())
                };
            });
            window.refresh();
        });
    column
        .child(common)
        .child(extra)
        .children(expanded.then(|| more.pl(ICON_SLOT)))
}

fn text_row(
    id: ElementId,
    label: &'static str,
    value: String,
    hint: String,
    focus: bool,
    write: impl Fn(&str, &mut Window, &mut gpui::App) + 'static,
) -> Div {
    let field = kit::TextField::new(id, value)
        .name(label)
        .placeholder(hint)
        .focus_selected(focus)
        .on_change(write);
    labelled(label, div().w(px(320.0)).min_w(LABEL_WIDTH).child(field))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum How {
    Same,
    Set,
    Add,
}

fn stat_row(
    root: &SplatRoot,
    key: &str,
    stat: &'static Stat,
    values: &Overrides,
    base: &splat_content::content::overrides::Base,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> (Div, bool) {
    let id = |part: &str| name_id(format!("changes-{part}:{}:{key}", stat.label));
    let change = (stat.of)(values);
    let typed = root.app.encounters.typed(key, stat.key);
    let typed = typed.and_then(|typed| typed.split_once(' '));
    let how = match (typed, change) {
        (Some(("set", _)), _) | (None, Some(Change::Set(_))) => How::Set,
        (Some(_), _) | (None, Some(Change::Add(_))) => How::Add,
        (None, None) => How::Same,
    };
    let alone = stat.alone(change);
    let resolved = alone.resolve(base);
    let read = |values: &Overrides| values.resolve(base).ok().and_then(|now| (stat.read)(&now));
    let effective = resolved.as_ref().ok().and_then(stat.read);
    let effective = effective.filter(|n| stat.set.as_ref().is_some_and(|set| set.contains(n)));
    let mut hows = vec![(How::Same, "Same"), (How::Add, "Add")];
    if stat.set.is_some() {
        hows.insert(1, (How::Set, "Set to"));
    }
    let owner = key.to_owned();
    let choose = kit::on_edit(cx, move |root: &mut SplatRoot, how: &How| {
        let value = match how {
            How::Same => None,
            How::Set => Some((true, effective.ok_or_else(String::new))),
            How::Add => Some((false, Ok(1))),
        };
        root.pages.encounters.focus = value.as_ref().map(|_| (owner.clone(), stat.key));
        root.app.encounters.change_stat(&owner, stat, value);
    });
    let name = format!("{}: how it changes", stat.label);
    let menu = kit::Dropdown::keyed(id("how"), name, hows, Some(how))
        .width(px(86.0))
        .density(Density::Read)
        .on_select(choose);
    let (mut line, indent) = if stat.key == "max_hp" {
        (inline(stat.label, menu), px(0.))
    } else {
        (labelled(stat.label, menu), LABEL_WIDTH + S)
    };
    if how == How::Same {
        let same = read(&Overrides::default());
        line = line.children(same.map(|value| {
            kit::secondary_text(match stat.key {
                "initiative_bonus" => format!("({value:+})"),
                _ => format!("({value})"),
            })
        }));
    } else {
        let set = how == How::Set;
        let word = if set { "value" } else { "amount" };
        let range = stat.set.clone().filter(|_| set).unwrap_or(stat.add.clone());
        let number = match change {
            Some(Change::Set(number) | Change::Add(number)) => number,
            None => 0,
        };
        let change = on_row(key, cx, move |page, key, value: &Result<i64, String>| {
            page.change_stat(key, stat, Some((set, value.clone())));
        });
        let stepper = kit::Stepper::new(id(word), format!("{}: {word}", stat.label), number, range)
            .well(STAT_WELL)
            .focus_selected(focus)
            .on_escape(kit::on_act(cx, close_changes))
            .review(typed.map(|(_, words)| words), change);
        line = line.child(if set { stepper } else { stepper.change() });
    }
    let fault = resolved.err();
    let preview = alone.rows(base).first().map(change_preview);
    let faulty = fault.is_some();
    let below = match fault {
        Some(words) => Some(wrong(words).into_any_element()),
        None => preview.map(|words| kit::secondary_text(words).into_any_element()),
    };
    let below = below.map(|words| div().pl(indent).child(words));
    let block = kit::v_flex().gap(XS).child(line).children(below);
    (block, faulty)
}

fn starting(root: &SplatRoot, key: &str, cx: &mut Context<SplatRoot>) -> Div {
    let page = &root.app.encounters;
    let Some(values) = page.starting(key) else {
        let words = "D&D Beyond decides this player’s HP while this encounter syncs.";
        return div().child(kit::help(words));
    };
    let mut column = kit::v_flex().gap(XS);
    for value in values {
        let (field, now) = (value.field, value.value);
        let next = value.usual.filter(|_| now.is_none());
        let on = now.is_some() || page.typed(key, field).is_some();
        let blocked = (!on && next.is_none()).then_some("Set Maximum HP first.");
        let id = name_id(format!("roster-value:{field}:{key}"));
        let tick = kit::Checkbox::new(id, value.label, on)
            .blocked(blocked)
            .on_click(act(key, cx, move |page, key| {
                page.set_starting(key, field, next.map(Ok).as_ref());
            }));
        let stepper = on.then(|| {
            let id = name_id(format!("roster-number:{field}:{key}"));
            kit::Stepper::new(id, value.label, now.unwrap_or(0), 0..=i64::MAX)
                .well(px(64.0))
                .on_escape(kit::on_act(cx, close_changes))
                .review(
                    page.typed(key, field),
                    on_row(key, cx, move |page, key, number| {
                        page.set_starting(key, field, Some(number));
                    }),
                )
        });
        let tick = div().w(LABEL_WIDTH).flex_none().child(tick);
        column = column.child(kit::h_flex().gap(S).child(tick).children(stepper));
    }
    column.child(kit::help(
        "Leave a box clear to use the creature’s usual value.",
    ))
}

fn conditions(
    root: &SplatRoot,
    key: &str,
    chosen: &[String],
    level: Option<u8>,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let toggle = |cx: &mut Context<SplatRoot>, name: String| {
        act(key, cx, move |page, key| page.toggle_condition(key, &name))
    };
    let known = || {
        splat_party::combat_sync::CONDITIONS
            .iter()
            .map(|(_, name)| *name)
    };
    let mut grid = kit::wrapping_row().gap(XS).max_w(FORM_WIDTH);
    for name in known() {
        let on = chosen
            .iter()
            .any(|condition| one_condition(condition, name));
        let id = name_id(format!("changes-condition:{name}:{key}"));
        let label = splat_content::combat::condition_label(name, level.filter(|_| on));
        let button = kit::Button::quiet(id, label)
            .icon(if on { icons::OK } else { icons::ADD })
            .density(Density::Read)
            .selected(on)
            .on_click(toggle(cx, name.to_owned()));
        grid = grid.child(div().w(px(170.0)).flex_none().child(button));
    }
    let mut column = kit::v_flex()
        .gap(XS)
        .pt(S)
        .child(kit::text::group_label("Starting conditions", 0))
        .child(grid);
    for other in chosen
        .iter()
        .filter(|c| !known().any(|name| one_condition(c, name)))
    {
        let id = name_id(format!("changes-effect:{other}:{key}"));
        let remove = kit::IconButton::new(id, icons::REMOVE, format!("Remove {other}"))
            .on_click(toggle(cx, other.clone()));
        let words = kit::body_text(other.clone()).flex_1().min_w_0();
        column = column.child(
            kit::h_flex()
                .gap(S)
                .max_w(FORM_WIDTH)
                .child(words)
                .child(remove),
        );
    }
    let typed = root.app.encounters.typed(key, "effect");
    let typed = typed.unwrap_or_default().to_owned();
    let wrong_name = (!is_condition(typed.trim()))
        .then_some("Use one word of letters and hyphens, for example silver-mark.");
    let waits = typed.trim().is_empty().then_some("Type an effect first.");
    let waits = waits.or(wrong_name);
    let owner = key.to_owned();
    let add = move |root: &mut SplatRoot| {
        let page = &mut root.app.encounters;
        let words = page
            .typed(&owner, "effect")
            .unwrap_or_default()
            .trim()
            .to_owned();
        if !is_condition(&words) {
            // The reason comes into view with its field.
            root.pages.encounters.focus = Some((owner.clone(), "effect"));
            return;
        }
        let changes = page.changing(&owner).and_then(|now| now.values.ok());
        let there = changes.is_some_and(|c| c.conditions.iter().any(|c| one_condition(c, &words)));
        if !words.is_empty() && !there {
            page.toggle_condition(&owner, &words);
        }
        page.type_in(&owner, "effect", None);
    };
    let field = kit::TextField::new(name_id(format!("changes-other-effect:{key}")), typed)
        .name("Other effect")
        .focus(focus)
        .clearable(name_id(format!("clear-effect:{key}")), "Clear effect")
        .keeps_on_escape()
        .placeholder("Other effect…")
        .on_change(on_row(key, cx, |page, key, words: &str| {
            page.type_in(key, "effect", (!words.is_empty()).then(|| words.into()));
        }))
        .on_enter(kit::on_act(cx, add.clone()));
    let button = kit::Button::secondary(name_id(format!("changes-other-effect-add:{key}")), "Add")
        .density(Density::Read)
        .blocked(waits)
        .on_click(kit::clicked(cx, add));
    let field = div().flex_1().child(field);
    let line = kit::h_flex().gap(XS).max_w(FORM_WIDTH);
    let line = line.child(field).child(button);
    let line = kit::v_flex().child(line).children(wrong_name.map(wrong));
    column.child(kit::reveal::revealed(line, focus.then_some(Align::Least)))
}

/// A side by menu, or typed after `Other…`. `field`: where the draft keeps the half-typed name.
pub(super) fn side_choice(
    root: &SplatRoot,
    (id, key, field, name): (String, &str, &'static str, &'static str),
    side: &str,
    pick: fn(&mut Encounters, &str, &str),
    cx: &mut Context<SplatRoot>,
) -> (Div, bool) {
    let page = &root.app.encounters;
    let choices = page.sides();
    let mut sides: Vec<_> = choices.names().map(str::to_owned).collect();
    if !side.is_empty() && !sides.iter().any(|known| known == side) {
        sides.push(side.to_owned());
    }
    let typed = page.typed(key, field);
    let other = typed.is_some() || root.pages.encounters.other_side.as_ref() == Some(&id);
    let options = kit::menu::side_options(sides)
        .map(|(side, words)| (Some(side), words))
        .chain([(None, "Other…".to_owned())]);
    let chosen = Some((!other).then(|| side.to_owned()));
    let (owner, opened) = (key.to_owned(), id.clone());
    let menu = kit::Dropdown::keyed(name_id(id.clone()), name, options, chosen)
        .width(px(144.0))
        .density(Density::Read)
        .on_select(kit::on_edit(
            cx,
            move |root: &mut SplatRoot, choice: &Option<String>| {
                let state = &mut root.pages.encounters;
                state.other_side = choice.is_none().then(|| opened.clone());
                state.focus_other_side.set(choice.is_none());
                if let Some(side) = choice {
                    root.app.encounters.type_in(&owner, field, None);
                    pick(&mut root.app.encounters, &owner, side);
                }
            },
        ));
    let row = kit::wrapping_row().gap(S).child(menu);
    if !other {
        return (row, false);
    }
    let owner = key.to_owned();
    let end = move |root: &mut SplatRoot, take: bool| {
        root.pages.encounters.other_side = None;
        let page = &mut root.app.encounters;
        let words = page
            .typed(&owner, field)
            .unwrap_or_default()
            .trim()
            .to_owned();
        page.type_in(&owner, field, None);
        if take && !words.is_empty() {
            pick(page, &owner, &words);
        }
    };
    let (enter, blur, escape) = (end.clone(), end.clone(), end);
    let text = typed.unwrap_or_default().to_owned();
    let row = row.w_full().child(
        div().flex_1().min_w(px(160.)).child(
            kit::TextField::new(name_id(format!("{id}:other")), text)
                .name(format!("Other side for {name}"))
                .placeholder("Side name")
                .focus(root.pages.encounters.focus_other_side.take())
                .on_change(on_row(key, cx, move |page, key, words: &str| {
                    page.type_in(key, field, Some(words.to_owned()));
                }))
                .on_enter(kit::on_act(cx, move |root| enter(root, true)))
                .on_blur(kit::on_act(cx, move |root| blur(root, true)))
                .on_escape(kit::on_act(cx, move |root| escape(root, false))),
        ),
    );
    (row, true)
}

/// Whether a side of the DM's own fights the party.
pub(super) fn hostility(
    root: &SplatRoot,
    id: String,
    table: Table,
    side: &str,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let page = &root.app.encounters;
    let hostile = page.hostility(table, side)?;
    let words = human_label(side);
    let choice = |label: String| {
        let side = side.to_owned();
        kit::Checkbox::new(name_id(format!("{id}:hostile")), label, hostile)
            .on_click(page_act(cx, move |page| {
                page.set_hostility(table, &side, !hostile)
            }))
    };
    let Some((owner, foe)) = page.owner_hostility(table, side) else {
        return Some(
            choice(format!("All members of {words} are hostile to the party")).into_any_element(),
        );
    };
    let role = if foe { "hostile" } else { "neutral" };
    let rule = format!("{owner} treats {words} as {role} to the party.");
    let label = format!("Treat {words} as hostile by default");
    let name = format!("{label}. {rule}");
    Some(
        kit::v_flex()
            .gap(XS)
            .child(kit::help(rule))
            .child(choice(label).name(name))
            .into_any_element(),
    )
}

// Another creature for a row whose own is gone.

/// The search, whether all rows with the same creature change, and the first result shown.
pub(super) type Replacing = (String, bool, usize);

fn replacement(
    root: &mut SplatRoot,
    table: Table,
    key: &str,
    packages: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    const PAGE: usize = 5;
    let id = |part: &str| name_id(format!("replacement-{part}:{key}"));
    let state = root.pages.encounters.replacing.get(key).cloned();
    let (query, all, start) = state.unwrap_or_else(|| (String::new(), true, 0));
    let page = &mut root.app.encounters;
    let Some(offer) = page.replacement_for(table, key) else {
        return div();
    };
    let same = offer.all_rows();
    let offer = Rc::new(offer);
    let (rows, start, total) = page.replacement_rows(&query, start, PAGE);
    let owner = key.to_owned();
    let choose = move |root: &mut SplatRoot, creature: Uuid| {
        if root.app.encounters.replace_creature(&offer, creature, all) {
            root.pages.encounters.replacing.remove(&owner);
        }
    };
    let picker = name_id(format!("replacement-choice:{key}:{start}:{query}"));
    let names: Vec<_> = rows.iter().map(|row| row.id.to_string()).collect();
    let active = active_choice(root, &picker, &names, true);
    let ids: Vec<_> = rows
        .iter()
        .map(|row| row.unavailable.is_none().then_some(row.id))
        .collect();
    let turn = |edit: fn(&mut Replacing, usize)| {
        let owner = key.to_owned();
        move |root: &mut SplatRoot, to: &usize| {
            let state = root.pages.encounters.replacing.entry(owner.clone());
            edit(state.or_insert_with(|| (String::new(), true, 0)), *to);
        }
    };
    let owner = key.to_owned();
    let none = (total == 0).then(|| kit::NoMatches::new(id("search"), "creatures", &query));
    let field = kit::TextField::new(id("search"), query)
        .search()
        .name("Replacement creature")
        .clearable(id("clear"), "Clear replacement search")
        .placeholder("Choose another creature…")
        .on_change(kit::on_edit(
            cx,
            move |root: &mut SplatRoot, words: &str| {
                let state = &mut root.pages.encounters.replacing;
                state.insert(owner.clone(), (words.to_owned(), all, 0));
            },
        ));
    let use_it = choose.clone();
    let pick = move |root: &mut SplatRoot, at: Option<usize>| {
        if let Some(id) = at.and_then(|at| ids[at]) {
            use_it(root, id);
        }
    };
    let field = picker_keys(field, picker, names, true, pick, cx);
    let mut block = kit::v_flex().gap(XS).pb(S).child(field).children(none);
    if packages {
        block = block.child(packages_link(id("packages"), cx));
    }
    if total > PAGE {
        let end = start + rows.len();
        let turn = kit::on_edit(cx, turn(|state, to| state.2 = to));
        let (back, next) = (start.checked_sub(PAGE), (end < total).then_some(end));
        block = block.child(
            kit::Pager::new(name_id(format!("replacements:{key}")), back, next)
                .count(format!("{}–{end} of {total}", start + 1))
                .icons("replacements", turn),
        );
    }
    if let Some(same) = same {
        let words = format!("Replace {same}");
        let tick = kit::Checkbox::new(id("all"), words, all);
        let flip = turn(|state, _| state.1 ^= true);
        block = block.child(tick.on_click(press(cx, move |root| flip(root, &0))));
    }
    for (at, row) in rows.into_iter().enumerate() {
        let (creature, choose) = (row.id, choose.clone());
        let on = active == Some(at);
        let title = kit::body_text(row.name.clone());
        let name = match &row.file {
            Some(file) => kit::text::file_hint(colors().muted, file, "", Some(title)),
            None => kit::flex_row()
                .items_baseline()
                .gap(XS)
                .child(title)
                .children(row.source.clone().map(kit::secondary_text)),
        };
        let button =
            kit::Button::quiet(name_id(format!("replacement-use:{key}:{creature}")), "Use")
                .name(format!("Use {}", row.choice_name()))
                .selected(on)
                .density(Density::Read)
                .blocked(row.unavailable.clone())
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    choose(root, creature)
                }));
        let words = kit::v_flex()
            .flex_1()
            .min_w_0()
            .child(name)
            .child(finder::stats(&row));
        block = block.child(
            kit::h_flex()
                .gap(L)
                .min_h(Density::Scan.row())
                .children(choice_mark(root, on))
                .child(words)
                .child(button),
        );
    }
    block
}

pub(super) fn packages_link(id: ElementId, cx: &mut Context<SplatRoot>) -> kit::Link {
    kit::Link::new(id, "Open Campaign packages").on_click(app_act(cx, |app| {
        app.open_campaign(crate::CampaignTab::Packages)
    }))
}

/// What stops a save or a start, with the way to the row.
pub(super) fn fault_button(
    fault: &Fault,
    narrow: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Button> {
    use splat_encounters_ui::encounters::At;
    let button = |words: &'static str| {
        kit::Button::quiet("review-encounter-choice", words).density(Density::Read)
    };
    let (words, key) = match &fault.at {
        At::Group(id) => {
            let id = *id;
            // Beside Lookup, leave room for both the instruction and the card number.
            let show = if narrow {
                button("Show").compact().name("Show group")
            } else {
                button("Show group")
            };
            return Some(show.on_click(page_act(cx, move |page| {
                page.pane = NarrowPane::Roster;
                page.focus_group = Some(id);
            })));
        }
        At::Row(key) => ("Show the row", key.clone()),
        At::Replace(key) => ("Choose replacement", key.clone()),
        _ => return None,
    };
    Some(
        button(words).on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            open(root, &key)
        })),
    )
}

/// The frame of a group's card: strong while it takes the creatures the DM adds.
pub(super) fn card(adding: bool, empty: bool) -> Div {
    let c = colors();
    let (width, color) = match adding {
        true => (crate::gui::theme::FOCUS_WIDTH, c.accent),
        false => (HAIRLINE_WIDTH, c.rule),
    };
    kit::v_flex()
        .gap(XS)
        .px(S + crate::gui::theme::FOCUS_WIDTH - width)
        .py((if empty { XS } else { S }) + crate::gui::theme::FOCUS_WIDTH - width)
        .rounded(crate::gui::theme::RADIUS_CONTROL)
        .border(width)
        .border_color(color)
}
