//! Rolls in a stat block or a sheet. An action is a tile: in a run a press arms it, elsewhere it
//! rolls. A roll changes nothing.
use crate::design::{self, signed};
use crate::library::reader::SpellDisplay;
use crate::library::spells::SpellTile;
pub use crate::rolls as plain;
use crate::state_context::{Slot, StateContext};
use splat::content::dice_text::{self, D20, DamagePart, RollLink};
use splat::dice::{Dice, Random, Roll};
use splat::memo::Memo;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Advantage,
    Disadvantage,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Number,
    Action,
}

/// Whose roll it is, as the answer names it.
#[derive(Clone, Debug)]
pub struct RollSource {
    name: Arc<str>,
}

impl RollSource {
    pub fn text(name: &str) -> Self {
        Self { name: name.into() }
    }
}

#[derive(Clone, Debug)]
pub struct Ask {
    pub intent: Intent,
    pub link: RollLink,
    pub occurrence: Option<SpellOccurrence>,
    pub mode: Mode,
    pub roller: Option<usize>,
    pub entry: RollSource,
    pub inspired: bool,
}

const ASK: Slot<Ask> = Slot::new("roll_ask");
const RUN_ROW: Slot<RunRow> = Slot::new("roll_run_row");
const ARMED_ACTION: Slot<ArmedAction> = Slot::new("roll_armed_action");
const CAST: Slot<(usize, String)> = Slot::new("roll_cast");
const PREVIEW: Slot<Random> = Slot::new("roll_preview_random");
const CAMPAIGN: Slot<Uuid> = Slot::new("roll_preview_campaign");
const PLACE: Slot<u64> = Slot::new("roll_place");
const HIDDEN: Slot<()> = Slot::new("roll_answer_hidden");

/// The press of this frame. A press left by the previous campaign does not roll here.
pub fn take_ask(ctx: &StateContext, campaign: Option<Uuid>) -> Option<Ask> {
    let ask = ctx.take(ASK);
    let same = ctx.get(CAMPAIGN) == campaign;
    ctx.put(CAMPAIGN, campaign);
    ask.filter(|_| same)
}

/// The pane that has the pointer or the keyboard. The answer of its next roll stands at its foot.
pub fn set_place(ctx: &StateContext, pane: Option<u64>) {
    ctx.put(PLACE, pane);
}

pub fn hide_answer(ctx: &StateContext) {
    ctx.set(HIDDEN, ());
}

pub fn take_hidden(ctx: &StateContext) -> bool {
    ctx.take(HIDDEN).is_some()
}

pub fn ask_cast(ctx: &StateContext, spell: &str) {
    ctx.put(CAST, roller(ctx).map(|row| (row, spell.to_owned())));
}

pub fn take_cast(ctx: &StateContext) -> Option<(usize, String)> {
    ctx.take(CAST)
}

#[derive(Clone, Debug, Default)]
pub struct RunRow {
    pub row: usize,
    pub changes: (i64, i64),
    pub inspired: bool,
    pub armed: Option<ArmedView>,
}

pub fn set_run_row(ctx: &StateContext, row: Option<RunRow>) {
    ctx.put(RUN_ROW, row);
}

pub fn roller(ctx: &StateContext) -> Option<usize> {
    Some(ctx.get(RUN_ROW)?.row)
}

/// What the fight adds to an attack and to damage. None outside a fight.
pub fn changes(ctx: &StateContext) -> Option<(i64, i64)> {
    Some(ctx.get(RUN_ROW)?.changes)
}

pub fn inspired(ctx: &StateContext) -> bool {
    ctx.get(RUN_ROW).is_some_and(|row| row.inspired)
}

pub fn send_armed_action(ctx: &StateContext, action: ArmedAction) {
    ctx.set(ARMED_ACTION, action);
}

