//! The plan's fights and groups that are still to come.
use super::super::tile::{Control, Room, RowAct, RowContent, RowControls, View};
use crate::design::outcome::{KeptLine, PaneFrame, Said, UndoStep};
use crate::encounter_run::{JoinRefused, RunGroup, RunTarget, Standing};
use crate::gui::pages::sessions::{plan_act, with_plan};
use crate::gui::theme::{Density, MIN_TARGET, S, Type, TypeExt as _, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::ContentIndex;
use crate::sessions::page::{Plan, PlanAct, Rows, What, fight_words};
use crate::timeline::{Book, FightStatus};
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, px};
use std::{rc::Rc, sync::Arc};
use uuid::Uuid;

const NOTHING_LEFT: &str = "No upcoming fights or groups.";
const NAME_LEAST: f32 = 96.0;

pub(super) fn view(room: &mut Room) -> View {
    let index = room.root.app.lookup.index();
    let played = room.root.app.sessions.gv_played();
    let found = played.and_then(|played| {
        with_plan(room.root, |sessions, _, book, plan| {
            let index = index.as_deref();
            let rows = sessions.plan_rows(played, book, plan.files(), index);
            let coming = rows.map(|rows| coming(&rows, book, plan, index));
            (coming, plan.blocked.map(str::to_owned))
        })
    });
    let Some((coming, blocked)) = found else {
        return super::section::no_session(room);
    };
    let coming = match coming {
        Ok(coming) => coming,
        Err(fault) => return View::missing(fault.words, Some(fault.next)),
    };
    if coming.is_empty() {
        let open = room.link("plan", "Open Session", |root, _, cx| {
            open_plan(root);
            root.show_page(crate::Page::Sessions, cx);
        });
        return View::empty(NOTHING_LEFT, Some(open.into_any_element()));
    }
    let run = room.root.app.encounters.run();
    let run = run.map(|run| (run.id(), crate::gui::pages::run::back_label(run)));
    let button = kit::Button::quiet("measure", "Continue fight").density(Density::Read);
    let beside = px(NAME_LEAST) + S * 3.0 + button.width(room.window);
    let below = room.narrow() || room.content_width() < beside;
    let under = if below {
        Density::Read.control()
    } else {
        px(0.)
    };
    let height = MIN_TARGET + Type::Small.line_px() + XS * 2.0 + under;
    let items = |_: &Room| coming.iter().map(|row| (row.key.clone(), height)).collect();
    View::body(
        room.rows(None, items, None, |room, at, controls| RowContent {
            below,
            ..row(room, &coming[at], blocked.as_deref(), run, controls)
        }),
    )
}

/// A fight or a group still to come.
struct Coming {
    key: String,
    name: String,
    what: ComingWhat,
}

enum ComingWhat {
    /// The last fight of the session: its state, its file and its encounter.
    Continue(String, RunTarget, Option<Uuid>),
    /// Its words with their strong ranges, and its start. No start while it runs.
    Fight(Uuid, String, Vec<std::ops::Range<usize>>, Option<Act>),
    /// Whether it can join the fight that is open.
    Group(Arc<RunGroup>, bool),
    Many(Vec<String>),
}

fn coming(rows: &Rows, book: &Book, plan: &Plan<'_>, index: Option<&ContentIndex>) -> Vec<Coming> {
    let last = rows.continues.map(|at| &book.events()[at]);
    let last = last.filter(|event| event.run != book.open_id());
    let last = last.and_then(|event| {
        let run = event.run?;
        let saved: Vec<_> = plan.saved_runs.with_id(run).collect();
        let what = match saved[..] {
            [saved] if saved.standing == Standing::Ended => {
                let is_encounter = |id: &Uuid| {
                    let at = index.and_then(|index| index.position(*id));
                    at.zip(index)
                        .is_some_and(|(at, index)| index.items[at].entry.kind == "encounter")
                };
                let state = FightStatus::Saved(saved).summary(true);
                let encounter = Some(saved.source).filter(is_encounter);
                ComingWhat::Continue(state, saved.target(), encounter)
            }
            [_, _, ..] => {
                let paths = saved.iter().map(|saved| saved.path.display().to_string());
                ComingWhat::Many(paths.collect())
            }
            _ => return None,
        };
        Some(Coming {
            key: format!("continue-{run}"),
            name: event.title.clone(),
            what,
        })
    });
    let planned = rows.list.iter().filter_map(|row| {
        let (kind, what) = match &row.what {
            What::Scene(_) => return None,
            What::Fight(at, day) => {
                let fight = &plan.fights[*at];
                let running = plan.open_encounter == Some(fight.id);
                let (words, strong) = fight_words(fight, day.as_deref(), running);
                let start = (!running).then(|| match &fight.saved {
                    Some(saved) => Act::Resume(saved.target()),
                    None => Act::Start(fight.path.clone()),
                });
                ("fight", ComingWhat::Fight(fight.id, words, strong, start))
            }
            What::Group(at) => {
                let group = plan.groups[*at].clone();
                let joins = plan.arrivals_open && !group.members.is_empty();
                ("group", ComingWhat::Group(group, joins))
            }
            What::Many(paths, true) => ("group", ComingWhat::Many(paths.clone())),
            What::Many(paths, false) => ("fight", ComingWhat::Many(paths.clone())),
        };
        Some(Coming {
            key: format!("{kind}-{}", row.name.to_lowercase()),
            name: row.name.clone(),
            what,
        })
    });
    last.into_iter().chain(planned).collect()
}

