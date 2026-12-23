//! The party: a table while the first names fit, else two or three lines for each player.
use super::super::tile::{self, Control, Room, RowAct, RowContent, View};
use crate::gui::pages::party::{self, bar};
use crate::gui::theme::{self, Density, S, Type, XS};
use crate::gui::{SplatRoot, icons, kit};
use crate::rests::{AskedIn, Rest, Who};
use crate::screen::{Kind, TabKey};
use gpui::{AnyElement, Context, ElementId, ParentElement, Pixels, Window, div, prelude::*, px};
use kit::WithTooltip as _;
use splat_party::party_bar::{Glance, Measured, Names, Source, Step, steps};
use std::rc::Rc;

const PORTRAIT: f32 = 24.0;
const CONDITIONS_LEAST: f32 = 64.0;
const XS_F: f32 = crate::design::XS;
const S_F: f32 = crate::design::S;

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
    let temp = row.temp(words);
    temp.map_or(0.0, |width| XS_F + width) + word.map_or(0.0, |width| S_F + width)
}

struct Layout {
    step: Step,
    table: Option<Columns>,
    lines: f32,
    names_fit: bool,
    /// The players whose first name is too wide.
    short: Vec<bool>,
    rests: Option<Pixels>,
}

impl Layout {
    fn height(&self, players: usize) -> Pixels {
        Density::Scan.row() * self.lines * players as f32
    }

    fn new(
        glances: &[Glance],
        rows: &[Measured],
        (width, height): (Pixels, Pixels),
        rests: Option<f32>,
        window: &Window,
    ) -> Self {
        let small = |words: &str| f32::from(kit::measure::width(window, Type::Small, words));
        let most = rows.iter().map(|row| row.stats.len()).max().unwrap_or(0);
        let conditions = glances.iter().map(|glance| glance.conditions.len());
        let conditions = conditions.max().unwrap_or(0);
        let reserve = match conditions {
            0 => 0.0,
            count => S_F + small(&count_words(count)),
        };
        let mut steps = steps(most);
        let bare = steps.iter().position(|step| step.shown == 0);
        if let Some(at) = bare.filter(|_| conditions > 0) {
            let step = Step {
                shown: 1,
                portrait: false,
                names: Names::First,
                state_word: false,
            };
            steps.insert(at, step);
        }
        let whole = f32::from(width) - S_F * 2.0 + XS_F * 2.0;
        let least = if conditions > 0 {
            S_F + CONDITIONS_LEAST
        } else {
            0.0
        };
        let full = Columns::of(rows, steps[0]).width(steps[0]) + least;
        let rests = rests.filter(|rests| full <= whole - rests);
        let room = whole - rests.unwrap_or_default();
        let count = rows.len() as f32;
        let lines = |lines: f32| Density::Scan.row() * lines * count <= height;
        let mut fitting = steps.into_iter().filter_map(|step| {
            let columns = Columns::of(rows, step);
            (columns.width(step) + reserve <= room).then_some((step, columns))
        });
        let table = fitting
            .next()
            .filter(|(step, _)| step.names == Names::First || !lines(2.0));
        if let Some((step, columns)) = table {
            let words = rows.iter().filter(|row| row.conditions > 0.0);
            let words = words.map(|row| S_F + row.conditions);
            let used = columns.width(step);
            let rests = rests.map(|rests| px(used + rests + S_F * 2.0 + words.fold(0.0, f32::max)));
            let names_fit = room - used - S_F >= CONDITIONS_LEAST;
            return Self {
                step,
                table: Some(columns),
                lines: 1.0,
                names_fit,
                short: Vec::new(),
                rests,
            };
        }
        let line = room - XS_F * 2.0;
        let detail = most > 0 && lines(3.0);
        let used = |row: &Measured, shown: usize| {
            let name = row.first.filter(|first| *first <= line).or(row.initial);
            let name = name.filter(|_| !detail).unwrap_or_default();
            let stats = row.stats.iter().take(shown).map(|width| width + S_F);
            name + stats.sum::<f32>() + reserve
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
            short: rows.iter().map(|row| row.first > Some(line)).collect(),
            rests: None,
        }
    }
}

