//! A deliberate fight start can choose its session. Opening a setup elsewhere leaves the
//! decision to Start round 1. Keep the user's exact action until the decision, never on disk.
use crate::encounter_run::Phase;
use crate::gui::pages::screen;
use crate::gui::{SplatRoot, kit};
use crate::sessions::page::{
    PlanAct,
    play::{FightFile, PlayQuestion},
};
use crate::{Page, Splat};
use gpui::{AnyElement, Context, ParentElement, Window};
use uuid::Uuid;

type Open = Box<dyn FnOnce(&mut SplatRoot, Option<Uuid>) -> Result<bool, String>>;

pub(super) struct Pending {
    campaign: Option<Uuid>,
    page: Page,
    asked: Option<Uuid>,
    question: Question,
    source: Option<FightFile>,
    open: Open,
}

/// Keep the labels that the DM saw. A sync can change a name or replace an offer.
#[derive(PartialEq, Eq)]
enum Question {
    Between([Choice; 2]),
    Resume(crate::sessions::page::play::Resume),
    Again {
        session: Uuid,
        date: String,
        name: String,
    },
}

#[derive(PartialEq, Eq)]
struct Choice {
    id: Uuid,
    description: String,
    action: String,
}

fn question(app: &mut Splat, asked: Option<Uuid>) -> Option<Question> {
    let sessions = &mut app.sessions;
    let current = sessions.gv_list_playing();
    let session = sessions.fight_destination(asked)?;
    // The screen's play bar already shows the offer to resume. Elsewhere, ask first.
    let waiting = sessions.resume_offer().filter(|_| app.page != Page::Screen);
    let other = match sessions.in_play() {
        Some(id) if id == session && waiting.is_some() => current,
        playing => playing.or(current),
    };
    let play = sessions.play_question(session, &app.timeline);
    let Some(other) = other.filter(|id| *id != session) else {
        let play = play.or_else(|| waiting.cloned().map(PlayQuestion::Waits))?;
        return Some(match play {
            PlayQuestion::Waits(offer) => Question::Resume(offer),
            PlayQuestion::PlayedOn(date) => Question::Again {
                session,
                date,
                name: sessions.gv_name_of(session)?,
            },
        });
    };
    let short = |id| sessions.added_to_name(Some(id));
    let number = |id| {
        sessions
            .place_of(id)
            .map(|at| sessions.gv_notes()[at].number)
    };
    let same = number(session) == number(other);
    let option = |id, role: &str| {
        let resume = waiting.is_some_and(|offer| offer.session == id);
        let role = if resume { "Resume session" } else { role };
        let name = sessions
            .place_of(id)
            .filter(|_| same)
            .map(|at| sessions.relative_file(&sessions.gv_notes()[at].path))
            .or_else(|| sessions.gv_name_of(id))
            .unwrap_or_else(|| "Missing session".into());
        let date = sessions
            .played_on(id, &app.timeline)
            .map(|date| format!(" · Played · {date}"))
            .unwrap_or_default();
        let action = match short(id) {
            _ if resume => "Resume session".to_owned(),
            Some(label) if !same => format!("Use {label}"),
            _ => format!("Use {}", role.to_lowercase()),
        };
        Choice {
            id,
            description: format!("{role} · {name}{date}"),
            action,
        }
    };
    let first = match (asked, app.page) {
        (None, _) => "Suggested session",
        (Some(_), Page::Run) => "Chosen session",
        (Some(_), Page::Screen) => "DM screen",
        _ => "Plan",
    };
    let second = if sessions.explicit_play().is_some() {
        "Session in play"
    } else {
        "Default session"
    };
    let mut choices = [option(session, first), option(other, second)];
    if let Some(values) = app.setup_difference([session, other]) {
        for (choice, hp) in choices.iter_mut().zip(values) {
            choice
                .description
                .push_str(&format!("\nStarting HP: {hp}."));
        }
    }
    Some(Question::Between(choices))
}

