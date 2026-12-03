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
//!   (or the group's file): never a name to search again. Each goes through the plan's act
//!   (`sessions::plan_act`) or the run's own add (`Run::join_from_plan`), from [`run_act`].
//! - **A refusal is said where the DM pressed.** [`run_act`] is the one way an act leaves the
//!   tile: a plan that cannot start a fight now, a start that did not happen and an add the run
//!   refused come back as the DM screen's answer for this tile's key (`DmScreen::refused`), in
//!   this tile's footer only. The add's result with its Undo is the run's, shown in each
//!   encounter tile.
//! - **Rows only through `tile::rows`, kept by their line.** The row, its name link and its press
//!   carry the line's identity (`ComingId`). When the list changes, [`follow`] moves the
//!   keyboard with its line (`Coming::follow`); when the line went or can no longer be told from
//!   an equal one, the keyboard goes back to the tile, and Enter acts on nothing.
//! - **Cost.** The rows are worked out once per change of what they read (`gv_coming`); a frame
//!   with no change compares one pointer, and only the rows in view are built.
use super::super::tile::{self, Body, Room, RowContent, TileAct, TileMessages, View};
use crate::design::memo::Revised;
use crate::design::outcome::{PaneFrame, Press, Said, UndoStep};
use crate::gui::pages::sessions::{plan_act, with_plan};
use crate::gui::theme::{MIN_TARGET, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::TileKey;
use crate::sessions::page::gpui_facade::{
    Coming, ComingId, ComingRow, Followed, PlanAct, SecondLine,
};
use gpui::{
    AnyElement, Context, ElementId, FocusHandle, IntoElement, ParentElement, SharedString, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// The words with nothing to come, and with no plan at all.
pub(crate) const NOTHING_LEFT: &str = "Nothing left in the plan";

/// The least width a row's name keeps before its act gives way to its icon alone.
pub(crate) const NAME_LEAST: f32 = 96.0;

/// Below this content width a row's act shows its icon only: its words are in hover and in
/// the row's accessible name.
const ACT_WORDS_FROM: f32 = 240.0;

/// The list the tile last laid out, by its pointer: equal only to itself.
#[derive(Clone)]
pub(crate) struct Laid(Arc<Coming>);

impl PartialEq for Laid {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Laid {}

/// The tile's view state: the list its keyboard was last placed in (to follow it at a change),
/// and each row's name link's keyboard, by its line.
#[derive(Default)]
pub(crate) struct Kept {
    laid: Option<Revised<Laid>>,
    links: HashMap<ComingId, FocusHandle>,
}

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let (coming, blocked) = match coming(root) {
        Some((coming, blocked)) => (coming, blocked),
        None => (Arc::new(Coming { rows: Vec::new() }), None),
    };
    let moved = follow(root, &room.key, &coming, window, cx);
    let view = if coming.rows.is_empty() {
        View::body(Body::Empty {
            words: NOTHING_LEFT.into(),
            action: None,
        })
    } else {
        let count = coming.rows.len();
        let key = room.key.clone();
        let narrow = f32::from(room.content_width()) < ACT_WORDS_FROM;
        View::body(tile::rows(
            root,
            &room.key,
            count,
            MIN_TARGET + Type::Small.line() + XS * 2.0,
            move |root, at, window, cx| {
                row(
                    root,
                    (&coming, blocked.as_deref()),
                    &key,
                    narrow,
                    at,
                    window,
                    cx,
                )
            },
            cx,
        ))
    };
    // After `tile::rows`, which keeps a handle for each row.
    let state = root.pages.screen.tile(&room.key, cx);
    match moved {
        Moved::Row(to) => {
            if let Some(focus) = state.row_focus.get(to).cloned() {
                state.rows.scroll_to_item(to, gpui::ScrollStrategy::Nearest);
                window.focus(&focus, cx);
            }
        }
        Moved::Tile => window.focus(&state.focus.clone(), cx),
        Moved::Stay => {}
    }
    view
}

/// Where the keyboard goes when the list changed.
enum Moved {
    Row(usize),
    Tile,
    Stay,
}

/// At a change of the list (a frame with none compares one pointer): what had the keyboard in
/// the tile, a row or a row's name link, and where its line is now (`Coming::follow`). A link
/// keeps its own handle by its line, so it stays with it by itself; a row's handle is its
/// place's (`tile::rows`), so the keyboard moves to its line's row. A line that went or cannot
/// be told apart any more sends the keyboard to the tile.
fn follow(
    root: &mut SplatRoot,
    key: &TileKey,
    now: &Arc<Coming>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Moved {
    let state = root.pages.screen.tile(key, cx);
    let laid = Laid(now.clone());
    let older = match &mut state.kind.encounters.laid {
        Some(kept) if **kept == laid => return Moved::Stay,
        Some(kept) => {
            let older = kept.0.clone();
            kept.set(laid);
            older
        }
        None => {
            state.kind.encounters.laid = Some(Revised::new(laid));
            return Moved::Stay;
        }
    };
    let row = state
        .row_focus
        .iter()
        .position(|focus| focus.is_focused(window))
        .and_then(|at| older.rows.get(at))
        .map(|item| item.id.clone());
    let link = state
        .kind
        .encounters
        .links
        .iter()
        .find(|(_, focus)| focus.is_focused(window))
        .map(|(id, _)| id.clone());
    let moved = match (row, link) {
        (Some(id), _) => match now.follow(&id, &older) {
            Followed::At(to) => Moved::Row(to),
            Followed::Lost => Moved::Tile,
        },
        (None, Some(id)) => match now.follow(&id, &older) {
            Followed::At(_) => Moved::Stay,
            Followed::Lost => Moved::Tile,
        },
        (None, None) => Moved::Stay,
    };
    state
        .kind
        .encounters
        .links
        .retain(|id, _| now.rows.iter().any(|item| item.id == *id));
    moved
}

/// The plan's fights and groups still to come, and why no fight can start now; `None` while no
/// session's note is played (or Sessions holds unsaved words of another note).
fn coming(root: &mut SplatRoot) -> Option<(Arc<Coming>, Option<String>)> {
    root.app.sessions.gv_open_played()?;
    let index = root.app.lookup.index();
    with_plan(root, |sessions, _, book, plan| {
        (
            sessions.gv_coming(book, plan, index.as_deref()),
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
    /// On this screen: the tile's footer line, or Lookup open over it.
    Here,
    /// The shell now shows this page, which holds the target.
    Shows(crate::Page),
    /// A fight's start, asked of the plan with this tile as the asker: the shell then shows the
    /// Run page, or this tile's footer says why the fight did not start (`App::plan_asker`).
    Asked,
    /// Nothing happened, and this is why: in this tile's footer.
    Refused(String),
}

/// The one way an act leaves the tile (a row's press and Enter, and its name link): an earlier
/// refusal ends, the act runs ([`act`]), and its outcome lands where the DM looks.
fn run_act(root: &mut SplatRoot, key: &TileKey, act: &Act, held: Option<&str>) {
    root.app.screen.end_refusal();
    match outcome(root, key, act, held) {
        Outcome::Here | Outcome::Asked => {}
        Outcome::Shows(page) => root.app.page = page,
        Outcome::Refused(words) => root.app.screen.refused(key, words),
    }
}

/// Run `act` (unless `held` refuses it) and say where its result is.
fn outcome(root: &mut SplatRoot, key: &TileKey, act: &Act, held: Option<&str>) -> Outcome {
    if let Some(reason) = held {
        return Outcome::Refused(reason.to_owned());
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
                Err(words) => Outcome::Refused(words),
            },
            None => Outcome::Refused("No fight is open.".to_owned()),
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
                return Outcome::Refused(reason);
            }
            let Some(campaign) = root.app.campaigns.active_campaign() else {
                return Outcome::Refused("No campaign is open.".to_owned());
            };
            match root.app.encounters.open_group_in_plan(path, &campaign) {
                crate::encounters::PlanOpen::Opened => {
                    root.app.sessions.gv_group_opened();
                    Outcome::Shows(crate::Page::Sessions)
                }
                crate::encounters::PlanOpen::Refused(reason) => Outcome::Refused(reason.to_owned()),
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
            link: None,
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
    key: &TileKey,
    narrow: bool,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> RowContent {
    let c = colors();
    let Some(item) = coming.rows.get(at) else {
        return RowContent {
            name: String::new(),
            hover: None,
            content: div().into_any_element(),
            act: Rc::new(|_, _| {}),
        };
    };
    let state = root.pages.screen.tile(key, cx);
    let chosen = state
        .row_focus
        .get(at)
        .is_some_and(|focus| focus.is_focused(window));
    let Line {
        second,
        act,
        link,
        hover,
    } = line(&item.row);
    let name = item.row.name().to_owned();
    let held = act.held(blocked);
    let word = act.word();
    // The name: cut with `…`, never under its least width; a link while it names one thing,
    // with its own keyboard kept by its line.
    let title: AnyElement = match link {
        Some(target) => {
            let focus = state
                .kind
                .encounters
                .links
                .entry(item.id.clone())
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            kit::Link::new(
                ElementId::Name(format!("screen-encounter-{}", item.id.key()).into()),
                name.clone(),
            )
            .cut()
            .keyboard(focus, None, None)
            .on_click({
                let key = key.clone();
                cx.listener(move |root, _, _, cx| {
                    // The link's press is its own, not the row's act.
                    cx.stop_propagation();
                    run_act(root, &key, &target, None);
                    cx.notify();
                })
            })
            .into_any_element()
        }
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
        act: Rc::new(move |root, cx| {
            run_act(root, &key, &act, held.as_deref());
            cx.notify();
        }),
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

/// The tile's footer: the run's result of the step that joined a planned group from an
/// encounter tile, with its Undo, while that step is the run's newest. (A refusal is the DM
/// screen's answer for the pressed tile, which the contract's footer says.)
pub(super) fn footer<'f>(root: &SplatRoot, frame: &'f PaneFrame, lines: &mut TileMessages<'f>) {
    let Some(run) = root.app.encounters.run() else {
        return;
    };
    let Some((shown, name)) = run.plan_join_result() else {
        return;
    };
    let words = crate::sentence!("Added “{}” to the fight.", name);
    let step = UndoStep::act(format!("add {name}"));
    lines.kept(shown.outcome(frame, |_| {
        Said::new(words).undo(step.pressed_as(TileAct::Undo)).into()
    }));
}

/// A press of the footer's `Undo`: back to the run, by its ticket. A refusal (the run file
/// changed since) is said in this tile.
pub(super) fn press(root: &mut SplatRoot, key: &TileKey, press: Press<TileAct>) {
    if press.id == TileAct::Undo
        && let Some(ticket) = press.ticket
        && let Some(run) = root.app.encounters.run_mut()
    {
        let refused = run.undo_plan_join(ticket).err();
        root.app.screen.end_refusal();
        if let Some(words) = refused {
            root.app.screen.refused(key, words);
        }
    }
}
