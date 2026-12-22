//! The run strip above every other page while a run is open.
use super::measure;
use crate::encounter_run::{NEXT_STEP, NOBODY_PRESENT, Phase, Run};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::{Page, party};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div,
};
use kit::WithTooltip as _;
use splat_party::combat_sync::SyncState;
use theme::{Density, Type, colors};

pub(crate) fn back_label(run: &Run) -> &'static str {
    match run.state().phase {
        Phase::Setup => "Back to setup",
        Phase::Running => crate::encounters::BACK_TO_FIGHT,
        Phase::Ended { .. } => "Back to results",
    }
}

pub(crate) fn strip_height(root: &SplatRoot) -> Option<Pixels> {
    (root.app.encounters.has_run() && root.app.page != Page::Run)
        .then(|| Density::Glance.control() + theme::S)
}

pub(crate) fn render_strip(
    root: &mut SplatRoot,
    height: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let Some(run) = root.app.encounters.run() else {
        return div().into_any_element();
    };
    let running = super::is_running(run);
    let room = window.viewport_size().width - root.rail_width(window, cx);
    let reminders = run.turn_reminders();
    let stopped = run.sync_stopped();
    let unsaved = run.save_problem();
    let mut syncs = run.syncs().values();
    let problem = unsaved.is_some()
        || syncs.any(|sync| matches!(sync.state(), SyncState::Conflict | SyncState::Error));
    let share = room
        / if problem && reminders.is_some() {
            10.0
        } else {
            4.0
        };
    let refusal = run
        .undo_refused()
        .filter(|_| running)
        .map(|why| format!("Not undone: {why}"));
    let line = |ty, color, words: String| kit::text::one_line(ty, color, words);
    let scope = kit::UndoScope::new("run-strip");
    let name = line(Type::Heading, c.text, run.name.clone());
    let turn = run.current_name().filter(|_| running).map(|turn| {
        let shown = measure::fit_name(window, Type::Name, &turn, share);
        let whole = format!("{turn}’s turn");
        let words = if shown == turn { whole.clone() } else { shown };
        kit::named_target(
            kit::text(Type::Name, c.turn.current, words)
                .id("run-strip-current")
                .flex_none()
                .whitespace_nowrap()
                .with_tooltip(whole),
            gpui::Role::Label,
            format!("Current turn: {turn}"),
        )
    });
    let nobody = (running && run.state().nobody_present()).then(|| {
        super::cut(
            "run-strip-empty",
            line(Type::Strong, c.result.warning, "Nobody present".into()),
            NOBODY_PRESENT.into(),
        )
    });
    let next = run.next_name().filter(|_| running).map(|next| {
        let words = format!("Next: {next}");
        super::cut(
            "run-strip-next",
            line(Type::Small, c.turn.next, words.clone()),
            words,
        )
    });
    let review = super::header::review_link(run, "run-strip-conflict", share, window, cx);
    let busy = review.is_some() || unsaved.is_some() || refusal.is_some();
    let middle = if busy || stopped || reminders.is_some() {
        div().flex_1().into_any_element()
    } else {
        crate::gui::live_rolls::space(&root.app.party.reader, cx).into_any_element()
    };
    let stopped = (stopped && !root.app.party.sync_stopped)
        .then(|| kit::status(&kit::Status::of(&party::SyncStopped::rail())));
    let unsaved = unsaved.map(|why| {
        let word = crate::design::save_row::SaveWord::NotSaved.status();
        kit::target(
            div()
                .id("run-strip-save")
                .child(kit::status(&kit::Status::of(&word)))
                .with_tooltip(why.clone()),
            why,
        )
    });
    let refusal = refusal.map(|words| {
        super::cut(
            "run-strip-not-undone",
            line(Type::Small, c.result.error, words.clone()),
            words,
        )
    });
    let reminders = reminders.map(|words| {
        div().flex_none().child(super::turn_reminder(
            "run-strip-reminders",
            words,
            share,
            window,
        ))
    });
    let undo = (running && run.last_step() == Some(NEXT_STEP)).then(|| {
        let label = run.undo_label();
        let button = kit::Button::secondary("run-strip-undo", "Undo turn")
            .density(Density::Read)
            .name(label.clone())
            .hint(label);
        let press = super::on_run_plain(cx, |run| {
            if run.last_step() == Some(NEXT_STEP) {
                run.undo();
            }
        });
        kit::Undo::new(&scope, None, button, press)
    });
    let back = kit::Button::secondary("run-strip-back", back_label(run))
        .density(Density::Read)
        .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| root.show_page(Page::Run, cx)));
    let next_turn = running.then(|| {
        kit::Button::secondary("run-strip-next-turn", "Next turn")
            .icon(icons::NEXT)
            .density(Density::Read)
            .blocked(run.state().nobody_present().then_some(NOBODY_PRESENT))
            .on_click(kit::clicked(cx, |root| {
                if let Some(run) = root.app.encounters.run_mut() {
                    run.next_turn();
                }
                let gave_way = root.app.notes_gave_way;
                root.app.sessions.after_a_step_back_to_note(gave_way);
            }))
    });
    scope
        .surface(div().id("run-strip"))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme::S)
        .w_full()
        .h(height)
        .flex_none()
        .px(theme::M)
        .py(theme::XS)
        .bg(c.current_row)
        .child(super::cut("run-strip-encounter", name, run.name.clone()))
        .child(kit::text(Type::Strong, c.text, run.state_words(false)).flex_none())
        .children(turn)
        .children(nobody)
        .children(next)
        .child(middle)
        .children(review)
        .children(stopped)
        .children(unsaved)
        .children(refusal)
        .children(reminders)
        .children(undo)
        .child(back)
        .children(next_turn)
        .into_any_element()
}