pub fn take_armed_action(ctx: &StateContext) -> Option<ArmedAction> {
    ctx.take(ARMED_ACTION)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static ASKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Ask {
    pub fn action(
        ctx: Option<&StateContext>,
        entry: &RollSource,
        link: RollLink,
        occurrence: Option<SpellOccurrence>,
    ) -> Self {
        Self {
            roller: ctx.and_then(roller),
            entry: entry.clone(),
            link,
            occurrence,
            mode: Mode::Normal,
            inspired: false,
            intent: Intent::Action,
        }
    }

    pub fn hold(&mut self, shift: bool, command: bool) {
        self.mode = match self.link {
            RollLink::D20 { .. } if shift => Mode::Advantage,
            RollLink::D20 { .. } if command => Mode::Disadvantage,
            _ => Mode::Normal,
        };
    }

    pub fn send(self, ctx: &StateContext) {
        #[cfg(any(test, feature = "test-support"))]
        ASKS.with(|asks| asks.set(asks.get() + 1));
        ctx.set(ASK, self);
    }
}

pub fn mode_choices(verb: &str, inspired: bool) -> Vec<(String, Mode, bool)> {
    let mut choices = vec![
        (verb.to_owned(), Mode::Normal, false),
        (format!("{verb} with advantage"), Mode::Advantage, false),
        (
            format!("{verb} with disadvantage"),
            Mode::Disadvantage,
            false,
        ),
    ];
    if inspired {
        let words = format!("{verb} with inspiration (advantage)");
        choices.push((words, Mode::Advantage, true));
    }
    choices
}

pub fn link_label(link: &RollLink) -> &str {
    match link {
        RollLink::D20 { label, .. }
        | RollLink::Damage { label, .. }
        | RollLink::SaveDc { label, .. }
        | RollLink::Dice { label, .. } => label,
    }
}

/// The name of a control that rolls the number in `words`. A check and a save can have one number.
pub fn number_name(link: &RollLink, words: &str) -> String {
    let save = match link {
        RollLink::D20 {
            what: D20::Save, ..
        } => "save ",
        _ => "",
    };
    format!("{} {save}{words}", link_label(link))
}

pub fn hint(link: &RollLink) -> String {
    with_mode_hint(link, inline_hint(link))
}

pub fn with_mode_hint(link: &RollLink, mut words: String) -> String {
    if matches!(link, RollLink::D20 { .. }) {
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str("Right-click for advantage.");
    }
    words
}

pub fn inline_hint(link: &RollLink) -> String {
    match link {
        RollLink::D20 {
            what,
            bonus,
            label,
            damage,
        } => {
            let what = match what {
                D20::Attack if damage.is_empty() => format!("{label} attack"),
                D20::Attack => format!("{label} attack and damage"),
                _ => d20_words(*what, label),
            };
            let bonus = signed_spaced(*bonus);
            format!("Roll 1d20 {bonus}: {what}.")
        }
        RollLink::Damage { label, parts } => {
            format!("Roll {}: {label} damage.", parts_text(parts))
        }
        RollLink::Dice { dice, .. } => format!("Roll {dice}."),
        RollLink::SaveDc {
            label,
            ability,
            dc,
            damage,
            ..
        } => {
            let its = if damage.is_empty() {
                ""
            } else {
                "its damage and "
            };
            format!("{label}: roll {its}each creature’s DC {dc} {ability} save.")
        }
    }
}

fn signed_spaced(value: i64) -> String {
    let sign = if value < 0 { '\u{2212}' } else { '+' };
    format!("{sign} {}", value.abs())
}

fn d20_words(what: D20, label: &str) -> String {
    match what {
        D20::Attack => "to hit".to_owned(),
        D20::Check => format!("{label} check"),
        D20::Save => format!("{label} save"),
        D20::Skill => label.to_owned(),
        D20::DeathSave => "death save".to_owned(),
    }
}

fn part_text(part: &DamagePart) -> String {
    match &part.kind {
        Some(kind) => format!("{} {}", part.dice, kind.to_lowercase()),
        None => part.dice.clone(),
    }
}

pub fn parts_text(parts: &[DamagePart]) -> String {
    let text = |(at, part): (usize, &DamagePart)| {
        let join = match &part.when {
            Some(when) if at > 0 && when.instead => "or ",
            Some(_) if at > 0 => "plus ",
            _ => "",
        };
        format!("{join}{}", part_text(part))
    };
    let parts: Vec<String> = parts.iter().enumerate().map(text).collect();
    parts.join(", ")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub label: String,
    pub faces: Vec<(i64, bool)>,
    pub dice: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Die {
    pub damage: bool,
    pub piece: usize,
    pub face: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rolled {
    pub who: String,
    pub link: RollLink,
    pub mode: Mode,
    pub pieces: Vec<Piece>,
    pub flat: i64,
    pub total: i64,
    pub by_kind: Vec<(i64, Option<String>)>,
    pub changed_from: Option<i64>,
    /// The d20 that counted, on an attack or a death save, where a 20 or a 1 matters.
    pub natural: Option<i64>,
    pub expression: String,
}

/// One roll whose d20 shows a 20 or a 1 where that matters. Another roll with the same die is not
/// equal to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Natural {
    order: design::ResultOrder,
    pub face: i64,
}

impl Natural {
    pub fn of(rolled: Option<&Rolled>) -> Option<Self> {
        let face = rolled?.natural_face()?;
        let order = design::ResultOrder::issue();
        Some(Self { order, face })
    }
}

impl Rolled {
    fn what(&self) -> String {
        match &self.link {
            RollLink::D20 { what, label, .. } => d20_words(*what, label),
            RollLink::Damage { .. } => "damage".to_owned(),
            RollLink::Dice { dice, .. } => dice.clone(),
            RollLink::SaveDc { .. } => String::new(),
        }
    }

    pub fn headline(&self) -> String {
        let of = |(amount, kind): &(i64, Option<String>)| match kind {
            Some(kind) => format!("{amount} {}", kind.to_lowercase()),
            None => amount.to_string(),
        };
        let all = format!("{} {}", self.total, self.what());
        match self.by_kind.as_slice() {
            [] | [(_, None)] => all,
            [one] => format!("{} damage", of(one)),
            each => {
                let each: Vec<String> = each.iter().map(of).collect();
                format!("{all}: {}", each.join(", "))
            }
        }
    }

    /// The face of its die, when it is a natural 20 or a natural 1.
    pub fn natural_face(&self) -> Option<i64> {
        self.natural.filter(|face| matches!(face, 1 | 20))
    }

    /// The words beside that die. A death save has no bonus, so its number stands once, on the die.
    pub fn words_beside_die(&self) -> String {
        match (&self.link, self.natural_face()) {
            (
                RollLink::D20 {
                    what: D20::DeathSave,
                    ..
                },
                Some(face),
            ) if face == self.total => "Death save".to_owned(),
            _ => self.headline(),
        }
    }

    pub fn natural_words(&self) -> Option<&'static str> {
        match self.natural {
            Some(20) => Some("Natural 20"),
            Some(1) => Some("Natural 1"),
            _ => None,
        }
    }

    /// A die that did not count is in brackets.
    pub fn parts_words(&self) -> String {
        let face = |(face, dropped): &(i64, bool)| match dropped {
            true => format!("({face})"),
            false => face.to_string(),
        };
        let pieces = self.pieces.iter().map(|piece| {
            let faces: Vec<String> = piece.faces.iter().map(face).collect();
            format!("{} {}", piece.label, faces.join(", "))
        });
        let mut words = pieces.collect::<Vec<_>>().join(" · ");
        if self.flat != 0 {
            words += &format!(" {}", signed_spaced(self.flat));
        }
        words
    }

    /// The total under a line that already says what the roll is, then its dice.
    fn answer(&self) -> (String, String) {
        let total = match &self.link {
            RollLink::Damage { .. }
            | RollLink::D20 {
                what: D20::Attack, ..
            } => self.headline(),
            _ => self.total.to_string(),
        };
        (total, self.parts_words())
    }

    pub fn changed_words(&self) -> Option<String> {
        let printed = signed(self.changed_from?);
        Some(format!("{} (changed from {printed})", signed(self.flat)))
    }

    fn dice_words(&self) -> String {
        let faces = self.pieces.iter().flat_map(|piece| &piece.faces);
        let faces: Vec<i64> = faces.map(|(face, _)| *face).collect();
        let mode = match self.mode {
            Mode::Normal => "",
            Mode::Advantage => " with advantage",
            Mode::Disadvantage => " with disadvantage",
            Mode::Critical => " as a critical hit",
        };
        format!("{}{mode}: {faces:?}", self.expression)
    }

    /// An attack on a creature, with its armor class if Splat knows it.
    pub fn line_on(&self, target: &str, armor: Option<i64>) -> String {
        let (who, total, dice) = (&self.who, self.total, self.dice_words());
        let what = match armor {
            Some(armor) => format!("{total} vs AC {armor}"),
            None => format!("{total} to hit"),
        };
        let natural = self.natural_words().map(|words| format!("{words}, "));
        let (action, natural) = (link_label(&self.link), natural.unwrap_or_default());
        format!("{who}, {action} \u{2192} {target}: {natural}{what} ({dice}).")
    }

    pub fn line(&self) -> String {
        let (who, total, rolled) = (&self.who, self.total, self.dice_words());
        let (feature, what) = match &self.link {
            RollLink::Dice { label, dice } if label.is_empty() && who == "DM" => {
                let faces = rolled.split_once(": ").map_or("", |(_, faces)| faces);
                return format!("DM roll {dice}: {faces} = {total}.");
            }
            RollLink::Dice { label, .. } => (label.as_str(), String::new()),
            RollLink::Damage { label, .. }
            | RollLink::D20 {
                what: D20::Attack,
                label,
                ..
            } => (label.as_str(), format!("{} ", self.what())),
            _ => ("", format!("{} ", self.what())),
        };
        let comma = if feature.is_empty() { "" } else { ", " };
        let natural = self.natural_words().map(|words| format!(" {words}."));
        let natural = natural.unwrap_or_default();
        format!("{who}{comma}{feature}: {what}{rolled} = {total}.{natural}")
    }

    fn add(
        &mut self,
        label: String,
        dice: &str,
        critical: bool,
        random: &mut Random,
    ) -> Result<i64, String> {
        let rolled = Dice::parse(dice)?.roll(random, critical)?;
        self.total += rolled.total;
        self.pieces.push(Piece {
            label,
            faces: faces(&rolled),
            dice: dice.to_owned(),
        });
        Ok(rolled.total)
    }

    fn add_bonus(&mut self, bonus: &str, random: &mut Random) -> Result<(), String> {
        let added = self.add(format!("{bonus} bonus"), bonus, false, random)?;
        if self.pieces.pop_if(|piece| piece.faces.is_empty()).is_some() {
            self.flat += added;
        }
        let minus = bonus.strip_prefix('-').map(|bonus| ('\u{2212}', bonus));
        let (sign, bonus) = minus.unwrap_or(('+', bonus));
        self.expression += &format!(" {sign} {bonus}");
        Ok(())
    }

    fn counted(&self) -> Option<i64> {
        let mut faces = self.pieces.first()?.faces.iter();
        Some(faces.find(|(_, dropped)| !dropped)?.0)
    }
}

fn faces(rolled: &Roll) -> Vec<(i64, bool)> {
    let faces = rolled.dice.iter().enumerate();
    let faces = faces.map(|(at, face)| (*face, rolled.dropped.contains(&at)));
    faces.collect()
}

pub fn roll(
    who: &str,
    link: &RollLink,
    mode: Mode,
    change: i64,
    random: &mut Random,
) -> Result<Rolled, String> {
    let mut rolled = Rolled {
        who: who.to_owned(),
        link: link.clone(),
        mode,
        pieces: Vec::new(),
        flat: change,
        total: change,
        by_kind: Vec::new(),
        changed_from: None,
        natural: None,
        expression: String::new(),
    };
    match link {
        RollLink::D20 { what, bonus, .. } => {
            let dice = match mode {
                Mode::Advantage => "2d20kh1",
                Mode::Disadvantage => "2d20kl1",
                Mode::Normal | Mode::Critical => "1d20",
            };
            rolled.add("d20".into(), dice, false, random)?;
            rolled.flat += bonus;
            rolled.total += bonus;
            rolled.changed_from = (change != 0).then_some(*bonus);
            if matches!(what, D20::Attack | D20::DeathSave) {
                rolled.natural = rolled.counted();
            }
            rolled.expression = format!("{dice} {}", signed_spaced(rolled.flat));
        }
        RollLink::Damage { parts, .. } => {
            for part in parts {
                let critical = mode == Mode::Critical;
                let amount = rolled.add(part_text(part), &part.dice, critical, random)?;
                rolled.by_kind.push((amount, part.kind.clone()));
            }
            rolled.expression = parts_text(parts);
            if change != 0 {
                rolled.expression += &format!(" {}", signed_spaced(change));
            }
            if let Some(first) = rolled.by_kind.first_mut() {
                first.0 += change;
            }
            if matches!(rolled.by_kind.as_slice(), [(_, None)]) {
                rolled.by_kind.clear();
            }
        }
        RollLink::Dice { dice, .. } => {
            rolled.add(dice.clone(), dice, false, random)?;
            rolled.expression.clone_from(dice);
        }
        RollLink::SaveDc { .. } => return Err("A save DC is not rolled.".into()),
    }
    Ok(rolled)
}

/// A spell's printed position, which a reload does not shift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpellOccurrence {
    pub paragraph: usize,
    pub line: usize,
    pub item: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub label: String,
    pub link: RollLink,
    pub text: String,
    pub facts: Option<String>,
    pub spell_occurrence: Option<SpellOccurrence>,
    pub concentration: bool,
}