#[derive(Clone)]
enum Act {
    Continue(RunTarget),
    Resume(RunTarget),
    Start(String),
    Back(&'static str),
    Join(Uuid, Arc<RunGroup>),
    Group(String),
    Session,
}

impl Act {
    fn of(row: &Coming, run: Option<(Uuid, &'static str)>) -> Self {
        match &row.what {
            ComingWhat::Continue(_, run, _) => Self::Continue(run.clone()),
            ComingWhat::Fight(.., Some(start)) => start.clone(),
            ComingWhat::Fight(.., None) => {
                Self::Back(run.map_or(crate::encounters::BACK_TO_FIGHT, |(_, label)| label))
            }
            ComingWhat::Group(group, joins) => match run.filter(|_| *joins) {
                Some((run, _)) => Self::Join(run, group.clone()),
                None => Self::Group(group.path.clone()),
            },
            ComingWhat::Many(_) => Self::Session,
        }
    }

    fn word(&self) -> &'static str {
        match self {
            Self::Continue(_) => "Continue fight",
            Self::Resume(_) => crate::encounters::RESUME_FIGHT,
            Self::Start(_) => "Start fight",
            Self::Back(label) => label,
            Self::Join(..) => "Add to fight now",
            Self::Group(_) => "Edit group",
            Self::Session => "Open Session",
        }
    }

