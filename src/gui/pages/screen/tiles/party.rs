//! The party: a table while the whole first names fit, else two or three lines for each player.
use super::super::placement;
use super::super::tile::{self, Control, Room, RowAct, RowContent, View};
use crate::design::memo::{Kept, Revised, kept};
use crate::gui::pages::party::{self, SCALES, bar};
use crate::gui::theme::{self, Density, RunScale, S, Type, TypeExt as _, XS};
use crate::gui::{SplatRoot, icons, kit};
use crate::rests::{AskedIn, Rest, Who};
use crate::screen::{Kind, TabKey};
use gpui::{AnyElement, Context, ParentElement, Pixels, Window, div, prelude::*, px};
use kit::WithTooltip as _;
use splat_party::party_bar::{Glance, Measured, Names, Source, Step};
use std::rc::Rc;
use uuid::Uuid;

#[cfg(test)]
thread_local! {
    pub(in super::super) static MEASURED: std::cell::Cell<usize> = const {std::cell::Cell::new(0)};
}

const XS_F: f32 = crate::design::XS;
const S_F: f32 = crate::design::S;
/// The least of a name that still says who it is.
const LEAST_NAME: f32 = 36.0;
/// How much of a long name stays beside passive Perception and AC, in heights of its type. A usual
/// name is shorter, so AC never cuts one.
const LONG_NAME: f32 = 5.0;

/// What a table has beside the names and the HP.
#[derive(Clone, Copy)]
struct Parts {
    stats: usize,
    portrait: bool,
    state: StateRoom,
}

#[derive(Clone, Copy, PartialEq)]
enum StateRoom {
    Words,
    Icons,
    None,
}

const fn parts(stats: usize, portrait: bool, state: StateRoom) -> Parts {
    Parts {
        stats,
        portrait,
        state,
    }
}

/// From the fullest down. The portraits go before a score, so that they keep no player in a smaller
/// size.
const TABLES: [Parts; 10] = [
    parts(4, true, StateRoom::Words),
    parts(4, false, StateRoom::Words),
    parts(3, true, StateRoom::Words),
    parts(3, false, StateRoom::Words),
    parts(2, true, StateRoom::Words),
    parts(2, true, StateRoom::Icons),
    parts(2, false, StateRoom::Icons),
    parts(1, false, StateRoom::Icons),
    parts(0, false, StateRoom::Icons),
    parts(0, false, StateRoom::None),
];

/// How the tile draws every player. It follows the names, the maximum HP and the scores, never the
/// state of one player: a hit or a condition moves nothing in another row.
struct Layout {
    scale: RunScale,
    /// One line is the table. Two have the name over the HP. Three have the scores under them.
    lines: usize,
    parts: Parts,
    /// Every player has space for a condition below the name or the scores.
    second: bool,
    name: f32,
    hp: f32,
    state: f32,
    stats: Vec<f32>,
    /// The width of a row, without the rests in it.
    line: f32,
    /// The width of the rests in a row.
    rests: Option<f32>,
    /// How many quarters of the longest name show. Four is each name whole.
    names: u8,
}

#[derive(Clone, Copy, PartialEq)]
enum ConditionPlace {
    AfterScores,
    BesideHp,
    BesideName,
    UnderName,
    UnderScores,
}

/// How one player's state shows. Conditions that find no room take that of the player's own last
/// scores.
struct Live {
    stats: usize,
    words: bool,
    /// The room for this player's HP and its state. A tight table can use the end of the
    /// name for +N. On a line of its own the HP can use the small type instead.
    hp: f32,
    state: f32,
    small_hp: bool,
    state_by_name: bool,
    conditions: Option<(String, f32)>,
    place: ConditionPlace,
    /// The conditions have no room for a word: a mark says that there are some. It stands beside
    /// the name, or beside the HP on its own line.
    mark: bool,
}

fn most(widths: impl Iterator<Item = f32>) -> f32 {
    widths.fold(0.0, f32::max)
}

fn quarters(room: f32, name: f32) -> u8 {
    match room >= name {
        true => 4,
        false => (room / name * 4.0).max(0.0) as u8,
    }
}

fn state_width(row: &Measured, words: bool) -> f32 {
    let word = if words { row.full_word } else { row.icon_word };
    let temp = row.temp(words);
    temp.map_or(0.0, |width| XS_F + width) + word.map_or(0.0, |width| S_F + width)
}

fn stats_width(stats: &[f32], shown: usize) -> f32 {
    stats.iter().take(shown).map(|width| S_F + width).sum()
}

