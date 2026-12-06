//! Campaign → Rules and runs: the run folder, how NPCs roll
//! initiative, ties in roster order, the inspiration rule when there are several, the house
//! rules in play, then the save row; the tab's footer holds the discard's Undo, the unread rule
//! choices, the runs a folder change leaves with their two choices, and the errors.
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Checkbox, Dropdown, Pane, TextField};
use crate::gui::pages::settings;
use crate::gui::theme::{FORM_WIDTH, L, S, Type, XS, colors};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
};

/// `Roll NPC initiative`'s help (`INITIATIVE_HELP`).
const INITIATIVE_HELP: &str = "Run setup starts with this choice. You can change it there for one roll. Groups that arrive later use it too.";
/// The stated party's help: when it weighs a fight.
const WEIGH_FOR_HELP: &str =
    "While the campaign has no party, each fight’s difficulty is weighed for this party.";
/// The stated party's help while the campaign has a party.
const WEIGH_FOR_PARTY_HELP: &str =
    "The campaign has a party, so each fight’s difficulty is weighed for it, not for this one.";
/// A new stated party: four characters at level 1.
const WEIGH_FOR_NEW: (u64, u64) = (4, 1);
/// The house rules' help (`HOUSE_RULES_HELP`).
const HOUSE_RULES_HELP: &str = "Trackers (Ctrl+T) shows the trackers of each note in play.";

