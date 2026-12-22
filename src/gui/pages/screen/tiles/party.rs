//! The party tile: one item for each player, with the party bar's parts (`party::bar::parts`)
//! and its order of what gives way (`party_bar::steps`). When the table fits the width, the
//! items are rows of one `Scan` height. Each part starts at
//! one x in every row (the name, the HP readout, a slot for temporary HP and the HP state, then
//! `AC`, `PP`, `Ins`, `DC`), each column as wide as its widest value in the party. In a narrow
//! tile an item wraps: name, then HP, then stats or conditions if present. The rows are the contract's
//! (`tile::rows`): Up and Down move the keyboard between players, and Enter or a press opens
//! the sheet on Party. The source status follows the title, in its short form when
//! the full one does not fit.
//!
//! **Rests.** Each row has its player's short rest and long rest beside it, as icons named
//! `Short rest for Mira` (hover and accessible name), while the sheet can take a rest and the table fits beside
//! them; else they go, and the table takes the room. Its menu (a right-click, Shift+F10, the Menu
//! key) always holds them, and the party's rests after a rule. The foot under the rows holds the
//! party's label and both icons only when the whole line fits. Rests sent to D&D Beyond ask first in the footer.
//! Without a connection or linked players only Splat applies the rest.
//!
//! **Cost.** The glances, their measures and the fit are worked out once for each change of
//! what they read (`Kept`): the party's members and sheets and tonight's fights (by revision),
//! and the run's players, the connection, the minute and the room (`Inputs`, compared as a
//! value: the run's players are the creatures of one fight). A frame with no change measures
//! nothing, and only the rows in view are built.
use super::super::tile::{
    self, Aside, Body, MenuChoice, Room, RowContent, RowList, RowMenu, RowParts, View,
};
use crate::design::memo::{Memo, Revised, Revision};
use crate::gui::pages::party::bar;
use crate::gui::theme::{Density, S, Type, XS};
use crate::gui::{SplatRoot, kit, theme};
use crate::rests::{AskedIn, Rest, Who};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window, div, px,
};
use splat_party::party_bar::{self, Glance, Measured, Names, Step};
use std::collections::BTreeMap;
use std::sync::Arc;

const PORTRAIT: f32 = 24.0;

crate::view_state! {
    /// What the party tile keeps from frame to frame.
    #[derive(Default)]
    pub(crate) struct Kept {
        inputs: Option<Revised<Inputs>>,
        projection: Memo<(Revision, Revision, Revision, Revision), Arc<Projection>>,
    }
}

/// The party's inputs of its last projection.
impl super::super::ViewState for Option<Revised<Inputs>> {}
/// The projection, by the revisions of the party, its inputs and the sheets.
impl super::super::ViewState for Memo<(Revision, Revision, Revision, Revision), Arc<Projection>> {}

/// What the glances and their fit read besides the party's own revisions.
#[derive(Clone, PartialEq, Eq)]
struct Inputs {
    /// The open fight's players as they are now.
    run: BTreeMap<uuid::Uuid, splat_campaign::encounter_run::FightRow>,
    connected: bool,
    /// The minute, for how old the sheets are.
    minute: u64,
    /// The room for the items, in whole pixels. Growing taller reveals more rows.
    room: u32,
    height: u32,
    shortcuts: bool,
}

/// The tile's items, measured and fitted.
struct Projection {
    glances: Vec<Glance>,
    /// Each row's identity: its player's id.
    rows: RowList,
    source: party_bar::Source,
    step: Step,
    /// The table's columns, for rows.
    columns: Columns,
    layout: Layout,
    /// Enough room for condition names. With less, keep a count.
    conditions_fit: bool,
    /// Each row's rests stand beside it (`Short rest`, `Long rest`).
    shortcut_width: Option<Pixels>,
    /// The foot's label, only when both actions fit beside it.
    foot: Option<&'static str>,
}

#[derive(Clone, Copy)]
enum Layout {
    Table,
    Wrapped { detail: bool },
}

impl Layout {
    fn height(self) -> Pixels {
        Density::Scan.row()
            * match self {
                Self::Table => 1.,
                Self::Wrapped { detail: false } => 2.,
                Self::Wrapped { detail: true } => 3.,
            }
    }
}