impl Layout {
    /// The largest size that shows every player with their names, passive Perception and AC. The
    /// largest of all shows every score in one line. When no size does, the smallest one, which shows
    /// the most. What a size asks for depends on no other size, so a wider tile never has smaller type.
    fn new(
        widths: &[Vec<Measured>; SCALES.len()],
        (width, height): (Pixels, Pixels),
        rests: Option<f32>,
        window: &Window,
    ) -> Self {
        let line = f32::from(width) - S_F * 2.0;
        let whole = |form: &Self| (height / form.height(1)).max(0.0) as usize;
        let players = widths[0].len();
        #[cfg(test)]
        MEASURED.set(MEASURED.get() + players);
        let most = widths[0].iter().map(|row| row.stats.len()).max();
        let most = most.unwrap_or(0);
        // One line for each player reads best, when it costs no value.
        let one = |form: &Self| form.lines == 1 && form.stats.len() == most;
        let best = |(scale, rows): (&RunScale, &Vec<Measured>)| {
            let table = Self::table(rows, scale, line, rests, window);
            let lines = [3, 2].map(|lines| Self::lines(rows, scale, line, lines));
            let rank = |form: &Self| {
                let shown = form.parts.stats;
                let players = whole(form).min(players);
                (
                    players,
                    shown > 0,
                    form.names,
                    shown.min(2),
                    one(form),
                    shown,
                )
            };
            // Of two that are equal, the last one wins: a table, then two lines.
            let best = lines.into_iter().chain(table).max_by_key(rank);
            best.expect("every size has a form")
        };
        let mut sizes = SCALES.iter().zip(widths).map(best).collect::<Vec<_>>();
        let least = (height / px(theme::PARTY_TIGHT.row)).max(0.0) as usize;
        let full = |form: &Self| {
            let names = form.names == 4 && form.parts.stats >= 2;
            let large = form.scale.row > theme::RUN_REGULAR.row;
            whole(form) >= least.min(players) && names && (one(form) || !large)
        };
        let at = sizes.iter().position(full).unwrap_or(sizes.len() - 1);
        let mut layout = sizes.swap_remove(at);
        // Use spare height without moving other players when a condition comes or goes.
        if layout.lines == 1 && layout.parts.stats >= 2 {
            layout.second = layout.second_height() * players as f32 <= height;
        }
        layout
    }

    /// The layout, and whether the party's rests have their line under the players. The title has the
    /// rests when the tile is too narrow for their words (`foot`), and when a player would leave the
    /// tile for that line. The players then have the whole height.
    fn over_rests(
        widths: &[Vec<Measured>; SCALES.len()],
        (width, height): (Pixels, Pixels),
        (rests, foot): (Option<f32>, bool),
        window: &Window,
    ) -> (Self, bool) {
        let layout = |height| Self::new(widths, (width, height), rests, window);
        let above = height - (Density::Read.control() + S);
        let over = foot.then(|| layout(above));
        match over.filter(|over| over.height(widths[0].len()) <= above) {
            Some(over) => (over, true),
            None => (layout(height), false),
        }
    }

    fn table(
        rows: &[Measured],
        scale: &RunScale,
        line: f32,
        rests: Option<f32>,
        window: &Window,
    ) -> Option<Self> {
        let word = |words| {
            let words = bar::width_at(window, Type::Small, scale.condition, words);
            f32::from(words)
        };
        let icon = S_F + f32::from(bar::icon_width_at(window, scale.condition, icons::BLOODIED));
        // The room for a usual condition, so that it takes the place of no score.
        let condition = S_F + word("Poisoned");
        let count = rows.iter().map(|row| row.stats.len()).max().unwrap_or(0);
        let stat = |at: usize| most(rows.iter().filter_map(|row| row.stats.get(at).copied()));
        let of = |parts: Parts| {
            let state = match parts.state {
                StateRoom::Words => icon + XS_F + word("Bloodied"),
                StateRoom::Icons => icon.max(XS_F + word("+00")),
                StateRoom::None => 0.0,
            };
            Self {
                scale: *scale,
                lines: 1,
                second: false,
                parts,
                name: most(rows.iter().filter_map(|row| row.first)),
                hp: most(rows.iter().map(|row| row.hp)),
                state,
                stats: (0..count.min(parts.stats)).map(stat).collect(),
                line,
                rests: None,
                names: 4,
            }
        };
        // `kept` is how many scores stay beside a condition.
        let fits = |form: &Self, room: f32, kept: usize| {
            let stats = form.stats.len();
            let roomy = form.parts.portrait || stats > 2;
            let condition = if roomy { condition } else { 0.0 };
            let width = form.table_width(stats.min(kept)) + condition;
            width.max(form.table_width(stats)) <= room
        };
        // The rests show only under the pointer or the keyboard, so they take no part's room.
        let full = of(TABLES[0]);
        if let Some(rests) = rests.filter(|rests| fits(&full, line - rests, 4)) {
            return Some(Self {
                line: line - rests,
                rests: Some(rests),
                ..full
            });
        }
        let whole = |stats: bool| {
            let forms = TABLES
                .into_iter()
                .filter(|parts| (parts.stats > 0) == stats);
            // A condition can take the save DC, the last score of its own player.
            forms.map(of).find(|form| fits(form, line, 3))
        };
        // A name that gives way still shows its player.
        let cut = |stats: usize| {
            let least = of(parts(stats, false, StateRoom::None));
            let whole = least.name;
            let name = whole + line - least.table_width(least.stats.len());
            let least = Self {
                name,
                names: quarters(name, whole),
                ..least
            };
            (name >= LEAST_NAME).then_some(least)
        };
        // The end of a name goes before passive Perception.
        let scored = whole(true).or_else(|| cut(1));
        scored.or_else(|| whole(false)).or_else(|| cut(0))
    }

