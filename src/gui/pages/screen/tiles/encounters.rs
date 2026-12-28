//! The fights of the session in play: the open one, a paused one, the plan's fights and groups that
//! are still to come, and the ended ones.
use super::super::listed_fight;
use super::super::tile::{Control, Room, RowAct, RowContent, RowControls, View};
use crate::encounter_run::{CONTINUE_DISK_CHANGED, PlanPlace, Run, RunGroup, RunTarget, Standing};
use crate::encounters::ListAction;
use crate::gui::pages::sessions::with_plan;
use crate::gui::theme::{Density, MIN_TARGET, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::lookup::ContentIndex;
use crate::sessions::page::{Plan, PlanAct, Rows, What, planned_fight};
use crate::timeline::{Book, FightStatus};
use gpui::{IntoElement, ParentElement, Styled, div, prelude::FluentBuilder as _, px};
use std::{rc::Rc, sync::Arc};
use uuid::Uuid;

const NOTHING_LEFT: &str = "No upcoming fights or groups.";

pub(super) fn view(room: &mut Room) -> View {
    let index = room.root.app.lookup.index();
    let shown = match super::section::shown_session(room) {
        Ok(shown) => shown,
        Err(none) => return none,
    };
    let found = with_plan(room.root, |sessions, _, book, plan| {
        let index = index.as_deref();
        let rows = sessions.plan_rows(shown, book, plan.files(), index);
        let coming = rows.map(|rows| {
            (
                coming(&rows, book, plan, index),
                rows.fight_warning()
                    .map(|(title, why)| (title, why.to_owned())),
            )
        });
        // A fight that ended goes on by the Timeline.
        let unsettled = book.conflict().then_some(CONTINUE_DISK_CHANGED);
        (coming, plan.blocked.or(unsettled).map(str::to_owned))
    });
    let Some((coming, blocked)) = found else {
        return View::empty(NOTHING_LEFT, None);
    };
    let (mut coming, problem) = match coming {
        Ok(coming) => coming,
        Err(fault) => return View::missing(fault.words, Some(fault.next)),
    };
    if let Some((title, why)) = &problem {
        coming.insert(
            0,
            Coming {
                key: "plan-problem".into(),
                name: (*title).into(),
                what: ComingWhat::Problem(why.clone()),
            },
        );
    }
    if coming.is_empty() {
        let open = room.link("plan", "Open Session", |root, _, _| read(root, None));
        return View::empty(NOTHING_LEFT, Some(open.into_any_element()));
    }
    let run = room.root.app.encounters.run().map(Run::id);
    let buttons = coming
        .iter()
        .map(|row| button(room, row, blocked.as_deref(), run));
    let buttons: Vec<Option<Control>> = buttons.collect();
    let below = room.narrow();
    let under = if below {
        Density::Read.control()
    } else {
        px(0.)
    };
    let small = Type::Small.line_px();
    let base = MIN_TARGET + small + XS * 2.0 + under;
    let measure = |(row, button): (&Coming, &Option<Control>)| {
        let button = button.as_ref().filter(|_| !below);
        let beside = button.map_or(px(0.), |button| button.width(room.window));
        let inset = beside + S * 4.0;
        let available = room.content_width() - inset;
        let words = row.second();
        let detail = kit::measure::width(room.window, Type::Small, &words);
        let lines = if detail > available {
            kit::measure::plain_lines(room.window, Type::Small, &words, available)
        } else {
            1
        };
        let width = button.filter(|_| !words.is_empty()).map(|_| {
            let name = kit::measure::width(room.window, Type::Body, &row.name);
            name.max(detail) + inset
        });
        Detail {
            words,
            lines,
            width,
            cut: false,
        }
    };
    let mut details: Vec<_> = coming.iter().zip(&buttons).map(measure).collect();
    // Give each long roster a second line first, then use spare lines in plan order.
    let spare = room.body_height - base * coming.len() as f32;
    let mut spare = (spare / small).max(0.0) as usize;
    let need = details.iter().filter(|detail| detail.lines > 1).count();
    let mut reserved = spare.min(need);
    for detail in details.iter_mut().filter(|detail| detail.lines > 1) {
        reserved = reserved.saturating_sub(1);
        let limit = 1 + spare - reserved;
        detail.cut = detail.lines > limit;
        detail.lines = detail.lines.min(limit);
        spare -= detail.lines - 1;
    }
    let height = |at: usize| base + small * (details[at].lines - 1) as f32;
    let items = |_: &Room| {
        let rows = coming.iter().enumerate();
        rows.map(|(at, row)| (row.key.clone(), height(at)))
            .collect()
    };
    let mut view = View::body(
        room.rows(None, items, None, |room, at, controls| RowContent {
            below,
            hover_width: details[at].width,
            ..row(
                room,
                &coming[at],
                buttons[at].clone(),
                &details[at],
                controls,
            )
        }),
    );
    view.warning = problem.map(|(_, why)| why);
    view
}

struct Detail {
    words: String,
    lines: usize,
    width: Option<gpui::Pixels>,
    cut: bool,
}

/// A fight of the session, or a group still to come.
struct Coming {
    key: String,
    name: String,
    what: ComingWhat,
}

impl Coming {
    /// The second line, which can need more room than one line.
    fn second(&self) -> String {
        match &self.what {
            ComingWhat::Played(words, ..)
            | ComingWhat::Fight(_, words, ..)
            | ComingWhat::Problem(words) => words.clone(),
            ComingWhat::Group(group, _) => format!("Group · {}", group.summary()),
            ComingWhat::Many(_) => String::new(),
        }
    }
}

enum ComingWhat {
    /// A fight that started in this session: its state, its act and its encounter. The one that is
    /// open leads back to it, and only the last one that ended can go on.
    Played(String, Option<Act>, Option<Uuid>),
    /// Its words with their strong ranges, and its act.
    Fight(Uuid, String, Vec<std::ops::Range<usize>>, Act),
    /// Whether it can join the fight that is open.
    Group(Arc<RunGroup>, bool),
    Many(Vec<String>),
    Problem(String),
}

fn coming(rows: &Rows, book: &Book, plan: &Plan<'_>, index: Option<&ContentIndex>) -> Vec<Coming> {
    let open = book.open_id();
    let is_encounter = |id: &Uuid| {
        let at = index.and_then(|index| index.position(*id));
        at.zip(index)
            .is_some_and(|(at, index)| index.items[at].entry.kind == "encounter")
    };
    let started = rows.fights.iter().filter_map(|&(at, run)| {
        let saved: Vec<_> = plan.saved_runs.with_id(run).collect();
        if Some(run) == open {
            let open = plan.open_fight.as_ref()?;
            let encounter = saved.first().map(|saved| saved.source);
            let encounter = encounter.filter(is_encounter);
            let back = Some(Act::Back(open.back));
            let row = Coming {
                key: format!("open-{run}"),
                name: book.events()[at].title.clone(),
                what: ComingWhat::Played(open.words.clone(), back, encounter),
            };
            return Some((0, row));
        }
        let (rank, what) = match saved[..] {
            [saved] => {
                let goes_on = rows.continues == Some(at);
                let (rank, act) = match saved.standing {
                    Standing::Unfinished => (1, Some(Act::Resume(saved.target(), None))),
                    Standing::Ended if goes_on => (2, Some(Act::Continue(saved.target()))),
                    Standing::Ended => (4, None),
                };
                let state = FightStatus::Saved(saved).summary(goes_on);
                let encounter = Some(saved.source).filter(is_encounter);
                (rank, ComingWhat::Played(state, act, encounter))
            }
            [_, _, ..] => {
                let paths = saved
                    .iter()
                    .map(|saved| plan.saved_runs.display_path(&saved.path));
                (2, ComingWhat::Many(paths.collect()))
            }
            _ => return None,
        };
        let row = Coming {
            key: format!("{}-{run}", if rank == 4 { "ended" } else { "continue" }),
            name: book.events()[at].title.clone(),
            what,
        };
        Some((rank, row))
    });
    let planned = rows.list.iter().filter_map(|row| {
        let mut name = row.name.clone();
        let (kind, what) = match &row.what {
            What::Fight(at, day) => {
                let fight = &plan.fights[*at];
                let shown = planned_fight(rows, row, (*at, day.as_deref()), plan);
                name = shown.name;
                let act = match (shown.open, shown.saved) {
                    (Some(open), _) => Act::Back(open.back),
                    (None, Some(saved)) => Act::Resume(saved.target(), Some(shown.place?.session)),
                    (None, None) => Act::Start(fight.path.clone(), shown.place?),
                };
                (
                    "fight",
                    ComingWhat::Fight(fight.id, shown.words, shown.strong, act),
                )
            }
            What::Group(at) => {
                let group = plan.groups[*at].clone();
                let joins = plan.arrivals_open && !group.members.is_empty();
                ("group", ComingWhat::Group(group, joins))
            }
            What::Many(paths, true) => ("group", ComingWhat::Many(paths.clone())),
            What::Many(paths, false) => ("fight", ComingWhat::Many(paths.clone())),
            What::Rest(_) => return None,
        };
        let row = Coming {
            key: format!(
                "{kind}-{}-{}",
                row.name.to_lowercase(),
                row.place.as_ref()?.key
            ),
            name,
            what,
        };
        Some((3, row))
    });
    // The open fight, the paused ones, the last one, what is still to come, then the others that ended.
    let mut all: Vec<_> = started.chain(planned).collect();
    all.sort_by_key(|(rank, _)| *rank);
    all.into_iter().map(|(_, row)| row).collect()
}

#[derive(Clone)]
enum Act {
    Continue(RunTarget),
    Resume(RunTarget, Option<Uuid>),
    Start(String, PlanPlace),
    Back(&'static str),
    Join(Uuid, Arc<RunGroup>),
    Group(Uuid),
    Session,
}

impl Act {
    /// None for a fight that is over.
    fn of(row: &Coming, run: Option<Uuid>) -> Option<Self> {
        Some(match &row.what {
            ComingWhat::Played(_, act, _) => return act.clone(),
            ComingWhat::Fight(.., act) => act.clone(),
            ComingWhat::Group(group, joins) => match run.filter(|_| *joins) {
                Some(run) => Self::Join(run, group.clone()),
                None => Self::Group(group.id),
            },
            ComingWhat::Many(_) | ComingWhat::Problem(_) => Self::Session,
        })
    }

    fn word(&self) -> &'static str {
        match self {
            Self::Continue(_) => "Continue fight",
            Self::Resume(..) => crate::encounters::RESUME_FIGHT,
            Self::Start(..) => "Start fight",
            Self::Back(label) => label,
            Self::Join(..) => "Add to fight now",
            Self::Group(_) => "Edit group",
            Self::Session => "Open Session",
        }
    }

    fn press(self, root: &mut SplatRoot) -> Result<(), String> {
        match self {
            Self::Continue(run) => listed_fight(root, None, ListAction::ContinueFight(run)),
            Self::Resume(run, from) => listed_fight(root, from, ListAction::Resume(run)),
            Self::Start(path, place) => listed_fight(
                root,
                Some(place.session),
                ListAction::StartPlanned(path, place),
            ),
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
    let blocked = with_plan(root, |_, _, _, plan| plan.group_blocked.map(str::to_owned));
    if let Some(why) = blocked.flatten() {
        return Err(why);
    }
    root.app.sessions.gv_go_to_shown()?;
    let session = root.app.sessions.gv_selected();
    root.app.edit_encounter(id, session)
}

fn read(root: &mut SplatRoot, id: Option<Uuid>) {
    if let Some(id) = id {
        root.app.lookup.open_id(id);
        super::super::show_link(root);
    } else {
        let sessions = &mut root.app.sessions;
        if sessions.gv_go_to_shown().is_ok() && !sessions.gv_locked() && !sessions.agenda_open() {
            sessions.toggle_agenda();
        }
        root.app.page = crate::Page::Sessions;
    }
}

fn press(act: Act, held: Option<String>) -> RowAct {
    Rc::new(move |root, _, _| {
        let done = match &held {
            Some(why) => Err(why.clone()),
            None => act.clone().press(root),
        };
        super::super::taken(root, done);
    })
}

/// The button of a row. A blocked one has an icon and says why.
fn button(room: &Room, row: &Coming, blocked: Option<&str>, run: Option<Uuid>) -> Option<Control> {
    let act = Act::of(row, run)?;
    let encounters = &room.root.app.encounters;
    let held = match (&row.what, &act) {
        (ComingWhat::Fight(id, ..), Act::Start(..)) => encounters.fight_blocked(*id, None),
        (_, Act::Resume(target, _)) => encounters.resume_blocked(target, false),
        (_, Act::Continue(_)) => blocked.map(str::to_owned),
        _ => None,
    };
    let word = act.word();
    let name = match &row.what {
        ComingWhat::Problem(_) => "Open Session to check planned fights".to_owned(),
        _ => format!("{word} for {}", row.name),
    };
    Some(Control {
        icon: held.as_ref().map(|_| icons::READ_ONLY),
        hint: held.as_ref().map(|why| format!("{word} · {why}")),
        ..Control::new(word, name, press(act, held))
    })
}

fn row(
    room: &Room,
    row: &Coming,
    button: Option<Control>,
    detail: &Detail,
    controls: &RowControls,
) -> RowContent {
    let c = colors();
    let long = |strong: Vec<std::ops::Range<usize>>| {
        let line = kit::text::with_strong(detail.words.clone(), strong).w_full();
        match detail.lines {
            1 => line.truncate(),
            lines => line.line_clamp(lines).text_ellipsis(),
        }
    };
    let name = row.name.clone();
    let many = |paths: &[String]| format!("{} files match:", paths.len());
    let (link, second, accessible) = match &row.what {
        ComingWhat::Played(_, act, encounter) => {
            let last = matches!(act, Some(Act::Continue(_)));
            let read = if last {
                "Read last fight"
            } else {
                "Read fight"
            };
            let verb = encounter.map_or("Open Session", |_| read);
            let color = if act.is_some() { c.text } else { c.muted };
            let second = long(Vec::new()).text_color(color).into_any_element();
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
        ComingWhat::Problem(why) => {
            let words = long(Vec::new()).text_color(c.result.warning);
            (None, words.into_any_element(), format!("{name}. {why}"))
        }
        ComingWhat::Many(paths) => {
            let icon = kit::icon(icons::WARN, Type::Small, c.result.warning);
            let words = kit::text::one_line(Type::Small, c.muted, many(paths));
            let words = div().flex_1().min_w_0().child(words);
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
        controls.name_link(name.clone(), to, open.clone(), room)
    });
    let title = title.unwrap_or_else(|| {
        kit::text::one_line(Type::Body, c.text, name.clone()).into_any_element()
    });
    let title = div().w_full().min_w_0().child(title);
    // The page of a fight closes to its row here, and what it said there comes along.
    let last = matches!(&row.what, ComingWhat::Played(_, Some(Act::Continue(_)), _));
    let content = kit::v_flex().w_full().min_w_0().child(title).child(second);
    let content = content.when(last, |row| row.relative().child(kit::results::keep_clear()));

    let menu = match &row.what {
        ComingWhat::Group(group, true) => {
            let edit = Act::Group(group.id);
            vec![Control::new(edit.word(), "", press(edit, None))]
        }
        _ => Vec::new(),
    };
    let hover = match &row.what {
        ComingWhat::Many(paths) => Some(format!("{}\n{}", many(paths), paths.join("\n"))),
        ComingWhat::Problem(why) => Some(why.clone()),
        _ => None,
    };
    RowContent {
        detail: hover.is_none().then(|| (detail.words.clone(), detail.cut)),
        hover,
        button,
        menu,
        ..RowContent::new(accessible, content, open)
    }
}
