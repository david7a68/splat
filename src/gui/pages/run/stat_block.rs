//! Show the participant's starting snapshot with the values of this fight.
//! The Reader shares the parsed entry with the live card. Keep snapshot
//! warnings visible while the DM scrolls its actions and spells.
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
use std::rc::Rc;
use theme::{Type, colors};

/// Where the run's copy of a stat block comes from.
const OWNER: &str = "Starting snapshot, saved with this run";

/// The tab's body for a stat block (not a sheet, and not a creature made up in the fight).
pub(super) fn render(
    run: &Run,
    index: usize,
    panel_scroll: &gpui::ScrollHandle,
    reading: &entry::combat::Reading,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let p = &run.state.participants[index];
    let definition = &p.definition;
    let mut column = kit::v_flex().gap(theme::XS).w_full();
    column = column.children(super::ended::card_loot(run, index, cx));
    if definition.fields.contains_key("splat_external") {
        let (_, notice) = run.reference_messages(index);
        column = column.child(kit::text(
            Type::Small,
            c.document.read_only,
            view::snapshot_values_line(notice),
        ));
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
    // A row's definition changes only with a step of the run (a new row, an Undo), and every
    // step gives the run a new revision: the text is kept by it.
    let revision = run.revision.revision();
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
                    builtin: false,
                },
            )
        },
        links,
    )
    // Its controls come into the panel's view when Tab reaches them.
    .jump_in(panel_scroll)
    .run(values)
    .on_open({
        let open = kit::on_edit(
            cx,
            |root, link: &crate::gui::pages::reader::entry::EntryLink| {
                // A followed related, feature or spell link opens in Lookup beside the run, at
                // the press: the entry by its id and file, at its place in Lookup's index now (a
                // queued place could meet a newer index).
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
    let view = if run.state.phase == crate::encounter_run::Phase::Running {
        column = column.pr(theme::XS);
        let key = p.key.clone();
        let id = run.id();
        let change = kit::on_edit(cx, move |root, press: &entry::combat::Change| {
            let Some(run) = root.app.encounters.run_mut().filter(|run| run.id() == id) else {
                return;
            };
            let Some((row, p)) = run
                .state
                .participants
                .iter()
                .enumerate()
                .find(|(_, p)| p.key == key)
            else {
                return;
            };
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

/// The tab's footer: the snapshot's notice and `Read the new version`, as kit messages.
pub(super) fn footer(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let (messages, _) = run.reference_messages(index);
    kit::messages::lines(
        ElementId::Name(format!("run-reference-footer-{index}").into()),
        &super::page_scope(),
        messages.into_plain(),
        kit::messages::handler(cx, |root, press, _, cx| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.reference_press(press);
            }
            cx.notify();
        }),
    )
}

/// What the encounter or group changed on this creature (`changes_block`): what to add by hand
/// above a stat block, the origin, `Changed`, each change with the value it replaces, and the
/// by-hand note.
pub(super) fn changes(p: &Participant, above_stat_block: bool) -> Option<AnyElement> {
    let c = colors();
    let lines = view::change_lines(p, above_stat_block);
    let mut block = kit::v_flex().gap(theme::XS);
    let mut any = false;
    if let Some(words) = lines.add_by_hand {
        any = true;
        block = block.child(kit::target(
            kit::text(Type::Body, c.participant.changed, words.clone()),
            words,
        ));
    }
    if let Some(origin) = lines.origin {
        any = true;
        block = block.child(kit::secondary_text(origin));
    }
    if let Some(word) = lines.status {
        any = true;
        block = block.child(kit::status(&kit::Status::new(
            icons::CHANGED,
            word,
            c.participant.changed,
        )));
    }
    if lines.gap {
        any = true;
        // What the DM must do comes first, in larger type; the rest the run has done.
        let (by_hand, applied): (Vec<_>, Vec<_>) = lines.rows.iter().partition(|row| row.by_hand);
        let separate = !by_hand.is_empty() && !applied.is_empty();
        for (at, row) in by_hand.iter().chain(&applied).enumerate() {
            if separate && at == by_hand.len() {
                block = block.child(kit::gap(theme::S));
            }
            let ty = if row.by_hand { Type::Body } else { Type::Small };
            let preview = view::change_preview(row);
            block = block.child(kit::target(
                kit::flex_row()
                    .flex_wrap()
                    .child(kit::text(ty, c.muted, format!("{}: ", row.label)))
                    .child(kit::text(ty, c.participant.changed, preview.clone())),
                format!("{}: {preview}", row.label),
            ));
        }
        if let Some(note) = lines.note {
            block = block.child(kit::secondary_text(note));
        }
        block = block.child(kit::gap(theme::S));
    }
    any.then(|| block.into_any_element())
}

/// The Reader's entry view as the run's row reads it. While it builds, the row is the roller in
/// the app's state context (`rolls::set_roller`): its
/// tiles show their `Ctrl+n`, the armed action and the numbers the run rolls. A press inside it
/// asks with the row as its roller, so the run rolls it (`Splat::route_rolls`); the same press in
/// Lookup stays a preview.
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
        // The entry view builds its tiles now, while the row is the roller.
        let view = self.view.render(window, cx).into_any_element();
        if let Some(ctx) = &ctx {
            rolls::set_roller(ctx, None);
            rolls::set_inspired(ctx, false);
        }
        div()
            .id("run-reader")
            .w_full()
            // Before the tile or dice link under the pointer asks (its click is a bubbling mouse
            // up), the row becomes the roller again; the next frame's poll clears it.
            .capture_any_mouse_up(move |_, _, cx| {
                if let Some(ctx) = host(cx) {
                    rolls::set_roller(&ctx, Some(row));
                }
            })
            // Enter or Space on a tile, an ability number or a dice link does what its click
            // does: its keyboard click comes with the key's release, after this.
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

/// The app's state context, where rolls wait for the frame logic.
fn host(cx: &App) -> Option<StateContext> {
    cx.try_global::<kit::markdown::Host>()
        .map(|host| host.0.clone())
}

/// Each frame on the Run page, before anything draws: what was pressed under an armed tile
///, and no roller left from a press.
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