    fn lines(rows: &[Measured], scale: &RunScale, line: f32, lines: usize) -> Self {
        let first = |row: &Measured| row.first.unwrap_or_default();
        // The scores follow the name. On a line of their own the first one has no gap before it.
        let start = |row: &Measured, shown: usize| match (lines, shown) {
            (3, _) => -S_F,
            (_, 1) => first(row).min(LEAST_NAME),
            (_, 2) => first(row).min(scale.name * LONG_NAME),
            _ => first(row),
        };
        let fits = |shown: &usize| {
            let mut rows = rows.iter();
            rows.all(|row| start(row, *shown) + stats_width(&row.stats, *shown) <= line)
        };
        let shown = (0..=4).rev().find(fits).unwrap_or(0);
        let name = |row: &Measured| {
            let beside = if lines == 2 { shown } else { 0 };
            quarters(line - stats_width(&row.stats, beside), first(row))
        };
        Self {
            scale: *scale,
            lines,
            second: false,
            parts: parts(shown, false, StateRoom::Words),
            name: 0.0,
            hp: most(rows.iter().map(|row| row.hp)),
            state: 0.0,
            stats: Vec::new(),
            line,
            rests: None,
            names: rows.iter().map(name).min().unwrap_or(4),
        }
    }

    fn second_height(&self) -> Pixels {
        let line = |size: f32| (Type::Small.line() * size / Type::Small.size()).ceil();
        let first = line(self.scale.name.max(self.scale.stat));
        px(first + line(self.scale.condition)) + theme::FOCUS_WIDTH * 2.
    }

    fn height(&self, players: usize) -> Pixels {
        let line = |ty: Type, size: f32| ty.line() * size / ty.size();
        let name = line(Type::Small, self.scale.name);
        let hp = line(Type::Strong, self.scale.hp) + 5.0;
        let row = match self.lines {
            1 if self.second => self.scale.row.max(f32::from(self.second_height())),
            1 => self.scale.row,
            2 => name + XS_F + hp + S_F + XS_F,
            _ => name + hp + line(Type::Small, self.scale.stat) + XS_F * 2.0 + S_F + XS_F,
        };
        px(row.ceil() * players as f32)
    }

    fn portrait(&self) -> f32 {
        match self.parts.portrait {
            true => f32::from(bar::portrait_size(&self.scale)) + XS_F,
            false => 0.0,
        }
    }

    fn table_width(&self, stats: usize) -> f32 {
        self.row_width(stats, self.state)
    }

    fn row_width(&self, stats: usize, state: f32) -> f32 {
        let stats = stats_width(&self.stats, stats);
        self.portrait() + self.name + S_F + self.hp + state + stats
    }

    fn name_slot(&self, live: &Live) -> f32 {
        let taken = self.row_width(live.stats, live.state);
        self.name + S_F - XS_F - (taken - self.line).max(0.)
    }