pub(super) fn render(
    root: &mut SplatRoot,
    _: &mut Window,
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
        return kit::icon(crate::gui::icons::BUSY, Type::Body, c.connection.busy)
            .into_any_element();
    };
    let closed = root
        .app
        .encounters
        .draft_dirty()
        .then_some("Save or discard the open encounter first.");
    let lines = {
        let SplatRoot { app, ctx, .. } = root;
        app.encounters
            .run_settings_lines(ctx, &active, &app.campaigns)
    };
    let row = root.app.encounters.run_row(&active);
    let mut column = div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(FORM_WIDTH)
        .pt(S)
        .pb(L);
    let id = |name: &str| ElementId::Name(SharedString::from(format!("{name}-{}", active.id)));
    column = column.child(kit::field(
        "Run folder",
        Some("Relative to the campaign folder, or an absolute path.".into()),
        None,
        TextField::new(id("run_folder"), form.folder.clone())
            .name("Run folder")
            .disabled(closed.is_some())
            .on_change(cx.listener(|root, words: &str, _, cx| {
                root.app.encounters.set_run_folder(words);
                cx.notify();
            })),
    ));
    column = column.child(kit::field(
        "Roll NPC initiative",
        Some(INITIATIVE_HELP.into()),
        None,
        Dropdown::new(
            id("run_initiative"),
            "Roll NPC initiative",
            form.groupings.clone(),
            Some(form.grouping),
        )
        .width(FORM_WIDTH)
        .blocked(closed)
        .on_select(cx.listener(|root, at: &usize, _, cx| {
            root.app.encounters.set_grouping(*at);
            cx.notify();
        })),
    ));
    let ties = form.roster_ties;
    column = column.child(
        div().pb(L).child(
            Checkbox::new(
                id("run_ties"),
                "Break initiative ties in roster order",
                ties,
            )
            .blocked(closed)
            .on_click(cx.listener(move |root, _, _, cx| {
                root.app.encounters.set_roster_ties(!ties);
                cx.notify();
            })),
        ),
    );
    // Row 10: the party a fight is weighed for while the campaign has none.
    let stated = form.weigh_for;
    let mut weigh = div().flex().flex_col().gap(XS).child(
        Checkbox::new(
            id("run_weigh_for"),
            "Weigh fights for a stated party",
            stated.is_some(),
        )
        .blocked(closed)
        .on_click(cx.listener(move |root, _, _, cx| {
            let next = if stated.is_some() {
                None
            } else {
                Some(WEIGH_FOR_NEW)
            };
            root.app.encounters.set_weigh_for(next);
            cx.notify();
        })),
    );
    if let Some((count, level)) = stated {
        let (most, highest) = form.weigh_most;
        let number = |at: i64| u64::try_from(at).unwrap_or(1);
        weigh = weigh.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(S)
                .child(
                    kit::Stepper::new(
                        id("run_weigh_count"),
                        "Characters",
                        i64::try_from(count).unwrap_or(1),
                        1..=i64::try_from(most).unwrap_or(1),
                    )
                    .grouped()
                    .disabled(closed.is_some())
                    .on_change(cx.listener(move |root, at: &i64, _, cx| {
                        root.app
                            .encounters
                            .set_weigh_for(Some((number(*at), level)));
                        cx.notify();
                    })),
                )
                .child(kit::text(Type::Body, c.text, "characters at level"))
                .child(
                    kit::Stepper::new(
                        id("run_weigh_level"),
                        "Level",
                        i64::try_from(level).unwrap_or(1),
                        1..=i64::try_from(highest).unwrap_or(1),
                    )
                    .grouped()
                    .disabled(closed.is_some())
                    .on_change(cx.listener(move |root, at: &i64, _, cx| {
                        root.app
                            .encounters
                            .set_weigh_for(Some((count, number(*at))));
                        cx.notify();
                    })),
                ),
        );
    }
    column = column.child(kit::field(
        "Difficulty",
        Some(
            if form.has_party {
                WEIGH_FOR_PARTY_HELP
            } else {
                WEIGH_FOR_HELP
            }
            .into(),
        ),
        None,
        weigh,
    ));
    if let Some((lines, chosen)) = form.inspiration.clone() {
        column = column.child(kit::field(
            "Inspiration rule",
            None,
            None,
            Dropdown::new(id("run_inspiration"), "Inspiration rule", lines, chosen)
                .placeholder("Inspiration rule")
                .width(FORM_WIDTH)
                .blocked(closed)
                .on_select(cx.listener(|root, at: &usize, _, cx| {
                    root.app.encounters.set_inspiration(*at);
                    cx.notify();
                })),
        ));
        if form.inspiration_unset {
            column = column.child(kit::help(
                "This campaign’s packages have more than one inspiration rule. Runs offer inspiration once you choose one.",
            ));
        }
    }
    // The one next step, as the Trackers empty state says it (`house_rule_step`).
    if crate::trackers::view::house_rule_step(Some(form.house_rules.len()))
        == crate::trackers::view::HouseRuleStep::MakeNote
    {
        let (_, words) = crate::trackers::view::HouseRuleStep::MakeNote.words();
        column = column.child(kit::field(
            "House rules in play",
            Some(words.into()),
            None,
            div().child(
                kit::Button::secondary(id("run-make-rule"), crate::trackers::view::MAKE_HOUSE_RULE)
                    .blocked(root.app.encounters.make_house_rule_blocked())
                    .on_click(cx.listener(|root, _, _, cx| {
                        root.app.trackers.wants_house_rule_note = true;
                        cx.notify();
                    })),
            ),
        ));
    }
    if !form.house_rules.is_empty() {
        let mut switches = div().flex().flex_col().gap(XS);
        for (at, (note, name, on)) in form.house_rules.into_iter().enumerate() {
            switches = switches.child(
                Checkbox::new(("run-house-rule", at), name, on)
                    .blocked(closed)
                    .on_click(cx.listener(move |root, _, _, cx| {
                        root.app.encounters.set_in_play(note, !on);
                        cx.notify();
                    })),
            );
        }
        column = column.child(kit::field(
            "House rules in play",
            Some(HOUSE_RULES_HELP.into()),
            None,
            switches,
        ));
    }
    if let Some(row) = row {
        let save_active = active.clone();
        column = column.child(
            kit::SaveRow::new(
                crate::SettingsForm::RunSettings,
                "Save run settings",
                &row.state,
            )
            .key(true)
            .discard_locked(closed.is_some())
            .on_save(cx.listener(move |root, _, _, cx| {
                let SplatRoot { app, ctx, .. } = root;
                app.encounters
                    .save_run_settings(ctx, &save_active, &app.campaigns);
                cx.notify();
            }))
            .on_discard(cx.listener(|root, _, _, cx| {
                root.app.encounters.discard_run_settings();
                cx.notify();
            })),
        );
    }
    let press_active = active.clone();
    let scope = kit::UndoScope::new("run-settings");
    let footer = kit::messages::lines(
        "run-settings-footer",
        &scope,
        lines,
        settings::on_press(cx, move |root, press, cx| {
            let SplatRoot { app, ctx, .. } = root;
            app.encounters
                .run_settings_press(ctx, &press_active, &app.campaigns, press);
            cx.notify();
        }),
    );
    let mut pane = Pane::new("run-settings")
        .flush()
        .scope(&scope)
        .child(column);
    for line in footer {
        pane = pane.footer(line);
    }
    pane.into_any_element()
}
