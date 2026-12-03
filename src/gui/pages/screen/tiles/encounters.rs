//! The encounter tile, `Fights and groups` (`docs/design-system.md`, Encounter tile): the fights
//! and groups of the plan of the session being played that are still to come, in the plan's
//! order, as two-line rows: the name, then the plan row's second line.
//!
//! - **The plan's rules, not a copy.** The rows are `Sessions::gv_coming`: the fight played
//!   last while it may continue (the plan's projection says which, by `continue_blocked`), the
//!   planned fights still to come and the planned groups, each made by the plan's own row
//!   builder, with its second line (`FightRow::second`). The tile writes no rule of its own for
//!   any of them.
//! - **A plan line resolves as a whole.** A row holds everything its line's name matches
//!   (`Matches`): two files with one name or one id are an ordinary state (a sync conflict's
//!   copy). [`resolve`] is the one way from that list to a row: only `Resolved::One` builds the
//!   link and the act, from the thing it holds; `Many` names the files and acts on nothing.
//! - **The acts are the plan's.** A fight's row starts it (`Start fight`, or `Resume` for its
//!   paused run), and the fight played last goes on (`Continue fight`), each through the plan's
//!   act (`sessions::plan_act`), which opens the Run page, or Encounters with why it could not.
//!   A group's row, while a run takes arrivals, adds the group to the run by the run's own add
//!   (`Run::join_from_plan`) and stays here; without one it has no act.
//! - **Rows only through `tile::rows`, chosen by their item.** Up and Down, Enter and a press run
//!   the row's act. The name is a link to the encounter: a plain press opens it in Lookup, as the
//!   plan's link does. The row with the keyboard is kept by its plan line's identity
//!   (`ComingId`, in [`Kept`]): when lines before it come or go, the keyboard follows the line
//!   ([`follow`]); when the line goes, the keyboard goes back to the tile, and Enter acts on
//!   nothing.
//! - **No act state.** `Added “Wolf pack” to the fight.` with `Undo` is the run's: the result
//!   of the step that joined the group (`Run::plan_join_result`), shown while that step is the
//!   newest, and undone by the run's own Undo of that step (`Run::undo_step`). The tile keeps
//!   only the chosen row's identity in its tile state.
//! - **Cost.** The rows are worked out once per change of what they read (`gv_coming`); a frame
//!   with no change copies nothing, and only the rows in view are built.
use super::super::tile::{self, Body, Room, RowContent, Stamped, TileAct, TileMessages, View};
use crate::design::outcome::{PaneFrame, Press, Said, UndoStep};
use crate::gui::pages::sessions::{plan_act, with_plan};
use crate::gui::theme::{MIN_TARGET, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::screen::resolved::Resolved;
use crate::sessions::page::gpui_facade::{
    Coming, ComingId, ComingItem, ComingRow, Matches, PlanAct, SecondLine,
};
use gpui::{
    AnyElement, Context, ElementId, FocusHandle, IntoElement, ParentElement, SharedString, Styled,
    Window, div,
};
use std::rc::Rc;
use std::sync::Arc;

/// The words with nothing to come, and with no plan at all.
pub(crate) const NOTHING_LEFT: &str = "Nothing left in the plan";

/// The tile's view state: the row that holds the keyboard, by its plan line, stamped with the
/// row handle that had the keyboard when it was chosen.
pub(crate) struct Kept {
    chosen: Stamped<Option<FocusHandle>, Option<ComingId>>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            chosen: Stamped::new(None, None),
        }
    }
}

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let Some((coming, blocked)) = coming(root) else {
        follow(root, room, &[], window, cx);
        return nothing_left();
    };
    follow(root, room, &coming.rows, window, cx);
    if coming.rows.is_empty() {
        return nothing_left();
    }
    let count = coming.rows.len();
    let name = format!("{}-{}", room.key.grid().0, room.key.tile().0);
    let body = tile::rows(
        root,
        &room.key,
        count,
        MIN_TARGET + Type::Small.line() + XS * 2.0,
        move |_, at, _, cx| row(&coming, blocked.as_deref(), &name, at, cx),
        cx,
    );
    View::body(body)
}

