//! The party: a table while the first names fit, else two or three lines for each player.
use super::super::tile::{self, Control, Room, RowAct, RowContent, View};
use crate::gui::pages::party::{self, bar};
use crate::gui::theme::{self, Density, S, Type, XS};
use crate::gui::{SplatRoot, icons, kit};
use crate::rests::{AskedIn, Rest, Who};
use crate::screen::{Kind, TabKey};
use gpui::{AnyElement, Context, ElementId, ParentElement, Pixels, Window, div, prelude::*, px};
use kit::WithTooltip as _;
use splat_party::party_bar::{Glance, LEAST, Measured, Names, STEPS, Source, Step, fullest};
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

/// What one row leaves out, because it has no room for it.
#[derive(Clone, Copy)]
struct Cut {
    /// The initial takes the place of the first name.
    name: bool,
    temp: bool,
}

struct Layout {
    step: Step,
    table: Option<Columns>,
    lines: f32,
    names_fit: bool,
    cuts: Vec<Cut>,
    rests: Option<Pixels>,
}

impl Layout {
    fn height(&self, players: usize) -> Pixels {
        Density::Scan.row() * self.lines * players as f32
    }

    /// `height` leaves room for the foot, which goes when `body` shows every player without it.
    fn new(
        rows: &[Measured],
        (width, height, body): (Pixels, Pixels, Pixels),
        rests: Option<f32>,
    ) -> Self {
        let counted = |row: &Measured| {
            if row.count > 0.0 {
                S_F + row.count
            } else {
                0.0
            }
        };
        let reserve = rows.iter().map(counted).fold(0.0, f32::max);
        let whole = f32::from(width) - S_F * 2.0 + XS_F * 2.0;
        let least = if reserve > 0.0 {
            S_F + CONDITIONS_LEAST
        } else {
            0.0
        };
        let table = |step: Step| Columns::of(rows, step).width(step);
        let full = table(STEPS[0]) + least;
        let rests = rests.filter(|rests| full <= whole - rests);
        let room = whole - rests.unwrap_or_default();
        let count = rows.len() as f32;
        let lines = |lines: f32| Density::Scan.row() * lines * count <= height;
        let line = room - XS_F * 2.0;
        let detail = lines(3.0);
        let stats = |row: &Measured, step: Step| {
            let stats = row.stats.iter().take(step.shown);
            stats.map(|width| width + S_F).sum::<f32>()
        };
        // The values and the count follow the name. With three lines they have their own, where the
        // first one has no gap before it.
        let shared = |width: f32, own: f32| if detail { own } else { width };
        let fits = |step: Step| {
            rows.iter().all(|row| {
                let name = match step.names {
                    Names::First => row.first,
                    Names::Initial => row.initial,
                };
                let name = shared(name.unwrap_or_default(), -S_F);
                name + stats(row, step) + counted(row) <= line
            })
        };
        // The HP has a line of its own. There the word of the state goes, then the temporary HP.
        let long = |row: &Measured, word: bool| row.hp + state_width(row, word) > line;
        let wrapped = Step {
            portrait: false,
            state_word: !rows.iter().any(|row| long(row, true)),
            ..fullest(fits).unwrap_or(LEAST)
        };
        let beside = |row: &Measured| shared(stats(row, wrapped) + counted(row), 0.0);
        let cuts = rows.iter().map(|row| Cut {
            name: row.first.unwrap_or_default() + beside(row) > line,
            temp: long(row, wrapped.state_word),
        });
        let cuts = Vec::from_iter(cuts);
        let table_cuts = |step: Step| {
            let initials = step.names == Names::Initial;
            let cuts = rows.iter().map(|row| Cut {
                name: initials && row.initial < row.first,
                temp: false,
            });
            Vec::from_iter(cuts)
        };
        // First the form that shows passive Perception wins, then the one that shows every player,
        // the one with more whole names and the one with more values. One line for each player is
        // calmer, so the table wins an equal answer.
        let values = |step: Step| {
            rows.iter()
                .map(|row| row.stats.len().min(step.shown))
                .sum::<usize>()
        };
        let shows = |step: Step, lines: f32, cuts: &[Cut]| {
            let every = Density::Scan.row() * lines * count <= body;
            let whole = cuts.iter().filter(|cut| !cut.name).count();
            (values(step) > 0, every, whole, values(step))
        };
        let wins =
            |step: &Step| shows(*step, 1.0, &table_cuts(*step)) >= shows(wrapped, 2.0, &cuts);
        let step = fullest(|step| table(step) + reserve <= room);
        if let Some(step) = step.filter(wins) {
            let columns = Columns::of(rows, step);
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
                cuts: table_cuts(step),
                rests,
            };
        }
        let used = rows.iter().map(|row| stats(row, wrapped));
        let used = used.fold(0.0, f32::max);
        Self {
            step: wrapped,
            table: None,
            lines: if detail { 3.0 } else { 2.0 },
            names_fit: detail && line - used >= CONDITIONS_LEAST,
            cuts,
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
    let foot_height = Density::Read.control() + S;
    let body = room.body_height;
    let above = body - foot_height;
    let [with_foot, without] = [above, body].map(|height| {
        let size = (room.content_width(), height, body);
        Layout::new(&measured, size, rests.then_some(buttons))
    });
    // The players come first, then passive Perception: the menus of the tile and of each row have
    // the rests too.
    let kept = with_foot.step.shown > 0 || without.step.shown == 0;
    let kept = kept && with_foot.height(glances.len()) <= above;
    let foot = if kept { foot(room) } else { None };
    let layout = if foot.is_some() { with_foot } else { without };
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
            .flush()
            .blocked(blocked.clone())
            .on_click(room.on(move |root, press: &gpui::ClickEvent, window, cx| {
                // A double click is one rest.
                if press.click_count() == 1 {
                    act(root, window, cx);
                }
            }))
    });
    let [short, long] = buttons.each_ref().map(|button| button.width(room.window));
    (short + S + long <= room.width).then(|| kit::button::flush_line(buttons).into_any_element())
}

/// Whether a tile of this size shows each player.
pub(in super::super) fn fits(
    root: &mut SplatRoot,
    (width, height): (Pixels, Pixels),
    window: &Window,
) -> bool {
    let (glances, measured) = party::measured(root, window);
    let size = (width - theme::SCROLL_BAR_WIDTH, height, height);
    Layout::new(&measured, size, None).height(glances.len()) <= height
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
        let said = root.app.rest_said(&asked_in(key));
        let mut tickets = said.undo.into_iter().chain(said.refused);
        tickets.any(|(ticket, _)| ticket == id)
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
    let cut = layout.cuts[at];
    let step = Step {
        names: if cut.name {
            Names::Initial
        } else {
            Names::First
        },
        ..layout.step
    };
    let mut parts = bar::parts(glance, step, &root.app.party, room.window);
    parts.temp = parts.temp.filter(|_| !cut.temp);
    let (name, hover) = (parts.label.clone(), parts.hover.clone());
    let conditions = (!glance.conditions.is_empty()).then(|| {
        let words = glance.condition_words();
        let color = theme::colors().participant.condition;
        let drawn = match layout.names_fit {
            true => kit::text::one_line(Type::Small, color, words.clone()),
            false => kit::text(
                Type::Small,
                color,
                bar::count_words(glance.conditions.len()),
            ),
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
    let open: RowAct = Rc::new(move |root, _, cx| {
        party::open_member(root, member.clone(), cx);
    });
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
