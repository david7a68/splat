//! The encounter tile, `Fights and groups` (`docs/design-system.md`, Encounter tile): the fights
//! and groups of the plan of the session being played that are still to come, in the plan's
//! order, as two-line rows: the name, then the plan row's second line.
//!
//! - **The plan's rows, not a copy.** The rows are `Sessions::gv_coming`: the fight played last
//!   while it may continue, then each plan line as the plan's projection resolved it, made by the
//!   plan's own row builders (`ComingRow`). A line that names several files is a `ManyRow`: it
//!   opens the plan to show the files and never acts on a candidate.
//! - **The acts take their target.** `Start fight` and `Resume` take the encounter's file,
//!   `Continue fight` the run's file, `Add to fight now` the group, the name link the encounter's id
//!   (a planned fight's, or the encounter of the fight that may continue) or the group's id:
//!   never a name to search again. Each goes through the plan's act
//!   (`sessions::plan_act`) or the run's own add (`Run::join_from_plan`), from [`run_act`].
//! - **A refusal is said where the DM pressed.** [`run_act`] is the one way an act leaves the
//!   tile: a plan that cannot start a fight now, a start that did not happen and an add the run
//!   refused come back as the DM screen's answer for this tile's key (`DmScreen::refused`), in
//!   the shared footer. The run issues the result and Undo when a group joins.
//! - **Rows only through `tile::rows`.** The kind declares its rows once per change of the
//!   plan's list (`RowList`, kept in [`Kept`]), each by its plan line's plain key and whether
//!   its name is a link. The contract makes the rows' identities (two lines of one name are told
//!   apart there), their focus, the name link (`RowControls::link`), and moves the keyboard with
//!   its line at a change.
//! - **Cost.** The rows are worked out once per change of what they read (`gv_coming`); a frame
//!   with no change compares one revision, and only the rows in view are built. With no plan,
//!   the empty state makes nothing.
use super::super::tile::{self, Body, Room, RowContent, RowControls, RowList, RowParts, View};
use crate::design::memo::{Memo, Revised, Revision};
use crate::design::outcome::{KeptLine, PaneFrame, Said, UndoStep};
use crate::encounter_run::JoinRefused;
use crate::gui::pages::sessions::{plan_act, with_plan};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Density, MIN_TARGET, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{FreeWords, TabKey, TileAnswer};
use crate::sessions::page::gpui_facade::{Coming, ComingRow, PlanAct, PlayedFault, SecondLine};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, px,
};
use std::rc::Rc;
use std::sync::Arc;

/// The plan may still have scenes and other work.
pub(crate) const NOTHING_LEFT: &str = "No upcoming fights or groups.";

/// The least width a row's name keeps beside its act.
pub(crate) const NAME_LEAST: f32 = 96.0;

crate::view_state! {
    /// The tile's view state: the rows it declared, while the plan's list is the one it declared
    /// them for (by the list's revision).
    #[derive(Default)]
    pub(crate) struct Kept {
        list: Memo<Revision, RowList>,
    }
}

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let (coming, blocked) = match coming(root) {
        Some((coming, blocked)) if !coming.rows.is_empty() => (coming, blocked),
        found => {
            let tab = root.pages.screen.tab(&room.key, cx);
            tab.kind.encounters.list.forget();
            let Some((plan, _)) = found else {
                return View::body(super::section::no_session(root, &room.key, cx));
            };
            return View::body(empty(&plan, root, &room.key, cx));
        }
    };
    let list = rows_of(root, &room.key, &coming, cx);
    let run = root
        .app
        .encounters
        .run()
        .map(|run| (run.id(), crate::gui::pages::run::back_label(run)));
    let key = room.key.clone();
    // All rows use the same placement, even when a shorter verb would fit.
    let below = room.narrow()
        || room.content_width()
            < px(NAME_LEAST)
                + S * 3.0
                + kit::Button::quiet("measure", "Continue fight")
                    .density(Density::Read)
                    .width(window);
    let height = MIN_TARGET + Type::Small.line_px() + XS * 2.0;
    View::body(tile::rows(
        root,
        room,
        list,
        height
            + if below {
                Density::Read.control()
            } else {
                px(0.)
            },
        move |_, at, controls, _, cx| {
            row(
                (&coming, blocked.as_deref(), run),
                (&key, below),
                at,
                controls,
                cx,
            )
        },
        window,
        cx,
    ))
}