/// A fight of the plan or the DM screen names a session. Else the first actual play uses
/// today's suggestion, respecting the offer to resume a session after a restart.
pub(crate) fn start(
    root: &mut SplatRoot,
    asked: Option<Uuid>,
    planned: Option<Uuid>,
    open: impl FnOnce(&mut SplatRoot, Option<Uuid>) -> Result<bool, String> + 'static,
) -> Result<(), String> {
    let app = &mut root.app;
    let check = planned.map(|id| app.sessions.planned_fight_check(id));
    let open = move |root: &mut SplatRoot, chosen| {
        if let Some(check) = check {
            check(&mut root.app.sessions)?;
        }
        open(root, chosen)
    };
    let before = app.sessions.fight_destination(asked);
    let source = app.sessions.fight_file(planned.or(before));
    if app.sessions.explicit_play().is_none()
        || asked.is_some() && asked != app.sessions.explicit_play()
    {
        app.sessions.refresh_for_fight(source.as_ref(), before)?;
    }
    if before != app.sessions.fight_destination(asked) {
        return Err("The session changed. Check the session and start the fight again.".to_owned());
    }
    let Some(session) = before else {
        return open(root, None).map(|_| ());
    };
    let Some(question) = question(app, asked) else {
        return perform(root, session, false, Box::new(open));
    };
    root.pages.sessions.fight = Some(Pending {
        campaign: app.campaigns.active_id(),
        page: app.page,
        asked,
        question,
        source,
        open: Box::new(open),
    });
    Ok(())
}

fn perform(root: &mut SplatRoot, id: Uuid, confirmed: bool, open: Open) -> Result<(), String> {
    let play = root.app.sessions.play_with_fight(id)?;
    let origin = root.app.page;
    // Preview HP with the chosen session's rests before Begin freezes the roster.
    if root.app.page == Page::Run
        && root
            .app
            .encounters
            .run()
            .is_some_and(|run| run.state().phase == Phase::Setup)
    {
        root.app.update_carry(Some(id));
        root.app.update_setup();
    }
    if !open(root, Some(id))? {
        if let Some(save) = root.app.encounters.take_group_save() {
            // Starting from the plan normally opens the editor on a failed save.
            // The save is still waiting. Keep the session choice until it ends.
            root.app.page = origin;
            let source = root.app.sessions.fight_file(save.planned().or(Some(id)));
            let check = save
                .planned()
                .map(|session| root.app.sessions.planned_fight_check(session));
            root.ask_groups(save, move |root, save| {
                if let Err(why) = root
                    .app
                    .sessions
                    .refresh_for_fight(source.as_ref(), Some(id))
                {
                    return refuse(root, why);
                }
                let resume = move |root: &mut SplatRoot, _| {
                    if let Some(check) = check {
                        check(&mut root.app.sessions)?;
                    }
                    root.app.encounters.finish_group_save(save);
                    if root.app.encounters.go_to_run.is_none() {
                        root.app.page = Page::Encounters;
                    }
                    root.app.opened_fight()
                };
                if let Err(why) = perform(root, id, confirmed, Box::new(resume)) {
                    refuse(root, why);
                }
            });
        }
        return Ok(());
    }
    if let Some(run) = root.app.encounters.run_mut()
        && run.state().phase == Phase::Setup
    {
        // A named setup keeps its session even when play waits after a restart.
        run.page.setup_session = Some(id);
        if !confirmed && root.app.page != Page::Screen {
            return Ok(());
        }
    }
    if let Some(play) = play {
        let (id, started) = root.app.sessions.fight_plays(play);
        if root.app.page == Page::Screen {
            super::planner::began(root, id);
            screen::play_started(root, started);
        }
    }
    Ok(())
}

pub(crate) fn warning(rows: &crate::sessions::page::Rows) -> Option<kit::Message> {
    let (title, why) = rows.fight_warning()?;
    Some(kit::Message::new(kit::Tone::Warning, format!("{title}. {why}")).small())
}

fn refuse(root: &mut SplatRoot, why: String) {
    match root.app.page {
        Page::Screen => screen::refuse(root, why),
        Page::Sessions => root.app.sessions.fight_not_opened(why),
        Page::Run => root.app.tell_run(&why),
        _ => root.app.encounters.acts.refuse(why),
    }
}

pub(super) fn plan(root: &mut SplatRoot, act: PlanAct) {
    let planned = match &act {
        PlanAct::StartPlanned(_, place) => Some(place.session),
        PlanAct::Resume(target, from) => {
            if let Some(why) = root.app.encounters.resume_blocked(target, false) {
                return refuse(root, why);
            }
            *from
        }
        PlanAct::StartFight(_) | PlanAct::ContinueFight(_) => None,
        PlanAct::WholeRun(_)
        | PlanAct::NewFight
        | PlanAct::NewGroup(_)
        | PlanAct::EditGroup(_)
        | PlanAct::EditEncounter(_)
        | PlanAct::AddToFight(_)
        | PlanAct::BackToRun
        | PlanAct::ReadEntry(_)
        | PlanAct::OpenEventOnTimeline(_) => return root.app.plan_act(act),
    };
    let session = root.app.sessions.gv_selected();
    let done = start(root, session, planned, move |root, _| {
        root.app.plan_act(act);
        root.app.opened_fight()
    });
    if let Err(why) = done {
        refuse(root, why);
    }
}

