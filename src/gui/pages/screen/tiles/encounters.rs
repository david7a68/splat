//! The plan's fights and groups that are still to come.
use super::super::tile::{self, MenuChoice, Room, RowAct, RowButton, RowContent, View};
use crate::design::outcome::{KeptLine, PaneFrame, Said, UndoStep};
use crate::encounter_run::{JoinRefused, RunGroup, RunTarget};
use crate::gui::pages::sessions::{plan_act, with_plan};
use crate::gui::theme::{Density, MIN_TARGET, S, Type, TypeExt as _, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::TabKey;
use crate::sessions::page::gpui_facade::{Coming, ComingRow, PlanAct, PlayedFault, SecondLine};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, px};
use std::{rc::Rc, sync::Arc};
use uuid::Uuid;

pub(crate) const NOTHING_LEFT: &str = "No upcoming fights or groups.";
/// The least width of a name beside its button.
pub(crate) const NAME_LEAST: f32 = 96.0;

pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let key = &room.key;
    let Some(played) = root.app.sessions.gv_played() else {
        return View::body(super::section::no_session(key, cx));
    };
    let index = root.app.lookup.index();
    let found = with_plan(root, |sessions, _, book, plan| {
        let coming = sessions.gv_coming(played, book, plan, index.as_deref());
        (coming, plan.blocked.map(str::to_owned))
    });
    let Some((coming, blocked)) = found else {
        return View::body(super::section::no_session(key, cx));
    };
    if coming.rows.is_empty() {
        return empty(&coming, key, cx);
    }
    let run = root.app.encounters.run();
    let run = run.map(|run| (run.id(), crate::gui::pages::run::back_label(run)));
    let button = kit::Button::quiet("measure", "Continue fight").density(Density::Read);
    let beside = px(NAME_LEAST) + S * 3.0 + button.width(window);
    let below = room.narrow() || room.content_width() < beside;
    let under = if below {
        Density::Read.control()
    } else {
        px(0.)
    };
    let height = MIN_TARGET + Type::Small.line_px() + XS * 2.0 + under;
    let items = coming
        .rows
        .iter()
        .map(|item| (item.key.clone(), height))
        .collect();
    let row = |_: &mut SplatRoot,
               at: usize,
               controls: &tile::RowControls,
               _: &mut Window,
               cx: &mut Context<SplatRoot>| {
        row(
            &coming.rows[at].row,
            blocked.as_deref(),
            run,
            below,
            controls,
            cx,
        )
    };
    View::body(tile::rows(root, room, items, None, row, window, cx))
}

fn empty(plan: &Coming, key: &TabKey, cx: &mut Context<SplatRoot>) -> View {
    if let Some(fault) = &plan.fault {
        let next = match fault {
            PlayedFault::TwoFiles(_) => "Merge the notes and keep one copy in the campaign.",
            _ => "Check the file, then open it in Session.",
        };
        return View::missing(fault.words(), Some(next));
    }
    let id = gpui::ElementId::Name(format!("screen-plan-{}", key.element_name()).into());
    let open = tile::on(key, cx, |root, _, _, cx| {
        open_plan(root);
        root.show_page(crate::Page::Sessions, cx);
    });
    let open = kit::Link::new(id, "Open Session").on_click(open);
    View::empty(NOTHING_LEFT, Some(open.into_any_element()))
}

/// What the button of a row does.
#[derive(Clone)]
enum Act {
    Continue(RunTarget),
    Resume(RunTarget),
    Start(String),
    Back(&'static str),
    /// Add the group to the fight with this id.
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

/// Read the encounter or group in Lookup, or open the plan.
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
    row: &ComingRow,
    blocked: Option<&str>,
    run: Option<(Uuid, &'static str)>,
    below: bool,
    controls: &tile::RowControls,
    cx: &mut Context<SplatRoot>,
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
                SecondLine::State(state) => small(c.muted, state.into()).into_any_element(),
                SecondLine::Words { words, strong } => strong_line(words, strong),
            };
            (Some(row.id), second, format!("Read encounter: {name}"))
        }
        ComingRow::Group(row, group) => {
            let second = small(c.muted, row.second().into()).into_any_element();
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
        let index = kit::markdown::link_index_of(cx);
        let to = index.and_then(|index| index.destination_of(id));
        controls.link(name.clone(), to, open.clone(), cx)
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
            let (label, act) = (edit.word().to_owned(), press(edit, None));
            vec![MenuChoice {
                label,
                blocked: None,
                rule_before: false,
                act,
            }]
        }
        _ => Vec::new(),
    };
    let hover = match row {
        ComingRow::Many(row) => {
            let paths = row.paths.iter().cloned();
            Some(
                std::iter::once(row.words())
                    .chain(paths)
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        _ => None,
    };
    let button = RowButton {
        below,
        link: None,
        label: word.to_owned(),
        icon: held.as_ref().map(|_| icons::READ_ONLY),
        hint: held.as_ref().map(|why| format!("{word} · {why}")),
        name: format!("{word} for {name}"),
        act: press(act, held),
    };
    RowContent {
        hover,
        button: Some(button),
        menu,
        ..RowContent::new(accessible, content, open)
    }
}

/// A line whose `strong` parts stand out.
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

/// A group that joined the open fight, with the run's own Undo.
pub(in crate::gui::pages::screen) fn result<'f>(
    root: &SplatRoot,
    frame: &'f PaneFrame,
) -> Option<KeptLine<'f, ()>> {
    let (shown, name) = root.app.encounters.run()?.plan_join_result()?;
    let words = crate::sentence!("Added “{}” to the fight.", name);
    let step = UndoStep::act(format!("add {name}"));
    Some(shown.outcome(frame, |_| Said::new(words).undo(step.pressed_as(())).into()))
}
