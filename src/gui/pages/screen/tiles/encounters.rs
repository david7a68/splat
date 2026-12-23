//! The plan's fights and groups that are still to come.
use super::super::listed_fight;
use super::super::tile::{Control, Room, RowAct, RowContent, RowControls, View};
use crate::encounter_run::{Run, RunGroup, RunTarget, Standing};
use crate::encounters::ListAction;
use crate::gui::pages::sessions::with_plan;
use crate::gui::theme::{Density, MIN_TARGET, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::ContentIndex;
use crate::sessions::page::{Plan, PlanAct, Rows, What, fight_words};
use crate::timeline::{Book, FightStatus};
use gpui::{IntoElement, ParentElement, Styled, div, px};
use std::{rc::Rc, sync::Arc};
use uuid::Uuid;

const NOTHING_LEFT: &str = "No upcoming fights or groups.";
const NAME_LEAST: f32 = 96.0;

pub(super) fn view(room: &mut Room) -> View {
    let index = room.root.app.lookup.index();
    let shown = match super::section::shown_session(room) {
        Ok(shown) => shown,
        Err(none) => return none,
    };
    let found = with_plan(room.root, |sessions, _, book, plan| {
        let index = index.as_deref();
        let rows = sessions.plan_rows(shown, book, plan.files(), index);
        let coming = rows.map(|rows| coming(&rows, book, plan, index));
        // A fight that ended goes on by the Timeline.
        let unsettled = book.conflict().then_some(Run::UNSETTLED);
        (coming, plan.blocked.or(unsettled).map(str::to_owned))
    });
    let Some((coming, blocked)) = found else {
        return View::empty(NOTHING_LEFT, None);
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
    let more = |row: &Coming| {
        let act = kit::Button::quiet("measure", Act::of(row, run).word()).density(Density::Read);
        let act = if below {
            px(0.)
        } else {
            act.width(room.window)
        };
        let words = row.second().unwrap_or_default();
        let words = kit::measure::width(room.window, Type::Small, &words);
        words > room.content_width() - act - S * 4.0
    };
    // A long second line takes one line more while the tile has the room for each of them.
    let mut two: Vec<_> = coming.iter().map(more).collect();
    let lines = two.iter().filter(|two| **two).count() as f32;
    if height * coming.len() as f32 + Type::Small.line_px() * lines > room.body_height {
        two.fill(false);
    }
    let height = |at: usize| {
        height
            + if two[at] {
                Type::Small.line_px()
            } else {
                px(0.)
            }
    };
    let items = |_: &Room| {
        let rows = coming.iter().enumerate();
        rows.map(|(at, row)| (row.key.clone(), height(at)))
            .collect()
    };
    View::body(
        room.rows(None, items, None, |room, at, controls| RowContent {
            below,
            ..row(
                room,
                &coming[at],
                (blocked.as_deref(), run, two[at]),
                controls,
            )
        }),
    )
}

/// A fight or a group still to come.
struct Coming {
    key: String,
    name: String,
    what: ComingWhat,
}

impl Coming {
    /// The second line of a fight or a group, which can need more room than one line.
    fn second(&self) -> Option<String> {
        match &self.what {
            ComingWhat::Fight(_, words, ..) => Some(words.clone()),
            ComingWhat::Group(group, _) => Some(format!("Group · {}", group.summary())),
            _ => None,
        }
    }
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
    let planned = rows.list.iter().map(|row| {
        let mut name = row.name.clone();
        let (kind, what) = match &row.what {
            What::Fight(at, day) => {
                let fight = &plan.fights[*at];
                let running = plan.open_encounter == Some(fight.id);
                let shown = fight_words(plan, fight, name, day.as_deref(), running);
                name = shown.name;
                let start = (!running).then(|| match &fight.saved {
                    Some(saved) => Act::Resume(saved.target()),
                    None => Act::Start(fight.path.clone()),
                });
                (
                    "fight",
                    ComingWhat::Fight(fight.id, shown.words, shown.strong, start),
                )
            }
            What::Group(at) => {
                let group = plan.groups[*at].clone();
                let joins = plan.arrivals_open && !group.members.is_empty();
                ("group", ComingWhat::Group(group, joins))
            }
            What::Many(paths, true) => ("group", ComingWhat::Many(paths.clone())),
            What::Many(paths, false) => ("fight", ComingWhat::Many(paths.clone())),
        };
        Coming {
            key: format!("{kind}-{}", row.name.to_lowercase()),
            name,
            what,
        }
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
    Group(Uuid),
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
                None => Self::Group(group.id),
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
        match self {
            Self::Continue(run) => listed_fight(root, ListAction::ContinueFight(run)),
            Self::Resume(run) => listed_fight(root, ListAction::Resume(run)),
            Self::Start(path) => listed_fight(root, ListAction::Run(path)),
            Self::Back(_) => {
                root.app.plan_act(PlanAct::BackToRun);
                Ok(())
            }
            Self::Join(shown, group) => match root.app.encounters.run_mut() {
                Some(run) if run.id() == shown => run.join_from_plan(group),
                Some(_) => Ok(()),
                None => Err("No fight is open.".to_owned()),
            },
            Self::Group(id) => edit_group(root, id),
            Self::Session => {
                read(root, None);
                Ok(())
            }
        }
    }
}

fn edit_group(root: &mut SplatRoot, id: Uuid) -> Result<(), String> {
    use crate::encounters::PlanOpen;
    let blocked = with_plan(root, |_, _, _, plan| plan.group_blocked.map(str::to_owned));
    if let Some(why) = blocked.flatten() {
        return Err(why);
    }
    root.app.sessions.gv_go_to_shown()?;
    let session = root.app.sessions.gv_selected();
    root.app.page = match root.app.encounters.open_group_in_plan(id, session) {
        PlanOpen::Opened => {
            root.app.sessions.gv_group_opened();
            crate::Page::Sessions
        }
        PlanOpen::Failed => crate::Page::Encounters,
    };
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
    if sessions.gv_go_to_shown().is_ok() && !sessions.gv_locked() && !sessions.agenda_open() {
        sessions.toggle_agenda();
    }
}

fn row(
    room: &Room,
    row: &Coming,
    (blocked, run, two): (Option<&str>, Option<(Uuid, &'static str)>, bool),
    controls: &RowControls,
) -> RowContent {
    let c = colors();
    let small = |ink, words: String| kit::text::one_line(Type::Small, ink, words);
    let long = |strong: Vec<std::ops::Range<usize>>| {
        let line = kit::text::with_strong(row.second().unwrap_or_default(), strong).w_full();
        match two {
            true => line.line_clamp(2).text_ellipsis(),
            false => line.truncate(),
        }
    };
    let name = row.name.clone();
    let many = |paths: &[String]| format!("{} files match:", paths.len());
    let (link, second, accessible) = match &row.what {
        ComingWhat::Continue(state, _, encounter) => {
            let verb = encounter.map_or("Open Session", |_| "Read last fight");
            let second = small(c.text, state.clone()).into_any_element();
            (*encounter, second, format!("{verb}: {name}"))
        }
        ComingWhat::Fight(id, _, strong, _) => {
            let read = format!("Read encounter: {name}");
            (Some(*id), long(strong.clone()).into_any_element(), read)
        }
        ComingWhat::Group(group, _) => {
            let read = format!("Read group: {name}");
            (Some(group.id), long(Vec::new()).into_any_element(), read)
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
    let held = match (&row.what, &act) {
        (ComingWhat::Fight(id, ..), Act::Start(_)) => {
            room.root.app.encounters.fight_blocked(*id, None)
        }
        (ComingWhat::Fight(id, ..), Act::Resume(target)) => {
            room.root.app.encounters.fight_blocked(*id, Some(target))
        }
        (_, Act::Continue(_)) => blocked.map(str::to_owned),
        _ => None,
    };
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
            let edit = Act::Group(group.id);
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
