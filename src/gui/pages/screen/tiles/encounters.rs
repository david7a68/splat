//! The plan's fights and groups that are still to come.
use super::super::tile::{Control, Room, RowAct, RowContent, RowControls, View};
use crate::design::outcome::{KeptLine, PaneFrame, Said, UndoStep};
use crate::encounter_run::{JoinRefused, RunGroup, RunTarget};
use crate::gui::pages::sessions::{plan_act, with_plan};
use crate::gui::theme::{Density, MIN_TARGET, S, Type, TypeExt as _, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::sessions::page::gpui_facade::{ComingRow, PlanAct, PlayedFault, SecondLine};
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
            let coming = sessions.gv_coming(played, book, plan, index.as_deref());
            (coming, plan.blocked.map(str::to_owned))
        })
    });
    let Some((coming, blocked)) = found else {
        return super::section::no_session(room);
    };
    if let (Some(fault), true) = (&coming.fault, coming.rows.is_empty()) {
        let next = match fault {
            PlayedFault::TwoFiles(_) => "Merge the notes and keep one copy in the campaign.",
            _ => "Check the file, then open it in Session.",
        };
        return View::missing(fault.words(), Some(next));
    }
    if coming.rows.is_empty() {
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
    let items = |_: &Room| {
        #[cfg(test)]
        super::super::tests::rows::PLACED.with(|placed| placed.set(coming.rows.len()));
        let rows = coming.rows.iter();
        rows.map(|item| (item.key.clone(), height)).collect()
    };
    let source = Some(coming.revision());
    View::body(
        room.rows(source, items, None, |room, at, controls| RowContent {
            below,
            ..row(
                room,
                &coming.rows[at].row,
                blocked.as_deref(),
                run,
                controls,
            )
        }),
    )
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
    fn of(row: &ComingRow, run: Option<(Uuid, &'static str)>) -> Self {
        match row {
            ComingRow::Continue(row) => Self::Continue(row.run.clone()),
            ComingRow::Fight(row) if row.running => {
                Self::Back(run.map_or(crate::encounters::BACK_TO_FIGHT, |(_, label)| label))
            }
            ComingRow::Fight(row) => match &row.saved {
                Some(saved) => Self::Resume(saved.target()),
                None => Self::Start(row.path.clone()),
            },
            ComingRow::Group(row, group) => match run.filter(|_| row.joins_fight) {
                Some((run, _)) => Self::Join(run, group.clone()),
                None => Self::Group(row.path.clone()),
            },
            ComingRow::Many(_) => Self::Session,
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
    row: &ComingRow,
    blocked: Option<&str>,
    run: Option<(Uuid, &'static str)>,
    controls: &RowControls,
) -> RowContent {
    let c = colors();
    let small = |ink, words: String| kit::text::one_line(Type::Small, ink, words);
    let name = row.name().to_owned();
    let (link, second, accessible) = match row {
        ComingRow::Continue(row) => {
            let verb = row.encounter.map_or("Open Session", |_| "Read last fight");
            let second = small(c.text, row.second.clone()).into_any_element();
            (row.encounter, second, format!("{verb}: {name}"))
        }
        ComingRow::Fight(row) => {
            let second = match row.second(false) {
                SecondLine::State(state) => small(c.muted, state).into_any_element(),
                SecondLine::Words { words, strong } => strong_line(words, strong),
            };
            (Some(row.id), second, format!("Read encounter: {name}"))
        }
        ComingRow::Group(row, group) => {
            let second = small(c.muted, row.second()).into_any_element();
            (Some(group.id), second, format!("Read group: {name}"))
        }
        ComingRow::Many(row) => {
            let icon = kit::icon(icons::WARN, Type::Small, c.result.warning);
            let words = div().flex_1().min_w_0().child(small(c.muted, row.words()));
            let second = kit::h_flex()
                .gap(XS)
                .w_full()
                .min_w_0()
                .child(icon)
                .child(words);
            (
                None,
                second.into_any_element(),
                format!("{name}: {}", row.words()),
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
    let menu = match row {
        ComingRow::Group(row, _) if row.joins_fight => {
            let edit = Act::Group(row.path.clone());
            vec![Control::new(edit.word(), "", press(edit, None))]
        }
        _ => Vec::new(),
    };
    let hover = match row {
        ComingRow::Many(row) => Some(format!("{}\n{}", row.words(), row.paths.join("\n"))),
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
