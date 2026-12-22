//! Rolls in a stat block or a sheet. An action is a tile: in a run a press arms it, elsewhere it
//! previews. A roll changes nothing.
use crate::design::{self, signed};
use crate::library::reader::SpellDisplay;
use crate::library::spells::SpellTile;
use crate::lookup::{Folder, NoteFile};
/// The other name of this module in its views.
pub use crate::rolls as plain;
use crate::state_context::{Slot, StateContext};
use splat::content::dice_text::{self, D20, DamagePart, RollLink};
use splat::execution::dice::{Dice, Random, Roll};
use splat::memo::Memo;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Advantage,
    Disadvantage,
    /// Damage dice twice over.
    Critical,
}

impl Mode {
    /// Shift rolls a d20 with advantage, Ctrl with disadvantage.
    pub fn from_held(link: &RollLink, shift: bool, command: bool) -> Self {
        match link {
            RollLink::D20 { .. } if shift => Self::Advantage,
            RollLink::D20 { .. } if command => Self::Disadvantage,
            _ => Self::Normal,
        }
    }
}

/// A number rolls by itself. An action title starts targeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Number,
    Action,
}

/// The entry or character that a number is in. The owner of a preview is never found by its name.
#[derive(Clone, Debug)]
pub struct RollSource {
    name: Arc<str>,
    owner: Option<Owner>,
}

#[derive(Clone, Debug, Hash)]
enum Owner {
    /// A sync copy can have the same note id, so the file counts too.
    File(Folder, NoteFile),
    Sheet(Uuid),
}

impl RollSource {
    pub fn file(name: &str, folder: Folder, file: NoteFile) -> Self {
        Self {
            owner: Some(Owner::File(folder, file)),
            ..Self::text(name)
        }
    }

    pub fn sheet(record: &crate::character::EntitySnapshot) -> Self {
        Self {
            owner: Some(Owner::Sheet(record.definition.splat_id)),
            ..Self::text(&record.definition.splat_name)
        }
    }

    /// Text without a file rolls only for its row of a run, or in the rail.
    pub fn text(name: &str) -> Self {
        let (name, owner) = (name.into(), None);
        Self { name, owner }
    }

    pub fn sheet_id(&self) -> Option<Uuid> {
        match self.owner {
            Some(Owner::Sheet(id)) => Some(id),
            _ => None,
        }
    }

    fn outcome_slot(&self, ctx: &StateContext) -> Option<Slot<Outcome>> {
        let owner = (ctx.get(CAMPAIGN), self.owner.as_ref()?);
        Some(Slot::new("roll_preview_outcome").with(owner))
    }

    /// The last preview, under the owner's current name.
    fn last_outcome(&self, ctx: &StateContext) -> Option<Outcome> {
        let mut outcome = ctx.get(self.outcome_slot(ctx)?)?;
        for rolled in outcome.first.iter_mut().chain(&mut outcome.damage) {
            self.name.as_ref().clone_into(&mut rolled.who);
        }
        Some(outcome)
    }

    pub fn sheet_preview(
        ctx: &StateContext,
        record: &crate::character::EntitySnapshot,
    ) -> Option<NumberPreview> {
        let entry = Self::sheet(record);
        entry.summary(&entry.last_outcome(ctx)?)
    }

    fn summary(&self, outcome: &Outcome) -> Option<NumberPreview> {
        let mut totals = Vec::new();
        for roll in outcome.rolls() {
            totals.push(roll.headline());
            let natural = roll.natural_words().filter(|_| self.sheet_id().is_some());
            totals.extend(natural.map(str::to_owned));
        }
        (!totals.is_empty()).then(|| NumberPreview {
            entry: self.name.to_string(),
            total: totals.join(" · "),
            detail: outcome.lines().join("\n"),
        })
    }
}

/// A press on a rollable number, waiting for whoever owns the dice.
#[derive(Clone, Debug)]
pub struct Ask {
    pub intent: Intent,
    pub link: RollLink,
    pub occurrence: Option<SpellOccurrence>,
    pub mode: Mode,
    /// The run row whose stat block or sheet was drawn, if any.
    pub roller: Option<usize>,
    pub entry: RollSource,
    /// The roller expends inspiration for advantage.
    pub inspired: bool,
}

const ASK: Slot<Ask> = Slot::new("roll_ask");
/// The run row whose stat block or sheet is drawn now, with its attack and damage changes, whether
/// it has inspiration, and the run's armed action.
const ROLLER: Slot<usize> = Slot::new("roll_roller");
const CHANGES: Slot<(usize, (i64, i64))> = Slot::new("roll_changes");
const INSPIRED: Slot<bool> = Slot::new("roll_inspired");
const ARMED: Slot<ArmedView> = Slot::new("roll_armed");
const ARMED_ACTION: Slot<ArmedAction> = Slot::new("roll_armed_action");
const CAST: Slot<(usize, String)> = Slot::new("roll_cast");
const PREVIEW: Slot<Random> = Slot::new("roll_preview_random");
/// One package can be read in two campaigns in this window.
const CAMPAIGN: Slot<Uuid> = Slot::new("roll_preview_campaign");