/// The keyboard stays with its plan line: when the row that holds it shows another line now
/// (lines before it came or went), the keyboard moves to its own line's row; when its line is
/// gone, to the tile. Then the chosen line is the row's that holds the keyboard. A frame with no
/// change compares one identity.
fn follow(
    root: &mut SplatRoot,
    room: &Room,
    rows: &[ComingItem],
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let state = root.pages.screen.tile(&room.key, cx);
    let Some(at) = state
        .row_focus
        .iter()
        .position(|focus| focus.is_focused(window))
    else {
        return;
    };
    let handle = state.row_focus[at].clone();
    let shown = rows.get(at).map(|item| &item.id);
    let chosen = state
        .kind
        .encounters
        .chosen
        .get(&Some(handle.clone()))
        .cloned()
        .flatten();
    let (handle, id) = match chosen {
        Some(id) if shown != Some(&id) => {
            match rows.iter().position(|item| item.id == id) {
                Some(to) if to < state.row_focus.len() => {
                    let handle = state.row_focus[to].clone();
                    state.rows.scroll_to_item(to, gpui::ScrollStrategy::Nearest);
                    window.focus(&handle, cx);
                    (Some(handle), Some(id))
                }
                // A row the list has not made yet: the next frame's `tile::rows` makes it.
                Some(_) => return,
                None => {
                    window.focus(&state.focus.clone(), cx);
                    (None, None)
                }
            }
        }
        _ => (Some(handle), shown.cloned()),
    };
    state.kind.encounters.chosen = Stamped::new(handle, id);
}

