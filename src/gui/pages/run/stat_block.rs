//! The stat block that a participant started with, with the values of this fight.
use crate::encounter_run::{Participant, Run, effect, view};
use crate::gui::pages::reader::entry::{self, EntryView, Source};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::library::creature;
use crate::library::view::{NoLinks, RunValues};
use crate::rolls;
use crate::state_context::StateContext;
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled,
    Window, div,
};
use splat::content::overrides::Row;
use std::sync::Arc;
use theme::{Type, TypeFace, colors};

const OWNER: &str = "Starting snapshot, saved with this fight";

pub(super) fn render(
    run: &Run,
    index: usize,
    panel_scroll: &gpui::ScrollHandle,
    reading: &entry::combat::Reading,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let p = &run.state().participants[index];
    let definition = &p.definition;
    let mut column = kit::v_flex().gap(theme::XS).w_full();
    if definition.fields.contains_key("splat_external") {
        let words = "Saved when this fight began. The roster has the current values.";
        column = column.child(kit::text(Type::Small, c.document.read_only, words));
    }
    column = column.children(changes(p, true));
    let links = run.content.clone().map_or_else(
        || Arc::new(NoLinks) as Arc<dyn crate::library::view::Links>,
        |index| index as _,
    );
    let values = RunValues {
        armor_class: p.armor_class,
        hp: p.max_hp,
        current_hp: p.hp(),
        initiative: p.initiative_bonus,
        speed: changed_speed(p),
    };
    // Its book, when the campaign still has the file. The names of rules in printed words are links.
    let folder = run.content.as_ref().and_then(|index| {
        let at = index.at_file(definition.id, &definition.path)?;
        Some(index.items[at].folder)
    });
    let revision = run.revision().revision();
    let shared = std::sync::Arc::clone(definition);
    let view = EntryView::new(
        super::named(format!("run-stat-block-{}", p.key)),
        (revision, links.revision()),
        move || {
            entry::EntryText::new(
                &shared.name,
                Some(&shared),
                &shared.body,
                Source {
                    path: shared.path.clone(),
                    owner: OWNER.to_owned(),
                    folder,
                },
            )
        },
        links,
    )
    .jump_in(panel_scroll)
    .run(values)
    .on_open({
        let open = kit::on_edit(
            cx,
            |root, link: &crate::gui::pages::reader::entry::EntryLink| {
                let at = root
                    .app
                    .lookup
                    .index()
                    .and_then(|index| index.at_file(link.id, &link.path));
                if let Some(at) = at {
                    root.app.notes_give_way();
                    root.app.lookup.open_position(at);
                }
            },
        );
        move |link, window, cx| open(link, window, cx)
    });
    let view = if run.state().phase == crate::encounter_run::Phase::Running {
        column = column.pr(theme::XS);
        let key = p.key.clone();
        let change = super::on_value(cx, move |run, press: &entry::combat::Change| {
            use crate::encounter_run::{Command, effect::Move, effect::Time};
            let step = match press.condition.time() {
                _ if press.restore => Move::Refill,
                Some(Time::Recharge { .. }) => Move::Recharge,
                _ => Move::Spend,
            };
            if let Some(row) = run.row_of(&key) {
                run.on_condition(row, &press.condition, |row, at| {
                    Command::Counter(row, at, step)
                });
            }
        });
        let rolled = |counter: &_| effect::rolled_now(run.state(), index, counter);
        view.combat(reading.card(&p.conditions, rolled, move |press, w, cx| {
            change(press, w, cx)
        }))
    } else {
        view
    };
    column
        .child(RunReader {
            view,
            row: rolls::RunRow {
                row: index,
                armed: run.armed_view(),
                inspired: run.can_buy_advantage(run.panel_row()),
                changes: run.changes(index),
            },
        })
        .into_any_element()
}

fn change_rows(p: &Participant) -> Vec<Row> {
    let changes = p.changes.as_ref();
    changes.map_or_else(Vec::new, |changes| changes.overrides.rows(&changes.base))
}

fn changed_speed(p: &Participant) -> Option<String> {
    let mut rows = change_rows(p).into_iter();
    rows.find(|row| row.label == "Speed").map(|row| row.changed)
}

/// The DM adds a change of this creature to its rolls or its words.
pub(super) fn adds_by_hand(p: &Participant) -> bool {
    change_rows(p).iter().any(|row| row.by_hand)
}