/// An unreadable plan is a fault in the note, never an empty list.
fn empty(plan: &Coming, root: &SplatRoot, key: &TabKey, cx: &mut Context<SplatRoot>) -> Body {
    match &plan.fault {
        Some(fault) => Body::Missing {
            words: fault.words().into(),
            next: Some(match fault {
                PlayedFault::TwoFiles(_) => {
                    "Merge the notes and keep one copy in the campaign.".into()
                }
                _ => "Check the file, then open it in Session.".into(),
            }),
        },
        None => Body::Empty {
            words: NOTHING_LEFT.into(),
            action: Some(
                kit::Link::new(
                    gpui::ElementId::Name(format!("screen-plan-{}", key.element_name()).into()),
                    "Open Session",
                )
                .on_click(tile::on(root, key, cx, |root, _, _, cx| {
                    open_plan(root);
                    root.show_page(crate::Page::Sessions, cx);
                }))
                .into_any_element(),
            ),
        },
    }
}

/// The rows the tile declares for the plan's list `coming`: kept while the list is the same
/// one (one revision compared), so the contract does no work for an unchanged list.
fn rows_of(
    root: &mut SplatRoot,
    key: &TabKey,
    coming: &Revised<Arc<Coming>>,
    cx: &mut Context<SplatRoot>,
) -> RowList {
    let kept = &mut root.pages.screen.tab(key, cx).kind.encounters.list;
    kept.get_or(coming.revision(), || {
        RowList::new(coming.rows.iter().map(|item| {
            (
                item.key.clone(),
                RowParts {
                    act: true,
                    link: target(&item.row).is_some(),
                    asides: 0,
                    menu: edit_in_menu(&item.row).is_some(),
                },
            )
        }))
    })
    .clone()
}

/// As in the Session plan, the add button moves Edit group into the row menu.
fn edit_in_menu(row: &ComingRow) -> Option<&str> {
    match row {
        ComingRow::Group(row, _) if row.joins_fight => Some(&row.path),
        _ => None,
    }
}

/// A row and its name can only open a note or the plan. The same target declares
/// the link to the keyboard and supplies its destination when drawn.
fn target(row: &ComingRow) -> Option<uuid::Uuid> {
    match row {
        ComingRow::Fight(row) => Some(row.id),
        ComingRow::Group(_, group) => Some(group.id),
        ComingRow::Continue(row) => row.encounter,
        ComingRow::Many(_) => None,
    }
}

/// The played session's fights and groups still to come, and why no fight can start now; `None`
/// while no session's note is played. It reads the plan without a change to the Sessions
/// selection (`Sessions::gv_coming`).
fn coming(root: &mut SplatRoot) -> Option<(Revised<Arc<Coming>>, Option<String>)> {
    let played = root.app.sessions.gv_played()?;
    let index = root.app.lookup.index();
    with_plan(root, |sessions, _, book, plan| {
        (
            sessions.gv_coming(played, book, plan, index.as_deref()),
            plan.blocked.map(str::to_owned),
        )
    })
}

/// Only a button can change a fight. Its words and availability follow its action.
enum Act {
    Continue(crate::encounter_run::RunTarget),
    Resume(crate::encounter_run::RunTarget),
    Start(String),
    Back(&'static str),
    Join(uuid::Uuid, Arc<crate::encounter_run::RunGroup>),
    Group(String),
    Session,
}

impl Act {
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

    fn press(&self, root: &mut SplatRoot, key: &TabKey, held: Option<&str>) {
        // A late press cannot add a group to another fight or erase its refusal.
        if let Self::Join(shown, _) = self
            && root
                .app
                .encounters
                .run()
                .is_some_and(|run| run.id() != *shown)
        {
            return;
        }
        run_act(root, key, |root| outcome(root, key, self, held));
    }

