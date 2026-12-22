//! Add to fight: a creature to find or make up, the party that is not here, and the groups.
use super::{on_run, on_run_plain, on_value, run_field};
use crate::design::memo::Revision;
use crate::encounter_run::ad_hoc::{AdHoc, ArrivalFocus};
use crate::encounter_run::{Field, FocusTarget, Run, RunGroup};
use crate::gui::kit::WithTooltip;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    Window, div, prelude::*, px,
};
use theme::{Density, Type, TypeFace, colors};
use uuid::Uuid;

const CREATURE: &str = "run-creature-search";
const TOTAL: Pixels = px(72.0);

/// Open Add to fight, with the keyboard in the search unless a creature is under way.
pub(super) fn open(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let run = root.app.encounters.run_mut();
    if let Some(run) = run.filter(|run| run.takes_arrivals()) {
        run.show_arrivals();
        if !run.ad_hoc.has_input() {
            kit::picker::open(CREATURE, window, cx);
        }
        cx.notify();
    }
}

struct Creatures;

impl kit::PickerSource<SplatRoot> for Creatures {
    type Key = usize;
    type Matches = Vec<usize>;
    type Revision = Option<Revision>;

    fn revision(&self, root: &SplatRoot) -> Self::Revision {
        Some(root.app.encounters.run()?.creatures.rows().revision())
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Vec<usize> {
        let run = root.app.encounters.run();
        run.map_or_else(Vec::new, |run| run.creatures.find(words))
    }

    fn count(&self, found: &Vec<usize>) -> usize {
        found.len()
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Vec<usize>,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<usize>> {
        let Some(run) = root.app.encounters.run() else {
            return Vec::new();
        };
        let rows = found.get(range).unwrap_or_default().iter();
        rows.filter_map(|&key| {
            let creature = run.creatures.rows().get(key)?;
            Some(kit::PickerRow {
                key,
                words: creature.entry.name.clone().into(),
                detail: Some(kit::picker::Detail::Words(creature.detail.clone().into())),
            })
        })
        .collect()
    }

    fn position(&self, _: &SplatRoot, _: &Vec<usize>, _: &usize) -> Option<usize> {
        None
    }
}

pub(super) fn render(
    run: &Run,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let block = theme::LIST_MEASURE.min(room);
    let focus = match run.page.focus {
        Some(FocusTarget::Arrival(target)) => Some(target),
        _ => None,
    };
    let offer = &run.arrival_offer;
    let mut column = kit::v_flex()
        .w(block)
        .gap(theme::XS)
        .pb(theme::XS)
        .child(creature_form(run, block, focus, window, cx))
        .child(kit::rule())
        .children(party_to_join(run, cx))
        .child(kit::text::group_label("Encounter groups", offer.len()));
    let Some(groups) = &run.groups else {
        let words = "This campaign’s groups have not loaded yet. If this stays, the Encounters page says why.";
        let words = kit::text(Type::Body, colors().muted, words);
        return vec![column.child(words).into_any_element()];
    };
    if groups.is_empty() {
        let new = kit::Button::quiet("run-new-group", "New group")
            .opens_form()
            .density(Density::Read)
            .on_click(on_run(cx, |run| new_group(run, String::new())));
        let words = kit::secondary_text("No groups yet. Make one on Encounters with");
        let line = kit::wrapping_row().gap(theme::XS).child(words).child(new);
        return vec![column.child(line).into_any_element()];
    }
    if !offer.sections().is_empty() {
        column = column.child(kit::help("Drag a group to the roster, or use Add."));
    }
    let choices = kit::picker::Indexed::new(|root: &SplatRoot| {
        let offer = &root.app.encounters.run()?.arrival_offer;
        Some((offer.serial, offer.choices.as_ref()))
    });
    let find = kit::Picker::new(
        "run-arrival-find-group",
        "Find a group",
        choices.place_label("Group"),
        cx,
    )
    .search_name("Search groups")
    .initial_search(run.page.group_search.clone())
    .create("New group")
    .placeholder("Find a group…")
    .width(block)
    .on_pick(|root, pick, _, cx| {
        if let Some(run) = root.app.encounters.run_mut() {
            match pick {
                kit::picker::Pick::Row(id) => {
                    run.page.group_search.clear();
                    run.pick_group(id);
                }
                kit::picker::Pick::Create(name) => new_group(run, name),
                kit::picker::Pick::Clear => {}
            }
        }
        cx.notify();
        kit::Answer::Took
    });
    column = column.child(find);
    for (heading, groups) in offer.sections() {
        column = column.child(kit::group_heading(heading, groups.len(), false));
        for group in groups {
            let wanted = focus == Some(ArrivalFocus::Group(group.id));
            let row = group_row(run, group, wanted, cx);
            let align = wanted.then_some(kit::reveal::Align::Least);
            column = column
                .child(kit::reveal::revealed(row, align))
                .child(kit::rule());
        }
    }
    vec![column.into_any_element()]
}

fn new_group(run: &mut Run, name: String) {
    run.page.group_search = name;
    run.page.wants_new_group = true;
}

fn party_to_join(run: &Run, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let joins = run.members_to_join();
    if joins.is_empty() {
        return None;
    }
    let heading = kit::group_heading("Party not in the fight", joins.len(), false);
    let mut column = kit::v_flex().gap(theme::XS).child(heading);
    for join in joins {
        let id = join.member.entry.id;
        let name = join.member.entry.name.clone();
        let add = move |root: &mut SplatRoot| {
            let carry = root.app.encounters.carry.clone();
            if let Some(run) = root.app.encounters.run_mut() {
                run.member_joins(id, carry.as_ref());
            }
        };
        let absent = join.absent.is_some();
        let missing = join
            .absent
            .is_none_or(|index| run.state().participants[index].initiative.is_none());
        let (status, action) = if absent {
            let id = ElementId::Name(format!("run-member-present-{id}").into());
            let button = kit::Button::quiet(id, "Mark present")
                .name(format!("Mark {name} present"))
                .density(Density::Read);
            ("Absent in this fight", button)
        } else {
            let id = ElementId::Name(format!("run-member-add-{id}").into());
            let name = format!("Add {name} to the initiative list");
            ("Not in this fight", kit::Button::row_add(id).name(name))
        };
        let total = missing.then(|| {
            let key = id.to_string();
            let field = ElementId::Name(format!("run-member-total-{id}").into());
            let field = total_field(run, field, key, cx)
                .placeholder(if absent { "Last" } else { "Roll" })
                .name(format!("Initiative total for {name}"))
                .on_enter(kit::on_act(cx, add));
            kit::h_flex()
                .gap(theme::XS)
                .child(kit::secondary_text("Initiative"))
                .child(run_field(field).w(TOTAL).flex_none())
        });
        let words = kit::v_flex()
            .flex_1()
            .min_w(px(120.0))
            .child(kit::text::one_line(Type::Strong, colors().text, name))
            .child(kit::secondary_text(status));
        column = column.child(
            kit::h_flex()
                .flex_wrap()
                .gap(theme::XS)
                .child(words)
                .children(total)
                .child(action.on_click(kit::clicked(cx, add))),
        );
    }
    Some(column.child(kit::rule()).into_any_element())
}

#[derive(Clone)]
pub(super) struct GroupDrag(Uuid);

pub(super) fn drop_zone(
    zone: gpui::Div,
    id: &'static str,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    kit::drag::target(
        zone.id(id).rounded(theme::RADIUS_CONTROL),
        |_: &GroupDrag, _: &gpui::App| true,
        |_| kit::drag::Mark::Into,
        on_value(cx, |run, drag: &GroupDrag| run.add_group_from_panel(drag.0)),
    )
}

fn group_row(
    run: &Run,
    group: &RunGroup,
    focus: bool,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let id = group.id;
    let part = |part: &str| ElementId::Name(format!("run-arrival-{part}-{id}").into());
    let name = run.arrival_offer.label(group);
    let blocked = run.group_waits(group);
    let blank = run.group_blank_initiative(group);
    let changed = group
        .members
        .iter()
        .any(|member| member.overrides.changes_creature());
    let changed = if changed { ". Changed." } else { "" };
    let (grip_name, color) = match &blocked {
        Some(reason) => {
            let words = format!("{name} cannot join now{changed} {reason}");
            (words, c.muted)
        }
        None => {
            let words = format!("Drag {name} to the initiative list{changed}");
            (words, c.text)
        }
    };
    let title = kit::text::one_line(Type::Strong, c.text, name.clone());
    let grip = kit::h_flex()
        .id(part("grip"))
        .gap(theme::XS)
        .min_w_0()
        .h(Density::Read.control())
        .child(kit::icon(icons::DRAG, Type::Strong, color))
        .child(kit::target(title, format!("Arrivals title of {name}")));
    let ghost = kit::drag::Ghost::new(icons::ADD, name.clone());
    let grip = kit::drag::source(grip, blocked.is_none().then_some((GroupDrag(id), ghost)));
    let (fight, hover) = run.fight_after(group);
    let hover = match &blocked {
        Some(reason) => format!("{hover}\nCannot join now: {reason}"),
        None => hover,
    };
    let grip = kit::named_target(
        grip.aria_description(hover.clone())
            .with_tooltip(hover.clone()),
        gpui::Role::Label,
        grip_name,
    );
    let fight = kit::target(
        super::cut(
            part("fight"),
            kit::text::one_line(Type::Small, c.muted, fight.clone()),
            hover,
        ),
        fight,
    );
    let add = move |run: &mut Run| run.add_group_from_panel(id);
    let field = total_field(run, part("total"), id.to_string(), cx)
        .placeholder(blank.placeholder())
        .name(format!("Initiative total for {name}"))
        .focus(focus)
        .disabled(group.problem.is_some())
        .on_enter(on_run_plain(cx, add));
    let words = if group.warnings.is_empty() {
        "Add".to_owned()
    } else {
        format!("Add {}", group.joinable_count())
    };
    let button = kit::Button::quiet(part("add"), words)
        .icon(icons::ADD)
        .name(format!("Add {name} to the initiative list"))
        .density(Density::Read)
        .blocked(blocked.clone())
        .on_click(on_run(cx, add));
    let summary = kit::secondary_text(run.group_summary(group))
        .flex_1()
        .min_w_0();
    let controls = kit::h_flex()
        .gap(theme::XS)
        .child(summary)
        .child(kit::secondary_text("Initiative"))
        .child(
            run_field(field)
                .w(TOTAL)
                .flex_none()
                .id(part("total-box"))
                .with_tooltip(blank.hint()),
        )
        .child(button);
    let waits = blocked.filter(|_| group.problem.is_none());
    let faults = super::footer::notes("run-arrival-fault", run.group_faults(group), cx);
    kit::v_flex()
        .gap(px(2.0))
        .py(theme::XS)
        .child(grip)
        .child(fight)
        .child(controls)
        .children(waits.map(|reason| kit::text(Type::Small, c.result.warning, reason)))
        .when(!faults.is_empty(), |row| {
            row.child(kit::secondary_text("Cannot join"))
        })
        .child(div().id(part("faults")).children(faults))
}

fn total_field(
    run: &Run,
    id: ElementId,
    key: String,
    cx: &mut Context<SplatRoot>,
) -> kit::TextField {
    let typed = run.typed(&key, Field::Total).unwrap_or_default();
    let edited = key.clone();
    kit::TextField::new(id, typed.to_owned())
        .on_change(on_value(cx, move |run, words: &str| {
            run.type_in(&edited, Field::Total, words);
        }))
        .on_escape(escape(cx, move |run| {
            run.take_typed(&key, Field::Total).unwrap_or_default()
        }))
}

fn escape(
    cx: &mut Context<SplatRoot>,
    clear: impl Fn(&mut Run) -> String + 'static,
) -> super::OnPlain {
    on_run_plain(cx, move |run| {
        if clear(run).is_empty() {
            run.close_arrivals();
        }
    })
}

fn creature_form(
    run: &Run,
    room: Pixels,
    focus: Option<ArrivalFocus>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let form = &run.ad_hoc;
    let mut find = kit::Picker::new(CREATURE, "Find or name a creature", Creatures, cx)
        .create("Make up")
        .placeholder("Find or name a creature…")
        .width(room)
        .on_pick(|root, pick, _, cx| {
            if let Some(run) = root.app.encounters.run_mut() {
                match pick {
                    kit::picker::Pick::Row(at) => run.pick_creature(at),
                    kit::picker::Pick::Create(name) => run.made_up(&name),
                    kit::picker::Pick::Clear => {}
                }
            }
            cx.notify();
            kit::Answer::Took
        });
    let detail = match &form.picked {
        Some(picked) => {
            find = find.chosen(picked.entry.name.clone(), None);
            picked.detail.clone()
        }
        None if !form.query.is_empty() => {
            find = find.chosen(form.query.clone(), None);
            "Made up here. It stays in this fight.".to_owned()
        }
        None if !form.has_overrides() => return kit::v_flex().child(find),
        None => String::new(),
    };
    let column = kit::v_flex()
        .gap(theme::XS)
        .child(find)
        .child(kit::secondary_text(detail));
    let add = run.creature_add();
    let label_width = super::measure::width(window, Type::Small, "Initiative").ceil();
    let mut field = |id: &'static str,
                     (label, name): (&'static str, &'static str),
                     hint: &str,
                     edit: fn(&mut AdHoc) -> &mut String,
                     value: &str| {
        let width = super::measure::width(window, Type::Body, hint) + px(34.0);
        let field = kit::TextField::new(id, value.to_owned())
            .placeholder(hint.to_owned())
            .name(name)
            .focus(id == "run-creature-hp" && focus == Some(ArrivalFocus::Hp))
            .on_change(on_value(cx, move |run, words: &str| {
                *edit(&mut run.ad_hoc) = words.to_owned();
            }))
            .on_escape(escape(cx, move |run| std::mem::take(edit(&mut run.ad_hoc))))
            .on_enter(on_run_plain(cx, Run::add_creature_from_form));
        let label = kit::secondary_text(label);
        let first = matches!(id, "run-creature-count" | "run-creature-total");
        kit::h_flex()
            .gap(theme::XS)
            .child(label.when(first, |label| label.w(label_width)))
            .child(run_field(field).w(width.max(px(56.0))))
    };
    let blank = add.blank.placeholder();
    let count = field(
        "run-creature-count",
        ("Count", "New creature count"),
        "1",
        |form| &mut form.count,
        &form.count,
    );
    let hp = field(
        "run-creature-hp",
        ("HP", "New creature HP"),
        &add.hp_hint,
        |form| &mut form.hp,
        &form.hp,
    );
    let ac = field(
        "run-creature-ac",
        ("AC", "New creature AC"),
        &add.ac_hint,
        |form| &mut form.ac,
        &form.ac,
    );
    let total = field(
        "run-creature-total",
        ("Initiative", "New creature initiative total"),
        blank,
        |form| &mut form.total,
        &form.total,
    );
    let side = kit::Dropdown::keyed(
        "run-creature-side",
        "Side of the new creature",
        kit::menu::side_options(run.sides_to_join()),
        Some(form.side().to_owned()),
    )
    .width(px(110.0))
    .density(Density::Read)
    .on_select(on_value(cx, |run, side: &String| {
        run.ad_hoc.side = Some(side.clone());
    }));
    let blocked = add.blocked();
    let button = kit::Button::secondary("run-creature-add", add.label.clone())
        .icon(icons::ADD)
        .fit()
        .density(Density::Read)
        .blocked(blocked.clone())
        .on_click(on_run(cx, Run::add_creature_from_form));
    let total = total
        .id("run-creature-total-box")
        .with_tooltip(add.blank.hint());
    let row = || kit::wrapping_row().gap(theme::S);
    column
        .child(row().child(count).child(hp).child(ac))
        .child(
            row()
                .child(total)
                .child(kit::secondary_text("Side"))
                .child(side),
        )
        .child(
            div()
                .min_h(Type::Small.line_px())
                .children(blocked.map(kit::secondary_text)),
        )
        .child(button)
        .when(form.has_overrides(), |column| {
            let reset = kit::Button::quiet("run-creature-reset", "Reset to defaults")
                .density(Density::Read)
                .on_click(on_run(cx, |run| run.ad_hoc.reset_overrides()));
            let words = kit::secondary_text("Edits carry over when you change creatures.");
            column.child(row().child(words).child(reset))
        })
}
