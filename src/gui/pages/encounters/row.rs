//! The rows of a roster and of a group's members, and the form of the open one.

use super::*;
use crate::design::reader::human_label;
use crate::gui::theme::{Density, FORM_WIDTH, HAIRLINE_WIDTH, L, TypeExt};
use gpui::px;
use splat_content::content::overrides::{Change, MAX_NAME, Overrides, same_condition};
use splat_encounters_ui::encounter_run::change_preview;
use splat_encounters_ui::encounters::{
    CreatureField, Fact, Fault, RowLine, RowMove, STATS, Stat, Table,
};

const LABEL_WIDTH: Pixels = px(120.0);
const STAT_WELL: Pixels = px(56.0);

fn label(words: impl Into<SharedString>) -> Div {
    let words = kit::secondary_text(words);
    div().w(LABEL_WIDTH).flex_none().child(words)
}

fn labelled(words: &'static str, field: impl IntoElement) -> Div {
    kit::wrapping_row().gap(S).child(label(words)).child(field)
}

fn wrong(words: impl Into<SharedString>) -> kit::Message {
    kit::Message::new(kit::Tone::Error, words).small()
}

/// A row on its way to another place in its table.
#[derive(Clone)]
struct Dragged {
    table: Table,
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

fn toggle(root: &mut SplatRoot, key: &str) {
    let page = &mut root.app.encounters;
    page.toggle_row(key);
    let state = &mut root.pages.encounters;
    state.focus = None;
    if page.expanded.is_some() && page.typed(key, "effect").is_some() {
        state.focus = Some((key.to_owned(), "effect"));
        return;
    }
    if page.expanded.is_some() {
        state.focus = Some((key.to_owned(), "name"));
    }
    state.reveal = Some(key.to_owned());
}

/// Open the form of a row, whatever is open now.
pub(super) fn open(root: &mut SplatRoot, key: &str) {
    root.app.encounters.pane = NarrowPane::Roster;
    root.app.encounters.expanded = None;
    toggle(root, key);
}

fn facts(parts: &[Fact], more: bool) -> Div {
    let c = colors();
    let mut line = kit::wrapping_row()
        .items_baseline()
        .min_w_0()
        .ty(Type::Small)
        .text_color(c.muted);
    for (at, (words, color, bloodied)) in parts.iter().enumerate() {
        let part = if *bloodied {
            let status = kit::Status::new(icons::BLOODIED, words.clone(), c.hp.bloodied);
            div().child(kit::status(&status))
        } else {
            let part = div().text_color(crate::gui::theme::color(*color));
            #[cfg(test)]
            let part = kit::shown_text(part, words);
            part.child(words.clone())
        };
        let gap = (at + 1 < parts.len() || more).then(|| div().flex_none().child(" · "));
        line = line.child(kit::flex_row().min_w_0().child(part).children(gap));
    }
    line
}

pub(super) fn row(
    root: &mut SplatRoot,
    table: Table,
    line: &RowLine,
    (at, count): (usize, usize),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let key = &line.key;
    let id = |part: &str| name_id(format!("roster-{part}:{key}"));
    let act = |cx: &mut Context<SplatRoot>, act: fn(&mut Encounters, &str)| {
        let key = key.clone();
        super::press(cx, move |root| act(&mut root.app.encounters, &key))
    };
    let press = |cx: &mut Context<SplatRoot>| {
        let key = key.clone();
        super::press(cx, move |root| toggle(root, &key))
    };
    let open = root.app.encounters.expanded.as_deref() == Some(key.as_str());
    let needs_cr = line.needs_cr && table == Table::Roster;

    let mut detail = facts(
        &line.facts,
        line.gone.is_some() || needs_cr || line.changed.is_some(),
    );
    if let Some(gone) = &line.gone {
        let tone = if gone.error {
            kit::Tone::Error
        } else {
            kit::Tone::Warning
        };
        let (icon, color) = tone.parts_in(c.result);
        detail = detail
            .child(small_icon(icon, color).mr(XS))
            .child(kit::text(Type::Small, color, gone.words.clone()));
    }
    if needs_cr {
        let link = kit::Link::new(id("set-cr"), "Set CR")
            .small()
            .name(format!("Set the CR of {}", line.name))
            .on_click(act(cx, |page, key| {
                page.make_it_yours(key, CreatureField::Cr)
            }));
        detail = detail
            .child(small_icon(icons::WARN, c.result.warning).mr(XS))
            .child(div().text_color(c.result.warning).child("XP not known"))
            .child(" · ")
            .child(link)
            .children(line.changed.is_some().then_some(" · "));
    }
    if let Some(changed) = &line.changed {
        let link = kit::Link::new(id("change"), changed.clone()).small();
        detail = detail
            .child(small_icon(icons::CHANGED, c.muted).mr(XS))
            .child(link.on_click(press(cx)));
    }
    let title = line.title();
    let drag = Dragged {
        table,
        key: key.clone(),
        at,
    };
    let text = kit::v_flex()
        .id(id("drag"))
        .flex_1()
        .min_w_0()
        .child(kit::text::one_line(Type::Strong, c.text, title.clone()))
        .child(detail);
    let ghost = kit::drag::Ghost::new(icons::DRAG, title);
    let text = kit::drag::source(text, Some((drag.clone(), ghost)));
    let text = kit::target(text, format!("Drag row {}", at + 1));

    let counted = line.can_repeat || line.count > 1 || table != Table::Roster;
    let counted = counted && !(table == Table::Roster && line.party);
    let stepper = counted.then(|| {
        let most = match table {
            Table::Roster if !line.can_repeat => line.count,
            _ => splat_content::content::encounter_group::MAX_COUNT,
        };
        let changing = key.clone();
        let change = kit::on_edit(cx, move |root: &mut SplatRoot, count| {
            root.app.encounters.set_count(&changing, count);
        });
        let name = format!("How many of {}", line.name);
        kit::Stepper::new(id("count"), name, line.count as i64, 1..=most as i64)
            .well(kit::stepper::well_for(window, 3))
            .grouped()
            .review(root.app.encounters.typed(key, "count"), change)
    });

    let edit = if line.gone.is_some() {
        "Replace…"
    } else {
        "Edit"
    };
    let action = match line.gone.as_ref().and_then(|gone| gone.repair.clone()) {
        Some((label, path)) => {
            let repair = crate::requests::LibraryRepair::file(path);
            kit::Button::quiet(id("repair"), label).on_click(kit::clicked(
                cx,
                move |root: &mut SplatRoot| {
                    let slot = crate::requests::OPEN_LIBRARY_REPAIR;
                    root.ctx.set(slot, repair.clone());
                },
            ))
        }
        None => {
            let handle = kit::focus::own_handle(&id("edit"), window, cx);
            let page = &mut root.app.encounters;
            if page.row_focus.take_if(|focus| focus == key).is_some() {
                window.focus(&handle, cx);
                root.pages.encounters.reveal = Some(key.clone());
            }
            let act = edit.trim_end_matches('…');
            let (label, name) = match open {
                true => ("Done", "Done with changes".to_owned()),
                false => (edit, format!("{act} {}", line.name)),
            };
            kit::Button::quiet(id("edit"), label)
                .name(name)
                .track(&handle)
                .hint("Alt+Up or Alt+Down moves this row.")
                .on_click(press(cx))
        }
    };
    let action = action.density(Density::Read);

    let mut items = Vec::new();
    if !open && line.gone.as_ref().is_none_or(|gone| gone.repair.is_none()) {
        items.push(kit::MenuItem::new(edit).on_click(press(cx)));
    }
    if let Some(creature) = line.creature {
        let peek = kit::clicked(cx, move |root: &mut SplatRoot| {
            root.app.encounters.peek = Some(creature);
        });
        items.push(kit::MenuItem::new("Open in Lookup").on_click(peek));
    }
    for (up, edge) in [(true, at == 0), (false, at + 1 == count)] {
        let to = if up { RowMove::Up } else { RowMove::Down };
        let key = key.clone();
        items.push(
            kit::key_list::move_at_edge(up, edge)
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    root.app.encounters.move_row(&key, &to)
                })),
        );
    }
    if line.can_repeat {
        let copy = act(cx, |page, key| page.duplicate_row(key));
        items.push(kit::MenuItem::new("Duplicate").on_click(copy));
    }
    if let Some(own) = line.own.filter(|_| table == Table::Roster) {
        let words = if own {
            "Edit creature"
        } else {
            "Make it yours"
        };
        let make = act(cx, |page, key| page.make_it_yours(key, CreatureField::Hp));
        items.push(kit::MenuItem::new(words).on_click(make));
    }
    let remove = act(cx, |page, key| page.remove_row(key));
    items.push(
        kit::MenuItem::new("Remove")
            .rule_before()
            .removal()
            .on_click(remove),
    );

    let facts = kit::h_flex()
        .flex_1()
        .min_w_0()
        .gap(S)
        .children(stepper)
        .child(text);
    let mut block = kit::v_flex()
        .child(
            kit::h_flex()
                .gap(S)
                .min_h(Density::Scan.row())
                .py(XS)
                .child(kit::target(facts, format!("Facts of row {}", at + 1)))
                .child(div().flex_none().child(action))
                .child(row_menu(id("menu"), &line.name, items)),
        )
        .children(line.fault.clone().map(wrong));
    if open {
        block = if line.gone.is_some() {
            let packages = line.gone.as_ref().is_some_and(|gone| gone.check_packages);
            block.child(replacement(root, line, packages, cx))
        } else {
            block.child(form(root, table, line, window, cx))
        };
        block = block.child(kit::rule());
    }
    let page = &mut root.app.encounters;
    let added = page.row_added.take_if(|added| added == key).is_some();
    let state = &mut root.pages.encounters;
    let shown = added || state.reveal.take_if(|reveal| reveal == key).is_some();
    let block = place(block.id(id("drop")), drag, open, cx);
    kit::reveal::revealed(block, shown.then_some(Align::Least))
}