/// The least room for a short condition name.
const CONDITIONS_LEAST: f32 = 64.0;

/// The widths of the table's columns at one step: each as wide as its widest value.
#[derive(Clone, Default)]
struct Columns {
    name: f32,
    hp: f32,
    /// Temporary HP, then the HP state (each with its leading space).
    state: f32,
    stats: Vec<f32>,
}

impl Columns {
    /// The columns of `items` at `step`.
    fn of(items: &[Measured], step: Step) -> Self {
        let max = |width: &dyn Fn(&Measured) -> f32| items.iter().map(width).fold(0.0, f32::max);
        let shown = items
            .iter()
            .map(|item| item.stats.len())
            .max()
            .unwrap_or(0)
            .min(step.shown);
        Self {
            name: max(&|item| {
                match step.names {
                    Names::First => item.first,
                    Names::Initial => item.initial,
                }
                .unwrap_or(0.0)
            }),
            hp: max(&|item| item.hp),
            state: max(&|item| {
                item.temp.map_or(0.0, |w| XS_F + w)
                    + if step.state_word {
                        item.full_word
                    } else {
                        item.icon_word
                    }
                    .map_or(0.0, |w| S_F + w)
            }),
            stats: (0..shown)
                .map(|at| max(&|item| item.stats.get(at).copied().unwrap_or(0.0)))
                .collect(),
        }
    }

    /// The width of a row of these columns, with its sides.
    fn width(&self, step: Step) -> f32 {
        XS_F + if step.portrait { PORTRAIT + XS_F } else { 0.0 }
            + self.name
            + S_F
            + self.hp
            + self.state
            + self.stats.iter().map(|w| S_F + w).sum::<f32>()
            + XS_F
    }
}

const XS_F: f32 = crate::design::XS;
const S_F: f32 = crate::design::S;

/// The tile.
pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let projection = project(root, room, window, cx);
    let actions = source_status(&projection.source, room.actions - S, window);
    if projection.glances.is_empty() {
        let open = kit::Link::new(id(room, "open-party"), "Open Party").on_click(
            super::super::tile::on(root, &room.key, cx, |root, _, _, cx| {
                root.show_page(crate::Page::Party, cx)
            }),
        );
        return View {
            actions,
            warning: None,
            body: Body::Empty {
                words: "No players in this campaign’s party yet.".into(),
                action: Some(open.into_any_element()),
            },
        };
    }
    let name = room.key.tile().0.clone();
    let height = projection.layout.height();
    let list = projection.rows.clone();
    let asked_in = asked_in(&room.key);
    let foot = projection
        .foot
        .map(|label| foot(root, room, &asked_in, label, cx));
    let body = tile::rows(
        root,
        room,
        list,
        height,
        move |root, at, controls, window, cx| {
            let focused = controls.focused
                && window.last_input_was_keyboard()
                && !kit::menu::any_open(window, cx);
            item(root, &projection, &name, &asked_in, focused, at, window)
        },
        window,
        cx,
    );
    View {
        actions,
        warning: None,
        body: match foot {
            Some(foot) => body.foot(foot),
            None => body,
        },
    }
}

/// The tab as the rests name the view they were pressed in, as the trackers name it.
fn asked_in(key: &crate::screen::TabKey) -> AskedIn {
    AskedIn::Tile {
        grid: key.grid().0.clone(),
        tile: key.local_name(),
    }
}

/// The foot and row menu name the same destination.
fn party_rest_label(root: &SplatRoot, rest: Rest) -> String {
    rest.party_label(root.app.rest_on_sheets(&Who::Party))
        .to_owned()
}

/// A press of a rest in this tile (`Splat::ask_rest`).
fn ask(rest: Rest, who: Who, asked_in: &AskedIn) -> tile::RowAct {
    let asked_in = asked_in.clone();
    std::rc::Rc::new(move |root, _, cx| {
        root.app.ask_rest(rest, who.clone(), asked_in.clone());
        cx.notify();
    })
}