pub(super) fn view(room: &mut Room) -> View {
    let (glances, measured) = party::measured(room.root, room.window);
    let source = room.root.app.party.glance_source(&glances);
    let window = &*room.window;
    let actions = Vec::from_iter(source_status(&source, room.actions - S, window));
    if glances.is_empty() {
        let open = room.page_link("Open Party", crate::Page::Party);
        let words = "No players in this campaign’s party yet.";
        return View {
            actions,
            ..View::empty(words, open)
        };
    }
    let app = &room.root.app;
    let on_sheets = app.rest_on_sheets(&Who::Party);
    let buttons = Rest::BOTH.map(|rest| {
        let button = kit::Button::quiet("rest", "").icon(rest.icon());
        f32::from(button.density(Density::Read).width(window)) + XS_F
    });
    let buttons = buttons.iter().sum::<f32>();
    let rests = on_sheets && !app.encounters.has_run() && !app.rests.waiting();
    let layout = |height: Pixels| {
        let size = (room.content_width(), height);
        let layout = Layout::new(&glances, &measured, size, rests.then_some(buttons), window);
        let all = layout.height(glances.len());
        (layout, all <= height)
    };
    // The players come first: the menus of the tile and of each row have the rests too.
    let foot_height = Density::Read.control() + S;
    let (layout, foot) = match layout(room.body_height - foot_height) {
        (layout, true) => (layout, foot(room)),
        _ => (layout(room.body_height).0, None),
    };
    let height = layout.height(1);
    let items = |_: &Room| {
        let glances = glances.iter();
        glances.map(|glance| (glance.id.clone(), height)).collect()
    };
    let rows = room.rows(None, items, foot, |room, at, controls| {
        let keyboard = room.window.last_input_was_keyboard();
        let tip = controls.focused && keyboard && !kit::menu::any_open(room.window, room.cx);
        item(room, &glances[at], &layout, at, tip)
    });
    View {
        actions,
        ..View::body(rows)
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

pub(crate) fn rest_menu(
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

/// Under the last player. A tile too narrow for the words has the rests in its menus only.
fn foot(room: &mut Room) -> Option<AnyElement> {
    let blocked = room.root.app.tile_rest_blocker(&Who::Party);
    let on_sheets = room.root.app.rest_on_sheets(&Who::Party);
    let buttons = Rest::BOTH.map(|rest| {
        let act = ask(rest, Who::Party, &room.key);
        let part = match rest {
            Rest::Short => "party-short",
            Rest::Long => "party-long",
        };
        let whole = party_label(room.root, rest);
        let (words, hint) = match on_sheets {
            true => (format!("{}…", rest.title()), whole.clone()),
            false => (rest.title().to_owned(), format!("{whole} · Splat only")),
        };
        kit::Button::quiet(room.id(part), words)
            .icon(rest.icon())
            .name(whole)
            .hint(hint)
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(room.on(move |root, _, window, cx| act(root, window, cx)))
    });
    let widths = buttons.iter().map(|button| button.width(room.window) + S);
    let fits = widths.fold(px(0.), |sum, width| sum + width) <= room.width;
    fits.then(|| kit::button::flush_line(buttons).into_any_element())
}

/// Whether a tile of this size shows each player.
pub(in super::super) fn fits(
    root: &mut SplatRoot,
    (width, height): (Pixels, Pixels),
    window: &Window,
) -> bool {
    let (glances, measured) = party::measured(root, window);
    let size = (width - theme::SCROLL_BAR_WIDTH, height);
    Layout::new(&glances, &measured, size, None, window).height(glances.len()) <= height
}

fn party_tiles(root: &mut SplatRoot) -> Vec<TabKey> {
    if root.pages.screen.arranging {
        return Vec::new();
    }
    let Some(shown) = super::super::shown(root) else {
        return Vec::new();
    };
    shown
        .tiles()
        .into_iter()
        .filter_map(|(key, tile)| {
            let tab = super::super::selected(root, &key, tile)?;
            (tab.kind == Kind::Party).then(|| key.with(&tab.id))
        })
        .collect()
}

pub(crate) fn shows_rest(root: &mut SplatRoot, id: crate::design::ResultOrder) -> bool {
    party_tiles(root).first().is_some_and(|key| {
        root.app
            .rest_said(&asked_in(key))
            .undo
            .is_some_and(|(ticket, _)| ticket == id)
    })
}

pub(crate) fn results(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    // Two tiles that say the same show it once.
    let mut lines: Vec<(String, AnyElement)> = Vec::new();
    for key in party_tiles(root) {
        let more = party::rest_lines(root, &asked_in(&key), &tile::scope(&key), cx);
        let new = more.into_iter().filter(|(words, _)| {
            let known = |(other, _): &(String, AnyElement)| other == words;
            !lines.iter().any(known)
        });
        let new: Vec<_> = new.collect();
        lines.extend(new);
    }
    lines.into_iter().map(|(_, line)| line).collect()
}

fn item(room: &mut Room, glance: &Glance, layout: &Layout, at: usize, tip: bool) -> RowContent {
    let (root, key) = (&mut *room.root, &room.key);
    let mut step = layout.step;
    if layout.short.get(at) == Some(&true) {
        step.names = Names::Initial;
    }
    let parts = bar::parts(glance, step, &root.app.party, room.window);
    let (name, hover) = (parts.label.clone(), parts.hover.clone());
    let conditions = (!glance.conditions.is_empty()).then(|| {
        let words = glance.condition_words();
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
    let tip = tip.then(|| {
        let id = format!("party-conditions-{}-{}", key.tile.tile, glance.id);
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
    let asides = Rest::BOTH.map(|rest| Control {
        icon: Some(rest.icon()),
        hint: Some(titled(rest)),
        blocked: blocked.clone(),
        ..Control::new("", titled(rest), ask(rest, one.clone(), key))
    });
    let asides = hover_width.map(|_| Vec::from(asides));
    let alone = Rest::BOTH.map(|rest| Control {
        blocked: blocked.clone(),
        ..Control::new(
            format!("{}…", titled(rest)),
            "",
            ask(rest, one.clone(), key),
        )
    });
    let together = Rest::BOTH.map(|rest| Control {
        blocked: for_party.clone(),
        ruled: rest == Rest::BOTH[0],
        ..Control::new(party_label(root, rest), "", ask(rest, Who::Party, key))
    });
    let open: RowAct = Rc::new(move |root, _, cx| party::open_member(root, member.clone(), cx));
    RowContent {
        hover: Some(hover),
        asides: asides.unwrap_or_default(),
        menu: alone.into_iter().chain(together).collect(),
        hover_width,
        ..RowContent::new(name, content, open)
    }
}

fn state(parts: &mut bar::Parts) -> [Option<gpui::Div>; 2] {
    let state = parts.state.take();
    [
        parts.temp.take().map(|temp| div().ml(XS).child(temp)),
        state.map(|state| div().ml(S).flex_none().child(state)),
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

fn source_status(source: &Source, room: Pixels, window: &Window) -> Option<AnyElement> {
    let color = theme::colors().muted;
    let fits = |words: &str| kit::measure::width(window, Type::Small, words) <= room;
    let icon = kit::measure::icon_width(window, Type::Small, icons::DOCUMENT) + XS;
    let age = source.sheet_age.as_ref();
    let sheets = age.map(|age| format!("Sheets · {age}"));
    let words = [Some(source.word.clone()), sheets].into_iter().flatten();
    let words = words.into_iter().find(|words| fits(words));
    let age = age.filter(|age| icon + kit::measure::width(window, Type::Small, age) <= room);
    let plain = |words: String| kit::text::one_line(Type::Small, color, words);
    let (words, label) = match (words, age) {
        (Some(words), _) => (words.clone(), plain(words)),
        (None, Some(age)) => {
            let status = kit::Status::new(icons::DOCUMENT, age.clone(), color);
            (source.word.clone(), kit::status(&status))
        }
        (None, None) if fits(source.short) => (source.short.to_owned(), plain(source.short.into())),
        _ => return None,
    };
    let status = div().id("screen-party-source").child(label);
    let status = status.with_tooltip(source.word.clone());
    Some(kit::target(status, words).into_any_element())
}