/// An unnamed setup leaves play alone. From such a setup only actual combat starts play.
pub(crate) fn launch(
    root: &mut SplatRoot,
    session: Option<Uuid>,
    open: impl FnOnce(&mut SplatRoot, Option<Uuid>) + 'static,
) {
    let done = start(root, session, None, move |root, chosen| {
        open(root, chosen);
        let opened = root.app.opened_fight()?;
        Ok(if root.app.page == Page::Run {
            root.app.running_fight().is_some()
        } else {
            opened && (session.is_some() || root.app.running_fight().is_some())
        })
    });
    if let Err(why) = done {
        refuse(root, why);
    }
}

/// The first save of a plan draft still goes to its plan when started from the ledger.
pub(crate) fn draft(
    root: &mut SplatRoot,
    id: Uuid,
    another: bool,
    open: impl FnOnce(&mut SplatRoot) + 'static,
) {
    let page = &root.app.encounters;
    let session = page.editor(id).and_then(|draft| draft.from_session);
    let saved = page.saved_runs();
    let paused = saved.unfinished_of(id).filter(|_| !another);
    let back = paused.is_some_and(|run| page.open_run_is(run));
    if !back && (session.is_some() || paused.is_some_and(|run| run.round > 0)) {
        launch(root, session, move |root, _| open(root));
    } else {
        open(root);
    }
}

fn cancel(root: &mut SplatRoot) {
    root.pages.sessions.fight = None;
}

fn choose(root: &mut SplatRoot, session: Uuid) {
    let Some(pending) = root.pages.sessions.fight.take() else {
        return;
    };
    let app = &mut root.app;
    let here = pending.campaign == app.campaigns.active_id() && pending.page == app.page;
    if here
        && let Err(why) = app
            .sessions
            .refresh_for_fight(pending.source.as_ref(), Some(session))
    {
        return refuse(root, why);
    }
    if !here || question(app, pending.asked).as_ref() != Some(&pending.question) {
        return refuse(
            root,
            "The session changed. Start the fight again.".to_owned(),
        );
    }
    if let Err(why) = perform(root, session, true, pending.open) {
        refuse(root, why);
    }
}

pub(crate) fn dialog(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let pending = root.pages.sessions.fight.as_ref()?;
    let back =
        kit::Button::secondary("fight-session-cancel", "Cancel").on_click(kit::clicked(cx, cancel));
    let mut dialog = kit::Dialog::new("fight-session", "Where should this fight go?")
        .action(back)
        .on_escape(kit::on_act(cx, cancel));
    let (session, play) = match &pending.question {
        Question::Between([first, other]) => {
            let id = other.id;
            let button = kit::Button::secondary("fight-session-other", other.action.clone())
                .blocked(root.app.sessions.resume_blocked(id))
                .on_click(kit::clicked(cx, move |root| choose(root, id)));
            dialog = dialog
                .child(kit::body_text("Choose where to add new notes and events."))
                .children([other, first].map(|choice| kit::body_text(choice.description.clone())))
                .action(button);
            (first.id, first.action.clone())
        }
        Question::Resume(offer) => {
            dialog = dialog.child(kit::body_text(format!(
                "Resume “{}” to add this fight and new notes there.",
                offer.label
            )));
            (offer.session, "Resume session".to_owned())
        }
        Question::Again {
            session,
            date,
            name,
        } => {
            let words = format!(
                "“{name}” was played. Its date is {date}. Play it again to add this fight and new notes there."
            );
            let new = kit::Button::secondary("fight-session-new", "New session")
                .opens_form()
                .blocked(super::locked(root))
                .on_click(kit::clicked(cx, |root| {
                    cancel(root);
                    super::planner::start_new_session(root);
                }));
            dialog = dialog.child(kit::body_text(words)).action(new);
            (*session, "Play again".to_owned())
        }
    };
    let act = kit::Button::primary("fight-session-use", play)
        .blocked(root.app.sessions.resume_blocked(session))
        .on_click(kit::clicked(cx, move |root| choose(root, session)));
    Some(dialog.action(act).present(window, cx))
}