/// The press of this frame. A press left by the previous campaign does not roll here.
pub fn take_ask(ctx: &StateContext, campaign: Option<Uuid>) -> Option<Ask> {
    let ask = ctx.take(ASK);
    let same = ctx.get(CAMPAIGN) == campaign;
    ctx.put(CAMPAIGN, campaign);
    ask.filter(|_| same)
}

/// A Cast press on a spell tile with no roll, by the run row drawn now.
pub fn ask_cast(ctx: &StateContext, spell: &str) {
    ctx.put(CAST, roller(ctx).map(|row| (row, spell.to_owned())));
}

pub fn take_cast(ctx: &StateContext) -> Option<(usize, String)> {
    ctx.take(CAST)
}

pub fn set_roller(ctx: &StateContext, roller: Option<usize>) {
    ctx.put(ROLLER, roller);
}

pub fn roller(ctx: &StateContext) -> Option<usize> {
    ctx.get(ROLLER)
}

pub fn set_inspired(ctx: &StateContext, inspired: bool) {
    ctx.set(INSPIRED, inspired);
}

pub fn inspired(ctx: &StateContext) -> bool {
    ctx.get(INSPIRED).unwrap_or_default()
}

/// The attack and damage changes of `row` in a run, for the numbers its tiles show.
pub fn set_changes(ctx: &StateContext, row: usize, changes: (i64, i64)) {
    ctx.set(CHANGES, (row, changes));
}

pub fn set_armed(ctx: &StateContext, view: Option<ArmedView>) {
    ctx.put(ARMED, view);
}

pub fn send_armed_action(ctx: &StateContext, action: ArmedAction) {
    ctx.set(ARMED_ACTION, action);
}

pub fn take_armed_action(ctx: &StateContext) -> Option<ArmedAction> {
    ctx.take(ARMED_ACTION)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many rolls were asked for.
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

    pub fn send(self, ctx: &StateContext) {
        #[cfg(any(test, feature = "test-support"))]
        ASKS.with(|asks| asks.set(asks.get() + 1));
        ctx.set(ASK, self);
    }
}

/// A press on a number in the text, with the keys held.
pub fn ask_pressed(
    ctx: &StateContext,
    entry: &RollSource,
    link: &RollLink,
    shift: bool,
    command: bool,
) {
    let ask = Ask {
        mode: Mode::from_held(link, shift, command),
        intent: Intent::Number,
        ..Ask::action(Some(ctx), entry, link.clone(), None)
    };
    ask.send(ctx);
}

/// A press on an action, with the keys held.
pub fn ask_pressed_at(
    ctx: &StateContext,
    entry: &RollSource,
    link: &RollLink,
    occurrence: Option<SpellOccurrence>,
    shift: bool,
    command: bool,
) {
    let ask = Ask {
        mode: Mode::from_held(link, shift, command),
        ..Ask::action(Some(ctx), entry, link.clone(), occurrence)
    };
    ask.send(ctx);
}

/// How the menu of a d20 can roll it: the words, the mode, and whether inspiration pays for it.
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

/// What a press on this number does, for its hover.
pub fn hint(link: &RollLink) -> String {
    with_mode_hint(link, inline_hint(link))
}

/// `words`, and the way to the menu of a d20.
pub fn with_mode_hint(link: &RollLink, mut words: String) -> String {
    if matches!(link, RollLink::D20 { .. }) {
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str("Right-click or Shift+F10 for more.");
    }
    words
}

/// What a press on a number without a menu does.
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
            format!("Roll 1d20 {bonus}: {what}. Shift: advantage. Ctrl: disadvantage.")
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

/// `2d6+2 bludgeoning`.
fn part_text(part: &DamagePart) -> String {
    match &part.kind {
        Some(kind) => format!("{} {}", part.dice, kind.to_lowercase()),
        None => part.dice.clone(),
    }
}

/// `2d6+2 bludgeoning, 1d6 fire`. A part with a condition follows as `or 4d6+4 piercing` or
/// `plus 1d4 slashing`.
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

/// One group of dice in a result: each face, and whether a keep dropped it.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub label: String,
    pub faces: Vec<(i64, bool)>,
    /// The dice rolled, such as `2d20kh1`, so that one die can roll again.
    pub dice: String,
}

/// One die of an outcome, by its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Die {
    pub damage: bool,
    pub piece: usize,
    pub face: usize,
}

