//! The party: a table while the first names fit, else two or three lines for each player.
use super::super::tile::{self, Aside, MenuChoice, Room, RowAct, RowContent, View};
use crate::gui::pages::party::{self, bar};
use crate::gui::theme::{self, Density, S, Type, XS};
use crate::gui::{SplatRoot, icons, kit};
use crate::rests::{AskedIn, Rest, Who};
use crate::screen::{Kind, TabKey};
use gpui::{AnyElement, Context, ElementId, ParentElement, Pixels, Window, div, prelude::*, px};
use kit::WithTooltip as _;
use splat_campaign::encounter_run::effect::Condition;
use splat_party::party_bar::{Glance, Measured, Names, Source, Step, steps};
use std::rc::Rc;

const PORTRAIT: f32 = 24.0;
/// The least width that shows the names of conditions and not their count.
const CONDITIONS_LEAST: f32 = 64.0;
const XS_F: f32 = crate::design::XS;
const S_F: f32 = crate::design::S;

/// The widths of the table's columns: each is as wide as its widest value.
#[derive(Default)]
struct Columns {
    name: f32,
    hp: f32,
    state: f32,
    stats: Vec<f32>,
}

impl Columns {
    fn of(rows: &[Measured], step: Step) -> Self {
        let mut columns = Self::default();
        for row in rows {
            let name = match step.names {
                Names::First => row.first,
                Names::Initial => row.initial,
            };
            columns.name = columns.name.max(name.unwrap_or_default());
            columns.hp = columns.hp.max(row.hp);
            columns.state = columns.state.max(state_width(row, step.state_word));
            for (at, width) in row.stats.iter().take(step.shown).enumerate() {
                match columns.stats.get_mut(at) {
                    Some(most) => *most = most.max(*width),
                    None => columns.stats.push(*width),
                }
            }
        }
        columns
    }

    fn width(&self, step: Step) -> f32 {
        let portrait = if step.portrait { PORTRAIT + XS_F } else { 0.0 };
        let stats = self.stats.iter().map(|width| S_F + width).sum::<f32>();
        XS_F * 2.0 + portrait + self.name + S_F + self.hp + self.state + stats
    }
}

fn state_width(row: &Measured, words: bool) -> f32 {
    let word = if words { row.full_word } else { row.icon_word };
    row.temp.map_or(0.0, |width| XS_F + width) + word.map_or(0.0, |width| S_F + width)
}

/// How every row is drawn.
struct Layout {
    step: Step,
    /// None wraps the rows.
    table: Option<Columns>,
    /// The lines of a wrapped row. The third holds the numbers and conditions.
    lines: f32,
    names_fit: bool,
    /// The width of a row whose rest buttons show on hover.
    rests: Option<Pixels>,
}