/// The row as a drop target, with the keys that move it and close its form.
fn place(
    block: gpui::Stateful<Div>,
    row: Dragged,
    open: bool,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let (key, table, at) = (row.key.clone(), row.table, row.at);
    let accepts = move |drag: &Dragged| drag.table == table && drag.at != at;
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
        let stroke = &event.keystroke;
        if kit::menu::any_open(window, cx) {
            return;
        }
        let escape = stroke.key == "escape" && !stroke.modifiers.modified();
        let page = &mut root.app.encounters;
        if open
            && escape
            && !kit::field::clears_on_escape(window)
            && root.pages.encounters.other_side.is_none()
        {
            page.expanded = None;
        } else if let Some(up) = kit::key_list::move_up(event, cx) {
            page.move_row(&row.key, if up { &RowMove::Up } else { &RowMove::Down });
        } else {
            return;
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
    if table == Table::Roster {
        let owner = key.clone();
        let side = side_choice(
            root,
            (format!("roster-side:{key}"), key, "side", "Side"),
            &row.side,
            move |root, side| root.app.encounters.set_side(&owner, side),
            cx,
        );
        let owner = key.clone();
        let group = row.extra.get("initiative_group");
        let group = group.and_then(|group| group.as_str()).unwrap_or_default();
        let group = kit::TextField::new(name_id(format!("roster-group:{key}")), group.to_owned())
            .name("Initiative group (optional)")
            .placeholder("Optional")
            .width(LABEL_WIDTH)
            .on_change(kit::on_edit(
                cx,
                move |root: &mut SplatRoot, words: &str| {
                    root.app.encounters.set_initiative_group(&owner, words);
                },
            ));
        column = column
            .child(labelled("Side", side))
            .children(hostility(
                root,
                format!("roster-side:{key}"),
                table,
                &row.side,
                cx,
            ))
            .child(labelled("Initiative group", group));
    }
    let title = format!("Changes for {}", line.name);
    column = column.child(
        kit::h_flex()
            .min_h(Density::Read.control())
            .child(kit::text::group_label(title, 0)),
    );
    let values = match &now.values {
        Ok(values) => values,
        Err(error) => {
            let repair = "Repair it in Library → Campaign only.";
            return column.child(wrong(format!("{error} {repair}")));
        }
    };
    let changed = values.side.as_deref();
    if changed.is_some() || table != Table::Roster {
        let side = changed.unwrap_or(&now.base.side);
        let owner = key.clone();
        let choice = side_choice(
            root,
            (
                format!("changes-side:{key}"),
                key,
                "changed side",
                "Changed side",
            ),
            side,
            move |root, side| {
                let side = side.trim().to_lowercase();
                let side = (!side.is_empty()).then_some(side);
                root.app
                    .encounters
                    .change(&owner, |values| values.side = side);
            },
            cx,
        );
        let owner = key.clone();
        let same = kit::Button::quiet(
            id("same-side"),
            if table == Table::Roster {
                "Same as row"
            } else {
                "Same as group"
            },
        );
        let same =
            same.density(Density::Read)
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    root.app
                        .encounters
                        .change(&owner, |values| values.side = None);
                }));
        let hostile = changed
            .and_then(|side| hostility(root, format!("changes-side:{key}"), table, side, cx));
        column = column
            .child(labelled("Side", choice).children(changed.map(|_| same)))
            .children(hostile);
    }
    let typed = page_typed(root, key, "name");
    let name = typed
        .clone()
        .or_else(|| values.name.clone())
        .unwrap_or_default();
    let hint = now.base.name.clone();
    let owner = key.clone();
    let rename = move |root: &mut SplatRoot, words: &str| {
        root.app.encounters.rename_row(&owner, words);
    };
    column = column
        .child(text_row(
            id("Display name"),
            "Display name",
            name,
            hint,
            focus == Some("name"),
            rename,
            cx,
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
        let (drawn, fault) = stat_row(root, key, stat, values, &now.base, cx);
        faulty |= fault;
        column = column.child(drawn);
        if stat.key == "max_hp" && table == Table::Roster {
            column = column.child(starting(root, key, cx));
        }
    }
    if let Some(error) = now.wrong.as_ref().filter(|_| !faulty) {
        column = column.child(wrong(error.clone()));
    }
    if !now.linked || !values.conditions.is_empty() {
        let focus = focus == Some("effect");
        column = column.child(conditions(root, key, &values.conditions, focus, cx));
    }
    let owner = key.clone();
    let note = values.note.clone().unwrap_or_default();
    let hint = "Why this creature differs";
    let write = move |root: &mut SplatRoot, words: &str| {
        let note = (!words.trim().is_empty()).then(|| words.to_owned());
        root.app
            .encounters
            .change(&owner, |values| values.note = note);
    };
    column = column.child(text_row(
        id("Note"),
        "Note",
        note,
        hint.into(),
        false,
        write,
        cx,
    ));
    let loot = loot::list(root, key, &line.name, false, window, cx);
    let loot = div().max_w(FORM_WIDTH + px(160.0)).pt(S).child(loot);
    column.child(loot)
}

