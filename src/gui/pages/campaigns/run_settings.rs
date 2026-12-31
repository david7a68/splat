use crate::gui::kit::{self, Checkbox, Dropdown, Pane};
use crate::gui::pages::encounters::settings;
use crate::gui::theme::{L, S, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use splat_encounters_ui::encounter_settings::{Grouping, GroupingWords as _, WEIGH_FOR_MOST};
use splat_encounters_ui::encounters::PartyNumber;
const INITIATIVE_HELP: &str = "Run setup starts with this choice. You can change it there for one roll. Groups that arrive later use it too.";
const WEIGH_FOR_HELP: &str =
    "If the campaign has no party, Splat rates fights for the group you save here.";
const WEIGH_FOR_NEW: (u64, u64) = (4, 1);
const HOUSE_RULES_HELP: &str = "Trackers (Ctrl+T) shows the trackers of each note in play.";

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    root.app.encounters.poll(&root.ctx, &root.app.campaigns);
    let Some(active) = root.app.campaigns.active_campaign() else {
        return div().into_any_element();
    };
    let problem = super::settings_problem(root, cx);
    let Some(mut form) = root.app.encounters.run_form() else {
        if let Some(problem) = problem {
            return Pane::new("run-settings").child(problem).into_any_element();
        }
        return kit::status(&kit::Status::new(
            icons::BUSY,
            "Loading…",
            c.connection.busy,
        ))
        .into_any_element();
    };
    let save = root.app.encounters.run_save(&active);
    let id = |name: &str| ElementId::Name(SharedString::from(format!("{name}-{}", active.id)));
    let notes = root.app.encounters.run_settings_notes();
    let mut footer: Vec<_> = problem.into_iter().collect();
    footer.extend(settings::notes("run-settings-note", notes, cx));
    let results = root.app.encounters.settings_results(None);
    footer.extend(settings::acts("run-settings-footer", results, cx));
    let warnings = root.app.encounters.rule_warnings(&active);
    let warnings = settings::notes("run-rule-warnings", warnings, cx);
    let wait = form.initiative_wait;
    let mut initiative = kit::v_flex().child(kit::field(
        "Roll NPC initiative",
        Some(
            if wait.is_some() {
                "A saved fight keeps the initiative it started with."
            } else {
                INITIATIVE_HELP
            }
            .into(),
        ),
        None,
        Dropdown::keyed(
            id("run_initiative"),
            "Roll NPC initiative",
            Grouping::ALL.map(|mode| (mode, mode.label())),
            wait.is_none().then_some(form.grouping),
        )
        .placeholder("Unavailable")
        .blocked(wait)
        .on_select(kit::on_edit(cx, |root, &mode| {
            root.app.encounters.set_grouping(mode);
        })),
    ));
    let ties = form.roster_ties;
    initiative = initiative.child(
        Checkbox::new(
            id("run_ties"),
            "Break initiative ties in roster order",
            ties,
        )
        .mixed(wait.is_some())
        .blocked(wait)
        .on_click(kit::clicked(cx, move |r| {
            r.app.encounters.set_roster_ties(!ties)
        })),
    );
    let leave = form.dead_leave;
    let leaves = "Monsters at 0 HP leave the turn order";
    initiative = initiative.child(
        Checkbox::new(id("run_dead"), leaves, leave)
            .mixed(wait.is_some())
            .blocked(wait)
            .on_click(kit::clicked(cx, move |root| {
                root.app.encounters.set_dead_leave(!leave)
            })),
    );
    if let Some(choices) = form.inspiration.take() {
        initiative = initiative.child(kit::gap(L)).child(kit::field(
            "Inspiration rule",
            form.inspiration_unset.then(|| {
                "This campaign’s packages have more than one inspiration rule. Runs offer inspiration once you choose one.".into()
            }),
            None,
            Dropdown::keyed(id("run_inspiration"), "Inspiration rule", choices.rules, choices.chosen)
                .placeholder("Inspiration rule")
                .on_select(kit::on_edit(cx, |root, choice: &uuid::Uuid| {
                    root.app.encounters.set_inspiration(*choice);
                })),
        ));
    }
    let party = if form.has_party {
        "Using the campaign party"
    } else {
        "No campaign party"
    };
    let stated = form.weigh_for;
    let mut weigh = kit::v_flex()
        .gap(XS)
        .child(kit::status(&kit::Status::new(icons::PARTY, party, c.text)))
        .child(
            Checkbox::new(
                id("run_weigh_for"),
                "Use a fallback party",
                stated.is_some(),
            )
            .on_click(kit::clicked(cx, move |root| {
                let next = if stated.is_some() {
                    None
                } else {
                    Some(form.previous_party.unwrap_or(WEIGH_FOR_NEW))
                };
                root.app.encounters.set_weigh_for(next);
            })),
        );
    {
        let (count, level) = stated.or(form.previous_party).unwrap_or(WEIGH_FOR_NEW);
        let closed = stated
            .is_none()
            .then_some("Select Use a fallback party first.");
        let (most, highest) = WEIGH_FOR_MOST;
        let well = kit::stepper::well_for(window, 2);
        let number = |name: &str, field: PartyNumber, value: u64, max: u64| {
            kit::Stepper::new(
                id(name),
                field.label(),
                i64::try_from(value).unwrap_or(1),
                1..=i64::try_from(max).unwrap_or(1),
            )
            .well(well)
            .blocked(closed)
            .review(
                form.rejected(field),
                kit::on_edit(cx, move |root, input| {
                    root.app.encounters.review_party(field, input);
                }),
            )
        };
        weigh = weigh.child(
            kit::h_flex()
                .gap(S)
                .child(number(
                    "run_weigh_count",
                    PartyNumber::Characters,
                    count,
                    most,
                ))
                .child(kit::body_text("characters at level"))
                .child(number(
                    "run_weigh_level",
                    PartyNumber::Level,
                    level,
                    highest,
                )),
        );
    }
    let mut rules = kit::v_flex().child(kit::field(
        "Difficulty",
        Some(WEIGH_FOR_HELP.into()),
        None,
        weigh,
    ));
    if form.house_rules.is_empty() {
        let reason = root.app.encounters.make_house_rule_blocked();
        rules = rules.child(kit::field(
            "House rules in play",
            Some(crate::trackers::view::HOUSE_RULE_HELP.into()),
            None,
            kit::button::toolbar(
                kit::Button::secondary(id("run-make-rule"), crate::trackers::view::MAKE_HOUSE_RULE)
                    .blocked(reason)
                    .on_click(cx.listener(|root, _, window, cx| {
                        if let Some(ticket) = root.app.make_house_rule_note() {
                            let edit =
                                kit::acts::control("run-settings-footer", "Edit rule", ticket);
                            kit::pane_step::request(edit.into(), window, cx);
                        }
                        cx.notify();
                    })),
            )
            .flex_wrap()
            .children(reason.map(kit::help)),
        ));
    } else {
        let mut switches = kit::v_flex().gap(XS);
        for (at, (note, name, on)) in form.house_rules.into_iter().enumerate() {
            let wait = on
                .is_none()
                .then_some("Fix the house rule list before changing it.");
            let on = on.unwrap_or_default();
            switches = switches.child(
                Checkbox::new(("run-house-rule", at), name, on)
                    .mixed(wait.is_some())
                    .blocked(wait)
                    .on_click(kit::clicked(cx, move |r| {
                        r.app.encounters.set_in_play(note, !on)
                    })),
            );
        }
        rules = rules.child(kit::field(
            "House rules in play",
            Some(HOUSE_RULES_HELP.into()),
            None,
            switches,
        ));
    }
    let layout = kit::FormLayout::new(root.page_width(window, cx));
    let groups = layout.groups(initiative, rules);
    let mut pane = Pane::new("run-settings")
        .children(warnings)
        .child(groups.pt(S));
    if let Some(save) = save {
        let id = crate::SettingsForm::RunSettings.id();
        let save = kit::SaveBar::new(id, "Save run settings", &save)
            .key(root.pages.save.on_page())
            .on_save(kit::clicked(cx, move |root| {
                root.app.encounters.save_run_settings(&active);
            }))
            .on_discard(kit::clicked(cx, |root| {
                root.app.encounters.discard_run_settings();
            }));
        pane = pane.header(
            kit::v_flex()
                .w(layout.groups_width())
                .child(save)
                .child(kit::rule()),
        );
    }
    pane.messages(footer).into_any_element()
}