pub(in crate::gui::pages::screen) fn rest_menu(
    mut menu: kit::MenuButton,
    root: &mut SplatRoot,
    key: &crate::screen::TabKey,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let blocked = root.app.tile_rest_blocker(&Who::Party);
    for rest in Rest::BOTH {
        let act = ask(rest, Who::Party, &asked_in(key));
        menu = menu.item(
            kit::MenuItem::new(party_rest_label(root, rest))
                .blocked(blocked.clone())
                .on_click(tile::on(root, key, cx, move |root, _, window, cx| {
                    act(root, window, cx)
                })),
        );
    }
    menu
}

/// The foot: the party's `Short rest` and `Long rest`, off with the reason when the party
/// cannot rest now.
fn foot(
    root: &mut SplatRoot,
    room: &Room,
    asked_in: &AskedIn,
    label: &'static str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let blocked = root.app.tile_rest_blocker(&Who::Party);
    let buttons = Rest::BOTH.into_iter().map(|rest| {
        let act = ask(rest, Who::Party, asked_in);
        let name = party_rest_label(root, rest);
        kit::Button::quiet(id(room, &format!("party-{}", rest_key(rest))), "")
            .icon(rest.icon())
            .name(name.clone())
            .hint(name)
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(tile::on(root, &room.key, cx, move |root, _, window, cx| {
                act(root, window, cx)
            }))
            .into_any_element()
    });
    kit::h_flex()
        .gap(XS)
        .child(
            div()
                .mr(XS)
                .child(kit::text(Type::Small, theme::colors().muted, label)),
        )
        .children(buttons)
        .into_any_element()
}

/// A rest's part of an element id: `short`, `long`.
fn rest_key(rest: Rest) -> &'static str {
    match rest {
        Rest::Short => "short",
        Rest::Long => "long",
    }
}

/// The rest lines of this tile's footer: the ask pressed here, and the rests' result
/// (`Rests::lines`), each press mapped to the tile's.
pub(super) fn footer<'f>(
    root: &SplatRoot,
    key: &crate::screen::TabKey,
    frame: &'f crate::design::outcome::PaneFrame,
    lines: &mut tile::TileMessages<'f>,
) {
    let campaign = root.app.campaigns.active_campaign().map(|c| c.path);
    let rests = root.app.rests.lines(
        frame,
        campaign.as_deref(),
        &asked_in(key),
        tile::TileAct::Rest,
        &root.app.timeline,
    );
    for line in rests.kept {
        lines.kept(line);
    }
    if let Some(fault) = rests.fault {
        lines.answer(fault);
    }
}

/// A press of a rest line from this tab, back to the rests with its ticket.
pub(super) fn press(
    root: &mut SplatRoot,
    press: crate::design::outcome::Press<tile::TileAct>,
    cx: &mut Context<SplatRoot>,
) {
    match press.id {
        #[cfg(test)]
        tile::TileAct::Undo => {}
        tile::TileAct::Rest(pressed) => {
            crate::gui::pages::party::press_rest(root, pressed, press.ticket, cx);
        }
    }
}

