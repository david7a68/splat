//! The encounter tile, `Fights and groups` (`docs/design-system.md`, Encounter tile): the fights
//! and groups of the plan of the session being played that are still to come, in the plan's
//! order, as two-line rows: the name, then the plan row's second line.
//!
//! - **The plan's rows, not a copy.** The rows are `Sessions::gv_coming`: the fight played last
//!   while it may continue, then each plan line as the plan's projection resolved it, made by the
//!   plan's own row builders (`ComingRow`). A line that names several files is a `ManyRow`: it
//!   holds no target, so nothing here can act on it.
//! - **The acts take their target.** `Start fight` and `Resume` take the encounter's file,
//!   `Continue fight` the run's file, `Add to fight` the group, the name link the encounter's id
//!   (a planned fight's, or the encounter of the fight that may continue) or the group's file:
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
use crate::design::outcome::{Messages, PaneFrame, Said, UndoStep};
use crate::encounter_run::JoinRefused;
use crate::gui::pages::sessions::{plan_act, with_plan};
use crate::gui::theme::{MIN_TARGET, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::{FreeWords, TabKey, TileAnswer};
use crate::sessions::page::gpui_facade::{Coming, ComingRow, PlanAct, SecondLine};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use std::rc::Rc;
use std::sync::Arc;

/// The words with nothing to come, and with no plan at all.
pub(crate) const NOTHING_LEFT: &str = "Nothing left in the plan";

/// The least width a row's name keeps before its act gives way to its icon alone.
pub(crate) const NAME_LEAST: f32 = 96.0;

/// Below this content width a row's act shows its icon only: its words are in hover and in
/// the row's accessible name.
const ACT_WORDS_FROM: f32 = 240.0;

/// The tile's view state: the rows it declared, while the plan's list is the one it declared
/// them for (by the list's revision).
#[derive(Default)]
pub(crate) struct Kept {
    list: Memo<Revision, RowList>,
}

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let found = coming(root);
    let Some((coming, blocked)) = found
        .as_ref()
        .filter(|(coming, _)| !coming.rows.is_empty())
        .cloned()
    else {
        // No plan, nothing left in it, or a plan that cannot be read (its fault, with no act):
        // the rows' list goes once (the contract lets the rows' state go when the body is not
        // rows).
        root.pages
            .screen
            .tab(&room.key, cx)
            .kind
            .encounters
            .list
            .forget();
        return match found.and_then(|(coming, _)| coming.fault.clone()) {
            Some(fault) => View::body(Body::Empty {
                words: fault.words().into(),
                action: None,
            }),
            None => empty(),
        };
    };
    let list = rows_of(root, &room.key, &coming, cx);
    let key = room.key.clone();
    let narrow = f32::from(room.content_width()) < ACT_WORDS_FROM;
    View::body(tile::rows(
        root,
        room,
        list,
        MIN_TARGET + Type::Small.line() + XS * 2.0,
        move |root, at, controls, window, cx| {
            row(
                root,
                (&coming, blocked.as_deref()),
                (&key, narrow),
                at,
                controls,
                window,
                cx,
            )
        },
        window,
        cx,
    ))
}

/// The empty state.
fn empty() -> View {
    View::body(Body::Empty {
        words: NOTHING_LEFT.into(),
        action: None,
    })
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
                    act: false,
                    link: linked(&item.row),
                    aside: false,
                },
            )
        }))
    })
    .clone()
}