    fn press(self, root: &mut SplatRoot) -> Result<(), String> {
        let ask = |root: &mut SplatRoot, act| {
            root.app.plan_on_screen = true;
            plan_act(root, act);
            Ok(())
        };
        match self {
            Self::Continue(run) => ask(root, PlanAct::ContinueFight(run)),
            Self::Resume(run) => ask(root, PlanAct::Resume(run)),
            Self::Start(path) => ask(root, PlanAct::StartFight(path)),
            Self::Back(_) => ask(root, PlanAct::BackToRun),
            Self::Join(shown, group) => match root.app.encounters.run_mut() {
                Some(run) if run.id() == shown => {
                    run.join_from_plan(group).map_err(|refused| match refused {
                        JoinRefused::Typed(refusal) => refusal.words().to_string(),
                        JoinRefused::Words(words) => words,
                    })
                }
                Some(_) => Ok(()),
                None => Err("No fight is open.".to_owned()),
            },
            Self::Group(path) => edit_group(root, &path),
            Self::Session => {
                read(root, None);
                Ok(())
            }
        }
    }
}

fn edit_group(root: &mut SplatRoot, path: &str) -> Result<(), String> {
    use crate::encounters::PlanOpen;
    let blocked = with_plan(root, |_, _, _, plan| plan.group_blocked.map(str::to_owned));
    if let Some(why) = blocked.flatten() {
        return Err(why);
    }
    let campaign = root
        .app
        .campaigns
        .active_campaign()
        .ok_or("No campaign is open.")?;
    if root.app.sessions.gv_open_played().is_some() {
        match root.app.encounters.open_group_in_plan(path, &campaign) {
            PlanOpen::Opened => root.app.sessions.gv_group_opened(),
            PlanOpen::Refused(why) => return Err(why.to_owned()),
            PlanOpen::Failed => {
                root.app.page = crate::Page::Encounters;
                return Ok(());
            }
        }
    }
    root.app.page = crate::Page::Sessions;
    Ok(())
}

fn read(root: &mut SplatRoot, id: Option<Uuid>) {
    if let Some(id) = id {
        root.app.lookup.open_id(id);
        super::super::show_link(root);
    } else {
        open_plan(root);
        root.app.page = crate::Page::Sessions;
    }
}

fn open_plan(root: &mut SplatRoot) {
    let sessions = &mut root.app.sessions;
    if sessions.gv_open_played().is_some() && !sessions.gv_locked() && !sessions.agenda_open() {
        sessions.toggle_agenda();
    }
}

fn row(
    room: &Room,
    row: &Coming,
    blocked: Option<&str>,
    run: Option<(Uuid, &'static str)>,
    controls: &RowControls,
) -> RowContent {
    let c = colors();
    let small = |ink, words: String| kit::text::one_line(Type::Small, ink, words);
    let name = row.name.clone();
    let many = |paths: &[String]| format!("{} files match:", paths.len());
    let (link, second, accessible) = match &row.what {
        ComingWhat::Continue(state, _, encounter) => {
            let verb = encounter.map_or("Open Session", |_| "Read last fight");
            let second = small(c.text, state.clone()).into_any_element();
            (*encounter, second, format!("{verb}: {name}"))
        }
        ComingWhat::Fight(id, words, strong, _) => {
            let read = format!("Read encounter: {name}");
            (Some(*id), strong_line(words.clone(), strong.clone()), read)
        }
        ComingWhat::Group(group, _) => {
            let second = small(c.muted, format!("Group · {}", group.summary()));
            let read = format!("Read group: {name}");
            (Some(group.id), second.into_any_element(), read)
        }
        ComingWhat::Many(paths) => {
            let icon = kit::icon(icons::WARN, Type::Small, c.result.warning);
            let words = div().flex_1().min_w_0().child(small(c.muted, many(paths)));
            let second = kit::h_flex()
                .gap(XS)
                .w_full()
                .min_w_0()
                .child(icon)
                .child(words);
            (
                None,
                second.into_any_element(),
                format!("{name}: {}", many(paths)),
            )
        }
    };
    let open: RowAct = Rc::new(move |root, _, _| read(root, link));
    let title = link.and_then(|id| {
        let index = kit::markdown::link_index_of(room.cx);
        let to = index.and_then(|index| index.destination_of(id));
        controls.link(name.clone(), to, open.clone(), room)
    });
    let title = title.unwrap_or_else(|| {
        kit::text::one_line(Type::Body, c.text, name.clone()).into_any_element()
    });
    let title = div().w_full().min_w_0().overflow_hidden().child(title);
    let content = kit::v_flex().w_full().min_w_0().child(title).child(second);

    let act = Act::of(row, run);
    let starts = matches!(act, Act::Continue(_) | Act::Resume(_) | Act::Start(_));
    let held = blocked.filter(|_| starts).map(str::to_owned);
    let word = act.word();
    let press = |act: Act, held: Option<String>| -> RowAct {
        Rc::new(move |root, _, _| {
            let done = match &held {
                Some(why) => Err(why.clone()),
                None => act.clone().press(root),
            };
            super::super::taken(root, done);
        })
    };
    let menu = match &row.what {
        ComingWhat::Group(group, true) => {
            let edit = Act::Group(group.path.clone());
            vec![Control::new(edit.word(), "", press(edit, None))]
        }
        _ => Vec::new(),
    };
    let hover = match &row.what {
        ComingWhat::Many(paths) => Some(format!("{}\n{}", many(paths), paths.join("\n"))),
        _ => None,
    };
    let button = Control {
        icon: held.as_ref().map(|_| icons::READ_ONLY),
        hint: held.as_ref().map(|why| format!("{word} · {why}")),
        ..Control::new(word, format!("{word} for {name}"), press(act, held))
    };
    RowContent {
        hover,
        button: Some(button),
        menu,
        ..RowContent::new(accessible, content, open)
    }
}

fn strong_line(words: String, strong: Vec<std::ops::Range<usize>>) -> AnyElement {
    let style = gpui::HighlightStyle {
        color: Some(colors().text),
        font_weight: Some(gpui::FontWeight::SEMIBOLD),
        ..Default::default()
    };
    let highlights = strong.into_iter().map(|range| (range, style));
    div()
        .ty(Type::Small)
        .w_full()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_color(colors().muted)
        .child(gpui::StyledText::new(words).with_highlights(highlights))
        .into_any_element()
}

pub(in crate::gui::pages::screen) fn result<'f>(
    root: &SplatRoot,
    frame: &'f PaneFrame,
) -> Option<KeptLine<'f, ()>> {
    let (shown, name) = root.app.encounters.run()?.plan_join_result()?;
    let words = crate::sentence!("Added “{}” to the fight.", name);
    let step = UndoStep::act(format!("add {name}"));
    Some(shown.outcome(frame, |_| Said::new(words).undo(step.pressed_as(())).into()))
}