/// A made roll, with what the action line and the Log say about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Rolled {
    pub who: String,
    pub link: RollLink,
    pub mode: Mode,
    pub pieces: Vec<Piece>,
    /// The part without dice: a bonus and a run's change.
    pub flat: i64,
    pub total: i64,
    /// The damage by type, when there is a type.
    pub by_kind: Vec<(i64, Option<String>)>,
    /// The printed bonus, when a run changed it.
    pub changed_from: Option<i64>,
    /// The d20 that counted, on an attack or a death save, where a 20 or a 1 matters.
    pub natural: Option<i64>,
    /// The expression the Log names.
    pub expression: String,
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

    /// `17 to hit`, `14 damage: 7 piercing, 7 fire`.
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

    pub fn natural_words(&self) -> Option<&'static str> {
        match self.natural {
            Some(20) => Some("Natural 20"),
            Some(1) => Some("Natural 1"),
            _ => None,
        }
    }

    /// The dice as they fell, then the flat part: `2d20kh1 (6), 13 + 4`. A die that did not count
    /// is in brackets.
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

    /// `+5 (changed from +4)`.
    pub fn changed_words(&self) -> Option<String> {
        let printed = signed(self.changed_from?);
        Some(format!("{} (changed from {printed})", signed(self.flat)))
    }

    /// The Log line.
    pub fn line(&self) -> String {
        let faces = self.pieces.iter().flat_map(|piece| &piece.faces);
        let faces: Vec<i64> = faces.map(|(face, _)| *face).collect();
        let (who, total) = (&self.who, self.total);
        let (feature, what) = match &self.link {
            RollLink::Dice { label, dice } if label.is_empty() && who == "DM" => {
                return format!("DM roll {dice}: {faces:?} = {total}.");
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
        let mode = match self.mode {
            Mode::Normal => "",
            Mode::Advantage => " with advantage",
            Mode::Disadvantage => " with disadvantage",
            Mode::Critical => " as a critical hit",
        };
        let natural = self.natural_words().map(|words| format!(" {words}."));
        let (expression, natural) = (&self.expression, natural.unwrap_or_default());
        format!("{who}{comma}{feature}: {what}{expression}{mode}: {faces:?} = {total}.{natural}")
    }

    /// Roll `dice` as one more piece, and return what it adds.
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

    /// A situational bonus on the total: a number, or dice of its own.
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

    /// The first die that counts: on a d20 roll, the d20.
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

/// Make a roll. `change` is a run's change of the attack or the damage.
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

/// One action of a creature or a character: a feature with an attack, a save or damage.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// `Bite +4`, `Ember Burst DC 12`, `Claw 2d6`.
    pub label: String,
    pub link: RollLink,
    /// The rules text, for hover.
    pub text: String,
    /// A tile's last line, when it does not come from the rules text.
    pub facts: Option<String>,
    pub spell_occurrence: Option<SpellOccurrence>,
    /// Its tile marks the caster concentrating.
    pub concentration: bool,
}

impl Chip {
    /// A save without damage has no dice to preview.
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

/// A creature's actions, in the order printed: a tile's Ctrl number is its place here.
pub(crate) fn chips(text: &str) -> Vec<Chip> {
    let actions = actions_of(text);
    actions.iter().map(|(_, chip)| chip.clone()).collect()
}

/// The actions in `text`, each with the place of its paragraph. A frame that draws the same text
/// parses nothing.
pub fn actions_of(text: &str) -> Arc<Vec<(usize, Chip)>> {
    static ACTIONS: Memo<Arc<Vec<(usize, Chip)>>> = Memo::new(128);
    ACTIONS.get_or(&[text.as_bytes()], || Arc::new(parse_actions(text)))
}

/// Each named paragraph with an attack, a save DC or damage. Quotes, tables and headings are not
/// rules, and the lists of spells are tiles of their own.
fn parse_actions(text: &str) -> Vec<(usize, Chip)> {
    let mut chips: Vec<(usize, Chip)> = Vec::new();
    for (at, paragraph) in text.split("\n\n").map(str::trim).enumerate() {
        if paragraph.starts_with(['>', '|', '#', '<'])
            || paragraph.starts_with("Spellcasting")
            || crate::library::spells::spellcasting(paragraph)
        {
            continue;
        }
        // An action can be an item of a list: `1. **Fear Ray.** *Wisdom Saving Throw:*`.
        let item = paragraph.trim_start_matches(|c: char| c.is_ascii_digit());
        let item = item
            .strip_prefix(". ")
            .filter(|_| item.len() < paragraph.len());
        let plain = item.unwrap_or(paragraph).replace('*', "");
        let Some(title) = design::reader::run_in_title(&plain) else {
            continue;
        };
        let spans = dice_text::find(&plain, title.split(" (").next().unwrap_or(title));
        let rank = |link: &RollLink| match link {
            RollLink::D20 {
                what: D20::Attack, ..
            } => Some(0),
            RollLink::SaveDc { .. } => Some(1),
            RollLink::Damage { .. } => Some(2),
            _ => None,
        };
        let links = spans.into_iter().map(|span| span.link);
        let link = links.filter(|link| rank(link).is_some()).min_by_key(rank);
        let chip = link.and_then(|link| Chip::new(link, plain.replace('_', "")));
        chips.extend(
            chip.filter(|chip| chips.iter().all(|(_, known)| known.label != chip.label))
                .map(|chip| (at, chip)),
        );
    }
    chips
}

/// The place of an action in an entry's whole list, by which Ctrl+number arms it.
pub fn place_of(all: &[(usize, Chip)], chip: &Chip) -> Option<usize> {
    let mut all = all.iter();
    all.position(|(_, known)| known.label == chip.label && known.link == chip.link)
}

/// One press of an action and what it rolled.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub link: RollLink,
    /// The d20, or plain dice.
    pub first: Option<Rolled>,
    pub damage: Option<Rolled>,
}

impl Outcome {
    fn rolls(&self) -> impl Iterator<Item = &Rolled> {
        self.first.iter().chain(&self.damage)
    }

    /// The Log lines, in the order rolled.
    pub fn lines(&self) -> Vec<String> {
        self.rolls().map(Rolled::line).collect()
    }

    /// The dice that inspiration can roll again, in words: `3 on the d20`, `1 on 2d6+2 slashing`.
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

/// Roll an action. An attack rolls its damage too, as a critical hit on a natural 20; a save DC
/// rolls its damage once. `changes` are a run's attack and damage changes; `extra` is a bonus for
/// the d20.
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

/// Roll one die of an outcome again; the new die stands. When an attack's d20 begins or ends a
/// critical hit, its damage rolls again too. Returns the outcome, the old face and the new.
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

/// What the rail shows for a press outside a run. A linked sheet shows its rolls in its header.
pub enum RailPreview {
    SelectedSheet,
    Number(NumberPreview),
}

#[derive(Clone)]
pub struct NumberPreview {
    pub entry: String,
    pub total: String,
    pub detail: String,
}

fn preview_dice() -> Random {
    #[cfg(any(test, feature = "test-support"))]
    let seed = 20_261_110;
    #[cfg(not(any(test, feature = "test-support")))]
    let seed = Uuid::new_v4().as_u128() as u64;
    Random::seeded(seed)
}

/// Roll a press outside a run, and keep the result with its entry.
pub fn preview(ctx: &StateContext, ask: &Ask) -> Option<RailPreview> {
    let mut random = ctx.get(PREVIEW).unwrap_or_else(preview_dice);
    let entry = &ask.entry;
    let outcome = make(&entry.name, &ask.link, ask.mode, (0, 0), None, &mut random);
    ctx.set(PREVIEW, random);
    let outcome = outcome.ok()?;
    let preview = match ask.intent {
        _ if entry.sheet_id().is_some() => Some(RailPreview::SelectedSheet),
        Intent::Number => entry.summary(&outcome).map(RailPreview::Number),
        Intent::Action => None,
    };
    if let Some(slot) = entry.outcome_slot(ctx) {
        ctx.set(slot, outcome);
    }
    preview
}

/// The run's armed action, for the tiles to mark it and say what can follow.
#[derive(Clone, Debug)]
pub struct ArmedView {
    pub link: RollLink,
    pub occurrence: Option<SpellOccurrence>,
    /// What to do next, such as `Click a target. Escape stops.`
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

/// What the line under an armed tile can ask the run to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmedAction {
    /// Roll a player's attack for them.
    RollForThem,
    /// Roll a save's damage once, into Amount.
    RollDamage,
    /// Mark the targets at or above the DC to take half.
    HalfMade,
    Stop,
}

impl ArmedAction {
    /// The step that continues the armed task has a border.
    pub fn continues(self) -> bool {
        self == Self::RollDamage
    }
}

/// The armed action, when one of these tiles is armed.
pub fn armed_under(ctx: &StateContext, chips: &[&Chip]) -> Option<ArmedView> {
    roller(ctx)?;
    let armed = ctx.get(ARMED)?;
    chips.iter().any(|chip| armed.marks(chip)).then_some(armed)
}

pub fn icon(link: &RollLink) -> &'static str {
    match link {
        RollLink::D20 { .. } => design::icons::ATTACK,
        RollLink::SaveDc { .. } => design::icons::SAVE_DC,
        RollLink::Damage { .. } | RollLink::Dice { .. } => design::icons::AREA,
    }
}

/// `1d6+2` with `change` added to its flat part: `1d6+3`.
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

/// `link` with a run's changes in its bonus and in its first damage part, or the part that takes
/// its place, as `make` rolls it.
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

/// The numbers of an inline roll for the row drawn now, with its changes in the run.
pub fn adjusted(ctx: &StateContext, link: &RollLink) -> RollLink {
    match (ctx.get(CHANGES), roller(ctx)) {
        (Some((row, changes)), Some(roller)) if row == roller => with_changes(link, changes),
        _ => link.clone(),
    }
}

/// A tile's numbers and its facts.
pub fn tile_words(chip: &Chip) -> (String, Option<String>) {
    (tile_detail(&chip.link), tile_facts(chip))
}

/// `+4 · 2d4+2 piercing, 1d6 fire` or `DC 12 Dexterity · 2d6 fire`.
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

/// `80/320` in `range 80/320 ft.`.
fn feet_after<'t>(text: &'t str, key: &str) -> Option<&'t str> {
    let mut words = text.split_once(key)?.1.split_whitespace();
    let feet = words.next()?;
    let number = feet.chars().all(|c| c.is_ascii_digit() || c == '/');
    let unit = words.next()?;
    (number && (unit.starts_with("ft") || unit.starts_with("feet"))).then_some(feet)
}