fn page_typed(root: &SplatRoot, key: &str, field: &str) -> Option<String> {
    root.app.encounters.typed(key, field).map(str::to_owned)
}

fn text_row(
    id: ElementId,
    label: &'static str,
    value: String,
    hint: String,
    focus: bool,
    write: impl Fn(&mut SplatRoot, &str) + 'static,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let field = kit::TextField::new(id, value)
        .name(label)
        .placeholder(hint)
        .focus_selected(focus)
        .on_change(kit::on_edit(cx, write));
    labelled(label, div().w(px(320.0)).min_w(LABEL_WIDTH).child(field))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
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
        root.app.encounters.change_stat(&owner, stat, value);
    });
    let name = format!("{}: how it changes", stat.label);
    let menu = kit::Dropdown::keyed(id("how"), name, hows, Some(how))
        .width(px(86.0))
        .density(Density::Read)
        .on_select(choose);
    let mut line = labelled(stat.label, menu);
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
        let owner = key.to_owned();
        let stepper = kit::Stepper::new(id(word), format!("{}: {word}", stat.label), number, range)
            .well(STAT_WELL)
            .review(
                typed.map(|(_, words)| words),
                kit::on_edit(
                    cx,
                    move |root: &mut SplatRoot, value: &Result<i64, String>| {
                        let value = Some((set, value.clone()));
                        root.app.encounters.change_stat(&owner, stat, value);
                    },
                ),
            );
        line = line.child(if set { stepper } else { stepper.change() });
    }
    let fault = resolved.err();
    let preview = alone.rows(base).first().map(change_preview);
    let below = |element: AnyElement| div().pl(LABEL_WIDTH + S).child(element);
    let block = kit::v_flex()
        .gap(XS)
        .child(line)
        .children(
            preview
                .filter(|_| fault.is_none())
                .map(|words| below(kit::secondary_text(words).into_any_element())),
        )
        .children(
            fault
                .clone()
                .map(|words| below(wrong(words).into_any_element())),
        );
    (block, fault.is_some())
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
        let blocked = (now.is_none() && next.is_none()).then_some("Set Maximum HP first.");
        let owner = key.to_owned();
        let on = now.is_some() || page.typed(key, field).is_some();
        let tick = kit::Checkbox::new(
            name_id(format!("roster-value:{field}:{key}")),
            value.label,
            on,
        )
        .blocked(blocked)
        .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            let next = next.map(Ok);
            root.app
                .encounters
                .set_starting(&owner, field, next.as_ref());
        }));
        let owner = key.to_owned();
        let stepper = now.map(|now| {
            let id = name_id(format!("roster-number:{field}:{key}"));
            kit::Stepper::new(id, value.label, now, 0..=i64::MAX)
                .well(px(64.0))
                .review(
                    page.typed(key, field),
                    kit::on_edit(cx, move |root: &mut SplatRoot, number| {
                        root.app
                            .encounters
                            .set_starting(&owner, field, Some(number));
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
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let toggle = |cx: &mut Context<SplatRoot>, name: String| {
        let key = key.to_owned();
        super::press(cx, move |root| {
            root.app.encounters.toggle_condition(&key, &name);
        })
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
            .any(|condition| same_condition(condition, name));
        let id = name_id(format!("changes-condition:{name}:{key}"));
        let button = kit::Button::quiet(id, name)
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
        .filter(|c| !known().any(|name| same_condition(c, name)))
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
    let typed = page_typed(root, key, "effect").unwrap_or_default();
    let waits = typed.trim().is_empty().then_some("Type an effect first.");
    let owner = key.to_owned();
    let add = move |root: &mut SplatRoot| {
        let page = &mut root.app.encounters;
        let words = page
            .typed(&owner, "effect")
            .unwrap_or_default()
            .trim()
            .to_owned();
        let changes = page.changing(&owner).and_then(|now| now.values.ok());
        let there = changes.is_some_and(|c| c.conditions.iter().any(|c| same_condition(c, &words)));
        if !words.is_empty() && !there {
            page.toggle_condition(&owner, &words);
        }
        page.type_in(&owner, "effect", None);
    };
    let owner = key.to_owned();
    let field = kit::TextField::new(name_id(format!("changes-other-effect:{key}")), typed)
        .name("Other effect")
        .focus(focus)
        .clearable(name_id(format!("clear-effect:{key}")), "Clear effect")
        .placeholder("Other effect…")
        .on_change(kit::on_edit(
            cx,
            move |root: &mut SplatRoot, words: &str| {
                let words = (!words.is_empty()).then(|| words.to_owned());
                root.app.encounters.type_in(&owner, "effect", words);
            },
        ))
        .on_enter(kit::on_act(cx, add.clone()));
    let button = kit::Button::secondary(name_id(format!("changes-other-effect-add:{key}")), "Add")
        .density(Density::Read)
        .blocked(waits)
        .on_click(kit::clicked(cx, add));
    let field = div().flex_1().child(field);
    let line = kit::h_flex().gap(XS).max_w(FORM_WIDTH);
    let line = line.child(field).child(button);
    column.child(kit::reveal::revealed(line, focus.then_some(Align::Least)))
}

/// A side by menu, or typed after `Other…`. `field`: where the draft keeps the half-typed name.
pub(super) fn side_choice(
    root: &SplatRoot,
    (id, key, field, name): (String, &str, &'static str, &'static str),
    side: &str,
    pick: impl Fn(&mut SplatRoot, &str) + Clone + 'static,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let page = &root.app.encounters;
    let mut sides = vec!["party".to_owned(), "enemies".to_owned()];
    for other in page
        .sides()
        .chain([side])
        .filter(|side| !side.trim().is_empty())
    {
        if !sides.iter().any(|known| known == other) {
            sides.push(other.to_owned());
        }
    }
    let typed = page.typed(key, field);
    let other = typed.is_some() || root.pages.encounters.other_side.as_ref() == Some(&id);
    let options = kit::menu::side_options(sides)
        .map(|(side, words)| (Some(side), words))
        .chain([(None, "Other…".to_owned())]);
    let chosen = Some((!other).then(|| side.to_owned()));
    let (choose, owner, opened) = (pick.clone(), key.to_owned(), id.clone());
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
                    choose(root, side);
                }
            },
        ));
    let row = kit::wrapping_row().gap(S).child(menu);
    if !other {
        return row;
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
            pick(root, &words);
        }
    };
    let (enter, blur, escape) = (end.clone(), end.clone(), end);
    let owner = key.to_owned();
    let text = typed.unwrap_or_default().to_owned();
    row.child(
        kit::TextField::new(name_id(format!("{id}:other")), text)
            .name(format!("Other side for {name}"))
            .placeholder("Side name")
            .width(px(96.0))
            .focus(root.pages.encounters.focus_other_side.take())
            .on_change(kit::on_edit(
                cx,
                move |root: &mut SplatRoot, words: &str| {
                    let words = Some(words.to_owned());
                    root.app.encounters.type_in(&owner, field, words);
                },
            ))
            .on_enter(kit::on_act(cx, move |root| enter(root, true)))
            .on_blur(kit::on_act(cx, move |root| blur(root, true)))
            .on_escape(kit::on_act(cx, move |root| escape(root, false))),
    )
}