    fn held<'a>(&self, blocked: Option<&'a str>) -> Option<&'a str> {
        match self {
            Self::Continue(_) | Self::Resume(_) | Self::Start(_) => blocked,
            Self::Back(_) | Self::Join(..) | Self::Group(_) | Self::Session => None,
        }
    }
}

/// Where an act's result is, as the DM sees it. There is no arm for a result on a page that is
/// not shown: each act lands on the screen the DM looks at, or on the page the shell now shows.
enum Outcome {
    /// On this screen: the shared footer, or Lookup open over it.
    Here,
    /// The shell now shows this page, which holds the target.
    Shows(crate::Page),
    /// A fight's start, asked of the plan with this tile as the asker: the shell then shows the
    /// Run page, or the shared footer says why the fight did not start (`App::plan_asker`).
    Asked,
    /// Nothing happened, and this is why: in the shared footer (`DmScreen::refused`), typed, or
    /// in its source's words until that source has a typed cause.
    NotDone(TileAnswer),
}

/// The one way an act leaves the tile (a row's press and Enter, and its name link): an earlier
/// refusal ends and the outcome lands where the DM looks.
fn run_act(root: &mut SplatRoot, key: &TabKey, act: impl FnOnce(&mut SplatRoot) -> Outcome) {
    root.app.screen.end_refusal();
    match act(root) {
        Outcome::Here | Outcome::Asked => {}
        Outcome::Shows(page) => root.app.page = page,
        Outcome::NotDone(words) => root.app.screen.refused(key, words),
    }
}

fn open(root: &mut SplatRoot, target: Option<uuid::Uuid>) -> Outcome {
    if let Some(id) = target {
        root.app.lookup.open_id(id);
        super::super::show_link(root);
        Outcome::Here
    } else {
        open_plan(root);
        Outcome::Shows(crate::Page::Sessions)
    }
}

fn ask(root: &mut SplatRoot, key: &TabKey, act: PlanAct) -> Outcome {
    root.app.plan_asker = Some(key.clone());
    plan_act(root, act);
    Outcome::Asked
}

/// Run `act` (unless `held` refuses it) and say where its result is.
fn outcome(root: &mut SplatRoot, key: &TabKey, act: &Act, held: Option<&str>) -> Outcome {
    if let Some(reason) = held {
        // The plan's blocked reason.
        return Outcome::NotDone(FreeWords::of(reason).into());
    }
    match act {
        Act::Continue(path) => ask(root, key, PlanAct::ContinueFight(path.clone())),
        Act::Resume(path) => ask(root, key, PlanAct::Resume(path.clone())),
        Act::Start(path) => ask(root, key, PlanAct::StartFight(path.clone())),
        Act::Back(_) => ask(root, key, PlanAct::BackToRun),
        Act::Join(_, group) => match root.app.encounters.run_mut() {
            Some(run) => match run.join_from_plan(group.clone()) {
                Ok(()) => Outcome::Here,
                Err(JoinRefused::Typed(refusal)) => Outcome::NotDone(refusal.into()),
                Err(JoinRefused::Words(words)) => Outcome::NotDone(FreeWords::of(words).into()),
            },
            None => Outcome::NotDone(FreeWords::of("No fight is open.").into()),
        },
        Act::Group(path) => {
            // The plan's own rule first, then the editor's: the same target as the plan's
            // link, the group's editor in the Sessions plan.
            let blocked =
                with_plan(root, |_, _, _, plan| plan.group_blocked.map(str::to_owned)).flatten();
            if let Some(reason) = blocked {
                return Outcome::NotDone(FreeWords::of(reason).into());
            }
            let Some(campaign) = root.app.campaigns.active_campaign() else {
                return Outcome::NotDone(FreeWords::of("No campaign is open.").into());
            };
            // The press shows the played session's plan on Sessions: that session is the one
            // selected there, as the DM goes to it (the tile's rows read it with no selection).
            if root.app.sessions.gv_open_played().is_none() {
                return Outcome::Shows(crate::Page::Sessions);
            }
            match root.app.encounters.open_group_in_plan(path, &campaign) {
                crate::encounters::PlanOpen::Opened => {
                    root.app.sessions.gv_group_opened();
                    Outcome::Shows(crate::Page::Sessions)
                }
                crate::encounters::PlanOpen::Refused(reason) => {
                    Outcome::NotDone(FreeWords::of(reason).into())
                }
                // Encounters says why it cannot read the file.
                crate::encounters::PlanOpen::Failed => Outcome::Shows(crate::Page::Encounters),
            }
        }
        Act::Session => open(root, None),
    }
}