    fn live(&self, row: &Measured, small: &Measured) -> Live {
        let table = self.lines == 1;
        let mut shown = self.parts.stats.min(row.stats.len());
        let temp = row.short_temp.map_or(0., |width| XS_F + width);
        let small_hp = !table && row.hp + temp > self.line;
        let health = if small_hp { small } else { row };
        let hp = if table { self.hp } else { health.hp };
        let state = if table {
            let least = match self.parts.state {
                StateRoom::None => temp,
                _ => state_width(row, false),
            };
            self.state.max(least)
        } else {
            self.line - hp
        };
        // A hit on one player never changes the columns or the type of any other player.
        while table && shown > 0 && self.row_width(shown, state) > self.line {
            shown -= 1;
        }
        let words = self.parts.state == StateRoom::Words && state_width(health, true) <= state;
        let plain = Live {
            stats: shown,
            words,
            hp,
            state,
            small_hp,
            state_by_name: !table && state_width(health, false) > state,
            conditions: None,
            place: ConditionPlace::AfterScores,
            mark: false,
        };
        type Form = (String, f32);
        let live = |stats, words, conditions: &Form, place| Live {
            stats,
            words,
            conditions: Some(conditions.clone()),
            place,
            ..plain
        };
        let Some((full, names)) = row.conditions.split_first() else {
            return plain;
        };
        // `part` is how much of the words has to show. The hover has them all.
        let by_scores = |(_, width): &Form, stats: usize, part: f32| {
            let before = match self.lines {
                1 => self.row_width(stats, state),
                2 => row.first.unwrap_or_default() + stats_width(&row.stats, stats),
                _ => stats_width(&row.stats, stats) - S_F,
            };
            before + S_F + width * part <= self.line
        };
        let by_hp = |(_, width): &Form, words: bool| {
            !table && hp + state_width(health, words) + S_F + width <= self.line
        };
        let by_name = |(_, width): &Form| {
            let icon = health.icon_word.filter(|_| plain.state_by_name);
            let name = row.first.unwrap_or_default() + icon.map_or(0., |w| XS_F + w);
            self.lines == 3 && name + S_F + width <= self.line
        };
        if by_hp(full, words) {
            return live(shown, words, full, ConditionPlace::BesideHp);
        }
        if by_scores(full, shown, 1.0) {
            return live(shown, words, full, ConditionPlace::AfterScores);
        }
        if by_name(full) {
            return live(shown, words, full, ConditionPlace::BesideName);
        }
        for form in names {
            if let Some(words) = [words, false].into_iter().find(|words| by_hp(form, *words)) {
                return live(shown, words, form, ConditionPlace::BesideHp);
            }
            if by_name(form) {
                return live(shown, words, form, ConditionPlace::BesideName);
            }
            // Before losing AC, use the space below the name or the scores.
            if self.second && shown >= 2 && !by_scores(form, 2, 1.) {
                if form.1 <= self.name_slot(&plain) {
                    return live(shown, words, form, ConditionPlace::UnderName);
                }
                if form.1 <= self.line - self.row_width(0, state) - S_F {
                    return live(shown, words, form, ConditionPlace::UnderScores);
                }
            }
            let mut fewer = (shown.min(1)..=shown).rev();
            if let Some(stats) = fewer.find(|stats| by_scores(form, *stats, 1.0)) {
                return live(stats, words, form, ConditionPlace::AfterScores);
            }
        }
        // The name of a condition comes before passive Perception, the last score to go.
        let short = names.last().unwrap_or(full);
        let least = [shown.min(1), 0];
        match least
            .into_iter()
            .find(|stats| by_scores(short, *stats, 0.7))
        {
            Some(least) => live(least, words, short, ConditionPlace::AfterScores),
            None => {
                let name = row.first.unwrap_or_default() + XS_F + self.scale.condition;
                let scores = if self.lines == 2 {
                    stats_width(&row.stats, shown)
                } else {
                    0.0
                };
                Live {
                    mark: true,
                    place: if !table
                        && name + scores > self.line
                        && state_width(health, words) + S_F + self.scale.condition <= state
                    {
                        ConditionPlace::BesideHp
                    } else {
                        ConditionPlace::AfterScores
                    },
                    ..plain
                }
            }
        }
    }
}

type Size = (Pixels, Pixels);
type BodyKey = (party::Stamp, Size, Option<f32>, bool);

#[derive(Default)]
pub(super) struct Layouts {
    title: Kept<(party::Stamp, Size), bool>,
    body: Kept<BodyKey, Rc<Revised<Drawing>>>,
}

struct Drawing {
    layout: Layout,
    below: bool,
    live: Vec<Live>,
    hover_width: Option<Pixels>,
}

fn drawing(widths: &party::Widths, (_, size, rests, foot): BodyKey, window: &Window) -> Drawing {
    let (layout, below) = Layout::over_rests(widths, size, (rests, foot), window);
    let rows = party::widths_at(widths, layout.scale);
    let small = party::widths_at(widths, theme::PARTY_SMALL);
    let live = Vec::from_iter(
        rows.iter()
            .zip(small)
            .map(|(row, small)| layout.live(row, small)),
    );
    let hover_width = layout.rests.map(|rests| {
        let shown = live.iter().filter_map(|live| live.conditions.as_ref());
        let shown = shown.map(|(_, width)| *width);
        let used = layout.table_width(layout.stats.len()) + S_F + most(shown);
        px(used.min(layout.line) + rests + S_F * 2.0 + XS_F * 2.0)
    });
    Drawing {
        layout,
        below,
        live,
        hover_width,
    }
}