/// Whose card and actions stand below, when the panel's title does not name it, and the numbers
/// that the DM needs while the card is at its actions.
pub(super) fn facts(run: &Run, index: usize) -> impl IntoElement {
    let c = colors();
    let p = &run.rows()[index];
    let name = run.card_apart().map(|_| p.shown_name());
    let saves = creature::saves(&p.definition).join(", ");
    let speed = changed_speed(p).or_else(|| creature::detail(&p.definition, "movement_text"));
    let facts = [
        p.armor_class.map(|armor| format!("AC {armor}")),
        (!saves.is_empty()).then(|| format!("Saves {saves}")),
        speed.map(|speed| format!("Speed {speed}")),
    ];
    let facts = facts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let whole = name.iter().chain([&facts]).cloned().collect::<Vec<_>>();
    let name = name.map(|name| {
        let name = kit::text::one_line(Type::Strong, c.accent, name);
        name.flex_none().max_w(gpui::relative(0.6))
    });
    let line = kit::h_flex()
        .gap(theme::S)
        .min_h(Type::Strong.line_px())
        .children(name)
        .child(kit::text::one_line(Type::Small, c.text, facts));
    let whole = whole.join(" · ");
    kit::target(super::cut("run-card-facts", line, whole.clone()), whole)
}

pub(super) fn changes(p: &Participant, above_stat_block: bool) -> Option<AnyElement> {
    let color = colors().participant.changed;
    let origin = view::change_origin(p);
    let changes = p.changes.as_ref().filter(|_| p.stat_changes());
    if origin.is_none() && changes.is_none() {
        return None;
    }
    let mut block = kit::v_flex()
        .gap(theme::XS)
        .children(origin.map(kit::secondary_text));
    if let Some(changes) = changes {
        let from = p.added_from.as_ref().filter(|from| !from.group.is_empty());
        let words = from.map_or_else(
            || "Changed".to_owned(),
            |from| format!("Changed · arrived with {}", from.group),
        );
        block = block.child(kit::status(&kit::Status::new(icons::CHANGED, words, color)));
        let own = ["Maximum HP", "AC", "Initiative bonus"];
        let rows = changes.overrides.rows(&changes.base).into_iter();
        let rows: Vec<Row> = rows
            .filter(|row| !(above_stat_block && own.contains(&row.label)))
            .filter(|row| !(p.npc_identity() && row.label == "Name"))
            .collect();
        for row in &rows {
            let preview = view::change_preview(row);
            let name = format!("{}: {preview}", row.label);
            let line = kit::flex_row()
                .flex_wrap()
                .child(kit::secondary_text(format!("{}: ", row.label)))
                .child(kit::text(Type::Small, color, preview));
            block = block.child(kit::target(line, name));
        }
        if rows.iter().any(|row| row.by_hand) {
            block = block.child(kit::secondary_text(splat::content::overrides::BY_HAND));
        }
        block = block.child(kit::gap(theme::S));
    }
    Some(block.into_any_element())
}

#[derive(IntoElement)]
struct RunReader {
    view: EntryView,
    row: rolls::RunRow,
}

impl RenderOnce for RunReader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ctx = host(cx);
        let row = self.row.row;
        if let Some(ctx) = &ctx {
            rolls::set_run_row(ctx, Some(self.row));
        }
        let view = self.view.render(window, cx).into_any_element();
        if let Some(ctx) = &ctx {
            rolls::set_run_row(ctx, None);
        }
        div()
            .id("run-reader")
            .w_full()
            .capture_any_mouse_up(move |_, _, cx| {
                if let Some(ctx) = host(cx) {
                    press_in(&ctx, row);
                }
            })
            .capture_key_up(move |event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space")
                    && let Some(ctx) = host(cx)
                {
                    press_in(&ctx, row);
                }
            })
            .child(view)
    }
}

fn press_in(ctx: &StateContext, row: usize) {
    let row = rolls::RunRow {
        row,
        ..Default::default()
    };
    rolls::set_run_row(ctx, Some(row));
}

fn host(cx: &App) -> Option<StateContext> {
    cx.try_global::<kit::markdown::Host>()
        .map(|host| host.0.clone())
}

pub(super) fn poll(root: &mut SplatRoot, cx: &App) {
    let Some(ctx) = host(cx) else {
        return;
    };
    rolls::set_run_row(&ctx, None);
    if let Some(action) = rolls::take_armed_action(&ctx)
        && let Some(run) = root.app.encounters.run_mut()
    {
        run.armed_action(action);
    }
}