impl Layout {
    fn new(
        glances: &mut [Glance],
        (width, height): (Pixels, Pixels),
        rests: Option<f32>,
        window: &Window,
    ) -> Self {
        let mut rows: Vec<_> = glances
            .iter()
            .map(|glance| bar::measure(window, glance))
            .collect();
        let small = |words: &str| f32::from(kit::measure::width(window, Type::Small, words));
        let most = rows.iter().map(|row| row.stats.len()).max().unwrap_or(0);
        let conditions = glances
            .iter()
            .map(|glance| glance.conditions.len())
            .max()
            .unwrap_or(0);
        let reserve = match conditions {
            0 => 0.0,
            count => S_F + small(&count_words(count)),
        };
        let mut steps = steps(most);
        // AC stays beside the count when the state can use its icon alone.
        if let Some(at) = steps
            .iter()
            .position(|step| step.shown == 0 && conditions > 0)
        {
            let (portrait, names, state_word) = (false, Names::First, false);
            steps.insert(
                at,
                Step {
                    shown: 1,
                    portrait,
                    names,
                    state_word,
                },
            );
        }
        let whole = f32::from(width) - S_F * 2.0 + XS_F * 2.0;
        let least = if conditions > 0 {
            S_F + CONDITIONS_LEAST
        } else {
            0.0
        };
        let full = Columns::of(&rows, steps[0]).width(steps[0]) + least;
        let rests = rests.filter(|rests| full <= whole - rests);
        let room = whole - rests.unwrap_or_default();
        let count = rows.len() as f32;
        let lines = |lines: f32| Density::Scan.row() * lines * count <= height;
        let mut fitting = steps.into_iter().filter_map(|step| {
            let columns = Columns::of(&rows, step);
            (columns.width(step) + reserve <= room).then_some((step, columns))
        });
        let table = fitting
            .next()
            .filter(|(step, _)| step.names == Names::First || !lines(2.0));
        if let Some((step, columns)) = table {
            let words = glances
                .iter()
                .filter(|glance| !glance.conditions.is_empty());
            let words = words.map(|glance| S_F + small(&condition_words(glance)));
            let used = columns.width(step);
            let rests = rests.map(|rests| px(used + rests + S_F * 2.0 + words.fold(0.0, f32::max)));
            let names_fit = room - used - S_F >= CONDITIONS_LEAST;
            return Self {
                step,
                table: Some(columns),
                lines: 1.0,
                names_fit,
                rests,
            };
        }
        let line = room - XS_F * 2.0;
        for (row, glance) in rows.iter_mut().zip(glances) {
            if row.first.unwrap_or_default() > line {
                glance.first_name.clone_from(&glance.short_name);
                row.first = row.initial;
            }
        }
        let detail = most > 0 && lines(3.0);
        let used = |row: &Measured, shown: usize| {
            let name = if detail {
                0.0
            } else {
                row.first.unwrap_or_default()
            };
            name + row
                .stats
                .iter()
                .take(shown)
                .map(|width| width + S_F)
                .sum::<f32>()
                + reserve
        };
        let fits = |shown: &usize| rows.iter().all(|row| used(row, *shown) <= line);
        let shown = (1..=most).rev().find(fits).unwrap_or(0);
        let state_word = rows
            .iter()
            .all(|row| row.hp + state_width(row, true) <= line);
        let stats = rows.iter().map(|row| used(row, shown)).fold(0.0, f32::max);
        Self {
            step: Step {
                shown,
                portrait: false,
                names: Names::First,
                state_word,
            },
            table: None,
            lines: if detail { 3.0 } else { 2.0 },
            names_fit: detail && line - stats + reserve >= CONDITIONS_LEAST,
            rests: None,
        }
    }
}

pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    let key = &room.key;
    let run = party::open_fight(&root.app);
    let mut glances = root.app.party.glances(&run);
    let source = root.app.party.glance_source(&glances);
    let actions: Vec<_> = source_status(&source, room.actions - S, window)
        .into_iter()
        .collect();
    if glances.is_empty() {
        let open = tile::on(key, cx, |root, _, _, cx| {
            root.show_page(crate::Page::Party, cx)
        });
        let open = kit::Link::new(id(key, "open-party"), "Open Party").on_click(open);
        let words = "No players in this campaign’s party yet.";
        return View {
            actions,
            ..View::empty(words, Some(open.into_any_element()))
        };
    }
    let app = &root.app;
    let on_sheets = app.rest_on_sheets(&Who::Party);
    let button = |rest: Rest| {
        kit::Button::quiet("rest", "")
            .icon(rest.icon())
            .density(Density::Read)
    };
    let buttons = Rest::BOTH.map(|rest| f32::from(button(rest).width(window)) + XS_F);
    let buttons = buttons.iter().sum::<f32>();
    let labels: &[&str] = match on_sheets {
        true => &["Rest party"],
        false => &["Rest party in Splat only", "Rest in Splat", "Local rest"],
    };
    let label = labels.iter().copied().find(|label| {
        kit::measure::width(window, Type::Small, label) + XS + px(buttons) <= room.width
    });
    let foot_height = if label.is_some() {
        Density::Read.control() + S
    } else {
        px(0.)
    };
    let size = (room.content_width(), room.body_height - foot_height);
    let rests = on_sheets && !app.encounters.has_run() && !app.rests.waiting();
    let layout = Layout::new(&mut glances, size, rests.then_some(buttons), window);
    let height = Density::Scan.row() * layout.lines;
    let all = height * glances.len() as f32;
    // Without the foot, every player can show.
    let label = label.filter(|_| all <= size.1 || all > room.body_height);
    let foot = label.map(|label| foot(root, key, label, cx));
    let items = glances
        .iter()
        .map(|glance| (glance.id.clone(), height))
        .collect();
    let row = |root: &mut SplatRoot,
               at: usize,
               controls: &tile::RowControls,
               window: &mut Window,
               cx: &mut Context<SplatRoot>| {
        let keyboard = window.last_input_was_keyboard() && !kit::menu::any_open(window, cx);
        item(
            root,
            &glances[at],
            &layout,
            key,
            at,
            controls.focused && keyboard,
            window,
        )
    };
    View {
        actions,
        ..View::body(tile::rows(root, room, items, foot, row, window, cx))
    }
}