/// An area in lower-case rules text, `10-foot emanation` or `20-foot-radius sphere`, as
/// `10-ft emanation`.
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

/// Where and how an action lands: `Reach 5 ft`, `10-ft emanation · half on a success`.
fn tile_facts(chip: &Chip) -> Option<String> {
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

/// The width of an action tile, when two fit on a line.
pub const TILE_WIDTH: f32 = 208.0;

/// The height of a line of buttons above the dock.
pub const BAR_BUTTONS: f32 = 28.0;

/// The rules that a tile's hover shows.
#[derive(Clone, Debug)]
pub enum Rules {
    /// The full spell is open beside the tile.
    Instructions,
    Text(String),
    Spell {
        display: Arc<SpellDisplay>,
        numbers: Option<String>,
    },
}

/// The words of one tile and its state.
#[derive(Clone, Debug)]
pub struct TileView {
    pub icon: &'static str,
    pub name: String,
    /// `Ctrl+1`, in a run.
    pub keys: Option<String>,
    /// Its numbers, with a run's changes, or an open tile's facts.
    pub detail: String,
    pub facts: Option<String>,
    pub armed: bool,
    pub rules: Rules,
    /// What a press does.
    pub tip: Vec<String>,
    /// Its accessible name.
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

/// The tiles of an entry's actions, each with its place in the whole list.
pub fn roll_tiles(ctx: &StateContext, chips: &[(Option<usize>, Chip)]) -> Vec<TileView> {
    let in_run = roller(ctx).is_some();
    let armed = ctx.get(ARMED).filter(|_| in_run);
    let tile = |(place, chip): &(Option<usize>, Chip)| {
        let shown = adjusted(ctx, &chip.link);
        let detail = tile_detail(&shown);
        let armed = armed.as_ref().is_some_and(|view| view.marks(chip));
        let keys = place.filter(|place| in_run && *place < 9);
        let keys = keys.map(|place| format!("Ctrl+{}", place + 1));
        let press = keys.as_ref().map(|keys| format!(" {keys}."));
        let press = press.unwrap_or_default();
        let name = link_label(&chip.link).to_owned();
        let facts = tile_facts(chip);
        let lands = facts.as_ref().map(|facts| format!(" {facts}."));
        let printed = (shown != chip.link).then(|| format!("Printed {}", tile_detail(&chip.link)));
        let does = format!("{}{press}", hint(&shown));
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

/// A spell's numbers, with the save that follows its attack even if it misses.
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

/// A tile that opens its spell. It still gives the save DC when there is no damage to roll.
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

/// One part of a result line. A total has the Log's words as its name, and its dice in its hover.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewPart {
    pub words: String,
    pub name: Option<String>,
    pub hover: Option<String>,
}

/// Outside a run, the last preview's result under the tiles that rolled it.
pub fn preview_parts(
    ctx: &StateContext,
    entry: &RollSource,
    links: &[&RollLink],
) -> Option<Vec<PreviewPart>> {
    let outcome = entry.last_outcome(ctx).filter(|_| roller(ctx).is_none())?;
    links
        .contains(&&outcome.link)
        .then(|| outcome_parts(&outcome))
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

#[cfg(any(test, feature = "test-support"))]
pub fn preview_words(
    ctx: &StateContext,
    entry: &RollSource,
    links: &[&RollLink],
) -> Option<Vec<String>> {
    let parts = preview_parts(ctx, entry, links)?;
    Some(parts.into_iter().map(|part| part.words).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tiles_number_is_its_place_in_the_whole_list_of_actions_of() {
        // A part of the body, as the reader draws one section, keeps the whole body's numbers.
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let entry = splat::content::Entry::parse("Aboleth.md", source).unwrap();
        let all = actions_of(&entry.body);
        let labels: Vec<&str> = all.iter().map(|(_, chip)| chip.label.as_str()).collect();
        let tentacle = labels
            .iter()
            .position(|label| label.starts_with("Tentacle"))
            .expect("a Tentacle action");
        assert!(tentacle > 0, "a trait with a save comes first: {labels:?}");
        let section = &entry.body[entry.body.find("Tentacle.").unwrap()..];
        let here = actions_of(section);
        assert_eq!(place_of(&all, &here[0].1), Some(tentacle));
        assert_eq!(
            chips(&entry.body)[tentacle],
            here[0].1,
            "Ctrl+number arms that tile"
        );
        // Spellcasting is prose in the reader, so it takes no number.
        let caster = "Dagger. Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Piercing damage.\n\nSpellcasting. The mage casts one of the following spells, using Intelligence as the spellcasting ability (spell save DC 14, +6 to hit with spell attacks).\n\nArcane Burst. Ranged Attack Roll: +6, range 120 ft. Hit: 14 (3d8 + 1) Force damage.";
        let labels: Vec<String> = chips(caster).into_iter().map(|chip| chip.label).collect();
        assert_eq!(labels, ["Dagger +4", "Arcane Burst +6"]);
        // Numbered items under one action are tiles of their own, each with its own number.
        let rays = "Gaze. The golem shoots one of these rays:\n\n1. **Frost Ray.** *Dexterity Saving Throw:* DC 13. *Failure:* 9 (2d8) Cold damage. *Success:* Half damage.\n\n2. **Slow Ray.** *Wisdom Saving Throw:* DC 13. *Failure:* The target is slowed.";
        let labels: Vec<String> = chips(rays).into_iter().map(|chip| chip.label).collect();
        assert_eq!(labels, ["Frost Ray DC 13", "Slow Ray DC 13"]);
        assert_eq!(
            actions_of(rays)[0].0,
            1,
            "the tile stands in its item's place"
        );
        // A rider that is no longer prose is in its tile's hover text.
        let claw = "Claw. Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Slashing damage. If the target is a creature that isn't an Undead or elf, it is subjected to the following effect. Constitution Saving Throw: DC 10. Failure: The target has the Paralyzed condition until the end of its next turn.";
        assert!(chips(claw)[0].text.contains("Paralyzed condition"));
        // The same text again is not parsed again.
        assert!(Arc::ptr_eq(&actions_of(caster), &actions_of(caster)));
    }

    fn attack() -> RollLink {
        RollLink::D20 {
            what: D20::Attack,
            bonus: 4,
            label: "Grab".into(),
            damage: vec![DamagePart {
                dice: "2d6+2".into(),
                kind: Some("Bludgeoning".into()),
                when: None,
            }],
        }
    }

    #[test]
    fn preview_belongs_to_one_file_even_with_a_duplicate_id() {
        let ctx = StateContext::new();
        let member = Uuid::from_u128(1);
        let file = NoteFile::new(member, "Characters/Ash.md");
        let ash = RollSource::file("Ash", Folder::Campaign, file.clone());
        let link = attack();
        plain::ask_pressed_at(&ctx, &ash, &link, None, false, false);
        preview(&ctx, &take_ask(&ctx, None).unwrap());
        let shown = |source: &RollSource| plain::preview_parts(&ctx, source, &[&link]);
        let original = shown(&ash).expect("the member rolled");
        let renamed = RollSource::file("Ash the Bold", Folder::Campaign, file.clone());
        let mut relabelled = original.clone();
        assert!(relabelled.iter().any(|part| part.name.is_some()));
        for part in &mut relabelled {
            if let Some(name) = &mut part.name {
                *name = name.replacen("Ash", "Ash the Bold", 1);
            }
        }
        assert_eq!(shown(&renamed).as_ref(), Some(&relabelled));
        for other in [
            RollSource::file(
                "Ash",
                Folder::Campaign,
                NoteFile::new(member, "Characters/Ash copy.md"),
            ),
            RollSource::file(
                "Ash",
                Folder::Campaign,
                NoteFile::new(Uuid::from_u128(2), file.path()),
            ),
            RollSource::file("Ash", Folder::Package(member), file.clone()),
            RollSource::text("Ash"),
        ] {
            assert_eq!(shown(&other), None, "{other:?} owns no roll");
            ask_pressed(
                &ctx,
                &other,
                &RollLink::d20(D20::Check, 2, "Strength"),
                false,
                false,
            );
            let ask = take_ask(&ctx, None).unwrap();
            let Some(RailPreview::Number(number)) = preview(&ctx, &ask) else {
                panic!("the reader's number has a rail result");
            };
            assert_eq!(number.entry, "Ash");
            assert_eq!(shown(&ash).as_ref(), Some(&original));
        }
        assert!(plain::preview_parts(&StateContext::new(), &ash, &[&link]).is_none());
        let mut changed = link.clone();
        if let RollLink::D20 { bonus, .. } = &mut changed {
            *bonus += 1;
        }
        assert!(plain::preview_parts(&ctx, &ash, &[&changed]).is_none());
    }

    #[test]
    fn advantage_keeps_the_higher_d20_and_the_log_names_both() {
        let rolled = roll(
            "Bugbear Warrior 2",
            &attack(),
            Mode::Advantage,
            0,
            &mut Random::controlled([6, 13]),
        )
        .unwrap();
        assert_eq!(rolled.natural, Some(13));
        assert_eq!(rolled.headline(), "17 to hit");
        assert_eq!(
            rolled.line(),
            "Bugbear Warrior 2, Grab: to hit 2d20kh1 + 4 with advantage: [6, 13] = 17."
        );
    }

    #[test]
    fn a_run_change_adds_to_the_bonus_and_says_what_it_replaced() {
        let rolled = roll(
            "Rival",
            &attack(),
            Mode::Normal,
            1,
            &mut Random::controlled([20]),
        )
        .unwrap();
        assert_eq!(rolled.changed_words().unwrap(), "+5 (changed from +4)");
        // The result line's total says its dice and the change in its hover, its name is the Log's
        // words, and the natural words follow it.
        let parts = plain::outcome_parts(&Outcome {
            link: attack(),
            first: Some(rolled.clone()),
            damage: None,
        });
        let words: Vec<&str> = parts.iter().map(|part| part.words.as_str()).collect();
        assert_eq!(words, ["25 to hit", "Natural 20"]);
        assert_eq!(parts[0].name.as_deref(), Some(rolled.line().as_str()));
        let hover = parts[0].hover.clone().unwrap();
        assert!(
            hover.contains("20") && hover.ends_with("\n+5 (changed from +4)"),
            "{hover}"
        );
    }

    #[test]
    fn critical_damage_doubles_dice_and_keeps_each_type() {
        let link = RollLink::Damage {
            label: "Bite".into(),
            parts: vec![
                DamagePart {
                    dice: "1d6+4".into(),
                    kind: Some("Piercing".into()),
                    when: None,
                },
                DamagePart {
                    dice: "1d6".into(),
                    kind: Some("Fire".into()),
                    when: None,
                },
            ],
        };
        let rolled = roll(
            "Wolf",
            &link,
            Mode::Critical,
            0,
            &mut Random::controlled([1, 2, 3, 4]),
        )
        .unwrap();
        assert_eq!(rolled.headline(), "14 damage: 7 piercing, 7 fire");
        // A keep rule (a sheet's `2d6kh1`): the total counts the kept die, and the detail shows
        // the dropped one in brackets, not as counted.
        let keep = RollLink::Damage {
            label: "Bite".into(),
            parts: vec![DamagePart {
                dice: "2d6kh1".into(),
                kind: Some("Piercing".into()),
                when: None,
            }],
        };
        let rolled = roll(
            "Wolf",
            &keep,
            Mode::Normal,
            0,
            &mut Random::controlled([2, 5]),
        )
        .unwrap();
        assert_eq!(rolled.total, 5);
        assert!(
            rolled.parts_words().contains("(2), 5"),
            "{}",
            rolled.parts_words()
        );
    }

    #[test]
    fn a_stat_block_gives_one_chip_per_action_in_order_and_skips_the_printed_quote() {
        let text = "### Actions\n\n> Bite. Melee Attack Roll: +9, reach 5 ft.\n\nGrab. Melee Attack Roll: +4, reach 10 ft. Hit: 9 (2d6 + 2) Bludgeoning damage.\n\nFire Breath (Recharge 5\u{2013}6). Dexterity Saving Throw: DC 21, each creature in a 60-foot Cone. Failure: 66 (12d10) Fire damage.\n\nRegeneration. The troll regains 10 Hit Points.";
        let labels: Vec<String> = chips(text).into_iter().map(|chip| chip.label).collect();
        assert_eq!(labels, ["Grab +4", "Fire Breath DC 21"]);
    }

    #[test]
    fn an_attack_rolls_its_damage_critical_on_a_natural_20() {
        let outcome = make(
            "Wolf",
            &attack(),
            Mode::Normal,
            (0, 1),
            None,
            &mut Random::controlled([20, 1, 2, 3, 4]),
        )
        .unwrap();
        assert_eq!(outcome.first.as_ref().unwrap().total, 24);
        assert_eq!(
            outcome.damage.as_ref().unwrap().total,
            1 + 2 + 3 + 4 + 2 + 1
        );
        assert_eq!(outcome.lines().len(), 2);
    }

    #[test]
    fn a_bonus_is_its_own_part_and_bad_words_are_refused() {
        let rolled = make(
            "Guard",
            &attack(),
            Mode::Normal,
            (0, 0),
            Some("1d4"),
            &mut Random::controlled([10, 3, 1, 1]),
        )
        .unwrap()
        .first
        .unwrap();
        assert_eq!(rolled.total, 17);
        assert!(
            rolled.line().contains("1d20 + 4 + 1d4"),
            "{}",
            rolled.line()
        );
    }

    #[test]
    fn a_tile_shows_a_runs_changes_in_the_numbers_it_rolls() {
        assert_eq!(add_flat("1d6+2", 1), "1d6+3");
        assert_eq!(add_flat("1d6", 1), "1d6+1");
        assert_eq!(add_flat("2d6+2", -2), "2d6");
        assert_eq!(add_flat("1d4 + 2", -3), "1d4\u{2212}1");
        assert_eq!(add_flat("1d8-1", 2), "1d8+1");
        assert_eq!(add_flat("7", 1), "8");
        let sickle = RollLink::D20 {
            what: D20::Attack,
            bonus: 3,
            label: "Scorching Sickle".into(),
            damage: vec![
                DamagePart {
                    dice: "1d6+2".into(),
                    kind: Some("Slashing".into()),
                    when: None,
                },
                DamagePart {
                    dice: "1d6".into(),
                    kind: Some("Fire".into()),
                    when: None,
                },
            ],
        };
        // iter-19-R-FT3: the numbers Splat rolls, with the printed ones kept for hover.
        assert_eq!(
            tile_detail(&with_changes(&sickle, (1, 1))),
            "+4 · 1d6+3 slashing, 1d6 fire"
        );
        assert_eq!(with_changes(&sickle, (0, 0)), sickle);
        // The hover names both shortcuts and the source menu.
        assert_eq!(
            hint(&sickle),
            "Roll 1d20 + 3: Scorching Sickle attack and damage. Shift: advantage. Ctrl: disadvantage. Right-click or Shift+F10 for more."
        );
        // `make` rolls the same: the bonus, and the damage change on the first part.
        let mut random = Random::controlled([10, 1, 1]);
        let outcome = make("Guard", &sickle, Mode::Normal, (1, 1), None, &mut random).unwrap();
        assert_eq!(outcome.first.unwrap().total, 14);
        assert_eq!(outcome.damage.unwrap().total, 1 + 2 + 1 + 1);
        // A part that takes the first one's place shows the change too, as it rolls with it.
        let charge = RollLink::D20 {
            what: D20::Attack,
            bonus: 3,
            label: "Gore".into(),
            damage: vec![
                DamagePart {
                    dice: "1d6+2".into(),
                    kind: Some("Piercing".into()),
                    when: None,
                },
                DamagePart {
                    dice: "2d6+2".into(),
                    kind: Some("Piercing".into()),
                    when: Some(dice_text::When {
                        text: "if the attack roll had Advantage".into(),
                        instead: true,
                    }),
                },
            ],
        };
        assert_eq!(
            tile_detail(&with_changes(&charge, (0, 1))),
            "+3 · 1d6+3 piercing, or 2d6+3 piercing"
        );
        let mut random = Random::controlled([10, 10, 1, 1]);
        let outcome = make("Goat", &charge, Mode::Advantage, (0, 1), None, &mut random).unwrap();
        assert_eq!(outcome.damage.unwrap().total, 1 + 1 + 2 + 1);
    }

    #[test]
    fn a_tile_says_where_its_action_lands() {
        let facts = |text: &str| chips(text).first().and_then(tile_facts).unwrap_or_default();
        assert_eq!(
            facts("Bite. Melee Attack Roll: +4, reach 5 ft. Hit: 7 (2d4 + 2) Piercing damage."),
            "Reach 5 ft"
        );
        // A book may print the parts' labels in italics; the tile reads the same.
        let italic =
            "Bite. *Melee Attack Roll:* +4, reach 5 ft. *Hit:* 7 (2d4 + 2) Piercing damage.";
        assert_eq!(chips(italic)[0].label, "Bite +4");
        assert_eq!(facts(italic), "Reach 5 ft");
        let italic_save = "Burst. *Dexterity Saving Throw:* DC 12, each creature in a 10-foot Emanation. *Failure:* 7 (2d6) Fire damage. *Success:* Half damage.";
        assert_eq!(facts(italic_save), "10-ft emanation · half on a success");
        // A line gives its length first.
        assert_eq!(
            facts(
                "Lightning Breath. Dexterity Saving Throw: DC 19, each creature in a 90-foot-long, 5-foot-wide Line. Failure: 55 (10d10) Lightning damage. Success: Half damage."
            ),
            "90-ft line, 5 ft wide · half on a success"
        );
        assert_eq!(
            facts(
                "Longbow. Ranged Attack Roll: +4, range 150/600 ft. Hit: 6 (1d8 + 2) Piercing damage."
            ),
            "Range 150/600 ft"
        );
        assert_eq!(
            facts(
                "Dagger. Melee or Ranged Attack Roll: +4, reach 5 ft. or range 20/60 ft. Hit: 4 (1d4 + 2) Piercing damage."
            ),
            "Reach 5 ft · range 20/60 ft"
        );
        assert_eq!(
            facts(
                "Ember Burst. Dexterity Saving Throw: DC 12, each creature in a 10-foot Emanation originating from the cultist. Failure: 7 (2d6) Fire damage. Success: Half damage."
            ),
            "10-ft emanation · half on a success"
        );
        assert_eq!(
            facts(
                "Fire Breath. The dragon exhales fire in a 15-foot cone. Each creature in that area must make a DC 13 Dexterity saving throw, taking 22 (4d10) fire damage on a failed save, or half as much damage on a successful one."
            ),
            "15-ft cone · half on a success"
        );
        assert_eq!(
            facts(
                "Fireball. Each creature in a 20-foot-radius Sphere must make a DC 15 Dexterity saving throw, taking 28 (8d6) fire damage on a failed save, or half as much damage on a successful one."
            ),
            "20-ft-radius sphere · half on a success"
        );
        // Feet that are no area, and a save with no half, say nothing they do not know.
        assert_eq!(
            facts(
                "Charge. If the goat moved 20+ feet straight toward a target, it takes 7 (2d6) damage."
            ),
            ""
        );
    }

    #[test]
    fn a_check_has_no_natural_mark() {
        let link = RollLink::D20 {
            what: D20::Save,
            bonus: 2,
            label: "Dexterity".into(),
            damage: Vec::new(),
        };
        let rolled = roll(
            "Goblin",
            &link,
            Mode::Normal,
            0,
            &mut Random::controlled([20]),
        )
        .unwrap();
        assert_eq!(rolled.natural_words(), None);
        assert_eq!(rolled.headline(), "22 Dexterity save");
    }
}