/// Whether a side of the DM's own fights the party.
pub(super) fn hostility(
    root: &SplatRoot,
    id: String,
    table: Table,
    side: &str,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Checkbox> {
    let hostile = root.app.encounters.hostility(table, side)?;
    let words = human_label(side);
    let words = format!("All members of {words} are hostile to the party");
    let side = side.to_owned();
    let tick = kit::Checkbox::new(name_id(format!("{id}:hostile")), words, hostile);
    Some(tick.on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
        root.app.encounters.set_hostility(table, &side, !hostile);
    })))
}

// Another creature for a row whose own is gone.

fn replacement(
    root: &mut SplatRoot,
    line: &RowLine,
    packages: bool,
    cx: &mut Context<SplatRoot>,
) -> Div {
    const PAGE: usize = 5;
    let key = &line.key;
    let id = |part: &str| name_id(format!("replacement-{part}:{key}"));
    let state = root.pages.encounters.replacing.get(key).cloned();
    let (query, all, start) = state.unwrap_or_else(|| (String::new(), true, 0));
    let page = &mut root.app.encounters;
    let (rows, start, total) = page.replacement_rows(&query, start, PAGE);
    let same = page.missing_rows(key);
    let owner = key.clone();
    let choose = move |root: &mut SplatRoot, creature: Uuid| {
        root.app.encounters.replace_creature(&owner, creature, all);
        root.pages.encounters.replacing.remove(&owner);
    };
    let picker = name_id(format!("replacement-choice:{key}:{start}:{query}"));
    let names: Vec<_> = rows.iter().map(|row| row.id.to_string()).collect();
    let active = active_choice(root, &picker, &names, true);
    let ids: Vec<_> = rows
        .iter()
        .map(|row| row.unavailable.is_none().then_some(row.id))
        .collect();
    let owner = key.clone();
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
    let mut block = kit::v_flex().gap(XS).pb(S).child(field);
    if total == 0 {
        block = block.child(kit::help(crate::design::no_matches("creatures")));
    }
    if packages {
        block = block.child(packages_link(id("packages"), cx));
    }
    if total > PAGE {
        let end = start + rows.len();
        let owner = key.clone();
        let turn = kit::on_edit(cx, move |root: &mut SplatRoot, &target| {
            let state = root.pages.encounters.replacing.entry(owner.clone());
            state.or_insert_with(|| (String::new(), true, 0)).2 = target;
        });
        let (back, next) = (start.checked_sub(PAGE), (end < total).then_some(end));
        block = block.child(
            kit::Pager::new(name_id(format!("replacements:{key}")), back, next)
                .count(format!("{}–{end} of {total}", start + 1))
                .icons("replacements", turn),
        );
    }
    if same > 1 {
        let owner = key.clone();
        let words = format!("Replace all {same} {} rows", line.name);
        let tick = kit::Checkbox::new(id("all"), words, all);
        block = block.child(tick.on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            let state = root.pages.encounters.replacing.entry(owner.clone());
            state.or_insert_with(|| (String::new(), true, 0)).1 ^= true;
        })));
    }
    for (at, row) in rows.into_iter().enumerate() {
        let (creature, choose) = (row.id, choose.clone());
        let on = active == Some(at);
        let source = row.source.clone().map(kit::secondary_text);
        let name = kit::flex_row()
            .items_baseline()
            .gap(XS)
            .child(kit::body_text(row.name.clone()))
            .children(source);
        let button =
            kit::Button::quiet(name_id(format!("replacement-use:{key}:{creature}")), "Use")
                .name(format!("Use {}", row.name))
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
    kit::Link::new(id, "Open Campaign packages")
        .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
            root.ctx.set(crate::requests::OPEN_CAMPAIGN_PACKAGES, true)
        }))
}

/// What stops a save or a start, with the way to the row.
pub(super) fn fault_button(fault: &Fault, cx: &mut Context<SplatRoot>) -> Option<kit::Button> {
    use splat_encounters_ui::encounters::At;
    let (words, key) = match &fault.at {
        At::Row(key) => ("Show the row", key.clone()),
        At::Replace(key) => ("Choose replacement", key.clone()),
        _ => return None,
    };
    let button = kit::Button::quiet("review-encounter-choice", words).density(Density::Read);
    Some(
        button.on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            open(root, &key)
        })),
    )
}

/// The frame of a group's card: strong while it takes the creatures the DM adds.
pub(super) fn card(adding: bool) -> Div {
    let c = colors();
    let (width, color) = match adding {
        true => (crate::gui::theme::FOCUS_WIDTH, c.accent),
        false => (HAIRLINE_WIDTH, c.rule),
    };
    kit::v_flex()
        .gap(XS)
        .p(S + crate::gui::theme::FOCUS_WIDTH - width)
        .rounded(crate::gui::theme::RADIUS_CONTROL)
        .border(width)
        .border_color(color)
}