fn nothing_left() -> View {
    View::body(Body::Empty {
        words: NOTHING_LEFT.into(),
        action: None,
    })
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

/// What a plan line names now, as a whole: the one thing to show and act on, the several it
/// matches (which it names and acts on none of), or nothing.
fn resolve<T>(matches: &Matches<T>) -> Resolved<&T> {
    Resolved::from_matches(matches.iter())
}

/// What a row's press and Enter do, with its word: the plan's act for it.
enum Act {
    Plan(&'static str, PlanAct),
    Join(Arc<crate::encounter_run::RunGroup>),
    None,
}

/// A resolved row's second line and act; or the files a line matches, when it matches several.
enum Line {
    One(AnyElement, Act),
    Many(Vec<String>),
}

impl Line {
    /// From a resolution: `One` gives its row by `one`, `Many` and `None` its files' paths.
    fn of<T>(resolved: Resolved<&T>, path: fn(&T) -> String, one: impl FnOnce(&T) -> Self) -> Self {
        if let Some(row) = resolved.one() {
            return one(row);
        }
        match resolved {
            Resolved::Many(rows) => Self::Many(rows.into_iter().map(path).collect()),
            Resolved::One(_) | Resolved::None => Self::Many(Vec::new()),
        }
    }
}

/// Row `at` as the tile gives it to the contract: the name as a link and the act's word on its
/// first line, the plan row's second line under it.
fn row(
    coming: &Coming,
    blocked: Option<&str>,
    tile: &str,
    at: usize,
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
    let line = match &item.row {
        ComingRow::Continue(matches) => Line::of(
            resolve(matches),
            |row| row.run.display().to_string(),
            |row| {
                Line::One(
                    small(row.second.clone()),
                    Act::Plan("Continue fight", PlanAct::ContinueFight(row.run.clone())),
                )
            },
        ),
        ComingRow::Fight(matches) => Line::of(
            resolve(matches),
            |row| row.path.clone(),
            |row| {
                let act = match (&row.saved, row.running) {
                    (_, true) => Act::Plan("Open the fight", PlanAct::BackToRun),
                    (Some(saved), false) => {
                        Act::Plan("Resume", PlanAct::Resume(saved.path.clone()))
                    }
                    (None, false) => {
                        Act::Plan("Start fight", PlanAct::StartFight(row.path.clone()))
                    }
                };
                let second = match row.second(false) {
                    SecondLine::State(state) => small(state),
                    SecondLine::Words { words, strong } => {
                        let highlights = strong.into_iter().map(|range| {
                            (
                                range,
                                gpui::HighlightStyle {
                                    color: Some(colors().text),
                                    font_weight: Some(gpui::FontWeight::SEMIBOLD),
                                    ..Default::default()
                                },
                            )
                        });
                        one_line(
                            div()
                                .text_color(colors().muted)
                                .child(gpui::StyledText::new(words).with_highlights(highlights)),
                        )
                    }
                };
                Line::One(second, act)
            },
        ),
        ComingRow::Group(matches) => Line::of(
            resolve(matches),
            |(row, _)| row.path.clone(),
            |(row, group)| {
                Line::One(
                    small(row.summary.clone()),
                    if row.joins_fight {
                        Act::Join(group.clone())
                    } else {
                        Act::None
                    },
                )
            },
        ),
    };
    let name = item.name.as_str();
    let (second, act, many) = match line {
        Line::One(second, act) => (second, act, None),
        Line::Many(paths) => {
            let words = match paths.len() {
                0 => "Not found".to_owned(),
                count => format!("{count} files match: {}", paths.join(", ")),
            };
            (small(words.clone()), Act::None, Some(words))
        }
    };
    // A fight that cannot start now says why in hover, as the plan's blocked button does.
    let held = match &act {
        Act::Plan(_, PlanAct::BackToRun) | Act::Join(_) | Act::None => None,
        Act::Plan(..) => blocked,
    };
    let word = match &act {
        Act::Plan(word, _) => Some(*word),
        Act::Join(_) => Some("Add to fight"),
        Act::None => None,
    };
    // The link only on a line that names one encounter or group.
    let title: AnyElement = if many.is_some() {
        kit::text::one_line(Type::Body, c.text, name.to_owned()).into_any_element()
    } else {
        let link_name = name.to_owned();
        kit::Link::new(
            ElementId::Name(format!("screen-encounter-{tile}-{at}").into()),
            name.to_owned(),
        )
        .on_click(cx.listener(move |root, _, _, cx| {
            // The link's press is its own, not the row's act.
            cx.stop_propagation();
            plan_act(root, PlanAct::ReadEncounter(link_name.clone()));
            cx.notify();
        }))
        .into_any_element()
    };
    let first = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .w_full()
        .child(div().flex_1().min_w_0().overflow_hidden().child(title))
        .children(word.map(|word| {
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(XS)
                .child(kit::icon(
                    if matches!(act, Act::Join(_)) {
                        icons::ADD
                    } else {
                        icons::RUN
                    },
                    Type::Small,
                    if held.is_some() { c.faint } else { c.muted },
                ))
                .child(kit::text::one_line(
                    Type::Small,
                    if held.is_some() { c.faint } else { c.muted },
                    word,
                ))
        }));
    let content = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .child(first)
        .child(second)
        .into_any_element();
    let accessible = match (word, &many) {
        (Some(word), _) => format!("{word}: {name}"),
        (None, Some(many)) => format!("{name}: {many}"),
        (None, None) => name.to_owned(),
    };
    let act: tile::RowAct = match (act, held) {
        (_, Some(_)) | (Act::None, None) => Rc::new(|_, _| {}),
        (Act::Plan(_, act), None) => Rc::new(move |root, cx| {
            plan_act(root, act.clone());
            cx.notify();
        }),
        (Act::Join(group), None) => Rc::new(move |root, cx| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.join_from_plan(group.clone());
            }
            cx.notify();
        }),
    };
    RowContent {
        name: accessible,
        hover: held.map(str::to_owned).or(many),
        content,
        act,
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

/// The tile's footer: the run's result of the step that joined a planned group from this
/// tile's kind, with its Undo, while that step is the run's newest.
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

/// A press of the footer's `Undo`: back to the run, by its ticket.
pub(super) fn press(root: &mut SplatRoot, press: Press<TileAct>) {
    if press.id == TileAct::Undo
        && let Some(ticket) = press.ticket
        && let Some(run) = root.app.encounters.run_mut()
    {
        run.undo_step(ticket);
    }
}