/// A file conflict in the open note keeps its own decision in front of the plan.
fn open_plan(root: &mut SplatRoot) {
    let sessions = &mut root.app.sessions;
    if sessions.gv_open_played().is_some() && !sessions.gv_locked() && !sessions.agenda_open() {
        sessions.toggle_agenda();
    }
}

/// A row's second line and its button, from the plan's row.
struct Line {
    second: AnyElement,
    act: Act,
    /// The whole second line, in hover, when it can be cut (a list of files).
    hover: Option<String>,
}

type OpenRun = (uuid::Uuid, &'static str);

fn line(row: &ComingRow, run: Option<OpenRun>) -> Line {
    let c = colors();
    match row {
        // A finished fight keeps its result in the text colour.
        ComingRow::Continue(row) => Line {
            second: kit::text::one_line(Type::Small, c.text, row.second.clone()).into_any_element(),
            act: Act::Continue(row.run.clone()),
            hover: None,
        },
        ComingRow::Fight(row) => {
            let act = match (&row.saved, row.running) {
                (_, true) => {
                    Act::Back(run.map_or(crate::encounters::BACK_TO_FIGHT, |(_, label)| label))
                }
                (Some(saved), false) => Act::Resume(saved.target()),
                (None, false) => Act::Start(row.path.clone()),
            };
            let second = match row.second(false) {
                SecondLine::State(state) => small(state),
                SecondLine::Words { words, strong } => {
                    let highlights = strong.into_iter().map(|range| {
                        (
                            range,
                            gpui::HighlightStyle {
                                color: Some(c.text),
                                font_weight: Some(gpui::FontWeight::SEMIBOLD),
                                ..Default::default()
                            },
                        )
                    });
                    one_line(
                        div()
                            .text_color(c.muted)
                            .child(gpui::StyledText::new(words).with_highlights(highlights)),
                    )
                }
            };
            Line {
                second,
                act,
                hover: None,
            }
        }
        ComingRow::Group(row, group) => Line {
            second: small(row.second()),
            act: if let Some(run) = run.filter(|_| row.joins_fight) {
                Act::Join(run.0, group.clone())
            } else {
                Act::Group(row.path.clone())
            },
            hover: None,
        },
        ComingRow::Many(row) => {
            let words = row.words();
            Line {
                second: kit::h_flex()
                    .gap(XS)
                    .w_full()
                    .min_w_0()
                    .child(kit::icon(icons::WARN, Type::Small, c.result.warning))
                    .child(div().flex_1().min_w_0().child(kit::text::one_line(
                        Type::Small,
                        c.muted,
                        words.clone(),
                    )))
                    .into_any_element(),
                act: Act::Session,
                hover: Some(
                    std::iter::once(row.words())
                        .chain(row.paths.iter().cloned())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
            }
        }
    }
}

/// Row `at` as the tile gives it to the contract: the name (a link while it names one thing)
/// and the act at its end, the plan row's second line under it.
fn row(
    (coming, blocked, run): (&Coming, Option<&str>, Option<OpenRun>),
    (key, below): (&TabKey, bool),
    at: usize,
    controls: &RowControls,
    cx: &mut Context<SplatRoot>,
) -> RowContent {
    let c = colors();
    let Some(item) = coming.rows.get(at) else {
        return RowContent {
            name: String::new(),
            hover: None,
            content: div().into_any_element(),
            act: Rc::new(|_, _, _| {}),
            button: None,
            asides: Vec::new(),
            menu: None,
        };
    };
    let Line { second, act, hover } = line(&item.row, run);
    let name = item.row.name().to_owned();
    let held = act.held(blocked);
    let word = act.word();
    let link = target(&item.row);
    // The name: cut with `…`, never under its least width; a link while it names one thing
    // (the contract's: its focus, its id and its press, which is its own, not the row's act).
    let title: AnyElement = match link.and_then(|id| {
        let key = key.clone();
        // An encounter's name names an object: its card shows it.
        let to =
            crate::gui::kit::markdown::link_index_of(cx).and_then(|index| index.destination_of(id));
        controls.link(
            name.clone(),
            to,
            Rc::new(
                move |root: &mut SplatRoot, _: &mut Window, _: &mut Context<SplatRoot>| {
                    run_act(root, &key, |root| open(root, Some(id)))
                },
            ),
            cx,
        )
    }) {
        Some(link) => link,
        None => kit::text::one_line(Type::Body, c.text, name.clone()).into_any_element(),
    };
    let content = kit::v_flex()
        .w_full()
        .min_w_0()
        .child(div().w_full().min_w_0().overflow_hidden().child(title))
        .child(second)
        .into_any_element();
    let accessible = match &item.row {
        ComingRow::Many(row) => format!("{name}: {}", row.words()),
        ComingRow::Group(..) => format!("Read group: {name}"),
        ComingRow::Continue(_) if link.is_some() => {
            format!("Read last fight: {name}")
        }
        ComingRow::Continue(_) => format!("Open Session: {name}"),
        ComingRow::Fight(_) => format!("Read encounter: {name}"),
    };
    let hint = held.map(|reason| format!("{word} · {reason}"));
    let menu = edit_in_menu(&item.row).map(|path| {
        let key = key.clone();
        let edit = Act::Group(path.to_owned());
        tile::RowMenu {
            shortcut_width: None,
            choices: vec![tile::MenuChoice {
                label: edit.word().into(),
                blocked: None,
                rule_before: false,
                act: Rc::new(move |root, _, _| edit.press(root, &key, None)),
            }],
        }
    });
    let row_key = key.clone();
    let key = key.clone();
    let held = held.map(str::to_owned);
    RowContent {
        name: accessible,
        hover,
        content,
        act: Rc::new(move |root, _, cx| {
            run_act(root, &row_key, |root| open(root, link));
            cx.notify();
        }),
        button: Some(tile::RowButton {
            place: if below {
                tile::Placement::Below(None)
            } else {
                tile::Placement::Beside
            },
            label: word.into(),
            icon: held.as_ref().map(|_| icons::READ_ONLY),
            hint,
            name: format!("{word} for {name}"),
            act: Rc::new(move |root, _, cx| {
                act.press(root, &key, held.as_deref());
                cx.notify();
            }),
        }),
        asides: Vec::new(),
        menu,
    }
}

/// Muted `Small` words on one line, cut with `…`.
fn small(words: impl Into<SharedString>) -> AnyElement {
    kit::text::one_line(Type::Small, colors().muted, words).into_any_element()
}

/// `Small` words on one line, cut at the row's edge.
fn one_line(words: gpui::Div) -> AnyElement {
    use crate::gui::theme::TypeExt as _;
    words
        .ty(Type::Small)
        .w_full()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .into_any_element()
}

/// The run owns this result and its ticket even after the originating tab leaves the grid.
pub(in crate::gui::pages::screen) fn result<'f>(
    root: &SplatRoot,
    frame: &'f PaneFrame,
) -> Option<KeptLine<'f, ()>> {
    let (shown, name) = root.app.encounters.run()?.plan_join_result()?;
    let words = crate::sentence!("Added “{}” to the fight.", name);
    let step = UndoStep::act(format!("add {name}"));
    Some(shown.outcome(frame, |_| Said::new(words).undo(step.pressed_as(())).into()))
}