fn asked_in(key: &TabKey) -> AskedIn {
    AskedIn::Tile {
        grid: key.tile.grid.clone(),
        tile: key.local_name(),
    }
}

fn ask(rest: Rest, who: Who, key: &TabKey) -> RowAct {
    let asked_in = asked_in(key);
    Rc::new(move |root, _, _| root.app.ask_rest(rest, who.clone(), asked_in.clone()))
}

fn party_label(root: &SplatRoot, rest: Rest) -> String {
    rest.party_label(root.app.rest_on_sheets(&Who::Party))
        .to_owned()
}

/// Both rests of the party, for the tab's menu.
pub(in crate::gui::pages::screen) fn rest_menu(
    mut menu: kit::MenuButton,
    root: &mut SplatRoot,
    key: &TabKey,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    let blocked = root.app.tile_rest_blocker(&Who::Party);
    for rest in Rest::BOTH {
        let act = ask(rest, Who::Party, key);
        let item = kit::MenuItem::new(party_label(root, rest)).blocked(blocked.clone());
        let act = tile::on(key, cx, move |root, _, window, cx| act(root, window, cx));
        menu = menu.item(item.on_click(act));
    }
    menu
}

fn foot(
    root: &mut SplatRoot,
    key: &TabKey,
    label: &'static str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let blocked = root.app.tile_rest_blocker(&Who::Party);
    let buttons = Rest::BOTH.map(|rest| {
        let act = ask(rest, Who::Party, key);
        let part = match rest {
            Rest::Short => "party-short",
            Rest::Long => "party-long",
        };
        let name = party_label(root, rest);
        kit::Button::quiet(id(key, part), "")
            .icon(rest.icon())
            .name(name.clone())
            .hint(name)
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(tile::on(key, cx, move |root, _, window, cx| {
                act(root, window, cx)
            }))
    });
    let label = kit::text(Type::Small, theme::colors().muted, label);
    let line = kit::h_flex().gap(XS).child(div().mr(XS).child(label));
    line.children(buttons).into_any_element()
}

/// The question and the results of rests, in the page's footer while a party tab shows.
pub(in crate::gui::pages::screen) fn results(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    use crate::design::outcome::{Messages, PaneFrame};
    let playing = !root.pages.screen.arranging && !super::super::rehearsing(root);
    let Some(shown) = super::super::shown(root).filter(|_| playing) else {
        return Vec::new();
    };
    let campaign = root
        .app
        .campaigns
        .active_campaign()
        .map(|campaign| campaign.path);
    let mut lines = Vec::new();
    for (key, tile) in shown.tiles() {
        let Some(tab) = super::super::selected(root, &key, tile) else {
            continue;
        };
        if tab.kind != Kind::Party {
            continue;
        }
        let key = key.with(&tab.id);
        let frame = PaneFrame::new();
        let mut messages = Messages::new();
        let (campaign, asked_in) = (campaign.as_deref(), asked_in(&key));
        let rests = root
            .app
            .rests
            .lines(&frame, campaign, &asked_in, |press| press, |_| None);
        // Every party tab shows one result. A question shows only for the tab that asked.
        let known = lines.len();
        for line in rests.kept {
            messages.kept(line);
        }
        if let Some(fault) = rests.fault {
            messages.outcome(fault);
        }
        let drawn = messages.into_plain();
        if drawn.len() <= known {
            continue;
        }
        let press = kit::messages::handler(cx, |root, press, _, cx| {
            party::press_rest(root, press.id, press.ticket, cx);
        });
        let id = format!("screen-result-{}", key.element_name());
        lines = kit::messages::lines(id, &tile::scope(&key), drawn, press);
    }
    lines
}

