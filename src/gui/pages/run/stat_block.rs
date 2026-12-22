//! The stat block that a participant started with, with the values of this fight.
use crate::encounter_run::{Participant, Run, view};
use crate::gui::pages::reader::entry::{self, EntryView, Source};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::library::view::{NoLinks, RunValues};
use crate::rolls::{self, ArmedView};
use crate::state_context::StateContext;
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Styled, Window, div,
};
use splat::content::overrides::Row;
use std::rc::Rc;
use theme::{Type, colors};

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
        || Rc::new(NoLinks) as Rc<dyn crate::library::view::Links>,
        entry::index_links,
    );
    let speed = p.changes.as_ref().and_then(|changes| {
        changes
            .overrides
            .rows(&changes.base)
            .into_iter()
            .find(|row| row.label == "Speed")
            .map(|row| row.changed)
    });
    let values = RunValues {
        armor_class: p.armor_class,
        hp: p.max_hp,
        current_hp: p.hp(),
        initiative: p.initiative_bonus,
        speed,
    };
    let revision = run.revision().revision();
    let shared = std::sync::Arc::clone(definition);
    let view = EntryView::new(
        ElementId::Name(format!("run-stat-block-{}", p.key).into()),
        (revision, revision),
        move || {
            entry::EntryText::new(
                &shared.name,
                Some(&shared),
                &shared.body,
                Source {
                    path: shared.path.clone(),
                    owner: OWNER.to_owned(),
                    folder: None,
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
                    .and_then(|index| link.place_in(&index));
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
        let change = kit::on_edit(cx, move |root, press: &entry::combat::Change| {
            let Some(run) = root.app.encounters.run_mut() else {
                return;
            };
            let Some(row) = run.row_of(&key) else {
                return;
            };
            let p = &run.state().participants[row];
            let Some(at) = p.conditions.iter().position(|c| c == &press.condition) else {
                return;
            };
            use crate::encounter_run::Command;
            run.run_command(if press.restore {
                Command::Refill(row, at)
            } else {
                Command::Spend(row, at)
            });
        });
        view.combat(reading.card(&p.conditions, move |press, w, cx| change(press, w, cx)))
    } else {
        view
    };
    column
        .child(RunReader {
            view,
            row: index,
            armed: run.armed_view(),
            inspired: run.can_buy_advantage(run.panel_row()),
            changes: run.changes(index),
        })
        .into_any_element()
}

/// What the encounter or group changed on this creature. Above the stat block, the values that the
/// block shows itself are left out.
pub(super) fn changes(p: &Participant, above_stat_block: bool) -> Option<AnyElement> {
    let c = colors();
    let origin = view::change_origin(p);
    let changes = p.changes.as_ref().filter(|_| p.stat_changes());
    if origin.is_none() && changes.is_none() {
        return None;
    }
    let own = ["Maximum HP", "AC", "Initiative bonus"];
    let shown = |row: &Row| {
        !(above_stat_block && own.contains(&row.label))
            && !(p.npc_identity() && row.label == "Name")
    };
    let rows = changes.map(|changes| changes.overrides.rows(&changes.base));
    let rows = rows.into_iter().flatten().filter(shown);
    // What the DM must do comes first, in larger type.
    let (by_hand, applied): (Vec<_>, Vec<_>) = rows.partition(|row| row.by_hand);
    let line = |row: &Row| {
        let ty = if row.by_hand { Type::Body } else { Type::Small };
        let preview = view::change_preview(row);
        let name = format!("{}: {preview}", row.label);
        let line = kit::flex_row()
            .flex_wrap()
            .child(kit::text(ty, c.muted, format!("{}: ", row.label)))
            .child(kit::text(ty, c.participant.changed, preview));
        kit::target(line, name)
    };
    let mut block = kit::v_flex().gap(theme::XS);
    if above_stat_block && !by_hand.is_empty() {
        let short = |row: &Row| {
            let value = row.changed.split(" on each").next().unwrap_or(&row.changed);
            let value = value.split(" (").next().unwrap_or(value);
            let label = row.label.trim_end_matches(" bonus").to_lowercase();
            format!("{label} {value}")
        };
        let list: Vec<_> = by_hand.iter().map(short).collect();
        let words = format!("Add by hand: {}", list.join(", "));
        let line = kit::text(Type::Body, c.participant.changed, words.clone());
        block = block.child(kit::target(line, words));
    }
    block = block.children(origin.map(kit::secondary_text));
    if changes.is_some() {
        let from = p.added_from.as_ref().filter(|from| !from.group.is_empty());
        let words = from.map_or_else(
            || "Changed".to_owned(),
            |from| format!("Changed · arrived with {}", from.group),
        );
        let status = kit::Status::new(icons::CHANGED, words, c.participant.changed);
        block = block.child(kit::status(&status));
        if !above_stat_block && !by_hand.is_empty() {
            block = block
                .children(by_hand.iter().map(line))
                .child(kit::gap(theme::S));
        }
        block = block.children(applied.iter().map(line));
        if !above_stat_block && !by_hand.is_empty() {
            block = block.child(kit::secondary_text(splat::content::overrides::BY_HAND));
        }
        block = block.child(kit::gap(theme::S));
    }
    Some(block.into_any_element())
}

/// The entry view with the row as the roller, while it builds and at a press inside it.
#[derive(IntoElement)]
struct RunReader {
    view: EntryView,
    row: usize,
    armed: Option<ArmedView>,
    inspired: bool,
    changes: (i64, i64),
}

impl RenderOnce for RunReader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ctx = host(cx);
        let row = self.row;
        if let Some(ctx) = &ctx {
            rolls::set_roller(ctx, Some(row));
            rolls::set_armed(ctx, self.armed);
            rolls::set_inspired(ctx, self.inspired);
            rolls::set_changes(ctx, row, self.changes);
        }
        let view = self.view.render(window, cx).into_any_element();
        if let Some(ctx) = &ctx {
            rolls::set_roller(ctx, None);
            rolls::set_inspired(ctx, false);
        }
        div()
            .id("run-reader")
            .w_full()
            // Before the tile under the pointer asks. The next frame's poll clears it.
            .capture_any_mouse_up(move |_, _, cx| {
                if let Some(ctx) = host(cx) {
                    rolls::set_roller(&ctx, Some(row));
                }
            })
            .capture_key_up(move |event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space")
                    && let Some(ctx) = host(cx)
                {
                    rolls::set_roller(&ctx, Some(row));
                }
            })
            .child(view)
    }
}

fn host(cx: &App) -> Option<StateContext> {
    cx.try_global::<kit::markdown::Host>()
        .map(|host| host.0.clone())
}

pub(super) fn poll(root: &mut SplatRoot, cx: &App) {
    let Some(ctx) = host(cx) else {
        return;
    };
    rolls::set_roller(&ctx, None);
    if let Some(action) = rolls::take_armed_action(&ctx)
        && let Some(run) = root.app.encounters.run_mut()
    {
        run.armed_action(action);
    }
}