impl Chip {
    pub fn can_preview(&self) -> bool {
        !matches!(&self.link, RollLink::SaveDc { damage, .. } if damage.is_empty())
    }

    pub fn new(link: RollLink, text: String) -> Option<Self> {
        let numbers = match &link {
            RollLink::D20 {
                what: D20::Attack,
                bonus,
                ..
            } => signed(*bonus),
            RollLink::SaveDc { dc, .. } => format!("DC {dc}"),
            RollLink::Damage { parts, .. } => parts_text(parts),
            _ => return None,
        };
        Some(Self {
            label: format!("{} {numbers}", link_label(&link)),
            link,
            text,
            facts: None,
            spell_occurrence: None,
            concentration: false,
        })
    }
}

pub(crate) fn chips(text: &str) -> Vec<Chip> {
    let actions = actions_of(text);
    actions.iter().map(|(_, chip)| chip.clone()).collect()
}

pub fn actions_of(text: &str) -> Arc<Vec<(usize, Chip)>> {
    static ACTIONS: Memo<Arc<Vec<(usize, Chip)>>> = Memo::new(128);
    ACTIONS.get_or(&[text.as_bytes()], || Arc::new(parse_actions(text)))
}

/// An action can be an item of a list: `1. **Fear Ray.** *Wisdom Saving Throw:*`. The number of
/// the item, then its words.
pub fn numbered(paragraph: &str) -> (&str, &str) {
    let digits = paragraph.trim_start_matches(|c: char| c.is_ascii_digit());
    let number = paragraph.len() - digits.len();
    match digits.strip_prefix(". ") {
        Some(words) if number > 0 => (&paragraph[..number + ". ".len()], words),
        _ => ("", paragraph),
    }
}