fn item(
    root: &mut SplatRoot,
    glance: &Glance,
    layout: &Layout,
    key: &TabKey,
    at: usize,
    focused: bool,
    window: &mut Window,
) -> RowContent {
    let parts = bar::parts(glance, layout.step, &root.app.party, window);
    let (name, hover) = (parts.label.clone(), parts.hover.clone());
    let conditions = (!glance.conditions.is_empty()).then(|| {
        let words = condition_words(glance);
        let color = theme::colors().participant.condition;
        let drawn = match layout.names_fit {
            true => kit::text::one_line(Type::Small, color, words.clone()),
            false => kit::text(Type::Small, color, count_words(glance.conditions.len())),
        };
        kit::target(drawn, format!("conditions {words}")).into_any_element()
    });
    let target = format!("{} row {at}", key.tile.tile);
    let content = match &layout.table {
        Some(columns) => table_row(parts, columns, layout.step.portrait, &target, conditions),
        None => wrapped(parts, layout.lines > 2.0, &target, conditions),
    };
    let tip = focused.then(|| {
        let id = format!("party-conditions-{}-{at}", key.tile.tile);
        let id = ElementId::Name(id.into());
        kit::tooltip::anchored_named(id, hover.clone(), "Party conditions")
    });
    let content = div().relative().w_full().child(content).children(tip);
    let member = glance.id.clone();
    let one = Who::One(member.clone());
    let blocked = root.app.tile_rest_blocker(&one);
    let for_party = root.app.tile_rest_blocker(&Who::Party);
    let hover_width = layout.rests.filter(|_| !glance.by_hand);
    let titled = |rest: Rest| format!("{} for {}", rest.title(), glance.name);
    let asides = Rest::BOTH
        .into_iter()
        .filter(|_| hover_width.is_some())
        .map(|rest| Aside {
            icon: Some(rest.icon()),
            label: "",
            name: titled(rest),
            key: None,
            blocked: blocked.clone(),
            act: ask(rest, one.clone(), key),
        });
    let alone = Rest::BOTH.map(|rest| MenuChoice {
        label: format!("{}…", titled(rest)),
        blocked: blocked.clone(),
        rule_before: false,
        act: ask(rest, one.clone(), key),
    });
    let together = Rest::BOTH.map(|rest| MenuChoice {
        label: party_label(root, rest),
        blocked: for_party.clone(),
        rule_before: rest == Rest::BOTH[0],
        act: ask(rest, Who::Party, key),
    });
    let open: RowAct = Rc::new(move |root, _, cx| party::open_member(root, member.clone(), cx));
    RowContent {
        hover: Some(hover),
        asides: asides.collect(),
        menu: alone.into_iter().chain(together).collect(),
        hover_width,
        ..RowContent::new(name, content, open)
    }
}

/// The temporary HP and the state after the HP.
fn state(parts: &mut bar::Parts) -> [Option<gpui::Div>; 2] {
    let temp = parts.temp.take().map(|temp| div().ml(XS).child(temp));
    [
        temp,
        parts
            .state
            .take()
            .map(|state| div().ml(S).flex_none().child(state)),
    ]
}

