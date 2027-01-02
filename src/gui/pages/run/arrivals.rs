//! Add to fight: one search for creatures and groups, the party that is not here, and the groups.
use super::{named, on_run, on_run_plain, on_value, run_field};
use crate::design::{grouped_number, memo::Revision};
use crate::encounter_run::ad_hoc::{AdHoc, ArrivalFocus};
use crate::encounter_run::arrivals::{Arrival, FoundArrivals};
use crate::encounter_run::{Field, FocusTarget, Phase, Run, RunGroup};
use crate::gui::kit::{WithTooltip, picker::Detail};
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

impl kit::Identity<SplatRoot> for Arrival {}

struct Arrivals;

impl kit::PickerSource<SplatRoot> for Arrivals {
    type Key = Arrival;
    type Matches = Option<FoundArrivals>;
    type Revision = Option<(Revision, u64, Revision)>;

    fn revision(&self, root: &SplatRoot) -> Self::Revision {
        let run = root.app.encounters.run()?;
        let creatures = run.creatures.rows().revision();
        Some((
            creatures,
            run.arrival_offer.serial,
            run.revision().revision(),
        ))
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Self::Matches {
        Some(root.app.encounters.run()?.find_arrivals(words))
    }

    fn count(&self, found: &Self::Matches) -> usize {
        found.as_ref().map_or(0, FoundArrivals::count)
    }

    fn second_part(&self, found: &Self::Matches) -> Option<(usize, &'static str)> {
        let found = found.as_ref()?;
        let words = if found.again() {
            "In the fight now"
        } else {
            "Creatures"
        };
        Some((found.divider()?, words))
    }

    fn rows(
        &self,
        root: &SplatRoot,
        found: &Self::Matches,
        range: std::ops::Range<usize>,
    ) -> Vec<kit::PickerRow<Arrival>> {
        let (Some(run), Some(found)) = (root.app.encounters.run(), found) else {
            return Vec::new();
        };
        let offer = &run.arrival_offer;
        let here = run.arrivals_in_run();
        range
            .filter_map(|row| {
                let key = found.key(run, row)?;
                let (words, detail) = match key {
                    Arrival::Creature(id) if run.creatures.get(id).is_none() => {
                        let (at, _) = here.get(&id)?;
                        let row = run.rows().get(*at)?;
                        (
                            format!("Show {}", row.shown_name()),
                            Detail::Words("In the fight now".into()),
                        )
                    }
                    Arrival::Creature(id) => {
                        let creature = run.creatures.get(id)?;
                        let name = &creature.entry.name;
                        let name = if here.contains_key(&id) {
                            format!("Show {name}")
                        } else if found.again() {
                            format!("Another {name}")
                        } else {
                            name.clone()
                        };
                        let facts = creature.detail.clone().into();
                        let detail = match &creature.file {
                            Some(file) => Detail::PathThen(file.to_string().into(), facts),
                            None => Detail::Words(facts),
                        };
                        (name, detail)
                    }
                    Arrival::Group(id) => {
                        let group = offer.get(&id)?;
                        let from = offer.source(id);
                        let detail = format!("{from} · {}", group.count_label());
                        (offer.label(group), Detail::Words(detail.into()))
                    }
                };
                Some(kit::PickerRow {
                    key,
                    words: words.into(),
                    detail: Some(detail),
                })
            })
            .collect()
    }

    fn position(&self, root: &SplatRoot, found: &Self::Matches, key: &Arrival) -> Option<usize> {
        found.as_ref()?.position(root.app.encounters.run()?, *key)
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
    let shown: usize = offer
        .sections()
        .iter()
        .map(|(_, groups)| groups.len())
        .sum();
    let heading = kit::text::group_label("Encounter groups", 0).when(!offer.is_empty(), |row| {
        let count = format!(
            "{} of {} shown",
            grouped_number(shown),
            grouped_number(offer.len())
        );
        row.child(kit::text(Type::Group, colors().muted, count))
    });
    let mut column = kit::v_flex()
        .w(block)
        .gap(theme::XS)
        .pb(theme::XS)
        .child(creature_form(run, block, focus, window, cx))
        .child(kit::rule())
        .children(party_to_join(run, block, window, cx))
        .child(heading);
    let Some(groups) = &run.groups else {
        let words = "This campaign’s groups have not loaded yet. If this stays, the Encounters page says why.";
        let words = kit::text(Type::Body, colors().muted, words);
        return vec![column.child(words).into_any_element()];
    };
    if groups.is_empty() {
        let new = kit::Button::quiet("run-new-group", "New group")
            .opens_form()
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                root.app.new_run_group("")
            }));
        let words = kit::secondary_text("No groups yet. Make one on Encounters with");
        let line = kit::wrapping_row().gap(theme::XS).child(words).child(new);
        return vec![column.child(line).into_any_element()];
    }
    let help = match shown {
        0 if offer.is_empty() => "All groups belong to other encounters.",
        0 => "Find a group in the search above.",
        _ if shown < offer.len() => "Search above for more. Drag to the roster or use Add.",
        _ => "Drag a group to the roster, or use Add.",
    };
    column = column.child(kit::help(help));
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