/// The marks of bold and italic words.
pub const STYLE: [char; 2] = ['*', '_'];

/// A paragraph of an action as it is shown, without its style marks. Its name and its numbers
/// roll what is read here.
pub struct Reading {
    pub plain: String,
    /// Where each byte of `plain` is in the paragraph.
    pub places: Vec<usize>,
    /// The bytes of the title in `plain`.
    pub title: usize,
    pub rolls: Vec<dice_text::Span>,
}

impl Reading {
    /// None: the paragraph has no title.
    pub fn of(paragraph: &str) -> Option<Self> {
        let (mut plain, mut places) = (String::new(), Vec::new());
        for (at, letter) in paragraph.char_indices() {
            if !STYLE.contains(&letter) {
                plain.push(letter);
                places.extend(at..at + letter.len_utf8());
            }
        }
        let title = design::reader::run_in_title(&plain)?;
        let name = title.split(" (").next().unwrap_or(title);
        let (title, rolls) = (title.len(), dice_text::find(&plain, name));
        Some(Self {
            plain,
            places,
            title,
            rolls,
        })
    }
}

/// Quotes, tables and headings are not rules, and the lists of spells are tiles of their own.
fn parse_actions(text: &str) -> Vec<(usize, Chip)> {
    let text = &*splat::content::written::shown(text);
    let mut chips: Vec<(usize, Chip)> = Vec::new();
    for (at, (.., paragraph)) in dice_text::paragraphs(text).enumerate() {
        if paragraph.starts_with(['>', '|', '#', '<']) {
            continue;
        }
        let Some(read) = Reading::of(numbered(paragraph).1) else {
            continue;
        };
        if read.plain.starts_with("Spellcasting")
            || crate::library::spells::spellcasting(&read.plain)
        {
            continue;
        }
        let rank = |link: &RollLink| match link {
            RollLink::D20 {
                what: D20::Attack, ..
            } => Some(0),
            RollLink::SaveDc { .. } => Some(1),
            RollLink::Damage { .. } => Some(2),
            _ => None,
        };
        let links = read.rolls.into_iter().map(|roll| roll.link);
        let link = links.filter(|link| rank(link).is_some()).min_by_key(rank);
        let chip = link.and_then(|link| Chip::new(link, read.plain));
        chips.extend(
            chip.filter(|chip| chips.iter().all(|(_, known)| known.label != chip.label))
                .map(|chip| (at, chip)),
        );
    }
    chips
}

pub fn place_of(all: &[(usize, Chip)], chip: &Chip) -> Option<usize> {
    let mut all = all.iter();
    all.position(|(_, known)| known.label == chip.label && known.link == chip.link)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub link: RollLink,
    pub first: Option<Rolled>,
    pub damage: Option<Rolled>,
}

impl Outcome {
    fn rolls(&self) -> impl Iterator<Item = &Rolled> {
        self.first.iter().chain(&self.damage)
    }

    /// Its Log lines. An attack names the creature that it is on, and its armor class.
    pub fn lines(&self, on: Option<&(String, Option<i64>)>) -> Vec<String> {
        let line = |rolled: &Rolled| match (&rolled.link, on) {
            (RollLink::D20 { .. }, Some((target, armor))) => rolled.line_on(target, *armor),
            _ => rolled.line(),
        };
        self.rolls().map(line).collect()
    }

    /// Equal faces of one piece are one choice, lowest first.
    pub fn dice(&self) -> Vec<(String, Die)> {
        let mut all = Vec::new();
        for rolled in self.rolls() {
            let damage = matches!(rolled.link, RollLink::Damage { .. });
            for (piece, part) in rolled.pieces.iter().enumerate() {
                let faces = part.faces.iter().enumerate();
                let mut faces: Vec<_> = faces.map(|(at, (face, _))| (face.abs(), at)).collect();
                faces.sort();
                faces.dedup_by_key(|(face, _)| *face);
                let the = if part.label == "d20" { "the " } else { "" };
                for (value, face) in faces {
                    let die = Die {
                        damage,
                        piece,
                        face,
                    };
                    all.push((format!("{value} on {the}{}", part.label), die));
                }
            }
        }
        all
    }
}

/// An attack rolls its damage too, as a critical hit on a natural 20; a save DC rolls it once.
pub fn make(
    who: &str,
    link: &RollLink,
    mode: Mode,
    changes: (i64, i64),
    extra: Option<&str>,
    random: &mut Random,
) -> Result<Outcome, String> {
    let (mut first, mut damage_mode) = (None, Mode::Normal);
    let parts = match link {
        RollLink::D20 { what, damage, .. } => {
            let change = if *what == D20::Attack { changes.0 } else { 0 };
            let mut d20 = roll(who, link, mode, change, random)?;
            if let Some(extra) = extra {
                d20.add_bonus(extra, random)?;
            }
            if d20.natural == Some(20) || mode == Mode::Critical {
                damage_mode = Mode::Critical;
            }
            first = Some(d20);
            damage.as_slice()
        }
        RollLink::Damage { parts, .. } => {
            damage_mode = mode;
            parts
        }
        RollLink::SaveDc { damage, .. } => damage,
        RollLink::Dice { .. } => {
            first = Some(roll(who, link, mode, 0, random)?);
            &[]
        }
    };
    // A run settles the other conditions before it calls this.
    let parts = dice_text::resolve(parts, |when| condition_by_mode(when, mode) == Some(true));
    let damage = damage_roll(
        who,
        link_label(link),
        &parts,
        damage_mode,
        changes.1,
        random,
    )?;
    Ok(Outcome {
        link: link.clone(),
        first,
        damage,
    })
}