/// Whether a row's name is a link: a fight's and the fight that may continue (Lookup, while the
/// campaign has its encounter), and a group's (its editor). A line that names several files has
/// plain words.
fn linked(row: &ComingRow) -> bool {
    match row {
        ComingRow::Fight(_) | ComingRow::Group(..) => true,
        ComingRow::Continue(row) => row.encounter.is_some(),
        ComingRow::Many(_) => false,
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

/// What a row's press and Enter, or its name link, do: the plan's act on a fight, the run's
/// add, the encounter read in Lookup, the group's editor, or nothing (a line that names several
/// files, a group with no fight open).
#[derive(Clone)]
enum Act {
    Plan(&'static str, PlanAct),
    Join(Arc<crate::encounter_run::RunGroup>),
    /// The name link of an encounter, by its id.
    Read(uuid::Uuid),
    /// The name link of a group, by its file.
    Group(String),
    None,
}

impl Act {
    /// The row act's words; a link's words are its name.
    fn word(&self) -> Option<&'static str> {
        match self {
            Self::Plan(word, _) => Some(word),
            Self::Join(_) => Some("Add to fight"),
            Self::Read(_) | Self::Group(_) | Self::None => None,
        }
    }

    /// What the plan's blocked state holds back: a fight's start, not the open fight, an add
    /// or a link.
    fn held<'a>(&self, blocked: Option<&'a str>) -> Option<&'a str> {
        match self {
            Self::Plan(_, PlanAct::BackToRun)
            | Self::Join(_)
            | Self::Read(_)
            | Self::Group(_)
            | Self::None => None,
            Self::Plan(..) => blocked,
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
/// refusal ends, the act runs ([`act`]), and its outcome lands where the DM looks.
fn run_act(root: &mut SplatRoot, key: &TabKey, act: &Act, held: Option<&str>) {
    root.app.screen.end_refusal();
    match outcome(root, key, act, held) {
        Outcome::Here | Outcome::Asked => {}
        Outcome::Shows(page) => root.app.page = page,
        Outcome::NotDone(words) => root.app.screen.refused(key, words),
    }
}

/// Run `act` (unless `held` refuses it) and say where its result is.
fn outcome(root: &mut SplatRoot, key: &TabKey, act: &Act, held: Option<&str>) -> Outcome {
    if let Some(reason) = held {
        // The plan's blocked reason.
        return Outcome::NotDone(FreeWords::of(reason).into());
    }
    match act {
        Act::Plan(_, act) => {
            root.app.plan_asker = Some(key.clone());
            plan_act(root, act.clone());
            Outcome::Asked
        }
        Act::Join(group) => match root.app.encounters.run_mut() {
            Some(run) => match run.join_from_plan(group.clone()) {
                Ok(()) => Outcome::Here,
                Err(JoinRefused::Typed(refusal)) => Outcome::NotDone(refusal.into()),
                Err(JoinRefused::Words(words)) => Outcome::NotDone(FreeWords::of(words).into()),
            },
            None => Outcome::NotDone(FreeWords::of("No fight is open.").into()),
        },
        Act::Read(id) => {
            root.app.notes_give_way();
            root.app.lookup.open_id(*id);
            Outcome::Here
        }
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
        Act::None => Outcome::Here,
    }
}

/// A row's second line, its act and where its name link goes, from the plan's row.
struct Line {
    second: AnyElement,
    act: Act,
    /// The name link's act (`Act::Read` or `Act::Group`).
    link: Option<Act>,
    /// The whole second line, in hover, when it can be cut (a list of files).
    hover: Option<String>,
}

fn line(row: &ComingRow) -> Line {
    let c = colors();
    match row {
        ComingRow::Continue(row) => Line {
            second: small(row.second.clone()),
            act: Act::Plan("Continue fight", PlanAct::ContinueFight(row.run.clone())),
            link: row.encounter.map(Act::Read),
            hover: None,
        },
        ComingRow::Fight(row) => {
            let act = match (&row.saved, row.running) {
                (_, true) => Act::Plan("Open the fight", PlanAct::BackToRun),
                (Some(saved), false) => Act::Plan("Resume", PlanAct::Resume(saved.path.clone())),
                (None, false) => Act::Plan("Start fight", PlanAct::StartFight(row.path.clone())),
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
                link: Some(Act::Read(row.id)),
                hover: None,
            }
        }
        ComingRow::Group(row, group) => Line {
            second: small(row.second()),
            act: if row.joins_fight {
                Act::Join(group.clone())
            } else {
                Act::None
            },
            link: Some(Act::Group(row.path.clone())),
            hover: None,
        },
        ComingRow::Many(row) => {
            let words = format!("{} {}", row.words(), row.paths.join(", "));
            Line {
                second: div()
                    .flex()
                    .flex_row()
                    .items_center()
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
                act: Act::None,
                link: None,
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
    root: &mut SplatRoot,
    (coming, blocked): (&Coming, Option<&str>),
    (key, narrow): (&TabKey, bool),
    at: usize,
    controls: &RowControls,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> RowContent {
    let c = colors();
    let Some(item) = coming.rows.get(at) else {
        return RowContent {
            name: String::new(),
            hover: None,
            content: div().into_any_element(),
            act: Rc::new(|_, _, _| {}),
            act_words: None,
            aside: None,
        };
    };
    let chosen = root.pages.screen.tab(key, cx).row_focus.held(window, cx) == Some(at);
    let Line {
        second,
        act,
        link,
        hover,
    } = line(&item.row);
    let name = item.row.name().to_owned();
    let held = act.held(blocked);
    let word = act.word();
    // The name: cut with `…`, never under its least width; a link while it names one thing
    // (the contract's: its focus, its id and its press, which is its own, not the row's act).
    let title: AnyElement = match link.and_then(|target| {
        let key = key.clone();
        controls.link(
            name.clone(),
            Rc::new(
                move |root: &mut SplatRoot, _: &mut Window, _: &mut Context<SplatRoot>| {
                    run_act(root, &key, &target, None)
                },
            ),
            cx,
        )
    }) {
        Some(link) => link,
        None => kit::text::one_line(Type::Body, c.text, name.clone()).into_any_element(),
    };
    // The act: muted; in the text colour on the row with the keyboard, which Enter presses;
    // held, in the disabled colour with no icon. Narrow, its icon alone.
    let act_color = match (held, chosen) {
        (Some(_), _) => c.disabled,
        (None, true) => c.text,
        (None, false) => c.muted,
    };
    let act_part = word.map(|word| {
        let icon = match (&act, held) {
            (_, Some(_)) => None,
            (Act::Join(_), None) => Some(icons::ADD),
            (_, None) => Some(icons::RUN),
        };
        div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(XS)
            .children(icon.map(|icon| kit::icon(icon, Type::Small, act_color)))
            .when(!narrow || icon.is_none(), |part| {
                part.child(kit::text::one_line(Type::Small, act_color, word))
            })
    });
    let first = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .w_full()
        .child(
            div()
                .flex()
                .flex_1()
                .min_w(px(NAME_LEAST))
                .overflow_hidden()
                .child(title),
        )
        .children(act_part);
    let content = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .child(first)
        .child(second)
        .into_any_element();
    let accessible = match word {
        Some(word) => format!("{word}: {name}"),
        None => match &item.row {
            ComingRow::Many(row) => format!("{name}: {}", row.words()),
            _ => name.clone(),
        },
    };
    let hover = held
        .map(str::to_owned)
        .or(hover)
        .or_else(|| narrow.then(|| word.map(str::to_owned)).flatten());
    let key = key.clone();
    let held = held.map(str::to_owned);
    RowContent {
        name: accessible,
        hover,
        content,
        act: Rc::new(move |root, _, cx| {
            run_act(root, &key, &act, held.as_deref());
            cx.notify();
        }),
        act_words: None,
        aside: None,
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
pub(in crate::gui::pages::screen) fn result(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<tile::PageLine> {
    let Some((shown, name)) = root
        .app
        .encounters
        .run()
        .and_then(|run| run.plan_join_result())
    else {
        return Vec::new();
    };
    let frame = PaneFrame::new();
    let mut messages = Messages::new();
    let words = crate::sentence!("Added “{}” to the fight.", name);
    let step = UndoStep::act(format!("add {name}"));
    messages.kept(shown.outcome(&frame, |_| {
        Said::new(words).undo(step.pressed_as(())).into()
    }));
    super::super::result_elements(
        root,
        window,
        cx,
        "screen-encounter-result",
        messages.into_plain(),
        cx.listener(|root, pressed: &kit::messages::Pressed<()>, _, cx| {
            if root.app.page == crate::Page::Screen
                && let Some(ticket) = pressed.take().and_then(|press| press.ticket)
                && let Some(run) = root.app.encounters.run_mut()
            {
                let refused = run.undo_plan_join(ticket).err();
                root.app.screen.end_refusal();
                if let Some(refusal) = refused {
                    root.app.screen.refused_result(refusal);
                }
                cx.notify();
            }
        }),
    )
}