fn arrival_detail(file: Option<&crate::library::FileClue>, detail: &str) -> gpui::Div {
    match file {
        Some(file) => kit::text::file_hint(colors().muted, file, detail, None),
        None => kit::secondary_text(detail.to_owned()),
    }
}

fn party_to_join(
    run: &Run,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let joins = run.members_to_join();
    if joins.is_empty() {
        return None;
    }
    let heading = kit::group_heading("Party not in the fight", joins.len(), false);
    let mut column = kit::v_flex().gap(theme::XS).child(heading);
    for join in joins {
        let id = join.member.entry.id;
        let name = join.member.choice_name();
        let add = move |root: &mut SplatRoot| {
            let carry = root.app.encounters.carry.clone();
            if let Some(run) = root.app.encounters.run_mut() {
                run.member_joins(id, &carry);
            }
        };
        let absent = join.absent.is_some();
        let missing = join.needs_total(run);
        let (status, action) = if absent {
            let id = named(format!("run-member-present-{id}"));
            let button = kit::Button::quiet(id, "Mark present")
                .name(format!("Mark {name} present"))
                .density(Density::Read);
            ("Absent in this fight", button)
        } else {
            let id = named(format!("run-member-add-{id}"));
            let name = format!("Add {name} to the initiative list");
            ("Not in this fight", kit::Button::row_add(id).name(name))
        };
        let blank = match run.state().phase {
            Phase::Setup => "",
            _ if absent => "Last",
            _ => "Roll",
        };
        let total = missing.then(|| {
            let key = id.to_string();
            let field = named(format!("run-member-total-{id}"));
            let field = total_field(run, field, key, cx)
                .placeholder(blank)
                .name(format!("Initiative total for {name}"))
                .on_enter(kit::on_act(cx, add));
            kit::h_flex()
                .gap(theme::XS)
                .child(kit::secondary_text("Initiative"))
                .child(run_field(field).w(TOTAL).flex_none())
        });
        // Wrap the controls before the file clue can push “Not” off the line.
        // A longer path gets a line of its own with the usual path shortening.
        let file = join.member.file.as_ref();
        let width = file.map_or(px(0.), |path| {
            super::measure::width(window, Type::Small, &format!("{status} · {path}")).ceil()
                + theme::XS
        });
        let words = kit::v_flex()
            .flex_1()
            .min_w(width.max(px(120.0)).min(room))
            .child(kit::text::one_line(
                Type::Strong,
                colors().text,
                join.member.entry.name.clone(),
            ));
        let words = if width > room {
            words
                .child(kit::secondary_text(status))
                .child(arrival_detail(file, ""))
        } else {
            words.child(arrival_detail(file, status))
        };
        column = column.child(
            kit::h_flex().flex_wrap().gap(theme::XS).child(words).child(
                kit::wrapping_row()
                    .gap(theme::XS)
                    .children(total)
                    .child(action.on_click(kit::clicked(cx, add))),
            ),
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
    let part = |part: &str| named(format!("run-arrival-{part}-{id}"));
    let name = run.arrival_offer.label(group);
    let blocked = run.group_waits(group);
    let changed = if group.changed() { ". Changed." } else { "" };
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
    let facts = group.facts();
    let label = format!("{facts} · {fight}");
    let detail = kit::fact::dotted_facts([kit::secondary_text(facts), kit::secondary_text(fight)]);
    let fight = kit::target(super::cut(part("fight"), detail, hover.clone()), label);
    let add = move |run: &mut Run| run.add_group_from_panel(id);
    let field = total_field(run, part("total"), id.to_string(), cx)
        .name(format!("Initiative total for {name}"))
        .focus(focus)
        .on_enter(on_run_plain(cx, add));
    let (field, hint) = match &group.problem {
        Some(reason) => (field.disabled(true), format!("Cannot join now: {reason}")),
        None => {
            let blank = run.group_blank_initiative(group);
            (
                field.placeholder(blank.placeholder()),
                blank.hint().to_owned(),
            )
        }
    };
    let words = if group.warnings.is_empty() {
        "Add".to_owned()
    } else {
        format!("Add {}", group.joinable_count())
    };
    let button = kit::Button::quiet(part("add"), words)
        .icon(icons::ADD)
        .name(format!("Add {name} to the initiative list"))
        .hint(hover)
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
                .with_tooltip(hint),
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
            // Escape and deleting the last character both leave an explicit edit.
            let old = run.typed(&key, Field::Total).unwrap_or_default().to_owned();
            if !old.is_empty() {
                run.type_in(&key, Field::Total, "");
            }
            old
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
    let mut find = kit::Picker::new(CREATURE, "Find a creature or a group", Arrivals, cx)
        .search_name("Search creatures and groups")
        .initial_search(run.page.group_search.clone())
        .create("Make up")
        .create_alternate(
            "Make a group with this name",
            |root: &mut SplatRoot, name, _, cx| {
                root.app.new_run_group(name);
                cx.notify();
            },
        )
        .placeholder("Find a creature or a group…")
        .width(room)
        .on_pick(|root, pick, _, cx| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.page.group_search.clear();
                match pick {
                    kit::picker::Pick::Row(Arrival::Creature(id)) => run.pick_creature(id),
                    kit::picker::Pick::Row(Arrival::Group(id)) => {
                        run.pick_group(id);
                    }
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
    let file = form.picked.as_ref().and_then(|row| {
        let saved = row.file.as_ref()?;
        // A restored draft carries only the full label. Use the current cut
        // positions only for that same creature and that same label.
        run.creatures
            .get(row.entry.id)
            .and_then(|current| current.file.as_ref())
            .filter(|file| file.full() == saved.full())
            .or(Some(saved))
    });
    let detail = arrival_detail(file, &detail);
    let column = kit::v_flex().gap(theme::XS).child(find).child(detail);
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
        .name(crate::library::presentation::list_subtitle(
            &add.label,
            file.map(|clue| &**clue),
        ))
        .icon(icons::ADD)
        .fit()
        .density(Density::Read)
        .blocked(blocked.clone())
        .on_click(on_run(cx, Run::add_creature_from_form));
    let total = total
        .id("run-creature-total-box")
        .with_tooltip(add.blank.hint());
    let discard = kit::Button::destructive("run-creature-discard", "Discard creature…")
        .density(Density::Read);
    let confirm = kit::MenuItem::new("Discard creature and edits")
        .destructive()
        .on_click(cx.listener(|root, _, window, cx| {
            let app = &mut root.app;
            if let Some(run) = app.encounters.run_mut() {
                run.discard_creature(app.recovery.drafts_mut());
                run.page.group_search.clear();
                root.checkpoint();
                open(root, window, cx);
            }
        }));
    let discard = kit::MenuButton::confirm(discard, confirm);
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
        .child(kit::button::form_actions(discard, button))
        .when(form.has_overrides(), |column| {
            let reset = kit::Button::quiet("run-creature-reset", "Reset to defaults")
                .density(Density::Read)
                .on_click(on_run(cx, |run| run.ad_hoc.reset_overrides()));
            let words = kit::secondary_text("Edits carry over when you change creatures.");
            column.child(row().child(words).child(reset))
        })
}