/// Whether a damage condition holds, when the roll's mode settles it: `if the attack roll had
/// Advantage`.
pub fn condition_by_mode(when: &dice_text::When, mode: Mode) -> Option<bool> {
    let words = when.text.to_lowercase();
    let has = |word| words.contains(word);
    let settles = has("attack roll") && has("advantage") && !has("disadvantage");
    settles.then_some(mode == Mode::Advantage)
}

fn damage_roll(
    who: &str,
    label: &str,
    parts: &[DamagePart],
    mode: Mode,
    change: i64,
    random: &mut Random,
) -> Result<Option<Rolled>, String> {
    if parts.is_empty() {
        return Ok(None);
    }
    let (label, parts) = (label.to_owned(), parts.to_vec());
    let link = RollLink::Damage { label, parts };
    roll(who, &link, mode, change, random).map(Some)
}

/// When an attack's d20 begins or ends a critical hit, its damage rolls again too.
pub fn reroll(
    who: &str,
    outcome: &Outcome,
    die: Die,
    changes: (i64, i64),
    random: &mut Random,
) -> Result<(Outcome, i64, i64), String> {
    let none = "There is no such die to reroll.";
    let mut outcome = outcome.clone();
    let rolled = if die.damage {
        &mut outcome.damage
    } else {
        &mut outcome.first
    };
    let rolled = rolled.as_mut().ok_or(none)?;
    let critical = die.damage && rolled.mode == Mode::Critical;
    let piece = rolled.pieces.get_mut(die.piece).ok_or(none)?;
    let before: Vec<i64> = piece.faces.iter().map(|(face, _)| *face).collect();
    let dice = Dice::parse(&piece.dice)?;
    let old = dice.settle(&before, critical)?;
    let new = dice.reroll(&before, die.face, random, critical)?;
    piece.faces = faces(&new);
    let change = new.total - old.total;
    rolled.total += change;
    if let Some(kind) = rolled.by_kind.get_mut(die.piece) {
        kind.0 += change;
    }
    if rolled.natural.is_some() {
        let was = rolled.natural == Some(20);
        rolled.natural = rolled.counted();
        let critical = rolled.natural == Some(20);
        if let RollLink::D20 { label, damage, .. } = &outcome.link
            && was != critical
        {
            let mode = if critical {
                Mode::Critical
            } else {
                Mode::Normal
            };
            outcome.damage = damage_roll(who, label, damage, mode, changes.1, random)?;
        }
    }
    let face = |roll: &Roll| roll.dice[die.face].abs();
    Ok((outcome, face(&old), face(&new)))
}

/// A roll outside a fight, as the foot of its pane says it.
#[derive(Clone, Debug)]
pub struct NumberPreview {
    /// The key of the pane that the DM pressed in.
    pub place: Option<u64>,
    pub entry: String,
    pub name: String,
    /// Each total with its dice.
    pub totals: Vec<(String, String)>,
    /// Its die stands before the first total.
    pub natural: Option<Natural>,
    pub detail: String,
}

fn answer_name(ask: &Ask) -> String {
    let own = |label: &str| *label == *ask.entry.name;
    let name = match &ask.link {
        RollLink::D20 {
            what: D20::Attack,
            label,
            ..
        } => label.clone(),
        RollLink::D20 { what, label, .. } => d20_words(*what, label),
        RollLink::Damage { label, .. } if own(label) => "damage".to_owned(),
        RollLink::Damage { label, .. } => label.clone(),
        RollLink::Dice { label, dice } if label.is_empty() || own(label) => dice.clone(),
        RollLink::Dice { label, dice } => format!("{label}, {dice}"),
        RollLink::SaveDc {
            label, ability, dc, ..
        } => format!("{label}, DC {dc} {ability} save"),
    };
    match ask.mode {
        Mode::Advantage => format!("{name} with advantage"),
        Mode::Disadvantage => format!("{name} with disadvantage"),
        Mode::Normal | Mode::Critical => name,
    }
}

fn preview_dice() -> Random {
    #[cfg(any(test, feature = "test-support"))]
    let seed = 20_261_110;
    #[cfg(not(any(test, feature = "test-support")))]
    let seed = Uuid::new_v4().as_u128() as u64;
    Random::seeded(seed)
}

/// The next rolls outside a fight show these faces.
#[cfg(any(test, feature = "test-support"))]
pub fn preview_faces(ctx: &StateContext, faces: &[u32]) {
    ctx.set(PREVIEW, Random::controlled(faces.to_vec()));
}

/// None when there is nothing to roll, as in a save without damage.
pub fn preview(ctx: &StateContext, ask: &Ask) -> Option<NumberPreview> {
    let mut random = ctx.get(PREVIEW).unwrap_or_else(preview_dice);
    let entry = &ask.entry;
    let outcome = make(&entry.name, &ask.link, ask.mode, (0, 0), None, &mut random);
    ctx.set(PREVIEW, random);
    let outcome = outcome.ok()?;
    let totals: Vec<_> = outcome.rolls().map(Rolled::answer).collect();
    (!totals.is_empty()).then(|| NumberPreview {
        place: ctx.get(PLACE),
        entry: entry.name.to_string(),
        name: answer_name(ask),
        totals,
        natural: Natural::of(outcome.first.as_ref()),
        detail: outcome.lines(None).join("\n"),
    })
}