fn table_row(
    mut parts: bar::Parts,
    columns: &Columns,
    portrait: bool,
    target: &str,
    conditions: Option<AnyElement>,
) -> AnyElement {
    let cell = |width: f32| div().flex_none().w(px(width)).overflow_hidden();
    let state = kit::h_flex().children(state(&mut parts).into_iter().flatten());
    let line = kit::h_flex()
        .overflow_hidden()
        .children(portrait.then(|| cell(PORTRAIT + XS_F).children(parts.portrait)))
        .child(cell(columns.name).children(parts.name))
        .child(cell(S_F))
        .child(cell(columns.hp).child(parts.hp))
        .child(cell(columns.state).child(state));
    let mut stats = parts.stats.into_iter();
    let stats = columns.stats.iter().enumerate().map(|(at, width)| {
        let stat = cell(*width).children(stats.next());
        div()
            .ml(S)
            .child(kit::target(stat, format!("{target} stat {at}")))
    });
    line.children(stats)
        .children(conditions.map(|words| div().ml(S).flex_1().min_w_0().child(words)))
        .into_any_element()
}

/// The name above the HP. The numbers and conditions follow the name, or have the third line.
fn wrapped(
    mut parts: bar::Parts,
    detail: bool,
    target: &str,
    conditions: Option<AnyElement>,
) -> AnyElement {
    let states = state(&mut parts);
    let hp = kit::h_flex()
        .child(parts.hp)
        .children(states.into_iter().flatten());
    let hp = kit::target(hp, format!("{target} HP"));
    let first = kit::wrapping_row().gap_x(S).children(parts.name);
    let column = kit::v_flex().w_full();
    if detail {
        let third = !parts.stats.is_empty() || conditions.is_some();
        let conditions = conditions.map(|words| div().flex_1().min_w_0().child(words));
        let third = third.then(|| {
            kit::h_flex()
                .w_full()
                .gap(S)
                .children(parts.stats)
                .children(conditions)
        });
        return column
            .py(XS)
            .gap(XS)
            .child(first)
            .child(hp)
            .children(third)
            .into_any_element();
    }
    // A count that has no room beside the name takes the padding for a line of its own.
    let column = match conditions.is_some() && parts.stats.is_empty() {
        true => column,
        false => column.py(XS).gap(XS),
    };
    let first = first.children(parts.stats).children(conditions);
    column.child(first).child(hp).into_any_element()
}

fn count_words(count: usize) -> String {
    format!("{count} cond.")
}

fn condition_words(glance: &Glance) -> String {
    let words: Vec<_> = glance.conditions.iter().map(Condition::words).collect();
    words.join(" · ")
}

/// Where the HP comes from, as long as `room` lets it be.
fn source_status(source: &Source, room: Pixels, window: &Window) -> Option<AnyElement> {
    let color = theme::colors().muted;
    let width = |words: &str| kit::measure::width(window, Type::Small, words);
    let icon = kit::measure::icon_width(window, Type::Small, icons::DOCUMENT) + XS;
    let sheets = source
        .sheet_age
        .as_ref()
        .map(|age| format!("Sheets · {age}"));
    let words = [Some(source.word.clone()), sheets].into_iter().flatten();
    let words = words.into_iter().find(|words| width(words) <= room);
    let age = source
        .sheet_age
        .as_ref()
        .filter(|age| icon + width(age) <= room);
    let (words, label) = match (words, age) {
        (Some(words), _) => (
            words.clone(),
            kit::text::one_line(Type::Small, color, words),
        ),
        (None, Some(age)) => {
            let status = kit::Status::new(icons::DOCUMENT, age.clone(), color);
            (source.word.clone(), kit::status(&status))
        }
        (None, None) => {
            let words = Some(source.short).filter(|words| width(words) <= room)?;
            (
                words.to_owned(),
                kit::text::one_line(Type::Small, color, words),
            )
        }
    };
    let status = div().id("screen-party-source").ml(S).child(label);
    let status = status.with_tooltip(source.word.clone());
    Some(kit::target(status, words).into_any_element())
}

fn id(key: &TabKey, part: &str) -> ElementId {
    let tile = &key.tile;
    ElementId::Name(format!("screen-{}-{}-{part}", tile.grid, tile.tile).into())
}
