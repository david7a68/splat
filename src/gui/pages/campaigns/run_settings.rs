//! Campaign → Rules and runs: one save row for the initiative and inspiration choices,
//! fight difficulty and house rules. The footer keeps the results and unread rules.
use crate::gui::kit::{self, Checkbox, Dropdown, Pane};
use crate::gui::theme::{L, S, XS, colors};
use crate::gui::{SplatRoot, icons};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use splat_encounters_ui::encounter_settings::{Grouping, GroupingWords as _};

/// `Roll NPC initiative`'s help (`INITIATIVE_HELP`).
const INITIATIVE_HELP: &str = "Run setup starts with this choice. You can change it there for one roll. Groups that arrive later use it too.";
/// The campaign's party always takes precedence, even while a fallback is being edited.
const WEIGH_FOR_HELP: &str =
    "If the campaign has no party, Splat rates fights for the group you save here.";
/// A new stated party: four characters at level 1.
const WEIGH_FOR_NEW: (u64, u64) = (4, 1);
/// The house rules' help (`HOUSE_RULES_HELP`).
const HOUSE_RULES_HELP: &str = "Trackers (Ctrl+T) shows the trackers of each note in play.";

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    {
        let SplatRoot { app, ctx, .. } = root;
        app.encounters.run_settings_prepare(ctx, &app.campaigns);
    }
    let Some(active) = root.app.campaigns.active_campaign() else {
        return div().into_any_element();
    };
    let Some(form) = root.app.encounters.run_form() else {
        return kit::status(&kit::Status::new(
            icons::BUSY,
            "Loading…",
            c.connection.busy,
        ))
        .into_any_element();
    };
    let closed = root
        .app
        .encounters
        .draft_dirty()
        .then_some("Save or discard the open encounter first.");
    let lines = root.app.encounters.run_settings_lines(&active);
    let row = root.app.encounters.run_row(&active);
    let id = |name: &str| ElementId::Name(SharedString::from(format!("{name}-{}", active.id)));
    let scope = kit::UndoScope::new("run-settings");
    let handler = || {
        let press_active = active.clone();
        kit::messages::handler(cx, move |root, press, _, cx| {
            let SplatRoot { app, ctx, .. } = root;
            app.encounters
                .run_settings_press(ctx, &press_active, &app.campaigns, press);
            cx.notify();
        })
    };
    let footer = kit::messages::lines("run-settings-footer", &scope, lines, handler());
    let warnings = kit::messages::lines(
        "run-rule-warnings",
        &scope,
        root.app.encounters.rule_warnings(&active),
        handler(),
    );
    let mut initiative = kit::v_flex().child(kit::field(
        "Roll NPC initiative",
        Some(INITIATIVE_HELP.into()),
        None,
        Dropdown::keyed(
            id("run_initiative"),
            "Roll NPC initiative",
            Grouping::ALL.map(|mode| (mode, mode.label())),
            Some(form.grouping),
        )
        .blocked(closed)
        .on_select(crate::gui::kit::on_edit(cx, |root, &mode| {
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
        .blocked(closed)
        .on_click(kit::clicked(cx, move |root| {
            root.app.encounters.set_roster_ties(!ties);
        })),
    );
    if let Some(choices) = form.inspiration {
        initiative = initiative.child(kit::gap(L)).child(kit::field(
            "Inspiration rule",
            form.inspiration_unset.then(|| {
                "This campaign’s packages have more than one inspiration rule. Runs offer inspiration once you choose one.".into()
            }),
            None,
            Dropdown::keyed(id("run_inspiration"), "Inspiration rule", choices.rules, choices.chosen)
                .placeholder("Inspiration rule")
                .blocked(closed)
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
            .blocked(closed)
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
        let closed = closed.or(stated
            .is_none()
            .then_some("Select Use a fallback party first."));
        let (most, highest) = form.weigh_most;
        let number = |at: i64| u64::try_from(at).unwrap_or(1);
        weigh = weigh.child(
            kit::h_flex()
                .gap(S)
                .child(
                    kit::Stepper::new(
                        id("run_weigh_count"),
                        "Characters",
                        i64::try_from(count).unwrap_or(1),
                        1..=i64::try_from(most).unwrap_or(1),
                    )
                    .grouped()
                    .blocked(closed)
                    .on_change(kit::on_edit(cx, move |root, at: &i64| {
                        root.app
                            .encounters
                            .set_weigh_for(Some((number(*at), level)));
                    })),
                )
                .child(kit::body_text("characters at level"))
                .child(
                    kit::Stepper::new(
                        id("run_weigh_level"),
                        "Level",
                        i64::try_from(level).unwrap_or(1),
                        1..=i64::try_from(highest).unwrap_or(1),
                    )
                    .grouped()
                    .blocked(closed)
                    .on_change(kit::on_edit(cx, move |root, at: &i64| {
                        root.app
                            .encounters
                            .set_weigh_for(Some((count, number(*at))));
                    })),
                ),
        );
    }
    let mut rules = kit::v_flex().child(kit::field(
        "Difficulty",
        Some(WEIGH_FOR_HELP.into()),
        None,
        weigh,
    ));
    // The one next step, as the Trackers empty state says it (`house_rule_step`).
    if crate::trackers::view::house_rule_step(Some(form.house_rules.len()))
        == crate::trackers::view::HouseRuleStep::MakeNote
    {
        let (_, words) = crate::trackers::view::HouseRuleStep::MakeNote.words();
        let reason = root.app.encounters.make_house_rule_blocked();
        rules = rules.child(kit::field(
            "House rules in play",
            Some(words.into()),
            None,
            kit::wrapping_row()
                .gap(S)
                .child(
                    kit::Button::secondary(
                        id("run-make-rule"),
                        crate::trackers::view::MAKE_HOUSE_RULE,
                    )
                    .blocked(reason)
                    .on_click(cx.listener(|root, _, _, cx| {
                        root.app.trackers.wants_house_rule_note = true;
                        cx.notify();
                    })),
                )
                .children(reason.map(kit::help)),
        ));
    }
    if !form.house_rules.is_empty() {
        let mut switches = kit::v_flex().gap(XS);
        for (at, (note, name, on)) in form.house_rules.into_iter().enumerate() {
            switches = switches.child(
                Checkbox::new(("run-house-rule", at), name, on)
                    .blocked(closed)
                    .on_click(kit::clicked(cx, move |root| {
                        root.app.encounters.set_in_play(note, !on);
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
    let groups = super::form_groups(root.page_width(window, cx), initiative, rules);
    let mut pane = Pane::new("run-settings")
        .flush()
        .scope(&scope)
        .children(crate::gui::pages::settings::campaign_list::blocked_reason(
            closed,
        ))
        .children(warnings)
        .child(groups.pt(S));
    if let Some(row) = row {
        let save_active = active.clone();
        let save = kit::SaveRow::new(
            crate::SettingsForm::RunSettings,
            "Save run settings",
            &row.state,
        )
        .key(root.pages.save.on_page())
        .discard_locked(closed.is_some())
        .reason_said_above(closed.is_some())
        .on_save(cx.listener(move |root, _, _, cx| {
            root.app.encounters.save_run_settings(&save_active);
            cx.notify();
        }))
        .on_discard(cx.listener(|root, _, _, cx| {
            root.app.encounters.discard_run_settings();
            cx.notify();
        }));
        pane = pane.header(kit::v_flex().child(save).child(kit::rule()));
    }
    for line in footer {
        pane = pane.footer(line);
    }
    pane.into_any_element()
}