#[derive(Clone, Debug)]
pub struct ArmedView {
    pub link: RollLink,
    pub occurrence: Option<SpellOccurrence>,
    pub status: String,
    pub actions: Vec<(&'static str, ArmedAction)>,
}

impl ArmedView {
    /// Only the chosen copy is active when a creature has the same spell twice.
    pub fn marks(&self, chip: &Chip) -> bool {
        let same = self.occurrence.is_none() || self.occurrence == chip.spell_occurrence;
        same && self.link == chip.link
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmedAction {
    RollForThem,
    RollDamage,
    Stop,
}

impl ArmedAction {
    pub fn continues(self) -> bool {
        self == Self::RollDamage
    }
}

pub fn armed_under(ctx: &StateContext, chips: &[&Chip]) -> Option<ArmedView> {
    let armed = ctx.get(RUN_ROW)?.armed?;
    chips.iter().any(|chip| armed.marks(chip)).then_some(armed)
}

pub fn icon(link: &RollLink) -> &'static str {
    match link {
        RollLink::D20 { .. } => design::icons::ATTACK,
        RollLink::SaveDc { .. } => design::icons::SAVE_DC,
        RollLink::Damage { .. } | RollLink::Dice { .. } => design::icons::AREA,
    }
}

fn add_flat(dice: &str, change: i64) -> String {
    let dice = dice.trim();
    let number = |text: &str| text.trim().parse::<i64>().ok();
    let flat = dice.rfind(['+', '-', '\u{2212}']).and_then(|at| {
        let (base, flat) = dice.split_at(at);
        let mut flat = flat.chars();
        let sign = if flat.next() == Some('+') { 1 } else { -1 };
        Some((base.trim_end(), sign * number(flat.as_str())?))
    });
    let (base, flat) = flat
        .or_else(|| Some(("", number(dice)?)))
        .unwrap_or((dice, 0));
    match flat + change {
        total if base.is_empty() => signed(total).trim_start_matches('+').to_owned(),
        0 => base.to_owned(),
        total => format!("{base}{}", signed(total)),
    }
}

fn with_changes(link: &RollLink, (attack, change): (i64, i64)) -> RollLink {
    let mut link = link.clone();
    let parts = match &mut link {
        RollLink::D20 {
            what: D20::Attack,
            bonus,
            damage,
            ..
        } => {
            *bonus += attack;
            damage
        }
        RollLink::SaveDc { damage, .. } => damage,
        RollLink::Damage { parts, .. } => parts,
        RollLink::D20 { .. } | RollLink::Dice { .. } => return link,
    };
    for (at, part) in parts.iter_mut().enumerate() {
        if change != 0 && (at == 0 || part.when.as_ref().is_some_and(|when| when.instead)) {
            part.dice = add_flat(&part.dice, change);
        }
    }
    link
}

pub fn adjusted(ctx: &StateContext, link: &RollLink) -> RollLink {
    match ctx.get(RUN_ROW) {
        Some(run) => with_changes(link, run.changes),
        None => link.clone(),
    }
}

pub fn tile_detail(link: &RollLink) -> String {
    let (head, parts) = match link {
        RollLink::D20 { bonus, damage, .. } => (signed(*bonus), damage),
        RollLink::SaveDc {
            ability,
            dc,
            damage,
            ..
        } => (format!("DC {dc} {ability}"), damage),
        RollLink::Damage { parts, .. } => return parts_text(parts),
        RollLink::Dice { dice, .. } => return dice.clone(),
    };
    if parts.is_empty() {
        return head;
    }
    format!("{head} · {}", parts_text(parts))
}

/// A tile's numbers with no-break spaces, so that a wrap never parts a type from its dice.
fn keep_together(text: &str) -> String {
    let kept = text.replace(' ', "\u{a0}");
    kept.replace("\u{a0}·\u{a0}", " · ")
        .replace(",\u{a0}", ", ")
}

fn feet_after<'t>(text: &'t str, key: &str) -> Option<&'t str> {
    let mut words = text.split_once(key)?.1.split_whitespace();
    let feet = words.next()?;
    let number = feet.chars().all(|c| c.is_ascii_digit() || c == '/');
    let unit = words.next()?;
    (number && (unit.starts_with("ft") || unit.starts_with("feet"))).then_some(feet)
}

pub(crate) fn area(text: &str) -> Option<String> {
    const SHAPES: &str = "cone cube cylinder emanation line sphere square";
    let words = text.split(|c: char| c == '-' || c.is_whitespace());
    let words: Vec<&str> = words.collect();
    (0..words.len()).find_map(|at| {
        let [size, "foot", rest @ ..] = &words[at..] else {
            return None;
        };
        let size = size.trim_start_matches('(');
        size.parse::<u32>().ok()?;
        // A line gives its length first, then its width: `90-foot-long, 5-foot-wide line`.
        if let ["long" | "long,", rest @ ..] = rest {
            let end = |word: &&str| word.starts_with("line") || word.ends_with(['.', ';']);
            let line = rest.iter().position(end)?;
            rest[line].starts_with("line").then_some(())?;
            let mut widths = rest[..line].windows(3);
            let wide = widths.find(|words| words[1..] == ["foot", "wide"]);
            let wide = wide.map(|words| format!(", {} ft wide", words[0]));
            return Some(format!("{size}-ft line{}", wide.unwrap_or_default()));
        }
        let (radius, shape) = match rest {
            ["radius", shape, ..] => ("-radius", shape),
            [shape, ..] => ("", shape),
            [] => return None,
        };
        let shape = shape.trim_end_matches(|c: char| !c.is_ascii_alphabetic());
        let known = SHAPES.split(' ').any(|known| known == shape);
        known.then(|| format!("{size}-ft{radius} {shape}"))
    })
}

pub fn tile_facts(chip: &Chip) -> Option<String> {
    if chip.facts.is_some() {
        return chip.facts.clone();
    }
    let text = chip.text.to_lowercase();
    let feet = |key: &str| feet_after(&text, key).map(|feet| format!("{key}{feet} ft"));
    let facts = [
        feet("reach "),
        feet("range "),
        area(&text).or_else(|| feet("within ")),
        chip.link.save_fact().map(str::to_owned),
    ];
    let mut facts = facts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    facts.get_mut(..1)?.make_ascii_uppercase();
    Some(facts)
}

pub const TILE_WIDTH: f32 = 208.0;

pub const BAR_BUTTONS: f32 = 28.0;