pub(super) fn view(room: &mut Room) -> View {
    let (glances, widths) = party::measured(room.root, room.window);
    let source = party::source(room.root);
    if glances.is_empty() {
        let open = room.page_link("Open Party", crate::Page::Party);
        let words = "No players in this campaign’s party yet.";
        return View {
            actions: Vec::from_iter(source_status(&source, room.actions - S, room.window)),
            ..View::empty(words, open)
        };
    }
    let app = &room.root.app;
    let on_sheets = app.rest_on_sheets(&Who::Party);
    let buttons = Rest::BOTH.map(|rest| {
        let button = kit::Button::quiet("rest", "").icon(rest.icon());
        f32::from(button.density(Density::Read).width(room.window)) + XS_F
    });
    let rests = on_sheets && !app.encounters.has_run() && !app.rests.waiting();
    let rests = rests.then(|| buttons.iter().sum::<f32>());
    let size = (room.content_width(), room.body_height);
    // One answer for the foot and each player.
    let blocked = room.root.app.rest_blocker(&Who::Party);
    let foot = foot(room, blocked.as_deref());
    let key = (party::stamp(room.root), size, rests, foot.is_some());
    let tab = room.root.pages.screen.tab(&room.key, room.cx);
    let draw = kept(&mut tab.kind.party.body, key, |key| {
        Rc::new(Revised::new(drawing(&widths, *key, room.window)))
    })
    .clone();
    let foot = foot.filter(|_| draw.below);
    let rest = foot.is_none() && !room.arranging;
    let mut actions = Vec::new();
    let mut left = room.actions - S;
    if rest && room.actions >= kit::IconButton::SIZE {
        let button = kit::IconButton::new(room.id("party-rest"), icons::LONG_REST, "Rest party")
            .hint_above();
        let menu = kit::MenuButton::new(room.id("party-rest-menu"), button);
        let menu = rest_menu(menu, room.root, &room.key, room.window, room.cx);
        actions.push(menu.into_any_element());
        left -= kit::IconButton::SIZE + XS;
    }
    actions.splice(0..0, source_status(&source, left, room.window));
    let height = draw.layout.height(1);
    let items = |_: &Room| {
        let glances = glances.iter();
        glances.map(|glance| (glance.id.clone(), height)).collect()
    };
    let rows = room.rows(Some(draw.revision()), items, foot, |room, at, _| {
        let hover_width = draw.hover_width.filter(|_| !glances[at].by_hand);
        let at = (at, hover_width);
        item(
            room,
            &glances[at.0],
            &draw.layout,
            &draw.live[at.0],
            at,
            blocked.as_deref(),
        )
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
    menu: kit::MenuButton,
    root: &mut SplatRoot,
    key: &TabKey,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> kit::MenuButton {
    party::rest_menu(menu, root, (window, cx), |rest| {
        let act = ask(rest, Who::Party, key);
        tile::on(key, cx, move |root, _, window, cx| act(root, window, cx))
    })
}

/// Under the last player. A tile too narrow for the words has the rests in its title line.
fn foot(room: &mut Room, blocked: Option<&str>) -> Option<AnyElement> {
    let on_sheets = room.root.app.rest_on_sheets(&Who::Party);
    let buttons = Rest::BOTH.map(|rest| {
        let act = ask(rest, Who::Party, &room.key);
        let part = match rest {
            Rest::Short => "party-short",
            Rest::Long => "party-long",
        };
        let whole = party_label(room.root, rest);
        let words = match on_sheets {
            true => format!("{}…", rest.title()),
            false => rest.title().to_owned(),
        };
        let hint = format!("{whole} · {}", room.root.app.party_rest_goes());
        kit::Button::quiet(room.id(part), words)
            .no_return()
            .icon(rest.icon())
            .name(whole)
            .hint(hint)
            .density(Density::Read)
            .flush()
            .blocked(blocked.map(str::to_owned))
            .on_click(kit::once(room.on(
                move |root, _: &gpui::ClickEvent, window, cx| act(root, window, cx),
            )))
    });
    let [short, long] = buttons.each_ref().map(|button| button.width(room.window));
    (short + S + long <= room.width).then(|| kit::button::flush_line(buttons).into_any_element())
}

fn age_width(window: &Window, age: &str) -> Pixels {
    let icon = kit::measure::icon_width(window, Type::Small, icons::DOCUMENT);
    icon.max(kit::status::ICON_WIDTH) + XS + kit::measure::width(window, Type::Small, age)
}

/// Keep the source below the title until its shortest form fits beside Rest party.
/// A second line must never put a player out of view.
pub(in super::super) fn source_below(
    root: &mut SplatRoot,
    tab: &TabKey,
    (width, height): Size,
    actions: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> bool {
    let source = party::source(root);
    let least = match source.sheet_age {
        Some(age) => age_width(window, &age),
        None => kit::measure::width(window, Type::Small, source.short),
    };
    if actions >= S + least + XS + kit::IconButton::SIZE {
        return false;
    }
    let size = (width - theme::SCROLL_BAR_WIDTH, height);
    let (glances, widths) = party::measured(root, window);
    let key = (party::stamp(root), size);
    let title = &mut root.pages.screen.tab(tab, cx).kind.party.title;
    *kept(title, key, |_| {
        Layout::new(&widths, size, None, window).height(glances.len()) <= height
    })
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
    let tiles = party_tiles(root);
    let first = tiles.first();
    first.is_some_and(|key| root.app.shows_rest(&asked_in(key), id))
}

pub(crate) fn results(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    // All tiles share the answers. Only the tile that asked can show the question.
    let tiles = party_tiles(root);
    let asked = tiles
        .iter()
        .find(|key| root.app.rests.asked(&asked_in(key)).is_some());
    let Some(key) = asked.or(tiles.first()) else {
        return Vec::new();
    };
    party::rest_lines(root, &asked_in(key), &tile::scope_of(&key.tile), cx)
}

/// The sheet in Lookup, beside the tiles. A member that Lookup cannot read opens in Party.
fn read(
    root: &mut SplatRoot,
    key: &TabKey,
    (member, note): (&str, Option<Uuid>),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let index = root.app.lookup.index();
    let readable = |note: &Uuid| index.is_none_or(|index| index.position(*note).is_some());
    match note.filter(readable) {
        Some(note) => super::super::lookup_for_link(root, key, window, cx, |root| {
            root.app.lookup.open_id(note);
        }),
        None => drop(party::open_member(root, member.to_owned(), cx)),
    }
}

/// The sheet and its pin, then the rests. A rest that no sheet can take is left out, and what
/// stops every rest is said once.
fn menu(
    root: &mut SplatRoot,
    key: &TabKey,
    glance: &Glance,
    (blocked, party_blocked): (Option<&str>, Option<&str>),
) -> Vec<Control> {
    let member = glance.id.clone();
    let open: RowAct = Rc::new(move |root, _, cx| {
        party::open_member(root, member.clone(), cx);
    });
    let mut menu = vec![Control::new("Open in Party", "", open)];
    let pin = glance.note.and_then(|note| placement::pins(root, note));
    menu.extend(pin.map(|(file, blocked)| {
        let pin: RowAct = Rc::new(move |root, window, cx| {
            placement::pin_file(root, &file, window, cx);
        });
        Control {
            blocked: blocked.map(str::to_owned),
            ..Control::new(placement::PIN, "", pin)
        }
    }));
    let from = menu.len();
    let one = Who::One(glance.id.clone());
    if blocked.is_none() {
        menu.extend(Rest::BOTH.map(|rest| {
            let words = format!("{} for {}…", rest.title(), glance.name);
            Control::new(words, "", ask(rest, one.clone(), key))
        }));
    }
    let party = menu.len();
    match party_blocked {
        Some(why) => menu.push(Control {
            blocked: Some(why.to_owned()),
            ..Control::new("Rest party", "", ask(Rest::Short, Who::Party, key))
        }),
        None => menu.extend(Rest::BOTH.map(|rest| Control {
            hint: Some(root.app.party_rest_goes().to_owned()),
            ..Control::new(party_label(root, rest), "", ask(rest, Who::Party, key))
        })),
    }
    for at in [from, party] {
        menu[at].ruled = true;
    }
    menu
}

fn item(
    room: &mut Room,
    glance: &Glance,
    layout: &Layout,
    live: &Live,
    (at, hover_width): (usize, Option<Pixels>),
    party_blocked: Option<&str>,
) -> RowContent {
    let (root, key) = (&mut *room.root, &room.key);
    let step = Step {
        shown: live.stats,
        portrait: layout.parts.portrait,
        // In a tight row with a condition, an ellipsis alone can fill the name slot.
        names: if layout.lines == 1 && live.mark && layout.name_slot(live) < LEAST_NAME {
            Names::Initial
        } else {
            Names::First
        },
        state_word: live.words,
    };
    let mut scale = layout.scale;
    if live.small_hp {
        scale.hp = theme::PARTY_SMALL.hp;
        scale.hp_max = theme::PARTY_SMALL.hp_max;
        scale.condition = theme::PARTY_SMALL.condition;
    }
    let mut parts = bar::parts(glance, step, &scale, &root.app.party, room.window);
    if layout.parts.state == StateRoom::None {
        parts.state = None;
    }
    let (name, hover) = (parts.label.clone(), parts.hover.clone());
    let mark = live.mark.then(|| {
        let mark = div()
            .icon_font(Type::Small)
            .text_size(px(layout.scale.condition))
            .text_color(theme::colors().participant.condition)
            .child(icons::INFO);
        let all = format!("conditions {}", glance.condition_words());
        kit::target(div().flex_none().child(mark), all)
    });
    let (by_hp, by_name) = match live.place == ConditionPlace::BesideHp {
        true => (mark, None),
        false => (None, mark),
    };
    if by_name.is_some() || live.state_by_name {
        let gap = if layout.lines == 1 { px(0.) } else { XS };
        let shown = kit::h_flex().min_w_0().gap(gap).children(parts.name.take());
        let status = live.state_by_name.then(|| parts.state.take()).flatten();
        parts.name = Some(shown.children(by_name).children(status).into_any_element());
    }
    let by_hp = by_hp.map(|mark| div().ml(S).child(mark).into_any_element());
    let conditions = live.conditions.clone().map(|(words, _)| {
        let color = theme::colors().participant.condition;
        let drawn = kit::text::one_line(Type::Small, color, words);
        let drawn = drawn.ty_at(Type::Small, layout.scale.condition);
        let all = format!("conditions {}", glance.condition_words());
        let drawn = kit::target(drawn, all);
        match live.place {
            ConditionPlace::UnderName => drawn.into_any_element(),
            ConditionPlace::UnderScores => drawn.ml(S).into_any_element(),
            _ => div()
                .ml(S)
                .flex_1()
                .min_w_0()
                .child(drawn)
                .into_any_element(),
        }
    });
    let conditions = conditions.or(by_hp);
    let target = format!("{} row {at}", key.tile.tile);
    let content = match layout.lines {
        1 => table_row(parts, layout, live, &target, conditions),
        lines => wrapped(
            parts,
            live.hp,
            lines == 3,
            &target,
            conditions,
            live.place,
        ),
    };
    let one = Who::One(glance.id.clone());
    let blocked = root.app.rest_blocker(&one);
    let asides = hover_width.map(|_| {
        Rest::BOTH.map(|rest| {
            let titled = format!("{} for {}", rest.title(), glance.name);
            Control {
                icon: Some(rest.icon()),
                hint: Some(titled.clone()),
                blocked: blocked.clone(),
                ..Control::new("", titled, ask(rest, one.clone(), key))
            }
        })
    });
    let (member, from) = ((glance.id.clone(), glance.note), key.clone());
    let open: RowAct = Rc::new(move |root, window, cx| {
        read(root, &from, (&member.0, member.1), window, cx);
    });
    RowContent {
        hover: Some(hover),
        asides: asides.map(Vec::from).unwrap_or_default(),
        menu: menu(root, key, glance, (blocked.as_deref(), party_blocked)),
        hover_width,
        ..RowContent::new(name, content, open)
    }
}

fn state(parts: &mut bar::Parts) -> impl Iterator<Item = gpui::Div> + use<> {
    let temp = parts.temp.take().map(|temp| div().ml(XS).child(temp));
    let state = parts.state.take();
    let state = state.map(|state| div().ml(S).flex_none().child(state));
    temp.into_iter().chain(state)
}

fn cell(width: f32) -> gpui::Div {
    div().flex_none().w(px(width)).overflow_hidden()
}

fn table_row(
    mut parts: bar::Parts,
    layout: &Layout,
    live: &Live,
    target: &str,
    mut conditions: Option<AnyElement>,
) -> AnyElement {
    let state = kit::h_flex().children(state(&mut parts));
    let portrait = parts
        .portrait
        .map(|part| cell(layout.portrait()).child(part));
    let stats = parts.stats.into_iter().zip(&layout.stats).enumerate();
    let stats = stats.map(|(at, (stat, width))| {
        let stat = cell(*width).child(stat);
        div()
            .ml(S)
            .child(kit::target(stat, format!("{target} stat {at}")))
    });
    let mut name = cell(layout.name_slot(live)).children(parts.name);
    if live.place == ConditionPlace::UnderName {
        name = name.flex().flex_col().children(conditions.take());
    }
    let stats = kit::h_flex().children(stats);
    let stats = if live.place == ConditionPlace::UnderScores {
        kit::v_flex().child(stats).children(conditions.take())
    } else {
        stats
    };
    kit::h_flex()
        .w_full()
        .overflow_hidden()
        .children(portrait)
        .child(name)
        .child(cell(live.hp).ml(XS).child(parts.hp))
        .child(cell(live.state).child(state))
        .child(stats)
        .children(conditions)
        .into_any_element()
}

fn wrapped(
    mut parts: bar::Parts,
    hp_width: f32,
    third: bool,
    target: &str,
    conditions: Option<AnyElement>,
    place: ConditionPlace,
) -> AnyElement {
    let state = state(&mut parts);
    let hp = kit::h_flex().w_full().child(cell(hp_width).child(parts.hp));
    let (by_hp, by_name, by_scores) = match place {
        ConditionPlace::BesideHp => (conditions, None, None),
        ConditionPlace::BesideName => (None, conditions, None),
        _ => (None, None, conditions),
    };
    let hp = kit::target(hp.children(state).children(by_hp), format!("{target} HP"));
    let has_scores = !parts.stats.is_empty() || by_scores.is_some();
    // Beside the scores a long name ends in `…`. Conditions there have room, or they stand elsewhere.
    let cut = !third && by_scores.is_none();
    let scores = kit::h_flex()
        .min_w_0()
        .gap(S)
        .children(parts.stats)
        .children(by_scores.map(|words| div().flex_1().min_w_0().ml(-S).child(words)));
    let name = kit::h_flex().w_full().min_w_0().children(parts.name).children(by_name);
    let column = kit::v_flex().w_full().gap(XS);
    let column = match third {
        true => column
            .child(name)
            .child(hp)
            .children(has_scores.then_some(scores)),
        false => {
            let scores = if cut {
                scores.flex_none()
            } else {
                scores.flex_1()
            };
            column.child(name.gap(S).child(scores)).child(hp)
        }
    };
    column.into_any_element()
}

fn source_status(source: &Source, room: Pixels, window: &Window) -> Option<AnyElement> {
    let color = theme::colors().muted;
    let fits = |words: &str| kit::measure::width(window, Type::Small, words) <= room;
    let age = source.sheet_age.as_ref();
    let sheets = age.map(|age| format!("Sheets · {age}"));
    let words = [Some(source.word.clone()), sheets].into_iter().flatten();
    let words = words.into_iter().find(|words| fits(words));
    let age = age.filter(|age| age_width(window, age) <= room);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fixtures::Seed, gui::harness::Shell};

    /// At each step of width, and at the heights of a small, a usual and a large tile.
    #[test]
    fn a_wider_tile_never_gets_smaller_words() {
        let mut shell = Shell::new("party-widths", Seed::Campaign);
        shell.update(|root, window, _| {
            let (glances, widths) = party::measured(root, window);
            assert_eq!(glances.len(), 5);
            for (players, height) in [3, 5, 8]
                .into_iter()
                .flat_map(|players| (100..=700).step_by(40).map(move |height| (players, height)))
            {
                let widths = widths.each_ref().map(|rows| {
                    let rows = rows.iter().cycle().take(players);
                    rows.cloned().collect::<Vec<_>>()
                });
                // With and without the line of the party's rests.
                for rests in [(None, false), (None, true), (Some(72.0), true)] {
                    let mut last = (0.0, 0.0);
                    let mut rested = None;
                    for width in 120..=1200 {
                        let size = (px(width as f32), px(height as f32));
                        let (layout, _) = Layout::over_rests(&widths, size, rests, window);
                        let words = (layout.scale.name, layout.scale.hp);
                        assert!(
                            words >= last,
                            "{width} x {height}: {words:?} after {last:?}"
                        );
                        last = words;
                        if layout.scale == theme::RUN_LARGE && layout.rests.is_some() {
                            rested.get_or_insert(layout.parts.portrait);
                        }
                    }
                    let foot = if rests.1 {
                        Density::Read.control() + S
                    } else {
                        px(0.0)
                    };
                    let rows = px(theme::RUN_LARGE.row * players as f32);
                    let largest = px(height as f32) - foot >= rows;
                    assert_eq!(
                        last.0 == theme::RUN_LARGE.name,
                        largest,
                        "{players} {height}"
                    );
                    let with_rests = (largest && rests.0.is_some()).then_some(true);
                    assert_eq!(rested, with_rests, "the portraits come before the rests");
                }
            }
        });
    }
}