/// The tile's items, from the kept projection while nothing it reads changed.
fn project(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Arc<Projection> {
    let SplatRoot { app, pages, .. } = root;
    let inputs = Inputs {
        run: crate::gui::pages::party::open_fight(app),
        connected: app.party.connected(),
        minute: crate::hermetic::now() / 60,
        room: f32::from(room.content_width()) as u32,
        height: f32::from(room.body_height) as u32,
        shortcuts: app.rest_on_sheets(&Who::Party)
            && !app.encounters.has_run()
            && !app.rests.waiting(),
    };
    let kept = &mut pages.screen.tab(&room.key, cx).kind.party;
    let revised = match &mut kept.inputs {
        Some(revised) => {
            revised.set(inputs);
            revised
        }
        None => kept.inputs.insert(Revised::new(inputs)),
    };
    let (sheets, tonight, by_hand) = app.party.glance_revisions();
    let key = (sheets, tonight, by_hand, revised.revision());
    let inputs: &Inputs = revised;
    let party = &app.party;
    kept.projection
        .get_or(key, || {
            #[cfg(test)]
            PARTY_WORK.with(|work| work.set(work.get() + 1));
            let mut glances = party.glances(&inputs.run);
            let source = party.glance_source(&glances);
            let mut measured: Vec<Measured> =
                glances.iter().map(|g| bar::measure(window, g)).collect();
            // A row's sides (`kit::Row`'s `S`) hold the measure's own `XS` at each end.
            let whole = inputs.room as f32 - S_F * 2.0 + XS_F * 2.0;
            let most = measured
                .iter()
                .map(|item| item.stats.len())
                .max()
                .unwrap_or(0);
            let mut steps = party_bar::steps(most);
            // The foot has no scroll bar. Measure the label, its margin, the
            // two buttons and their gaps against the full width of the tile.
            let beside = asides_width(window);
            let labels: &[&str] = if app.rest_on_sheets(&Who::Party) {
                &["Rest party"]
            } else {
                &["Rest party in Splat only", "Rest in Splat", "Local rest"]
            };
            let foot = labels.iter().copied().find(|label| {
                kit::measure::width(window, Type::Small, label) + XS + px(beside) <= room.width
            });
            let rows_height = px(inputs.height as f32)
                - if foot.is_some() {
                    Density::Read.control() + S
                } else {
                    px(0.)
                };
            let fits_lines =
                |lines: f32| Density::Scan.row() * lines * glances.len() as f32 <= rows_height;
            // A condition is visible even before fitting optional stats. The rest
            // shortcuts only return when they leave the words room.
            let count = glances
                .iter()
                .map(|g| g.conditions.len())
                .max()
                .unwrap_or(0);
            // Keep AC beside a condition marker when the HP icon alone is enough.
            if count > 0
                && let Some(at) = steps.iter().position(|step| step.shown == 0)
            {
                steps.insert(
                    at,
                    Step {
                        shown: 1,
                        portrait: false,
                        names: Names::First,
                        state_word: false,
                    },
                );
            }
            let reserve = if count > 0 {
                S_F + f32::from(kit::measure::width(
                    window,
                    Type::Small,
                    &condition_count(count),
                ))
            } else {
                0.0
            };
            let asides = inputs.shortcuts
                && steps.first().is_some_and(|full| {
                    Columns::of(&measured, *full).width(*full)
                        + if count > 0 {
                            S_F + CONDITIONS_LEAST
                        } else {
                            0.0
                        }
                        <= whole - beside
                });
            let room = if asides { whole - beside } else { whole };
            let table = steps
                .iter()
                .copied()
                .find(|step| Columns::of(&measured, *step).width(*step) + reserve <= room)
                .filter(|step| step.names != Names::Initial || !fits_lines(2.0));
            let mut step = table
                .or_else(|| {
                    steps.iter().copied().find(|step| {
                        // Dropping the HP word solely to keep AC helps a table. On a
                        // wrapped row, use that room to remove the third line instead.
                        (step.state_word || step.shown == 0)
                            && (step.shown == 0 || fits_lines(3.0))
                            && measured
                                .iter()
                                .all(|item| wrapped_width(item, *step, reserve) <= room)
                    })
                })
                .or_else(|| steps.last().copied())
                .expect("at least one step");
            // Wrapped names have their own line. Shorten only the one that
            // needs it, keeping the full name for focus and hover.
            let inline_stats = table.is_none() && step.shown == 0;
            if inline_stats {
                let line = room - 2.0 * XS_F;
                step.names = Names::First;
                for (item, glance) in measured.iter_mut().zip(&mut glances) {
                    if item.first.unwrap_or_default() > line {
                        glance.first_name.clone_from(&glance.short_name);
                        item.first = item.initial;
                    }
                }
                // Keep the same stats across the party. Allow for a count
                // only in rows that actually have conditions.
                step.shown = (1..=most)
                    .rev()
                    .find(|&shown| {
                        measured.iter().zip(&glances).all(|(item, glance)| {
                            let stats =
                                item.stats.iter().take(shown).map(|w| *w + S_F).sum::<f32>();
                            let marker = if glance.conditions.is_empty() {
                                0.0
                            } else {
                                reserve
                            };
                            item.first.unwrap_or_default() + stats + marker <= line
                        })
                    })
                    .unwrap_or_default();
            }
            let rows = RowList::new(glances.iter().map(|glance| {
                (
                    glance.id.clone(),
                    RowParts {
                        asides: if asides && !glance.by_hand {
                            Rest::BOTH.len() as u8
                        } else {
                            0
                        },
                        menu: true,
                        ..RowParts::default()
                    },
                )
            }));
            let columns = Columns::of(&measured, step);
            let (layout, free) = if table.is_some() {
                (Layout::Table, room - columns.width(step) - S_F)
            } else if inline_stats {
                (Layout::Wrapped { detail: false }, 0.0)
            } else {
                let stats = columns.stats.iter().map(|w| *w + S_F).sum::<f32>();
                (Layout::Wrapped { detail: true }, room - XS_F * 2.0 - stats)
            };
            // Keep shortcuts near the stats. Reserve the widest condition once for
            // the whole table so every row's targets start at the same place.
            let shortcut_width = asides.then(|| {
                let conditions = glances
                    .iter()
                    .filter(|g| !g.conditions.is_empty())
                    .map(|g| kit::measure::width(window, Type::Small, &condition_words(g)) + S)
                    .max()
                    .unwrap_or_default();
                px(columns.width(step) + beside + S_F * 2.0) + conditions
            });
            // The title menu keeps both rests. Give a complete party priority
            // when the footer alone would force the last player off screen.
            let all = layout.height() * glances.len() as f32;
            let foot = foot.filter(|_| all <= rows_height || all > px(inputs.height as f32));
            Arc::new(Projection {
                layout,
                conditions_fit: free >= CONDITIONS_LEAST,
                columns,
                rows,
                glances,
                source,
                step,
                shortcut_width,
                foot,
            })
        })
        .clone()
}

#[cfg(test)]
thread_local! {
    /// How many times this thread worked out a party tile's items: a frame with no change works
    /// them out none.
    pub(crate) static PARTY_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The room the rests take beside a row: each icon button and the gap before it.
fn asides_width(window: &Window) -> f32 {
    Rest::BOTH
        .into_iter()
        .map(|rest| {
            f32::from(
                kit::Button::quiet("measure", "")
                    .icon(rest.icon())
                    .density(Density::Read)
                    .width(window),
            ) + XS_F
        })
        .sum()
}

/// One player's row as the party tile gives it to the contract (`tile::rows`): the bar's parts
/// in the table's columns (or wrapped), its name and hover, its act (the sheet on Party), its
/// rests beside it when they fit, and its menu.
fn item(
    root: &mut SplatRoot,
    projection: &Projection,
    tile: &str,
    asked_in: &AskedIn,
    focused: bool,
    at: usize,
    window: &mut Window,
) -> RowContent {
    let Some(glance) = projection.glances.get(at) else {
        return RowContent {
            name: String::new(),
            hover: None,
            content: div().into_any_element(),
            act: std::rc::Rc::new(|_, _, _| {}),
            button: None,
            asides: Vec::new(),
            // The row declared a menu: an empty one keeps its place.
            menu: Some(RowMenu {
                choices: Vec::new(),
                shortcut_width: None,
            }),
        };
    };
    let parts = bar::parts(glance, projection.step, &root.app.party, window);
    let conditions = conditions(glance, projection.conditions_fit);
    let (name, hover) = (parts.label.clone(), parts.hover.clone());
    let content = if matches!(projection.layout, Layout::Table) {
        table_row(
            parts,
            &projection.columns,
            projection.step,
            &format!("{tile} row {at}"),
            conditions,
        )
    } else {
        wrapped(
            parts,
            conditions,
            matches!(projection.layout, Layout::Wrapped { detail: false }),
            format!("{tile} row {at} HP"),
        )
    };
    let content = if focused {
        let id = ElementId::Name(format!("party-conditions-{tile}-{at}").into());
        let words = hover.clone();
        div()
            .relative()
            .w_full()
            .child(content)
            .child(kit::tooltip::anchored_named(id, words, "Party conditions"))
            .into_any_element()
    } else {
        content
    };
    let member = glance.id.clone();
    let one = Who::One(member.clone());
    let for_one = root.app.tile_rest_blocker(&one);
    let for_party = root.app.tile_rest_blocker(&Who::Party);
    let first = glance.name.clone();
    let shortcut_width = projection.shortcut_width.filter(|_| !glance.by_hand);
    let asides = if shortcut_width.is_some() {
        Rest::BOTH
            .into_iter()
            .map(|rest| Aside {
                control: tile::AsideControl::Icon {
                    icon: rest.icon(),
                    name: format!("{} for {first}", rest.title()),
                },
                key: None,
                blocked: for_one.clone(),
                act: ask(rest, one.clone(), asked_in),
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut choices: Vec<MenuChoice> = Rest::BOTH
        .into_iter()
        .map(|rest| MenuChoice {
            label: format!("{} for {first}…", rest.title()),
            blocked: for_one.clone(),
            rule_before: false,
            act: ask(rest, one.clone(), asked_in),
        })
        .collect();
    choices.extend(
        Rest::BOTH
            .into_iter()
            .enumerate()
            .map(|(n, rest)| MenuChoice {
                label: party_rest_label(root, rest),
                blocked: for_party.clone(),
                rule_before: n == 0,
                act: ask(rest, Who::Party, asked_in),
            }),
    );
    RowContent {
        name,
        hover: Some(hover),
        content,
        act: std::rc::Rc::new(move |root, _, cx| {
            crate::gui::pages::party::open_member(root, member.clone(), cx);
        }),
        button: None,
        asides,
        menu: Some(RowMenu {
            choices,
            shortcut_width,
        }),
    }
}

/// The parts in the table's columns: each starts at one x in every row, and a part a row does
/// not have leaves its place empty. `name` names the stat cells for the harness.
fn table_row(
    parts: bar::Parts,
    columns: &Columns,
    step: Step,
    name: &str,
    conditions: Option<AnyElement>,
) -> AnyElement {
    let cell = |width: f32| div().flex_none().w(px(width)).overflow_hidden();
    let mut line = kit::h_flex().overflow_hidden();
    if step.portrait {
        line = line.child(cell(PORTRAIT + XS_F).children(parts.portrait));
    }
    line = line
        .child(cell(columns.name).children(parts.name))
        .child(cell(S_F))
        .child(cell(columns.hp).child(parts.hp));
    let mut state = kit::h_flex();
    if let Some(temp) = parts.temp {
        state = state.child(div().ml(XS).child(temp));
    }
    if let Some(word) = parts.state {
        state = state.child(div().ml(S).flex_none().child(word));
    }
    line = line.child(cell(columns.state).child(state));
    let mut stats = parts.stats.into_iter();
    for (at, width) in columns.stats.iter().enumerate() {
        line = line.child(cell(S_F)).child(kit::target(
            cell(*width).children(stats.next()),
            format!("{name} stat {at}"),
        ));
    }
    // The conditions take the room the columns leave, cut with `…`; hover keeps them whole.
    if let Some(conditions) = conditions {
        line = line
            .child(cell(S_F))
            .child(div().flex_1().min_w_0().child(conditions));
    }
    line.into_any_element()
}

fn condition_count(count: usize) -> String {
    format!("{count} cond.")
}

fn condition_words(glance: &Glance) -> String {
    glance
        .conditions
        .iter()
        .map(splat_campaign::encounter_run::effect::Condition::words)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A player's conditions on one line, as the run writes each one (`Condition::words`), in the
/// run's condition colour; none when the player has none. It shortens with `…` to its room.
fn conditions(glance: &Glance, names: bool) -> Option<AnyElement> {
    if glance.conditions.is_empty() {
        return None;
    }
    let words = condition_words(glance);
    if !names {
        let color = theme::colors().participant.condition;
        return Some(
            kit::target(
                kit::text(Type::Small, color, condition_count(glance.conditions.len())),
                format!("conditions {words}"),
            )
            .into_any_element(),
        );
    }
    Some(
        kit::target(
            kit::text::one_line(
                Type::Small,
                theme::colors().participant.condition,
                words.clone(),
            ),
            format!("conditions {words}"),
        )
        .into_any_element(),
    )
}

/// A wrapped item's widest line: portrait and name; HP, temporary HP and its state; its stats.
fn wrapped_width(item: &Measured, step: Step, reserve: f32) -> f32 {
    let one = Measured {
        stats: Vec::new(),
        hp: 0.0,
        temp: None,
        full_word: None,
        icon_word: None,
        ..item.clone()
    };
    let two = Measured {
        first: None,
        initial: None,
        stats: Vec::new(),
        ..item.clone()
    };
    let three = Measured {
        first: None,
        initial: None,
        hp: 0.0,
        temp: None,
        full_word: None,
        icon_word: None,
        ..item.clone()
    };
    let no_portrait = Step {
        portrait: false,
        ..step
    };
    [
        one.width(step) + if step.shown == 0 { reserve } else { 0.0 },
        two.width(no_portrait),
        three.width(no_portrait) + reserve,
    ]
    .into_iter()
    .fold(0.0, f32::max)
}

/// Keep the count together. If it does not fit beside the name, it takes
/// the next line, above HP, within the same two Scan rows.
fn wrapped(
    mut parts: bar::Parts,
    mut conditions: Option<AnyElement>,
    inline: bool,
    hp_label: String,
) -> AnyElement {
    let line = || kit::h_flex();
    let compact = inline && conditions.is_some() && parts.stats.is_empty();
    let mut first = if inline {
        kit::wrapping_row().gap_x(S)
    } else {
        line()
    };
    if let Some(portrait) = parts.portrait {
        first = first.child(div().mr(XS).child(portrait));
    }
    if let Some(name) = parts.name {
        first = first.child(name);
    }
    if inline {
        first = first.children(parts.stats.drain(..));
        if let Some(marker) = conditions.take() {
            first = first.child(div().flex_none().child(marker));
        }
    }
    let mut second = line().child(parts.hp);
    if let Some(temp) = parts.temp {
        second = second.child(div().ml(XS).child(temp));
    }
    if let Some(state) = parts.state {
        second = second.child(div().ml(S).child(state));
    }
    let third = (!parts.stats.is_empty() || conditions.is_some()).then(|| {
        line()
            .w_full()
            .gap(S)
            .children(parts.stats)
            .children(conditions.map(|item| div().flex_1().min_w_0().child(item)))
    });
    let column = kit::v_flex().w_full();
    let column = if compact {
        column
    } else {
        column.py(XS).gap(XS)
    };
    column
        .child(first)
        .child(kit::target(second, hp_label))
        .children(third)
        .into_any_element()
}

/// The source status in the room the title line leaves: its full words, else its short form,
/// else nothing. Hover keeps the full words.
fn source_status(source: &party_bar::Source, room: Pixels, window: &mut Window) -> Vec<AnyElement> {
    let width = |words: &str| kit::measure::width(window, Type::Small, words);
    let compact = source
        .sheet_age
        .as_ref()
        .map(|age| format!("Sheets · {age}"));
    let color = theme::colors().muted;
    let (words, label) = if let Some(words) = [Some(&source.word), compact.as_ref()]
        .into_iter()
        .flatten()
        .find(|words| width(words) <= room)
    {
        (
            words.clone(),
            kit::text::one_line(Type::Small, color, words.clone()),
        )
    } else if let Some(age) = &source.sheet_age
        && kit::measure::icon_width(window, Type::Small, crate::gui::icons::DOCUMENT)
            + XS
            + width(age)
            <= room
    {
        (
            source.word.clone(),
            kit::status(&kit::Status::new(
                crate::gui::icons::DOCUMENT,
                age.clone(),
                color,
            )),
        )
    } else if width(source.short) <= room {
        (
            source.short.to_owned(),
            kit::text::one_line(Type::Small, color, source.short),
        )
    } else {
        return Vec::new();
    };
    let status = div()
        .id("screen-party-source")
        .ml(S)
        .child(label)
        .with_tooltip(source.word.clone());
    vec![kit::target(status, words).into_any_element()]
}

fn id(room: &Room, part: &str) -> ElementId {
    ElementId::Name(
        format!(
            "screen-{}-{}-{}",
            room.key.grid().0,
            room.key.tile().0,
            part
        )
        .into(),
    )
}

use gpui::prelude::*;
use kit::WithTooltip as _;