#[derive(Clone, Debug)]
pub enum Rules {
    Instructions,
    Text(String),
    Spell {
        display: Arc<SpellDisplay>,
        numbers: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub struct TileView {
    pub icon: &'static str,
    pub name: String,
    pub keys: Option<String>,
    pub detail: String,
    pub facts: Option<String>,
    pub armed: bool,
    pub rules: Rules,
    pub tip: Vec<String>,
    pub label: String,
}

impl TileView {
    pub fn plain_detail(&self) -> String {
        self.detail.replace('\u{a0}', " ")
    }

    pub fn without_spell_card(mut self) -> Self {
        self.rules = Rules::Instructions;
        self
    }

    pub fn set_spell(&mut self, display: Arc<SpellDisplay>) {
        let numbers = Some(self.plain_detail());
        self.rules = Rules::Spell { display, numbers };
    }
}

pub fn roll_tiles(ctx: &StateContext, chips: &[(Option<usize>, Chip)]) -> Vec<TileView> {
    let run = ctx.get(RUN_ROW);
    let armed = run.as_ref().and_then(|run| run.armed.as_ref());
    let tile = |(place, chip): &(Option<usize>, Chip)| {
        let shown = adjusted(ctx, &chip.link);
        let detail = tile_detail(&shown);
        let armed = armed.is_some_and(|view| view.marks(chip));
        let keys = place.filter(|place| run.is_some() && *place < 9);
        let keys = keys.map(|place| format!("Ctrl+{}", place + 1));
        let press = keys.as_ref().map(|keys| format!(" {keys}."));
        let press = press.unwrap_or_default();
        let name = link_label(&chip.link).to_owned();
        let facts = tile_facts(chip);
        let lands = facts.as_ref().map(|facts| format!(" {facts}."));
        let printed = (shown != chip.link).then(|| format!("Printed {}", tile_detail(&chip.link)));
        let does = match &shown {
            // Without a fight there is no target to save.
            RollLink::SaveDc { label, damage, .. } if run.is_none() => {
                format!("Roll {}: {label} damage.", parts_text(damage))
            }
            _ => format!("{}{press}", hint(&shown)),
        };
        TileView {
            icon: if armed {
                design::icons::ARMED
            } else {
                icon(&chip.link)
            },
            label: format!("{name} · {detail}.{}{press}", lands.unwrap_or_default()),
            name,
            keys,
            detail: keep_together(&detail),
            facts,
            armed,
            rules: Rules::Text(chip.text.clone()),
            tip: printed.into_iter().chain([does]).collect(),
        }
    };
    chips.iter().map(tile).collect()
}

pub fn spell_numbers(ctx: Option<&StateContext>, spell: &SpellTile) -> Option<String> {
    let detail = |chip: &Chip| match ctx {
        Some(ctx) => tile_detail(&adjusted(ctx, &chip.link)),
        None => tile_detail(&chip.link),
    };
    let numbers = detail(spell.chip.as_ref()?);
    Some(match &spell.hit_or_miss {
        Some(save) => format!("{numbers}\nHit or miss · {}", detail(save)),
        None => numbers,
    })
}

pub fn open_tile(spell: &SpellTile) -> TileView {
    let mut view = spell_tile(&spell.name, &spell.facts, spell.display.clone());
    if let Some(chip) = &spell.chip {
        let numbers = tile_detail(&chip.link);
        view.detail = keep_together(&numbers);
        view.facts = Some(spell.facts.clone());
        view.label = format!("{} · {numbers}. {}", spell.name, spell.facts);
        view.set_spell(spell.display.clone());
    }
    view.label.push_str(". Opens its description.");
    view
}

pub fn spell_tile(name: &str, facts: &str, display: Arc<SpellDisplay>) -> TileView {
    let numbers = None;
    let words = [name, facts].into_iter().filter(|words| !words.is_empty());
    TileView {
        icon: design::icons::SPELL,
        name: name.to_owned(),
        keys: None,
        detail: facts.to_owned(),
        facts: None,
        armed: false,
        rules: Rules::Spell { display, numbers },
        tip: Vec::new(),
        label: words.collect::<Vec<_>>().join(" · "),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewPart {
    pub words: String,
    pub name: Option<String>,
    pub hover: Option<String>,
}

pub fn outcome_parts(outcome: &Outcome) -> Vec<PreviewPart> {
    let mut parts = Vec::new();
    for rolled in outcome.rolls() {
        let mut hover = rolled.parts_words();
        if let Some(changed) = rolled.changed_words() {
            hover += &format!("\n{changed}");
        }
        parts.push(PreviewPart {
            words: rolled.headline(),
            name: Some(rolled.line()),
            hover: Some(hover),
        });
        parts.extend(rolled.natural_words().map(|words| PreviewPart {
            words: words.to_owned(),
            name: None,
            hover: None,
        }));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(dice: &str, kind: &str, when: Option<&str>) -> DamagePart {
        DamagePart {
            dice: dice.into(),
            kind: Some(kind.into()),
            when: when.map(|text| dice_text::When {
                text: text.into(),
                instead: true,
            }),
        }
    }

    fn attack(damage: Vec<DamagePart>) -> RollLink {
        RollLink::D20 {
            what: D20::Attack,
            bonus: 4,
            label: "Grab".into(),
            damage,
        }
    }

    #[test]
    fn an_answer_names_its_entry_and_its_roll() {
        let ctx = StateContext::new();
        let said = |entry: &str, link: RollLink, mode| {
            let entry = RollSource::text(entry);
            let ask = Ask {
                mode,
                ..Ask::action(Some(&ctx), &entry, link, None)
            };
            preview(&ctx, &ask).map(|roll| (roll.entry, roll.name, roll.totals.len()))
        };
        let dice = |label: &str| RollLink::Dice {
            label: label.into(),
            dice: "2d8".into(),
        };
        let fire = RollLink::Damage {
            label: "Fireball".into(),
            parts: vec![part("8d6", "Fire", None)],
        };
        let save = |damage: Vec<DamagePart>| RollLink::SaveDc {
            label: "Acid Breath".into(),
            ability: "Dexterity".into(),
            dc: 18,
            success: dice_text::OnSave::Half,
            damage,
        };
        let breath = save(vec![part("12d8", "Acid", None)]);
        let hit = attack(vec![part("2d6+2", "Bludgeoning", None)]);
        let check = RollLink::d20(D20::Check, 2, "Strength");
        for (entry, link, mode, name, totals) in [
            ("Ash", hit, Mode::Normal, "Grab", 2),
            (
                "Ash",
                check,
                Mode::Advantage,
                "Strength check with advantage",
                1,
            ),
            ("Fireball", fire.clone(), Mode::Normal, "damage", 1),
            ("Pit Fiend", fire, Mode::Normal, "Fireball", 1),
            ("Potion", dice("Potion"), Mode::Normal, "2d8", 1),
            ("Ash", dice("Heal"), Mode::Normal, "Heal, 2d8", 1),
            (
                "Wyrm",
                breath,
                Mode::Normal,
                "Acid Breath, DC 18 Dexterity save",
                1,
            ),
        ] {
            let wanted = (entry.to_owned(), name.to_owned(), totals);
            assert_eq!(said(entry, link, mode), Some(wanted));
        }
        assert_eq!(said("Wyrm", save(Vec::new()), Mode::Normal), None);
    }

    /// The headlines of a roll with these dice.
    fn said(link: &RollLink, mode: Mode, change: (i64, i64), dice: &[i64]) -> String {
        let mut random = Random::controlled(dice.iter().map(|die| *die as _).collect::<Vec<_>>());
        let outcome = make("Wolf", link, mode, change, None, &mut random).unwrap();
        let lines: Vec<String> = outcome.rolls().map(Rolled::headline).collect();
        lines.join("; ")
    }

    #[test]
    fn every_roll_says_its_dice_its_change_and_each_type() {
        let bite = attack(vec![
            part("1d6+4", "Piercing", None),
            part("1d6", "Fire", None),
        ]);
        let critical = said(&bite, Mode::Normal, (1, 1), &[20, 1, 2, 3, 4]);
        assert_eq!(critical, "25 to hit; 15 damage: 8 piercing, 7 fire");
        let tile = tile_detail(&with_changes(&bite, (1, 1)));
        assert_eq!(tile, "+5 · 1d6+5 piercing, 1d6 fire");
        let words = "Roll 1d20 + 4: Grab attack and damage. Right-click for advantage.";
        assert_eq!(hint(&bite), words);
        // A part that takes the first one's place has the change too.
        let when = Some("if the attack roll had Advantage");
        let gore = attack(vec![
            part("1d6+2", "Cold", None),
            part("2d6+2", "Cold", when),
        ]);
        let tile = tile_detail(&with_changes(&gore, (0, 1)));
        assert_eq!(tile, "+4 · 1d6+3 cold, or 2d6+3 cold");
        let gored = said(&gore, Mode::Advantage, (0, 1), &[6, 13, 1, 1]);
        assert_eq!(gored, "17 to hit; 5 cold damage");
        let save = RollLink::d20(D20::Save, 2, "Dexterity");
        assert_eq!(
            said(&save, Mode::Normal, (0, 0), &[20]),
            "22 Dexterity save"
        );

        let mut random = Random::controlled([6, 13, 3, 1, 1]);
        let hit = make(
            "Wolf",
            &bite,
            Mode::Advantage,
            (1, 0),
            Some("1d4"),
            &mut random,
        )
        .unwrap();
        let first = hit.first.clone().unwrap();
        assert_eq!((first.natural, first.total), (Some(13), 21));
        assert!(
            first
                .line()
                .starts_with("Wolf, Grab: to hit 2d20kh1 + 5 + 1d4 with advantage")
        );
        assert_eq!(first.changed_words().unwrap(), "+5 (changed from +4)");
        assert!(first.parts_words().contains("(6), 13"));
        assert_eq!(outcome_parts(&hit)[0].name, Some(first.line()));
        for (dice, change, changed) in [
            ("1d6", 1, "1d6+1"),
            ("2d6+2", -2, "2d6"),
            ("1d4 + 2", -3, "1d4\u{2212}1"),
            ("7", 1, "8"),
        ] {
            assert_eq!(add_flat(dice, change), changed);
        }
    }

    #[test]
    fn a_tile_is_one_action_in_its_place_and_says_where_it_lands() {
        let text = "> Bite. Melee Attack Roll: +9, reach 5 ft.\n\nSpellcasting. The mage casts a spell (spell save DC 14, +6 to hit with spell attacks).\n\nGrab. *Melee or Ranged Attack Roll:* +4, reach 5 ft. or range 20/60 ft. *Hit:* 9 (2d6 + 2) Bludgeoning damage. The target must succeed on a Constitution Saving Throw: DC 10 or be stunned.\n\nGaze. One of these rays:\n\n1. **Frost Ray.** *Dexterity Saving Throw:* DC 13, each creature in a 90-foot-long, 5-foot-wide Line. *Failure:* 9 (2d8) Cold damage. *Success:* Half damage.\n\n2. **Slow Ray.** *Wisdom Saving Throw:* DC 13. *Failure:* The target is slowed.\n\nFireball. Each creature in a 20-foot-radius Sphere must make a DC 15 Dexterity saving throw, taking 28 (8d6) fire damage on a failed save, or half as much damage on a successful one.\n\nCharge. If it moved 20+ feet, the target takes 7 (2d6) damage.\n\n- **Toll.** *Melee Attack Roll:* +5, reach 5 ft. *Hit:* 7 (1d8 + 3) Thunder damage.\n- **Echo (Recharge 5–6).** *Wisdom Saving Throw:* DC 12, each creature in a\n  15-foot Cone.\n\n- **At Will:** Light\n- **1/Day:** Bless";
        let all = actions_of(text);
        let tiles = all.iter().map(|(_, chip)| {
            let facts = tile_facts(chip).unwrap_or_default();
            format!("{}: {facts}", chip.label)
        });
        let expected = [
            "Grab +4: Reach 5 ft · range 20/60 ft",
            "Frost Ray DC 13: 90-ft line, 5 ft wide · half on a success",
            "Slow Ray DC 13: ",
            "Fireball DC 15: 20-ft-radius sphere · half on a success",
            "Charge 2d6: ",
            "Toll +5: Reach 5 ft",
            "Echo DC 12: 15-ft cone",
        ];
        assert_eq!(tiles.collect::<Vec<_>>(), expected);
        assert!(all[0].1.text.contains("or be stunned"));
        let (_, item, spells) = dice_text::paragraphs(text).last().unwrap();
        assert_eq!(
            (item, spells),
            (0, "- **At Will:** Light\n- **1/Day:** Bless"),
            "a list of spells stays whole"
        );
        // One section of the body keeps the whole body's numbers.
        let section = actions_of(&text[text.find("Fireball").unwrap()..]);
        assert_eq!(place_of(&all, &section[0].1), Some(3));
        assert!(
            Arc::ptr_eq(&all, &actions_of(text)),
            "one text is read once"
        );
    }
}
