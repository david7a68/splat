//! Rolls during a run, as in a tactics game. A tile in the stat block or sheet arms its
//! action, and the panel stays on the actor while it is armed. Each row then shows the chance
//! to hit it. A click on a row targets it: a creature's attack rolls with its damage, which
//! goes into Amount for that row, and Enter applies it. A player rolls their own dice, so a
//! party member's attack only targets the row and the DM types what the player says. A save
//! adds each clicked row as a target and rolls its save, shown where the row's AC is. A roll
//! changes no participant by itself: it goes to the Log, and Undo keeps it.
use super::{Command, FocusTarget, Phase, Run, fight::InspirationMove};
use crate::rolls::{
    self, ArmedAction, ArmedView, Ask, Chip, Mode, Outcome, Rolled, SpellOccurrence,
};
use splat::content::Entry;
use splat::content::dice_text::{self, D20, DamagePart, OnSave, RollLink, When};
use splat::content::inspiration::Inspiration;
use splat::execution::dice::Random;
use std::collections::BTreeMap;

/// Who last set Amount. A new roll replaces a copied result, never a manual edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AmountSource {
    #[default]
    Action,
    Typed,
    Copied,
}

/// An armed action: whose, which, and how its d20 rolls.
#[derive(Clone, Debug)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Armed {
    pub actor: usize,
    pub link: RollLink,
    occurrence: Option<SpellOccurrence>,
    concentration: Option<Concentration>,
    pub mode: Mode,
    /// The actor expends inspiration for advantage on the roll made for them.
    pub inspired: bool,
    /// A save's damage, once rolled: the total before any half.
    pub damage: Option<i64>,
    /// That damage by type, for each target's defences (`Run::defence`).
    kinds: Vec<(i64, Option<String>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Concentration {
    Ready,
    Cast,
}

impl Armed {
    fn pending_attack(&self, row: usize) -> bool {
        self.concentration == Some(Concentration::Ready)
            && matches!(
                self.link,
                RollLink::D20 {
                    what: D20::Attack,
                    ..
                }
            )
            && self.can_target(row)
    }

    fn can_target(&self, row: usize) -> bool {
        self.actor != row || matches!(self.link, RollLink::SaveDc { .. })
    }
}

/// A save can come from the table without inventing a d20 total.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Save {
    #[default]
    Pending,
    Roll(i64),
    Manual(bool),
}

impl Save {
    fn made(self, dc: i64) -> Option<bool> {
        match self {
            Self::Pending => None,
            Self::Roll(total) => Some(total >= dc),
            Self::Manual(made) => Some(made),
        }
    }
}

/// When a target has no half mark, its save can still prevent damage or need a ruling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Share {
    #[default]
    Decide,
    Full,
    Zero,
    /// The DM chose this amount after the save and the target’s defences.
    Defended(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct TargetSave {
    result: Save,
    share: Share,
}

/// A save as it stood when its damage step applied: the armed save with its damage rolled,
/// each creature's save, the dock's targets and halves, and Amount. The page keys it by step id
/// to resume the cast on Undo. It never enters a fight snapshot.
#[derive(Clone, Debug)]
pub struct Cast {
    armed: Armed,
    saves: BTreeMap<usize, TargetSave>,
    selected: usize,
    also: std::collections::BTreeSet<usize>,
    halved: std::collections::BTreeSet<usize>,
    amount: String,
    /// The source of Amount before applying damage.
    amount_source: AmountSource,
    /// The rows' own words then, such as `No damage · see the text`.
    badges: BTreeMap<usize, Badge>,
}

/// Sync review must leave the dock idle. A cast is tied to this turn and
/// these exact participants, even if an arrival later reuses a row number.
pub(super) struct Interrupted {
    cast: Cast,
    round: u64,
    turn: usize,
    owners: Vec<(usize, String)>,
}

/// Where a row's roll words come from (`row_badge_source`).
enum BadgeSource<'a> {
    Badge(&'a Badge),
    Words(String),
    Chance(i64),
}

/// What a row shows from the current action, and, for a rolled attack, the dice and run change
/// of that roll: the detail lives in the badge that shows its result, so replacing, clearing or
/// removing the badge ends it too.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Badge {
    takeover: Option<Mode>,
    pub words: String,
    pub detail: Option<String>,
    /// An attack's rolled damage by type, for the row's defences (`Run::defence`).
    pub kinds: Vec<(i64, Option<String>)>,
}

impl From<String> for Badge {
    fn from(words: String) -> Self {
        Self {
            words,
            takeover: None,
            detail: None,
            kinds: Vec::new(),
        }
    }
}

/// What a target's defences make of typed damage: their words, `Resists fire`, and the
/// damage after them. A defence with words that limit it (`from magic weapons`) may not hold,
/// so the damage without it is `otherwise`: the row shows both, and the DM decides
/// (`Run::defence`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defended {
    pub words: String,
    pub damage: i64,
    pub otherwise: Option<i64>,
}

impl Defended {
    /// The damage the row shows: one number, or both when a limited defence may not hold.
    pub fn amounts(&self) -> String {
        match self.otherwise {
            Some(otherwise) => format!("{} or {otherwise}", self.damage),
            None => self.damage.to_string(),
        }
    }

    fn choices(&self, save: bool) -> Vec<(String, RowChoice)> {
        let where_to = if save { "for this target" } else { "in Amount" };
        match self.otherwise {
            Some(otherwise) => vec![
                (
                    format!("Use {} {where_to}: it holds", self.damage),
                    RowChoice::Defended(self.damage),
                ),
                (
                    format!("Use {otherwise} {where_to}: it does not"),
                    RowChoice::Defended(otherwise),
                ),
            ],
            None => vec![(
                format!("Use {} {where_to}", self.damage),
                RowChoice::Defended(self.damage),
            )],
        }
    }
}

/// What `entry`'s defences (`creature_filter::defences`, the one reader the filters use too)
/// make of damage by type: immune gives 0, resistance halves, vulnerability doubles. None
/// when no defence names a type of this damage.
fn defended(entry: &Entry, kinds: &[(i64, Option<String>)]) -> Option<Defended> {
    use splat::content::creature_filter::{Defence, Facet, defences};
    let defences = defences(entry);
    // The damage with the limited defences holding (`limited`) or not; the words name each
    // defence that changed it.
    let total = |limited: bool, words: &mut Vec<String>| -> i64 {
        kinds
            .iter()
            .map(|(amount, kind)| {
                let mut amount = (*amount).max(0);
                let Some(kind) = kind else {
                    return amount;
                };
                let find = |facet: Facet| {
                    defences
                        .iter()
                        .filter(|defence| {
                            defence.facet == facet
                                && defence.damage()
                                && defence.kind.eq_ignore_ascii_case(kind)
                                && (limited || defence.limit.is_none())
                        })
                        .min_by_key(|defence| defence.limit.is_some())
                };
                let kind = kind.to_lowercase();
                let mut say = |verb: &str, defence: &Defence| {
                    let said = match &defence.limit {
                        Some(limit) => format!("{verb} {kind} {limit}"),
                        None => format!("{verb} {kind}"),
                    };
                    if !words.contains(&said) {
                        words.push(said);
                    }
                };
                if let Some(defence) = find(Facet::Immunities) {
                    amount = 0;
                    say("immune to", defence);
                } else {
                    if let Some(defence) = find(Facet::Resistances) {
                        amount /= 2;
                        say("resists", defence);
                    }
                    if let Some(defence) = find(Facet::Vulnerabilities) {
                        amount *= 2;
                        say("vulnerable to", defence);
                    }
                }
                amount
            })
            .sum()
    };
    let mut words = Vec::new();
    let damage = total(true, &mut words);
    let otherwise = total(false, &mut Vec::new());
    let words = words.join(", ");
    let mut letters = words.chars();
    let first = letters.next()?;
    Some(Defended {
        words: first.to_uppercase().chain(letters).collect(),
        damage,
        otherwise: (otherwise != damage).then_some(otherwise),
    })
}

/// A target that waits for the DM to say which damage condition holds, as in `if the goat
/// moved 20+ feet straight toward the target`. Each choice is its words and its damage.
#[derive(Clone, Debug)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Asking {
    pub row: usize,
    pub mode: Mode,
    pub inspired: bool,
    /// What the DM is asked, such as `If the goat moved 20+ feet …?`
    pub question: String,
    pub choices: Vec<(String, Vec<DamagePart>)>,
}

/// A question for the DM, and its choices of damage.
type Question = (String, Vec<(String, Vec<DamagePart>)>);

/// The last roll the run made for a player, of which their inspiration can reroll one die.
#[derive(Clone, Debug)]
#[cfg_attr(test, derive(PartialEq))]
pub struct Reroll {
    pub actor: usize,
    /// The row that shows the result: the target, or the actor for a check.
    pub shown: usize,
    pub outcome: Outcome,
    /// The save whose damage this is, rolled once for all of these targets.
    pub save: Option<(Armed, Vec<usize>)>,
}

/// A row as it appeared when its controls were drawn. Each run, step and Undo
/// gets a fresh revision, so neither a row nor a counter slot can be reused by
/// a pending press. Changing the selection alone leaves the press on its owner.
#[derive(Clone, Copy, Debug)]
pub struct ShownRow {
    revision: crate::design::memo::Revision,
    index: usize,
}

impl ShownRow {
    pub fn resolve(self, run: &Run) -> Option<usize> {
        (self.revision == run.fight.revision().revision()).then_some(self.index)
    }
}

/// A menu action carries its own row. The caller cannot supply a different one.
#[derive(Clone, Debug)]
pub struct RowAction {
    row: ShownRow,
    choice: RowChoice,
}

type Items = Vec<(String, RowAction)>;

pub enum RowMenu {
    Question(String, Items),
    Sections(Vec<(String, Items)>),
}

impl RowAction {
    pub fn press(&self, run: &mut Run) {
        if let Some(row) = self.row.resolve(run) {
            run.row_choice(row, self.choice.clone());
        }
    }

    pub fn is_counter(&self) -> bool {
        matches!(
            self.choice,
            RowChoice::Spend(_) | RowChoice::Recharge(_) | RowChoice::Refill(_)
        )
    }

    pub fn spoken(&self, name: &str, heading: &str, words: &str) -> Option<String> {
        let subject = match self.choice {
            _ if self.is_counter() => name,
            RowChoice::Save(_) | RowChoice::ConcSave(_) | RowChoice::Hit(_) => heading,
            _ => return None,
        };
        Some(format!("{subject} · {words}"))
    }
}

/// What a row's right-click menu chose.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum RowChoice {
    /// Roll the armed action against the row, or the row's save, this way.
    Roll(Mode, bool),
    Hit(bool),
    Save(bool),
    Share(Share),
    /// The damage of this choice, for the asking row.
    Damage(usize),
    /// Reroll this die of the row's result with inspiration.
    Reroll(rolls::Die),
    /// Close the question without rolling.
    Cancel,
    /// Record the row's pending concentration save: made, or failed.
    ConcSave(bool),
    /// Roll the row's pending concentration save with its Constitution save bonus, and
    /// record it (`Run::roll_conc_save`).
    ConcRoll,
    /// Use the damage after the row’s defences for this target (`Run::defence`).
    Defended(i64),
    /// A counter of the row, by its place in its conditions: the same commands as the
    /// counter's own press on the row.
    Spend(usize),
    Recharge(usize),
    Refill(usize),
}

/// Damage that needs the DM’s ruling before it goes into Amount. The dock withdraws
/// the offer on a change of targets, an amount edit, a step, a roll or an Undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitOffer {
    /// The attacked participant's key.
    pub key: String,
    pub damage: i64,
    reason: &'static str,
}

#[path = "rolling/machine.rs"]
mod machine;
use machine::Action;
pub(super) use machine::{Dock, Move};
#[cfg(test)]
use machine::{DockState, Menu};

impl Run {
    pub fn amount(&self) -> &str {
        &self.dock.amount
    }
    /// Only a prefix the DM typed can belong to a word in Notes.
    pub fn take_note_prefix(&mut self) -> String {
        if self.dock.amount_source != AmountSource::Typed {
            return String::new();
        }
        let mut amount = String::new();
        self.dock.step(Move::TakeAmount(&mut amount));
        amount
    }
    pub fn armed(&self) -> Option<&Armed> {
        match &self.dock.action {
            Action::Idle => None,
            Action::Armed(a) | Action::Question(a, ..) => Some(a),
        }
    }
    pub fn asking(&self) -> Option<&Asking> {
        match &self.dock.action {
            Action::Question(_, q, _) => Some(q),
            _ => None,
        }
    }

    /// The damage the dock offers, `10 damage if it hits`, while the attacked participant is the
    /// only target and Amount is empty.
    pub fn hit_offer(&self) -> Option<&HitOffer> {
        self.dock.hit_offer.as_ref().filter(|offer| {
            self.page.also().is_empty()
                && self.dock.amount.is_empty()
                && self
                    .fight
                    .rows()
                    .get(self.page.selected())
                    .is_some_and(|p| p.key == offer.key)
        })
    }

    /// Amount's words as the DM edited them: the one path for an edit, which ends the offer.
    pub fn edit_amount(&mut self, words: String) {
        // An edit for one save target replaces its share. Removing a different
        // target never counts as an edit, so a typed group total keeps its marks.
        let row = self.page.selected();
        if self.dock.amount != words
            && self.page.also().is_empty()
            && self.takes_half(row)
            && self.save_caster().is_some()
            && super::dock::Amount::read(&words)
                .ok()
                .and_then(super::dock::Amount::damage)
                .is_some()
        {
            self.page.mark_half(row, false);
        }
        self.dock.step(Move::Edit(words));
    }

    /// Only damage can be copied. Checks, attack totals and
    /// recharge rolls do not describe an amount of damage.
    pub fn copyable_roll(&self) -> Option<i64> {
        let roll = self.card_roll()?;
        (self.dock.amount.is_empty()
            && self.armed().is_none()
            && roll.total > 0
            && matches!(roll.link, RollLink::Damage { .. }))
        .then_some(roll.total)
    }

    pub fn copy_roll(&mut self, total: i64, target: ShownRow) {
        if let Some(row) = target.resolve(self)
            && self.copyable_roll() == Some(total)
        {
            self.select(row);
            self.dock.step(Move::Copy(total));
            self.page.focus = Some(FocusTarget::Amount);
        }
    }

    pub(super) fn forget_copy(&mut self) {
        self.dock.step(Move::ForgetCopy);
    }

    /// Tests only: offer this damage on the selected row, as a short attack would.
    #[cfg(any(test, feature = "test-support"))]
    pub fn offer_for_test(&mut self, damage: i64) {
        let key = self.fight.rows()[self.page.selected()].key.clone();
        self.dock.step(Move::Offer(HitOffer {
            key,
            damage,
            reason: "Below AC",
        }));
    }

    /// Put the offered damage in Amount, for Enter or Damage to apply.
    pub fn take_hit_offer(&mut self) {
        if let Some(damage) = self.hit_offer().map(|offer| offer.damage) {
            self.dock.step(Move::TakeOffer(damage));
            self.page.focus = Some(FocusTarget::Amount);
        }
    }
}

/// `link` with this damage in place of its own.
fn with_damage(link: &RollLink, parts: Vec<DamagePart>) -> RollLink {
    match link.clone() {
        RollLink::D20 {
            what, bonus, label, ..
        } => RollLink::D20 {
            what,
            bonus,
            label,
            damage: parts,
        },
        RollLink::Damage { label, .. } => RollLink::Damage { label, parts },
        other => other,
    }
}

/// The damage parts of an attack, a save or a damage roll.
fn damage_of(link: &RollLink) -> &[DamagePart] {
    match link {
        RollLink::D20 { damage, .. } | RollLink::SaveDc { damage, .. } => damage,
        RollLink::Damage { parts, .. } => parts,
        RollLink::Dice { .. } => &[],
    }
}

/// `2d6+2 bludgeoning`, for a choice in the question.
fn parts_words(parts: &[DamagePart]) -> String {
    if parts.is_empty() {
        return "no dice".to_owned();
    }
    rolls::parts_text(parts)
}

/// Why nothing rolls once the encounter has ended.
const ENDED: &str = "This encounter has ended. Undo the ending to continue.";

/// A save bonus from a stat block: its Save value, or else its ability modifier.
pub(super) fn save_bonus(entry: &Entry, ability: &str) -> Option<i64> {
    let ability = ability.to_lowercase();
    entry
        .stat(&format!("save_{ability}"))
        .or_else(|| entry.stat(&ability).map(|score| (score - 10).div_euclid(2)))
}

/// The armed hint for an attack the run rolls.
const ROLL_HINT: &str = "Click a target to roll against it. Enter applies Amount. Escape stops.";
/// The armed hint for a player's attack: the player rolls, the DM types the damage.
const PLAYER_HINT: &str = "Click a target, then type the player’s damage. Escape stops.";

fn mode_words(mode: Mode) -> Option<&'static str> {
    match mode {
        Mode::Advantage => Some("advantage"),
        Mode::Disadvantage => Some("disadvantage"),
        Mode::Normal | Mode::Critical => None,
    }
}

/// The damage `command` gives each row: one amount, or each target's own.
pub(crate) fn damage_shares(command: &Command) -> Vec<(usize, i64)> {
    match command {
        Command::Damage(row, amount) => vec![(*row, *amount)],
        Command::Several(commands) | Command::FromSheets(commands) => {
            commands.iter().flat_map(damage_shares).collect()
        }
        _ => Vec::new(),
    }
}

// Natural 1 and 20 keep even the most extreme chances strictly between 0 and 100.
fn chance_words(percent: i64) -> String {
    match percent {
        0 => "<1%".into(),
        100 => ">99%".into(),
        _ => format!("{percent}%"),
    }
}

/// The chance that d20 + `bonus` meets `armor`, as a whole percent. A natural 1 always
/// misses and a natural 20 always hits; advantage rolls twice and keeps the higher.
pub(crate) fn hit_chance(bonus: i64, armor: i64, mode: Mode) -> i64 {
    let faces = (21 - (armor - bonus)).clamp(1, 19) as f64;
    let one = faces / 20.0;
    let chance = match mode {
        Mode::Advantage => 1.0 - (1.0 - one) * (1.0 - one),
        Mode::Disadvantage => one * one,
        Mode::Normal | Mode::Critical => one,
    };
    (chance * 100.0).round() as i64
}

impl Run {
    /// A tile or a number in a participant's stat block or sheet. An action arms; a check,
    /// a save, a skill or plain dice rolls at once and shows on the actor's row.
    pub fn roll_link(&mut self, ask: Ask) {
        let Some(actor) = self.existing(ask.roller) else {
            return;
        };
        let inspired = ask.inspired && self.can_buy_advantage(actor);
        // Inspiration's advantage is for one roll, so it is not the action's own mode. Without
        // inspiration to pay for it, there is none.
        let mode = if ask.inspired { Mode::Normal } else { ask.mode };
        let result = match &ask.link {
            RollLink::Damage { parts, .. }
                if ask.intent == rolls::Intent::Number && parts.len() == 1 =>
            {
                self.roll_alone(actor, &ask.link, mode, inspired)
            }
            RollLink::D20 {
                what: D20::Attack,
                damage,
                ..
            } if ask.intent == rolls::Intent::Number && damage.is_empty() => {
                self.roll_alone(actor, &ask.link, mode, inspired)
            }
            RollLink::D20 {
                what: D20::Attack, ..
            }
            | RollLink::SaveDc { .. }
            | RollLink::Damage { .. } => {
                self.arm(actor, ask.link, ask.occurrence, mode, inspired);
                Ok(())
            }
            RollLink::D20 { .. } | RollLink::Dice { .. } => {
                self.roll_alone(actor, &ask.link, mode, inspired)
            }
        };
        if let Err(error) = result {
            self.error = Some(error);
        }
    }

    /// The row, if it is still in the run.
    pub fn existing(&self, row: Option<usize>) -> Option<usize> {
        row.filter(|row| *row < self.fight.rows().len())
    }

    /// The one way a spell tile marks concentration, with a roll or without (its Cast): the
    /// caster now concentrates on `spell`, as a step of its own with a Log line and Undo. A
    /// spell it concentrated on before ends, with the saves owed for it; the same spell again
    /// is no step. Only in combat.
    pub fn concentrate_on(&mut self, caster: usize, spell: &str) {
        if let Some(command) = self.concentration_command(caster, spell) {
            self.run_command(command);
        }
    }

    fn concentration_command(&self, caster: usize, spell: &str) -> Option<Command> {
        let p = self.fight.rows().get(caster)?;
        (self.fight.state().phase == Phase::Running && p.conc_spell() != Some(spell))
            .then(|| Command::Concentrate(caster, spell.to_owned()))
    }

    /// Arming and cancelling are free. A roll or a DM’s ruling commits the cast.
    fn cast_armed_spell(&mut self) {
        if let Some(armed) = self.armed()
            && armed.concentration == Some(Concentration::Ready)
        {
            if let Some(command) =
                self.concentration_command(armed.actor, rolls::link_label(&armed.link))
                && !self.try_command(command)
            {
                return;
            }
            self.dock.step(Move::Cast);
        }
    }

    /// A physical attack may first become definite when the DM applies damage.
    /// Stage the two changes together so a refusal or Undo applies to both.
    pub(super) fn apply_amount(&mut self, command: Command) -> Result<(), String> {
        if let Command::Damage(row, _) = &command
            && self.dock.amount_source == AmountSource::Typed
            && let Some(armed) = self.armed().filter(|a| a.pending_attack(*row))
        {
            let cast = self.concentration_command(armed.actor, rolls::link_label(&armed.link));
            self.apply(match cast {
                Some(cast) => Command::Several(vec![cast, command]),
                None => command,
            })?;
            self.dock.step(Move::Cast);
            Ok(())
        } else {
            self.apply(command)
        }
    }

    /// Arm an action. Its rows' results from before go.
    pub fn arm(
        &mut self,
        actor: usize,
        link: RollLink,
        occurrence: Option<SpellOccurrence>,
        mode: Mode,
        inspired: bool,
    ) {
        self.interrupted = None;
        self.fight.clear_roll_results();
        if self.page.selected() != actor {
            self.select(actor);
        }
        // A new effect never spends the previous effect’s Amount on its targets.
        if self.armed().is_some() || matches!(link, RollLink::SaveDc { .. }) {
            self.clear_targets();
            self.dock.step(Move::Aim);
        }
        self.forget_copy();
        let concentration = occurrence.and_then(|occurrence| {
            let required = if let Some(record) = self.actor_sheet(actor) {
                crate::party::sheet_concentration(record, occurrence)
            } else {
                self.chips(actor)
                    .iter()
                    .any(|chip| chip.spell_occurrence == Some(occurrence) && chip.concentration)
            };
            required.then_some(Concentration::Ready)
        });
        self.dock.step(Move::Arm(Armed {
            concentration,
            actor,
            link,
            occurrence,
            mode,
            inspired,
            damage: None,
            kinds: Vec::new(),
        }));
    }

    /// Stop the armed action. Its rows' results stay until the next action or turn.
    pub fn disarm(&mut self) {
        if self.save_caster().is_some() {
            self.end_cast();
            return;
        }
        self.dock.step(Move::Disarm);
    }

    /// A check, a save, a skill or dice: rolled now, shown on the actor's row.
    pub fn roll_alone(
        &mut self,
        actor: usize,
        link: &RollLink,
        mode: Mode,
        inspired: bool,
    ) -> Result<(), String> {
        let who = self.fight.rows()[actor].shown_name();
        let mode = if inspired { Mode::Advantage } else { mode };
        let outcome = self.record(
            |random| rolls::make(&who, link, mode, (0, 0), None, random),
            |outcome: &Outcome| spent_lines(&who, inspired, outcome.lines()),
        )?;
        if inspired {
            self.spend_inspiration(actor);
        }
        if let Some(first) = outcome.first.as_ref().or(outcome.damage.as_ref()) {
            self.standalone = Some(super::dock::StandaloneRoll::Card {
                key: self.fight.rows()[actor].key.clone(),
                roll: first.clone(),
            });
            self.dock.step(Move::Badge(actor, first.headline().into()));
        }
        self.keep_for_reroll(actor, actor, outcome, None);
        Ok(())
    }

    pub(super) fn settle_spent_inspiration(&mut self) {
        if self.fight.settle_spent_inspiration() {
            self.changed();
        }
    }

    /// True when this row's character has inspiration they can expend now.
    pub(super) fn has_inspiration(&self, row: usize) -> bool {
        if self.inspiration.is_none()
            || !self.player(row)
            || self
                .fight
                .spent_inspiration()
                .contains(&self.fight.rows()[row].key)
        {
            return false;
        }
        match self
            .fight
            .syncs()
            .get(&row)
            .and_then(|sync| sync.values().get("inspiration"))
        {
            Some(group) => group["inspiration"] == true,
            None => self.sheet_inspiration.get(&row) == Some(&true),
        }
    }

    /// What a read of a character's sheet says about their inspiration. A sheet that shows
    /// none has caught up with what the run spent.
    pub(super) fn note_sheet_inspiration(&mut self, row: usize, has: bool) {
        self.sheet_inspiration.insert(row, has);
        if !has && self.fight.inspiration_step(InspirationMove::Confirmed(row)) {
            self.changed();
        }
    }

    /// True when this row's character can expend inspiration for advantage before a roll:
    /// only by a rule that says so, and only if they have it.
    pub fn can_buy_advantage(&self, row: usize) -> bool {
        self.inspiration == Some(Inspiration::Advantage) && self.has_inspiration(row)
    }

    /// The character expends inspiration. The run remembers it until their sheet shows none:
    /// a synced sheet is sent it now, or when its sync next can take it.
    pub(super) fn spend_inspiration(&mut self, row: usize) {
        self.fight.inspiration_step(InspirationMove::Spend(row));
        self.changed();
        self.settle_spent_inspiration();
    }

    /// Keep a roll made for a player for a reroll, by a rule that rerolls after the roll.
    pub(super) fn keep_for_reroll(
        &mut self,
        actor: usize,
        shown: usize,
        outcome: Outcome,
        save: Option<(Armed, Vec<usize>)>,
    ) {
        let mut kept = (self.inspiration == Some(Inspiration::Reroll)
            && self.has_inspiration(actor))
        .then_some(Reroll {
            actor,
            shown,
            outcome,
            save,
        });
        self.dock.step(Move::KeepReroll(&mut kept));
    }

    /// Reroll one die of the kept roll with inspiration. The new die stands.
    pub(super) fn reroll_with_inspiration(&mut self, die: rolls::Die) -> Result<(), String> {
        let mut kept = None;
        self.dock.step(Move::TakeReroll(&mut kept));
        let Some(kept) = kept else {
            return Ok(());
        };
        if !self.has_inspiration(kept.actor) || !self.reroll_stands(&kept) {
            return Ok(());
        }
        let who = self.fight.rows()[kept.actor].shown_name();
        let changes = self.changes(kept.actor);
        let (outcome, ..) = self.record(
            |random| rolls::reroll(&who, &kept.outcome, die, changes, random),
            |(outcome, old, new): &(Outcome, i64, i64)| {
                let mut lines = vec![format!(
                    "{who} expends inspiration to reroll a die: {old} becomes {new}."
                )];
                // Only what the new die changed is said again.
                let changed = |new: &Option<Rolled>, old: &Option<Rolled>| {
                    new.as_ref().filter(|_| new != old).map(Rolled::line)
                };
                lines.extend(changed(&outcome.first, &kept.outcome.first));
                lines.extend(changed(&outcome.damage, &kept.outcome.damage));
                lines
            },
        )?;
        self.spend_inspiration(kept.actor);
        if kept.save.is_some() {
            self.show_save_damage(&outcome);
        } else if kept.shown != kept.actor {
            self.show_attack(kept.shown, &outcome);
        } else if let Some(first) = outcome.first.as_ref().or(outcome.damage.as_ref()) {
            if let Some(super::dock::StandaloneRoll::Card { key, roll }) = &mut self.standalone
                && *key == self.fight.rows()[kept.actor].key
                && Some(&*roll) == kept.outcome.first.as_ref().or(kept.outcome.damage.as_ref())
            {
                *roll = first.clone();
            }
            self.dock
                .step(Move::Badge(kept.shown, first.headline().into()));
        }
        Ok(())
    }

    /// True while a kept roll is still about what the dock shows. A save's damage is one roll
    /// for its targets: it stands only while that save is armed against the same rows.
    pub(super) fn reroll_stands(&self, kept: &Reroll) -> bool {
        let Some((save, targets)) = &kept.save else {
            return true;
        };
        self.armed()
            .is_some_and(|armed| armed.actor == save.actor && armed.link == save.link)
            && self.sorted_save_targets() == *targets
    }

    /// The save's targets, in row order.
    pub(super) fn sorted_save_targets(&self) -> Vec<usize> {
        let mut rows = self.targets();
        rows.sort_unstable();
        rows
    }

    /// A run's change to the actor's attack and damage, from its encounter or group.
    pub fn changes(&self, actor: usize) -> (i64, i64) {
        self.fight.changes(actor)
    }

    /// Roll on the run's dice, and write the Log lines in every Undo step too, so Undo keeps
    /// them and the dice never repeat.
    pub fn record<T>(
        &mut self,
        roll: impl FnOnce(&mut Random) -> Result<T, String>,
        lines: impl Fn(&T) -> Vec<String>,
    ) -> Result<T, String> {
        if self.ended() {
            return Err(ENDED.into());
        }
        let mut random = self.fight.state().random.clone();
        let made = roll(&mut random)?;
        self.forget_copy();
        self.fight.record_roll(random, lines(&made));
        self.dock.step(Move::Withdraw);
        // A roll is no step: its lines are in every kept state, and no file's bytes from
        // before hold them.
        self.changed();
        self.error = None;
        Ok(made)
    }

    /// The panel's participant: the armed actor while an action is armed.
    pub fn panel_row(&self) -> usize {
        self.armed()
            .map(|armed| armed.actor)
            .filter(|row| *row < self.fight.rows().len())
            .unwrap_or(self.page.selected())
    }

    /// True for a party member, whose player rolls their own dice.
    pub fn player(&self, row: usize) -> bool {
        self.fight.player(row)
    }

    /// A click on a row while an action is armed: the row becomes its target.
    /// Returns false when nothing is armed, so the click selects as usual.
    pub fn target(&mut self, row: usize, mode: Option<Mode>) -> bool {
        let Some(armed) = self.armed().cloned() else {
            return false;
        };
        if !armed.can_target(row) {
            return true;
        }
        self.dock.step(Move::Ask(None));
        let mode = mode.unwrap_or(armed.mode);
        let result = match &armed.link {
            RollLink::SaveDc { ability, .. } => {
                self.toggle_save_target(row, ability, mode);
                Ok(())
            }
            _ if self.player(armed.actor) => {
                // The player says the numbers; the DM types the damage.
                self.aim(row);
                self.dock.step(Move::Badge(
                    row,
                    Badge {
                        takeover: Some(mode),
                        ..Badge::from("Player rolls · type the damage".to_owned())
                    },
                ));
                Ok(())
            }
            link => self.attack(armed.actor, row, link, mode, false),
        };
        if let Err(error) = result {
            self.error = Some(error);
        }
        true
    }

    /// Ask the DM which damage condition holds, in a menu under the target's row; the page opens
    /// it once.
    fn ask(&mut self, asking: Option<Asking>) {
        self.dock.step(Move::Ask(asking));
    }

    /// Whether a question was just asked, so its menu opens now. Once per question.
    pub fn take_ask_menu(&mut self) -> bool {
        self.dock.step(Move::Show)
    }

    pub fn shown_row(&self, index: usize) -> ShownRow {
        ShownRow {
            revision: self.fight.revision().revision(),
            index,
        }
    }

    pub fn cancel_question(&mut self) {
        self.ask(None);
    }

    /// Only the open menu needs these choices. Bind each to the row that supplied it.
    pub fn row_menu(&self, index: usize) -> RowMenu {
        let row = self.shown_row(index);
        let bind = |(words, choice)| (words, RowAction { row, choice });
        if let Some(asking) = self.asking().filter(|asking| asking.row == index) {
            let choices = asking
                .choices
                .iter()
                .enumerate()
                .map(|(at, (words, _))| (words.clone(), RowChoice::Damage(at)))
                .chain([("Cancel".to_owned(), RowChoice::Cancel)])
                .map(bind)
                .collect();
            return RowMenu::Question(asking.question.clone(), choices);
        }
        RowMenu::Sections(
            self.row_menu_sections(index)
                .into_iter()
                .map(|(heading, items)| (heading, items.into_iter().map(bind).collect()))
                .collect(),
        )
    }

    /// What a row's right-click menu chose.
    pub(super) fn row_choice(&mut self, row: usize, choice: RowChoice) {
        let result = match choice {
            RowChoice::Cancel => {
                self.cancel_question();
                Ok(())
            }
            RowChoice::Reroll(die) => self.reroll_with_inspiration(die),
            RowChoice::Defended(damage) => {
                if self.save_caster().is_some() {
                    self.set_share(row, self.takes_half(row), Share::Defended(damage));
                } else {
                    self.dock.step(Move::Defended(damage));
                }
                self.page.focus = Some(FocusTarget::Amount);
                return;
            }
            RowChoice::ConcRoll => {
                self.roll_conc_save(row);
                self.follow_with_keyboard();
                return;
            }
            RowChoice::Spend(at) | RowChoice::Recharge(at) | RowChoice::Refill(at) => {
                self.run_command(match choice {
                    RowChoice::Spend(_) => Command::Spend(row, at),
                    RowChoice::Recharge(_) => Command::Recharge(row, at),
                    _ => Command::Refill(row, at),
                });
                self.follow_with_keyboard();
                return;
            }
            RowChoice::ConcSave(made) => {
                self.run_command(Command::ConcSave(row, made));
                // The menu closes: the keyboard goes back for the next number.
                self.follow_with_keyboard();
                return;
            }
            RowChoice::Damage(index) => {
                let mut question = None;
                self.dock.step(Move::TakeQuestion(&mut question));
                match question {
                    Some(asking) if asking.row == row => self.answer(asking, index),
                    _ => Ok(()),
                }
            }
            RowChoice::Hit(hit) => {
                if self.armed().is_some_and(|a| a.pending_attack(row)) {
                    self.cast_armed_spell();
                    if !hit || self.page.selected() != row {
                        self.aim(row);
                    }
                    let words = if hit {
                        "Hit · type the damage"
                    } else {
                        "Miss"
                    };
                    self.dock.step(Move::Badge(row, words.to_owned().into()));
                }
                Ok(())
            }
            RowChoice::Save(made) if self.save_caster().is_some() => {
                self.add_save_target(row);
                self.set_save(row, Save::Manual(made));
                Ok(())
            }
            RowChoice::Share(share) if self.save_caster().is_some() && self.is_target(row) => {
                self.set_share(row, false, share);
                Ok(())
            }
            RowChoice::Share(_) | RowChoice::Save(_) => return,
            RowChoice::Roll(mode, inspired) => {
                let Some(armed) = self.armed().cloned().filter(|armed| armed.can_target(row))
                else {
                    return;
                };
                self.dock.step(Move::Ask(None));
                match &armed.link {
                    // The menu rolls this row's save again, or makes it a target first.
                    // It never takes a target away.
                    RollLink::SaveDc { ability, .. } => {
                        self.add_save_target(row);
                        self.roll_save(row, ability, mode);
                        Ok(())
                    }
                    // For a player, the menu rolls for them.
                    link => {
                        let bought = inspired && self.can_buy_advantage(armed.actor);
                        // Advantage that inspiration cannot pay for is not given.
                        let mode = if inspired { Mode::Normal } else { mode };
                        self.attack(armed.actor, row, link, mode, bought)
                    }
                }
            }
        };
        if let Err(error) = result {
            self.error = Some(error);
        }
    }

    /// What a row's right-click menu offers now: each section is a heading and its choices.
    pub(super) fn row_menu_sections(&self, row: usize) -> Vec<(String, Vec<(String, RowChoice)>)> {
        let mut sections: Vec<(String, Vec<(String, RowChoice)>)> = Vec::new();
        if let Some(armed) = self.armed().filter(|armed| armed.can_target(row)) {
            let name = &self.fight.rows()[row].shown_name();
            let heading = match &armed.link {
                RollLink::SaveDc { label, ability, .. } => {
                    format!("{name}’s {ability} save against {label}")
                }
                link => format!("{} against {name}", rolls::link_label(link)),
            };
            let mut items = Vec::new();
            match &armed.link {
                RollLink::SaveDc {
                    ability, damage, ..
                } => {
                    if self.save_modifier(row, ability).is_some() {
                        for (words, mode, _) in rolls::mode_choices("Roll its save", false) {
                            items.push((words, RowChoice::Roll(mode, false)));
                        }
                    }
                    items.extend([
                        ("Save made".to_owned(), RowChoice::Save(true)),
                        ("Save failed".to_owned(), RowChoice::Save(false)),
                    ]);
                    if self.is_target(row) && (!damage.is_empty() || self.has_save_amount()) {
                        items.extend([
                            ("No damage".to_owned(), RowChoice::Share(Share::Zero)),
                            ("Full damage".to_owned(), RowChoice::Share(Share::Full)),
                        ]);
                    }
                }
                RollLink::D20 { .. } => {
                    let verb = if self.player(armed.actor) {
                        "Roll for them"
                    } else {
                        "Roll"
                    };
                    let inspired = self.can_buy_advantage(armed.actor);
                    for (words, mode, inspired) in rolls::mode_choices(verb, inspired) {
                        items.push((words, RowChoice::Roll(mode, inspired)));
                    }
                    if armed.pending_attack(row) {
                        items.extend([
                            ("Record hit".to_owned(), RowChoice::Hit(true)),
                            ("Record miss".to_owned(), RowChoice::Hit(false)),
                        ]);
                    }
                }
                _ => {}
            }
            if !items.is_empty() {
                sections.push((heading, items));
            }
        }
        // A save's damage is one roll for all of its targets, so each of their rows offers it.
        if let Some(kept) = self.dock.reroll.as_ref().filter(|kept| {
            let shown = match &kept.save {
                Some((_, targets)) => targets.contains(&row),
                None => kept.shown == row,
            };
            shown && self.reroll_stands(kept) && self.has_inspiration(kept.actor)
        }) {
            sections.push((
                "Inspiration: reroll one die".to_owned(),
                kept.outcome
                    .dice()
                    .into_iter()
                    .map(|(words, die)| (words, RowChoice::Reroll(die)))
                    .collect(),
            ));
        }
        if self.is_target(row)
            && (self.save_caster().is_some() || self.page.also().is_empty())
            && let Some(defended) = self.defence(row)
        {
            let choices = defended.choices(self.save_caster().is_some());
            sections.push((defended.words, choices));
        }
        // A concentration save that is due: the DM records how it went.
        if let Some(dc) = self.conc_save_dc(row) {
            let roll = self.conc_save_bonus(row).map(|bonus| {
                (
                    format!("Roll the save ({})", crate::design::signed(bonus)),
                    RowChoice::ConcRoll,
                )
            });
            let more = match self.fight.state().conc_saves_after(row) {
                0 => String::new(),
                1 => ", 1 more due after it".to_owned(),
                n => format!(", {n} more due after it"),
            };
            sections.push((
                format!("Concentration save, DC {dc}{more}"),
                roll.into_iter()
                    .chain([
                        ("Save made".to_owned(), RowChoice::ConcSave(true)),
                        (
                            "Save failed: concentration ends".to_owned(),
                            RowChoice::ConcSave(false),
                        ),
                    ])
                    .collect(),
            ));
        }
        // The row's counters, for the keyboard: each with the moves its state allows.
        let counters: Vec<(String, RowChoice)> = self
            .fight
            .rows()
            .get(row)
            .into_iter()
            .flat_map(|p| p.conditions.iter().enumerate())
            .flat_map(|(at, condition)| {
                let name = condition.name();
                match condition.time() {
                    Some(super::effect::Time::Uses { uses, left }) => [
                        (left > 0).then(|| {
                            (
                                format!("{name} · Spend one use ({left} of {uses} left)"),
                                RowChoice::Spend(at),
                            )
                        }),
                        (left < uses).then(|| (format!("Refill {name}"), RowChoice::Refill(at))),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                    Some(super::effect::Time::Recharge { spent: false, .. }) => {
                        vec![(format!("Mark {name} spent"), RowChoice::Recharge(at))]
                    }
                    Some(super::effect::Time::Recharge { spent: true, .. }) => vec![
                        (
                            format!("Roll the recharge of {name}"),
                            RowChoice::Recharge(at),
                        ),
                        (format!("Mark {name} ready"), RowChoice::Refill(at)),
                    ],
                    _ => Vec::new(),
                }
            })
            .collect();
        if !counters.is_empty() {
            sections.push((
                format!("{} · Counters", self.fight.rows()[row].shown_name()),
                counters,
            ));
        }
        sections
    }

    /// Whether a damage condition holds, when the run can tell: the roll's mode, or whether
    /// the target or the actor is Bloodied. `None` when only the DM knows.
    pub(super) fn condition_holds(
        &self,
        when: &When,
        mode: Mode,
        actor: usize,
        row: usize,
    ) -> Option<bool> {
        self.fight.condition_holds(when, mode, actor, row)
    }

    /// Whether a condition holds for every one of `rows`. `None` when the run cannot tell for
    /// one of them, or when they differ: one roll of damage cannot be both.
    pub(super) fn condition_holds_for(
        &self,
        when: &When,
        mode: Mode,
        actor: usize,
        rows: &[usize],
    ) -> Option<bool> {
        let mut answers = rows
            .iter()
            .map(|row| self.condition_holds(when, mode, actor, *row));
        let first = answers.next()??;
        answers.all(|answer| answer == Some(first)).then_some(first)
    }

    /// The question a target waits on: one choice without the unknown conditions, then one
    /// with each. `None` when the run can tell every condition, with the damage to roll.
    pub(super) fn damage_for(
        &self,
        link: &RollLink,
        mode: Mode,
        actor: usize,
        rows: &[usize],
    ) -> Result<Vec<DamagePart>, Question> {
        let parts = damage_of(link);
        let unknown: Vec<&When> = dice_text::conditions(parts)
            .into_iter()
            .filter(|when| self.condition_holds_for(when, mode, actor, rows).is_none())
            .collect();
        let settle = |yes: Option<&When>| {
            dice_text::resolve(parts, |when| {
                self.condition_holds_for(when, mode, actor, rows)
                    .unwrap_or(Some(when) == yes)
            })
        };
        if unknown.is_empty() {
            return Ok(settle(None));
        }
        // One condition is a yes or no; several are lettered in the question. The rule's `if`
        // goes: the condition is said as a statement, and the choices answer it.
        let sentence = |when: &When| {
            let text = when.text.trim();
            let mut words = text
                .get(..3)
                .filter(|start| start.eq_ignore_ascii_case("if "))
                .map_or(text, |_| &text[3..])
                .to_owned();
            if let Some(first) = words.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            words
        };
        let without = settle(None);
        if let [when] = unknown.as_slice() {
            let with = settle(Some(when));
            return Err((
                format!("{}:", sentence(when)),
                vec![
                    (format!("Yes · {}", parts_words(&with)), with),
                    (format!("No · {}", parts_words(&without)), without),
                ],
            ));
        }
        let mut question = vec!["Which applies?".to_owned()];
        let mut choices = Vec::new();
        for (at, when) in unknown.iter().enumerate() {
            let letter = char::from(b'A' + at as u8);
            question.push(format!("{letter}: {}", sentence(when)));
            let parts = settle(Some(when));
            choices.push((format!("{letter} · {}", parts_words(&parts)), parts));
        }
        choices.push((format!("None · {}", parts_words(&without)), without));
        Err((question.join("\n"), choices))
    }

    /// Roll the asking target with the chosen damage.
    pub fn answer(&mut self, asking: Asking, index: usize) -> Result<(), String> {
        let Some(armed) = self.armed().cloned() else {
            return Ok(());
        };
        let Some((_, parts)) = asking.choices.get(index) else {
            return Ok(());
        };
        if matches!(armed.link, RollLink::SaveDc { .. }) {
            return self.roll_save_damage(&armed, parts);
        }
        let link = with_damage(&armed.link, parts.clone());
        self.roll_attack(armed.actor, asking.row, &link, asking.mode, asking.inspired)
    }

    /// Make `row` the dock's only target, keeping the panel on the actor.
    pub(super) fn aim(&mut self, row: usize) {
        self.dock.step(Move::Aim);
        self.page.attack_target(row);
    }

    /// Roll an attack, or damage alone, against `row`. Its damage goes into Amount for it.
    /// A damage condition the run cannot tell waits for the DM's choice first.
    pub fn attack(
        &mut self,
        actor: usize,
        row: usize,
        link: &RollLink,
        mode: Mode,
        inspired: bool,
    ) -> Result<(), String> {
        let mode = if inspired { Mode::Advantage } else { mode };
        match self.damage_for(link, mode, actor, &[row]) {
            Ok(parts) => self.roll_attack(actor, row, &with_damage(link, parts), mode, inspired),
            Err((question, choices)) => {
                self.ask(Some(Asking {
                    row,
                    mode,
                    inspired,
                    question,
                    choices,
                }));
                Ok(())
            }
        }
    }

    /// Roll an attack whose damage is settled against `row`.
    pub(super) fn roll_attack(
        &mut self,
        actor: usize,
        row: usize,
        link: &RollLink,
        mode: Mode,
        inspired: bool,
    ) -> Result<(), String> {
        let who = self.fight.rows()[actor].shown_name();
        let changes = self.changes(actor);
        let outcome = self.record(
            |random| rolls::make(&who, link, mode, changes, None, random),
            |outcome: &Outcome| spent_lines(&who, inspired, outcome.lines()),
        )?;
        if inspired {
            self.spend_inspiration(actor);
            // It paid for this one roll. The armed action's later rolls have none.
            self.dock.step(Move::SpentInspiration);
        }
        self.cast_armed_spell();
        self.show_attack(row, &outcome);
        self.keep_for_reroll(actor, row, outcome, None);
        Ok(())
    }

    /// An attack's result on its target's row, and its damage in Amount.
    pub(super) fn show_attack(&mut self, row: usize, outcome: &Outcome) {
        self.aim(row);
        let armor = self.fight.rows()[row].armor_class;
        let mut words = Vec::new();
        if let Some(first) = &outcome.first {
            // The total beside the AC, with no verdict: the DM rules on cover, Shield and the
            // like. The natural words come first, so a narrow row drops them before the
            // comparison.
            if let Some(natural) = first.natural_words() {
                words.push(natural.to_owned());
            }
            words.push(match armor {
                Some(armor) => format!("{} vs AC {armor}", first.total),
                None => format!("{} to hit", first.total),
            });
        }
        if let Some(damage) = &outcome.damage {
            // A d20 needs a known AC to suggest a hit, except on a natural 20.
            let reason = outcome
                .first
                .as_ref()
                .and_then(|first| match (first.natural, armor) {
                    (Some(20), _) => None,
                    (Some(1), _) => Some("Natural 1"),
                    (_, None) => Some("AC unknown"),
                    (_, Some(ac)) if first.total < ac => Some("Below AC"),
                    _ => None,
                });
            if let Some(reason) = reason {
                words.push(format!("if it hits, {} damage", damage.total.max(0)));
                let key = self.fight.rows()[row].key.clone();
                self.dock.step(Move::Offer(HitOffer {
                    key,
                    damage: damage.total.max(0),
                    reason,
                }));
            } else {
                words.push(format!("{} damage", damage.total.max(0)));
                self.dock
                    .step(Move::Amount(damage.total.max(0).to_string()));
            }
        }
        let words = words.join(" · ");
        // A fresh attack takes the place of a result applied on this row before (a save's that
        // Undo brought back), as a new save's damage does (`show_save_damage`).
        self.fight.forget_roll_results([row]);
        // Each total's dice, and a run change with the bonus it replaced, for the row's words.
        let detail = rolls::plain::outcome_parts(outcome)
            .into_iter()
            .filter_map(|part| part.hover.map(|hover| format!("{}: {hover}", part.words)))
            .collect::<Vec<_>>()
            .join("\n");
        self.dock.step(Move::Badge(
            row,
            Badge {
                words,
                takeover: None,
                detail: (!detail.is_empty()).then_some(detail),
                kinds: outcome
                    .damage
                    .as_ref()
                    .map(|damage| damage.by_kind.clone())
                    .unwrap_or_default(),
            },
        ));
    }

    /// The dice and run change behind the row's roll words: only while the words the row
    /// shows are its own badge's (`row_badge`), which holds the roll that made them.
    pub fn row_badge_detail(&self, row: usize) -> Option<String> {
        match self.row_badge_source(row)? {
            BadgeSource::Badge(badge) => badge.detail.clone(),
            BadgeSource::Words(_) | BadgeSource::Chance(_) => None,
        }
    }

    /// A click on a row while a save is armed: a new row becomes a target and rolls its
    /// save, and a target stops being one. Removing the last returns to the caster.
    pub(super) fn toggle_save_target(&mut self, row: usize, ability: &str, mode: Mode) {
        if !self.is_target(row) {
            self.add_save_target(row);
            self.roll_save(row, ability, mode);
            return;
        }
        if !self.page.remove_target(row) {
            self.clear_targets();
            if let Some(caster) = self.save_caster() {
                self.page.select_row(caster);
            }
            self.dock.step(Move::LeaveSave);
        }
        self.dock.step(Move::RemoveTarget(row));
        self.save_targets_changed();
    }

    /// Make `row` one of a save's targets. The targets before it stay.
    pub(super) fn add_save_target(&mut self, row: usize) {
        if self.is_target(row) {
            return;
        }
        if !self.is_target(self.page.selected()) {
            self.page.select_row(row);
            self.page.focus = Some(FocusTarget::Amount);
        } else {
            self.page.add_target(row);
        }
        self.dock.step(Move::Save(row, TargetSave::default()));
        self.dock.step(Move::Withdraw);
        self.save_targets_changed();
    }

    /// After a save's targets changed. A roll kept for a reroll was for the targets before,
    /// and ends for good. Damage that a condition settled for those targets is rolled again
    /// for these; other damage stays, and Amount is made again from it.
    pub(super) fn save_targets_changed(&mut self) {
        let conditional = self
            .armed()
            .is_some_and(|armed| !dice_text::conditions(damage_of(&armed.link)).is_empty());
        let targets = self
            .armed()
            .filter(|a| conditional && a.damage.is_some())
            .map(|_| self.targets());
        self.dock.step(Move::SaveTargets {
            conditional: targets.as_deref(),
        });
        if !conditional {
            self.refresh_save_damage();
        }
    }

    /// A selection made outside the armed save's targeting, such as by the arrow keys. The
    /// rolled damage and a roll kept for a reroll were for the targets before it, and coming
    /// back to those targets does not bring them back.
    pub(super) fn selection_left_save(&mut self) {
        self.dock.step(Move::LeaveSave);
    }

    pub(super) fn save_modifier(&self, row: usize, ability: &str) -> Option<i64> {
        if self.player(row) {
            return None;
        }
        save_bonus(&self.fight.rows()[row].definition, ability)
    }

    /// Roll a creature target's save, in place of one it rolled before. A player rolls their
    /// own.
    pub(super) fn roll_save(&mut self, row: usize, ability: &str, mode: Mode) {
        let p = &self.fight.rows()[row];
        let Some(bonus) = self.save_modifier(row, ability) else {
            return;
        };
        let save = RollLink::d20(D20::Save, bonus, ability);
        let name = p.shown_name();
        match self.record(
            |random| rolls::roll(&name, &save, mode, 0, random),
            |rolled: &Rolled| vec![rolled.line()],
        ) {
            Ok(rolled) => self.set_save_total(row, rolled.total),
            Err(error) => self.error = Some(error),
        }
    }

    /// A new save decides this row's initial mark. Damage rolls and changes to other
    /// targets must leave the DM's choice alone.
    fn set_save_total(&mut self, row: usize, total: i64) {
        self.set_save(row, Save::Roll(total));
    }

    fn set_save(&mut self, row: usize, result: Save) {
        let Some(RollLink::SaveDc { success, dc, .. }) = self.armed().map(|a| &a.link) else {
            return;
        };
        let (half, share) = match (result.made(*dc), success) {
            (Some(false), _) => (false, Share::Full),
            (Some(true), OnSave::Half) => (true, Share::Full),
            (Some(true), OnSave::NoDamage) => (false, Share::Zero),
            _ => (false, Share::Decide),
        };
        self.resolve_save(row, TargetSave { result, share }, half);
    }

    pub(super) fn set_share(&mut self, row: usize, half: bool, share: Share) {
        let result = self.target_save(row).result;
        self.resolve_save(row, TargetSave { result, share }, half);
    }

    fn resolve_save(&mut self, row: usize, save: TargetSave, half: bool) {
        self.cast_armed_spell();
        self.dock.step(Move::Save(row, save));
        self.page.mark_half(row, half);
        self.refresh_save_damage();
    }

    fn target_save(&self, row: usize) -> TargetSave {
        self.dock.saves.get(&row).copied().unwrap_or_default()
    }

    /// An exact ruling takes precedence over a half mark in both Amount and the preview.
    pub(super) fn fixed_damage(&self, row: usize) -> Option<i64> {
        self.save_caster()?;
        match self.target_save(row).share {
            Share::Zero => Some(0),
            Share::Defended(amount) => Some(amount),
            _ => None,
        }
    }

    fn save_question(&self, row: usize) -> Option<&'static str> {
        if self.save_caster().is_none() || !self.is_target(row) {
            return None;
        }
        let save = self.target_save(row);
        match (save.share, save.result) {
            (Share::Decide, Save::Pending) => Some("Save needed"),
            (Share::Decide, _) if self.has_save_amount() => Some("Saved · choose damage"),
            _ => None,
        }
    }

    pub(super) fn pending_save(&self) -> Option<String> {
        self.save_caster()?;
        self.targets().into_iter().find_map(|row| {
            let question = self.save_question(row)?;
            let name = self.fight.rows()[row].shown_name();
            Some(format!(
                "{name} · {question}. Right-click or press Shift+F10."
            ))
        })
    }

    /// The Constitution save bonus the run rolls a concentration save with: a creature's,
    /// from its stat block. None for a player, who rolls their own, and for a creature whose
    /// stat block gives none.
    pub fn conc_save_bonus(&self, row: usize) -> Option<i64> {
        self.fight.conc_save_bonus(row)
    }

    /// Roll this row's pending concentration save on the run's dice (the roll is in the Log,
    /// as every roll), then record it made or failed by its DC: one step, with Undo, through
    /// the path the row menu's `Save made` and `Save failed` take (`Command::ConcSave`).
    pub fn roll_conc_save(&mut self, row: usize) {
        let (Some(dc), Some(bonus)) = (self.conc_save_dc(row), self.conc_save_bonus(row)) else {
            self.error = Some("No concentration save is due for this participant.".into());
            return;
        };
        let save = RollLink::d20(D20::Save, bonus, "Constitution");
        let name = self.fight.rows()[row].shown_name();
        match self.record(
            |random| rolls::roll(&name, &save, Mode::Normal, 0, random),
            |rolled: &Rolled| vec![rolled.line()],
        ) {
            Ok(rolled) => {
                self.run_command(Command::ConcSave(row, rolled.total >= i64::from(dc)));
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn target_mode(&self) -> Option<Mode> {
        let armed = self.armed()?;
        Some(
            self.dock
                .badges
                .get(&self.page.selected())
                .and_then(|badge| badge.takeover)
                .unwrap_or(armed.mode),
        )
    }

    /// What the line under the armed tile offers: the action's state, and its next steps.
    pub fn armed_view(&self) -> Option<ArmedView> {
        let armed = self.armed()?;
        let (status, mut actions) = match &armed.link {
            RollLink::SaveDc {
                dc,
                success,
                damage,
                ..
            } => {
                let targets = self.targets();
                let status = if targets.is_empty() {
                    "Click each target. Escape stops.".to_owned()
                } else {
                    let count = crate::design::count(targets.len(), "target", "targets");
                    let hint = if self.has_save_amount() {
                        self.save_hint(&targets, *success == OnSave::Half, *dc, armed.damage)
                    } else if damage.is_empty() {
                        "Click more or stop.".to_owned()
                    } else {
                        "Click more or roll damage.".to_owned()
                    };
                    format!("{count}. {hint}")
                };
                let mut actions = Vec::new();
                if !targets.is_empty() && !damage.is_empty() {
                    let roll = if armed.damage.is_some() {
                        "Reroll damage"
                    } else {
                        "Roll damage"
                    };
                    actions.push((roll, ArmedAction::RollDamage));
                }
                if *success == OnSave::Half && !self.dock.saves.is_empty() && targets.len() > 1 {
                    actions.push(("Half for those at or above DC", ArmedAction::HalfMade));
                }
                (status, actions)
            }
            _ if self.player(armed.actor) => {
                let mut actions = Vec::new();
                if self.page.selected() != armed.actor {
                    actions.push(("Roll for them", ArmedAction::RollForThem));
                }
                (PLAYER_HINT.to_owned(), actions)
            }
            _ => (ROLL_HINT.to_owned(), Vec::new()),
        };
        let status = if let Some(offer) = self.hit_offer() {
            let reason = offer.reason;
            if self.page.lookup_open() {
                format!("{reason}. Choose the damage to fill Amount, then press Enter.")
            } else {
                format!("{reason}. If it hits, press I to fill Amount, then Enter to apply damage.")
            }
        } else {
            status
        };
        let status = if self.page.lookup_open() || self.page.notes_open() {
            status.replace("Escape stops.", "Choose Stop to finish.")
        } else {
            status
        };
        // The way the d20 rolls leads, so the DM can tell how the next click rolls.
        let status = match self.target_mode().and_then(mode_words) {
            Some(mode) => format!("With {mode}. {status}"),
            None => status,
        };
        actions.push(("Stop", ArmedAction::Stop));
        Some(ArmedView {
            link: armed.link.clone(),
            occurrence: armed.occurrence,
            status,
            actions,
        })
    }

    /// Say where the mark is applied. A typed total can still have one half mark.
    fn save_hint(&self, targets: &[usize], half: bool, dc: i64, total: Option<i64>) -> String {
        let Some(amount) = super::dock::Amount::read(&self.dock.amount)
            .ok()
            .and_then(super::dock::Amount::damage)
        else {
            return "Check Amount before applying damage.".into();
        };
        if let Some(question) = self.pending_save() {
            return question;
        }
        if targets.iter().any(|&row| self.fixed_damage(row).is_some()) {
            return "Enter applies the damage shown for each target.".to_owned();
        }
        let saved = |row: &usize| self.target_save(*row).result.made(dc) == Some(true);
        if let [row] = targets {
            return if self.dock.amount_source != AmountSource::Action {
                if self.takes_half(*row) {
                    return format!(
                        "Enter deals {} damage (half).",
                        self.damage_share(*row, amount)
                    );
                }
                "Enter applies Amount to this target."
            } else if self.takes_half(*row) {
                "Enter applies half damage. Amount already includes it."
            } else if Some(amount) == total {
                "Enter applies full damage to this target."
            } else {
                "Enter applies Amount to this target."
            }
            .into();
        }
        let full = targets
            .iter()
            .filter(|row| half && saved(row) && !self.page.halved().contains(row))
            .count();
        if full > 0 {
            return format!("Enter applies full damage to {full} who saved. Choose Half to reset.");
        }
        if self.page.halved().is_empty() {
            "Enter applies full damage to all targets.".to_owned()
        } else {
            "Enter applies the damage shown for each target.".to_owned()
        }
    }

    pub fn save_caster(&self) -> Option<usize> {
        self.armed()
            .filter(|armed| matches!(armed.link, RollLink::SaveDc { .. }))
            .map(|armed| armed.actor)
    }

    /// A DM may enter damage from physical dice instead of rolling in Splat.
    pub(super) fn has_save_amount(&self) -> bool {
        self.save_caster().is_some()
            && (self.armed().is_some_and(|armed| armed.damage.is_some())
                || (self.dock.amount_source == AmountSource::Typed
                    && !self.dock.amount.trim().is_empty()))
    }

    /// What was pressed under the armed tile.
    pub fn armed_action(&mut self, action: ArmedAction) {
        let Some(armed) = self.armed().cloned() else {
            return;
        };
        let result = match action {
            ArmedAction::Stop => {
                self.disarm();
                Ok(())
            }
            ArmedAction::RollForThem => {
                let row = self.page.selected();
                let inspired = armed.inspired && self.can_buy_advantage(armed.actor);
                self.attack(
                    armed.actor,
                    row,
                    &armed.link,
                    self.target_mode().unwrap_or(armed.mode),
                    inspired,
                )
            }
            ArmedAction::RollDamage => self.save_damage(&armed),
            ArmedAction::HalfMade => {
                self.half_made();
                Ok(())
            }
        };
        if let Err(error) = result {
            self.error = Some(error);
        }
    }

    /// A save's damage, rolled once for every target, into Amount. Halves follow the marks.
    /// A damage condition is settled first: by the targets, when the run can tell and they
    /// agree, or else by a question under the first target's row.
    pub(super) fn save_damage(&mut self, armed: &Armed) -> Result<(), String> {
        let targets = self.targets();
        if targets.is_empty() {
            return Err("Choose a target first.".into());
        }
        match self.damage_for(&armed.link, Mode::Normal, armed.actor, &targets) {
            Ok(parts) => self.roll_save_damage(armed, &parts),
            Err((question, choices)) => {
                self.ask(targets.first().map(|row| Asking {
                    row: *row,
                    mode: Mode::Normal,
                    inspired: false,
                    question,
                    choices,
                }));
                Ok(())
            }
        }
    }

    /// Roll a save's settled damage once, into Amount.
    pub(super) fn roll_save_damage(
        &mut self,
        armed: &Armed,
        parts: &[DamagePart],
    ) -> Result<(), String> {
        let RollLink::SaveDc { label, .. } = &armed.link else {
            return Ok(());
        };
        if parts.is_empty() {
            // Its condition gives these targets another effect, in the rules text. An amount
            // from before is not this save's damage, so Enter must not apply it.
            let targets = self.targets();
            self.dock.step(Move::NoDamage(&targets));
            // A result applied to these rows before no longer says what this roll does.
            self.fight.forget_roll_results(targets);
            return Ok(());
        }
        let link = RollLink::Damage {
            label: label.clone(),
            parts: parts.to_vec(),
        };
        let who = self.fight.rows()[armed.actor].shown_name();
        let changes = self.changes(armed.actor);
        let outcome = self.record(
            |random| rolls::make(&who, &link, Mode::Normal, changes, None, random),
            Outcome::lines,
        )?;
        self.cast_armed_spell();
        self.show_save_damage(&outcome);
        let shown = self.page.selected();
        let save = (armed.clone(), self.sorted_save_targets());
        self.keep_for_reroll(armed.actor, shown, outcome, Some(save));
        Ok(())
    }

    /// The armed save's rolled damage: kept on the armed action until it is applied, and in
    /// Amount. Each target's row then says what Enter gives it, from Amount; an older result
    /// on these rows no longer stands.
    pub(super) fn show_save_damage(&mut self, outcome: &Outcome) {
        let Some(rolled) = &outcome.damage else {
            return;
        };
        // A new roll takes the place of an amount from before, typed or not.
        let targets = self.targets();
        self.dock.step(Move::SaveDamage {
            targets: &targets,
            total: rolled.total,
            kinds: &rolled.by_kind,
        });
        self.fight.forget_roll_results(targets);
        self.refresh_save_damage();
    }

    /// Refresh a rolled amount when the targets, saves or marks change.
    pub(super) fn refresh_save_damage(&mut self) {
        let Some(total) = self.armed().and_then(|armed| armed.damage) else {
            return;
        };
        let row = self.page.selected();
        let amount = if !self.page.also().is_empty() {
            total
        } else if let Some(fixed) = self.fixed_damage(row) {
            fixed
        } else if self.takes_half(row) {
            total / 2
        } else {
            total
        };
        self.dock.step(Move::SaveAmount(amount));
        if self.dock.amount_source == AmountSource::Action {
            self.page.focus = Some(FocusTarget::Amount);
        }
    }

    /// What a save's damage does to one target: its save, then the damage `command` gives
    /// it, as `Saved · 1 damage (half)` or `Failed · 3 damage`. `None` for a row the save
    /// does not target, or before its damage is rolled or entered.
    pub(super) fn save_result(&self, row: usize, command: &Command) -> Option<String> {
        let armed = self.armed()?;
        let RollLink::SaveDc { dc, .. } = &armed.link else {
            return None;
        };
        if !self.has_save_amount() || !self.is_target(row) {
            return None;
        }
        let (_, share) = damage_shares(command)
            .into_iter()
            .find(|(target, _)| *target == row)?;
        let saved = self.target_save(row).result.made(*dc);
        let mut words = match saved {
            Some(true) => format!("Saved · {share} damage"),
            Some(false) => format!("Failed · {share} damage"),
            None => format!("{share} damage"),
        };
        if matches!(self.target_save(row).share, Share::Defended(_)) {
            words.push_str(" (defence)");
        } else if self.takes_half(row) {
            words.push_str(" (half)");
        }
        Some(words)
    }

    /// Each save target's result, from the damage step about to apply, so its row keeps
    /// what it was given after Amount and the targets clear. `apply` keeps them with the
    /// step's state, and spends the save's damage. Nothing for another step.
    pub(super) fn save_results(&self, command: &Command) -> Vec<(usize, String)> {
        damage_shares(command)
            .into_iter()
            .filter_map(|(row, _)| Some((row, self.save_result(row, command)?)))
            .collect()
    }

    /// The armed action a new concentration ends: a step that has the caster concentrate on
    /// `spell` (`Command::Concentrate`) while another concentration spell of theirs is armed.
    /// The step keeps it as it stood (its targets and Amount too) and retires it
    /// (`end_cast`); Undo arms it again (`resume_cast`).
    pub(super) fn retired_cast(&self, command: &Command) -> Option<Cast> {
        let Command::Concentrate(caster, spell) = command else {
            return None;
        };
        let armed = self
            .armed()
            .cloned()
            .filter(|armed| armed.actor == *caster)?;
        (armed.concentration.is_some() && rolls::link_label(&armed.link) != spell)
            .then(|| self.cast_of(armed))
    }

    /// The save as it stands, when `results` are its damage step's results. `None` for any
    /// other step.
    pub(super) fn finished_cast(&self, results: &[(usize, String)]) -> Option<Cast> {
        if results.is_empty() {
            return None;
        }
        let armed = self
            .armed()
            .cloned()
            .filter(|armed| matches!(armed.link, RollLink::SaveDc { .. }))?;
        Some(self.cast_of(armed))
    }

    pub(super) fn interrupt_cast(&mut self) {
        let (Some(armed), Some(turn)) = (self.armed(), self.current()) else {
            return;
        };
        let cast = self.cast_of(armed.clone());
        let owners = [turn, armed.actor, cast.selected]
            .into_iter()
            .chain(cast.also.iter().copied())
            .map(|row| (row, self.fight.rows()[row].key.clone()))
            .collect();
        self.interrupted = Some(Interrupted {
            cast,
            turn,
            round: self.state().round,
            owners,
        });
    }

    pub fn interrupted_action(&self) -> Option<String> {
        let pending = self.interrupted.as_ref()?;
        if self.state().phase != Phase::Running
            || self.state().round != pending.round
            || self.current() != Some(pending.turn)
            || self.armed().is_some()
            || !self.amount().is_empty()
            || !self.page.also().is_empty()
            || pending.owners.iter().any(|(row, key)| {
                self.fight
                    .rows()
                    .get(*row)
                    .is_none_or(|p| !p.present || p.key != *key)
            })
        {
            return None;
        }
        Some(format!(
            "Resume {}",
            rolls::link_label(&pending.cast.armed.link)
        ))
    }

    pub fn resume_action(&mut self) {
        if self.interrupted_action().is_some()
            && let Some(pending) = self.interrupted.take()
        {
            self.resume_cast(pending.cast);
            self.page.show(super::Panel::Reference);
            self.page.scroll();
            self.follow_with_keyboard();
        }
    }

    /// The armed action as it stands now, for a step to keep.
    fn cast_of(&self, armed: Armed) -> Cast {
        Cast {
            armed,
            saves: self.dock.saves.clone(),
            selected: self.page.selected(),
            also: self.page.also().clone(),
            halved: self.page.halved().clone(),
            amount: self.dock.amount.clone(),
            amount_source: self.dock.amount_source,
            badges: self.dock.badges.clone(),
        }
    }

    /// A save's damage is applied, so the save is finished. Its tile disarms, each row shows
    /// its AC again beside its result, and the panel and the dock go back to the caster, as
    /// before the save was armed.
    ///
    /// It is `resume_cast`'s inverse, and the one end of a save's step however it was reached
    /// (the step itself, or its Redo): what the save filled in (its damage in Amount, its
    /// targets and half marks) is spent with it.
    pub(super) fn end_cast(&mut self) {
        let Some(actor) = self.armed().map(|a| a.actor) else {
            return;
        };
        self.dock.step(Move::Finish);
        self.clear_targets();
        if actor < self.fight.rows().len() {
            self.page.select_row(actor);
        }
    }

    /// Undo of a save's damage step: the save is armed again as it stood, with its saves, its
    /// targets, its damage in Amount, and each target's result from it. What a later action
    /// left on the rows, and a roll it kept for a reroll, go.
    pub(super) fn resume_cast(&mut self, cast: Cast) {
        let rows = self.fight.rows().len();
        if cast.armed.actor >= rows || cast.selected >= rows {
            return;
        }
        self.interrupted = None;
        self.page.point_keyboard(None);
        self.dock.step(Move::Resume {
            armed: cast.armed,
            saves: cast.saves,
            badges: cast.badges,
            amount: cast.amount,
            source: cast.amount_source,
        });
        self.page
            .restore_targets(cast.selected, cast.also, cast.halved);
    }

    /// Restore both recorded and rolled saves. Leave unresolved targets alone.
    pub(super) fn half_made(&mut self) {
        for row in self.targets() {
            let result = self.target_save(row).result;
            if result != Save::Pending {
                self.set_save(row, result);
            }
        }
    }

    /// What a row shows while an action is armed or after it: the chance to hit, or the
    /// result against it.
    pub fn row_badge(&self, row: usize) -> Option<String> {
        let words = self.row_badge_source(row).map(|source| match source {
            BadgeSource::Badge(badge) => badge.words.clone(),
            BadgeSource::Words(words) => words,
            BadgeSource::Chance(chance) => format!("{} to hit", chance_words(chance)),
        })?;
        Some(match self.defence(row) {
            Some(defended) => format!("{words} · {}: {}", defended.words, defended.amounts()),
            None => words,
        })
    }

    /// What this row's defences make of the typed damage rolled against it now: an attack's
    /// on its target, or an armed save's on each target, by that target's share (a half
    /// for a save made). The row shows it; the DM decides (`RowChoice::Defended`). It is the
    /// current result's: it ends with the badge or the armed save it reads.
    pub(super) fn defence(&self, row: usize) -> Option<Defended> {
        let p = self.fight.rows().get(row)?;
        if let Some(armed) = self
            .armed()
            .filter(|armed| armed.damage.is_some() && self.is_target(row))
        {
            // A typed replacement has no breakdown by damage type. A defence calculated
            // from the previous roll would suggest the wrong amount.
            if self.dock.amount_source != AmountSource::Action
                || self.target_save(row).share == Share::Zero
                || self.save_question(row).is_some()
            {
                return None;
            }
            let half = self.takes_half(row);
            let kinds: Vec<(i64, Option<String>)> = armed
                .kinds
                .iter()
                .map(|(amount, kind)| (if half { amount / 2 } else { *amount }, kind.clone()))
                .collect();
            return defended(&p.definition, &kinds);
        }
        if self.fight.state().roll_results.contains_key(&row) {
            return None;
        }
        defended(&p.definition, &self.dock.badges.get(&row)?.kinds)
    }

    /// While aiming, the roster has a column for the odds. A result takes their place.
    pub fn row_chance(&self, row: usize) -> Option<String> {
        match self.row_badge_source(row)? {
            BadgeSource::Chance(chance) => Some(chance_words(chance)),
            _ => None,
        }
    }

    /// Where the row's roll words come from: a badge of the current action, or other words.
    fn row_badge_source(&self, row: usize) -> Option<BadgeSource<'_>> {
        if let Some(words) = self.save_question(row)
            && !self.dock.badges.contains_key(&row)
        {
            return Some(BadgeSource::Words(words.into()));
        }
        // A save's rolled damage that waits for Enter comes first for its targets: the row
        // says what Enter gives it now, from Amount, not a result applied before.
        if self.has_save_amount() && self.is_target(row) {
            let amount = super::dock::Amount::read(&self.dock.amount)
                .ok()?
                .damage()?;
            return self
                .save_result(row, &self.amount_command(amount, super::dock::Act::Damage))
                .map(BadgeSource::Words);
        }
        // Then a save's applied result: it lives in the run's state, so Undo takes it back.
        if let Some(words) = self.fight.state().roll_results.get(&row) {
            return Some(BadgeSource::Words(words.clone()));
        }
        if let Some(badge) = self.dock.badges.get(&row) {
            return Some(BadgeSource::Badge(badge));
        }
        let armed = self.armed()?;
        let RollLink::D20 {
            what: D20::Attack,
            bonus,
            ..
        } = armed.link
        else {
            return None;
        };
        let p = &self.fight.rows()[row];
        if row == armed.actor || !p.present || self.player(armed.actor) {
            return None;
        }
        let bonus = bonus + self.changes(armed.actor).0;
        let chance = hit_chance(bonus, p.armor_class?, armed.mode);
        Some(BadgeSource::Chance(chance))
    }

    /// Show the decision with the total as soon as a target has rolled.
    pub fn save_outcome(&self, row: usize) -> Option<String> {
        let RollLink::SaveDc { dc, .. } = self.armed()?.link else {
            return None;
        };
        Some(match self.target_save(row).result {
            Save::Pending => return None,
            Save::Manual(true) => "Save made".into(),
            Save::Manual(false) => "Save failed".into(),
            Save::Roll(total) if total >= dc => format!("Saved ({total})"),
            Save::Roll(total) => format!("Failed ({total})"),
        })
    }

    /// A save result in place of AC on a row, such as `DEX` and 19.
    pub fn save_on_row(&self, row: usize) -> Option<(String, i64)> {
        let Save::Roll(total) = self.target_save(row).result else {
            return None;
        };
        let Some(RollLink::SaveDc { ability, .. }) = self.armed().map(|armed| &armed.link) else {
            return None;
        };
        Some((
            ability.chars().take(3).collect::<String>().to_uppercase(),
            total,
        ))
    }

    fn actor_sheet(&self, row: usize) -> Option<&splat::character::EntitySnapshot> {
        self.sheet
            .as_deref()
            .filter(|_| self.sheet_for == Some(row))
    }

    /// The actions of a row: from its linked sheet, or else from its stat block's text, then
    /// the spells its Spellcasting lists that roll.
    pub fn chips(&self, row: usize) -> Vec<Chip> {
        if let Some(record) = self.actor_sheet(row) {
            return crate::party::sheet_chips(record);
        }
        let definition = &self.fight.rows()[row].definition;
        let links = self
            .content
            .as_deref()
            .map(|index| index as &dyn crate::library::view::Links);
        crate::library::spells::ordered_actions(definition, links)
    }

    /// The spells the row's Cast marks, in its stat block's order (`spells::run_casts`).
    pub(super) fn run_casts(&self, row: usize) -> Vec<String> {
        let (Some(index), Some(p)) = (self.content.as_deref(), self.fight.rows().get(row)) else {
            return Vec::new();
        };
        crate::library::spells::run_casts(&p.definition, index)
    }

    /// The Cast key: the panel's participant concentrates on its next spell that Cast marks,
    /// after the one it concentrates on, so each press reaches the next (`run_casts`).
    pub fn cast_next(&mut self) -> bool {
        let row = self.panel_row();
        let spells = self.run_casts(row);
        let now = self.fight.rows()[row].conc_spell();
        let at = now
            .and_then(|now| spells.iter().position(|spell| spell == now))
            .map_or(0, |at| (at + 1) % spells.len().max(1));
        let Some(spell) = spells.get(at).cloned() else {
            return false;
        };
        self.concentrate_on(row, &spell);
        true
    }

    /// Ctrl+1 to Ctrl+9 arm the panel's participant's actions, in tile order.
    pub fn arm_by_number(&mut self, number: usize) {
        let row = self.panel_row();
        if let Some(chip) = self.chips(row).into_iter().nth(number.saturating_sub(1)) {
            self.arm(row, chip.link, chip.spell_occurrence, Mode::Normal, false);
        }
    }

    /// Undo can take away rows. An action whose actor is gone ends.
    pub(super) fn forget_removed_rollers(&mut self) {
        let rows = self.fight.rows().len();
        if self.armed().is_some_and(|armed| armed.actor >= rows) {
            self.end_cast();
        }
        if self.asking().is_some_and(|asking| asking.row >= rows) {
            self.dock.step(Move::Ask(None));
        }
        self.dock.step(Move::Prune(rows));
        self.sheet_inspiration.retain(|row, _| *row < rows);
        // A save's targets go with their rows, so Amount never names a row that is gone.
        let lost_target =
            self.page.selected() >= rows || self.page.also().last().is_some_and(|row| *row >= rows);
        if !self.page.keep_targets(rows) {
            // Do not transfer an arrival's damage to whoever has the turn.
            self.dock.step(Move::ClearAmount);
            self.page.select_row(self.current().unwrap_or(0));
            self.end_cast();
        }
        if lost_target && self.save_caster().is_some() {
            self.save_targets_changed();
        }
    }
}

/// A roll's Log lines, after a line that says the roller expended inspiration for it.
fn spent_lines(who: &str, inspired: bool, lines: Vec<String>) -> Vec<String> {
    if !inspired {
        return lines;
    }
    let mut all = vec![format!("{who} expends inspiration for advantage.")];
    all.extend(lines);
    all
}

#[cfg(test)]
mod tests {
    use super::super::Command;
    use super::*;
    use splat::content::dice_text::DamagePart;

    fn live() -> Run {
        let mut run = super::super::tests::run();
        for (index, total) in [20, 15, 10].into_iter().enumerate() {
            run.apply(Command::Initiative(index, Some(total))).unwrap();
        }
        run.apply(Command::Begin).unwrap();
        run
    }

    fn live_actor() -> (Run, usize) {
        let run = live();
        let actor = run.current().unwrap();
        (run, actor)
    }

    fn live_with_targets() -> (Run, usize, Vec<usize>) {
        let (run, actor) = live_actor();
        (run, actor, other_rows(actor))
    }

    fn other_rows(actor: usize) -> Vec<usize> {
        (0..3).filter(|row| *row != actor).collect()
    }

    fn dex_save(label: &str, dice: &str, kind: &str) -> RollLink {
        RollLink::SaveDc {
            label: label.into(),
            ability: "Dexterity".into(),
            dc: 14,
            success: OnSave::Half,
            damage: vec![DamagePart {
                dice: dice.into(),
                kind: Some(kind.into()),
                when: None,
            }],
        }
    }

    fn death_glare() -> RollLink {
        let text = "Death Glare. Wisdom Saving Throw: DC 11, one Frightened creature. Failure: If the target has 20 Hit Points or fewer, it drops to 0 Hit Points. Otherwise, the target takes 13 (3d8) Psychic damage.";
        dice_text::find(text, "Death Glare")
            .into_iter()
            .find_map(|span| matches!(span.link, RollLink::SaveDc { .. }).then_some(span.link))
            .unwrap()
    }

    #[track_caller]
    fn roll_damage(run: &mut Run, armed: &Armed, faces: impl IntoIterator<Item = u32>) {
        run.fight.fixture_state().random = Random::controlled(faces);
        run.save_damage(armed).unwrap();
    }

    #[test]
    fn dock_moves_from_each_action() {
        let armed = || Armed {
            concentration: None,
            actor: 0,
            link: attack(),
            occurrence: None,
            mode: Mode::Normal,
            inspired: false,
            damage: None,
            kinds: vec![],
        };
        let question = || Asking {
            row: 1,
            mode: Mode::Normal,
            inspired: false,
            question: "Which damage?".into(),
            choices: vec![],
        };
        let fresh = Armed {
            actor: 2,
            ..armed()
        };
        let ask = Asking {
            row: 2,
            ..question()
        };
        let filled = DockState {
            action: Action::Idle,
            reroll: Some(Reroll {
                actor: 1,
                shown: 2,
                outcome: Outcome {
                    link: attack(),
                    first: None,
                    damage: None,
                },
                save: None,
            }),
            saves: BTreeMap::from([(
                1,
                TargetSave {
                    result: Save::Roll(15),
                    share: Share::Full,
                },
            )]),
            badges: BTreeMap::from([(1, Badge::from("Saved".to_owned()))]),
            amount: "9".into(),
            amount_source: AmountSource::Typed,
            amount_refused: Some(("9".into(), "Too much".into())),
            hit_offer: Some(HitOffer {
                key: "Guard".into(),
                damage: 7,
                reason: "Below AC",
            }),
        };
        let actor = armed();
        let armed = Action::Armed(actor.clone());
        let pending = Action::Question(actor.clone(), question(), Menu::Pending);
        let shown = Action::Question(actor.clone(), question(), Menu::Shown);
        let asking = Action::Question(actor.clone(), ask.clone(), Menu::Pending);
        // Start, ask, cancel, show, and whether Show opens the menu.
        for (start, asked, cancelled, opened, opens) in [
            (
                Action::Idle,
                Action::Idle,
                Action::Idle,
                Action::Idle,
                false,
            ),
            (
                armed.clone(),
                asking.clone(),
                armed.clone(),
                armed.clone(),
                false,
            ),
            (pending, asking.clone(), armed.clone(), shown.clone(), true),
            (shown.clone(), asking, armed, shown, false),
        ] {
            let idle = DockState {
                hit_offer: None,
                ..filled.clone()
            };
            let arm = DockState {
                action: Action::Armed(fresh.clone()),
                reroll: None,
                saves: BTreeMap::new(),
                badges: BTreeMap::new(),
                ..filled.clone()
            };
            let finish = DockState {
                saves: BTreeMap::new(),
                amount: String::new(),
                amount_source: AmountSource::Action,
                ..idle.clone()
            };
            for (change, expected, result) in [
                (Move::Arm(fresh.clone()), arm, false),
                (
                    Move::Ask(Some(ask.clone())),
                    DockState {
                        action: asked,
                        ..filled.clone()
                    },
                    false,
                ),
                (
                    Move::Ask(None),
                    DockState {
                        action: cancelled,
                        ..filled.clone()
                    },
                    false,
                ),
                (
                    Move::Show,
                    DockState {
                        action: opened,
                        ..filled.clone()
                    },
                    opens,
                ),
                (Move::Disarm, idle, false),
                (Move::Finish, finish, false),
                (Move::Turn, DockState::default(), false),
            ] {
                let mut dock = Dock::seeded(DockState {
                    action: start.clone(),
                    ..filled.clone()
                });
                let returned = dock.step(change);
                assert_eq!(
                    (&*dock, returned),
                    (&expected, result),
                    "dock moves from state {start:?}"
                );
            }

            // Check the whole dock after each move. Keep a refusal and an offer in
            // the fixture so that clearing either one by mistake is visible.
            for source in [
                AmountSource::Typed,
                AmountSource::Action,
                AmountSource::Copied,
            ] {
                for save_roll in [false, true] {
                    let action = |inspired, damage, kinds: Vec<(i64, Option<String>)>| {
                        let a = Armed {
                            inspired,
                            damage,
                            kinds,
                            ..actor.clone()
                        };
                        match start {
                            Action::Idle => Action::Idle,
                            Action::Armed(_) => Action::Armed(a),
                            Action::Question(_, _, Menu::Pending) => {
                                Action::Question(a, question(), Menu::Pending)
                            }
                            Action::Question(_, _, Menu::Shown) => {
                                Action::Question(a, question(), Menu::Shown)
                            }
                        }
                    };
                    let mut kept = filled.reroll.clone().unwrap();
                    kept.save = save_roll.then(|| (actor.clone(), vec![1]));
                    let before = DockState {
                        action: action(true, Some(9), vec![]),
                        amount_source: source,
                        reroll: Some(kept.clone()),
                        ..filled.clone()
                    };
                    let active = !matches!(start, Action::Idle);
                    let rolled = source == AmountSource::Action;
                    let typed = source == AmountSource::Typed;
                    let copied = source == AmountSource::Copied;
                    let empty = String::new();
                    let clear = DockState {
                        amount: empty.clone(),
                        ..before.clone()
                    };
                    let no_offer = DockState {
                        hit_offer: None,
                        ..before.clone()
                    };
                    let accepted = DockState {
                        amount_refused: None,
                        ..before.clone()
                    };
                    let applied = DockState {
                        amount_refused: None,
                        ..clear.clone()
                    };
                    let no_roll = DockState {
                        reroll: None,
                        ..before.clone()
                    };
                    let mut taken = None;
                    let mut number = String::new();
                    let mut reroll = None;
                    let check = |name: &str, change: Move<'_>, expected: DockState| {
                        let mut dock = Dock::seeded(before.clone());
                        let shown = dock.step(change);
                        assert_eq!(
                            (&*dock, shown),
                            (&expected, false),
                            "dock fields after {name} from {start:?}, {source:?}, save roll {save_roll}"
                        );
                    };

                    let after_question = if active {
                        Action::Armed(Armed {
                            inspired: true,
                            damage: Some(9),
                            ..actor.clone()
                        })
                    } else {
                        Action::Idle
                    };
                    check(
                        "take question",
                        Move::TakeQuestion(&mut taken),
                        DockState {
                            action: after_question,
                            ..before.clone()
                        },
                    );
                    check("take amount", Move::TakeAmount(&mut number), clear.clone());
                    check(
                        "take reroll",
                        Move::TakeReroll(&mut reroll),
                        no_roll.clone(),
                    );
                    assert_eq!(
                        (taken, number, reroll),
                        (
                            matches!(start, Action::Question(..)).then(question),
                            "9".to_owned(),
                            Some(kept.clone())
                        ),
                        "dock hands back the question, words and roll"
                    );

                    check("same words", Move::Edit("9".into()), before.clone());
                    check(
                        "edit",
                        Move::Edit("5".into()),
                        DockState {
                            amount: "5".into(),
                            amount_source: AmountSource::Typed,
                            amount_refused: None,
                            ..no_offer.clone()
                        },
                    );
                    check("clear", Move::ClearAmount, clear.clone());
                    check(
                        "refuse",
                        Move::Refuse("Wait".into()),
                        DockState {
                            amount_refused: Some(("9".into(), "Wait".into())),
                            ..before.clone()
                        },
                    );
                    check("applied", Move::Applied, applied.clone());
                    check(
                        "targets",
                        Move::TargetsChanged { fresh: false },
                        if typed {
                            accepted.clone()
                        } else {
                            applied.clone()
                        },
                    );
                    check(
                        "lookup",
                        Move::TargetsChanged { fresh: true },
                        applied.clone(),
                    );
                    check(
                        "copy",
                        Move::Copy(5),
                        DockState {
                            amount: "5".into(),
                            amount_source: AmountSource::Copied,
                            ..no_offer.clone()
                        },
                    );
                    check(
                        "forget copy",
                        Move::ForgetCopy,
                        if copied {
                            DockState {
                                amount_source: AmountSource::Action,
                                ..clear.clone()
                            }
                        } else {
                            before.clone()
                        },
                    );
                    let offer = HitOffer {
                        key: "Scout".into(),
                        damage: 5,
                        reason: "Below AC",
                    };
                    check(
                        "offer",
                        Move::Offer(offer.clone()),
                        DockState {
                            hit_offer: Some(offer),
                            ..clear.clone()
                        },
                    );
                    check("withdraw", Move::Withdraw, no_offer.clone());
                    let damage = DockState {
                        amount: "5".into(),
                        amount_source: AmountSource::Action,
                        ..no_offer.clone()
                    };
                    check("take offer", Move::TakeOffer(5), damage.clone());
                    check(
                        "defended",
                        Move::Defended(5),
                        DockState {
                            amount_refused: None,
                            ..damage
                        },
                    );
                    check(
                        "aim",
                        Move::Aim,
                        DockState {
                            amount_source: AmountSource::Action,
                            hit_offer: None,
                            ..applied
                        },
                    );
                    check(
                        "amount",
                        Move::Amount("5".into()),
                        DockState {
                            amount: "5".into(),
                            ..before.clone()
                        },
                    );
                    check(
                        "badge",
                        Move::Badge(1, "Hit".to_owned().into()),
                        DockState {
                            badges: BTreeMap::from([(1, "Hit".to_owned().into())]),
                            ..before.clone()
                        },
                    );
                    check("end reroll", Move::KeepReroll(&mut None), no_roll.clone());
                    kept.shown = 1;
                    check(
                        "keep reroll",
                        Move::KeepReroll(&mut Some(kept.clone())),
                        DockState {
                            reroll: Some(kept),
                            ..before.clone()
                        },
                    );
                    check(
                        "spent",
                        Move::SpentInspiration,
                        DockState {
                            action: action(false, Some(9), vec![]),
                            ..before.clone()
                        },
                    );
                    check(
                        "remove target",
                        Move::RemoveTarget(1),
                        DockState {
                            badges: BTreeMap::new(),
                            saves: BTreeMap::new(),
                            amount_refused: None,
                            ..no_offer
                        },
                    );
                    let targets = if save_roll {
                        no_roll.clone()
                    } else {
                        before.clone()
                    };
                    check(
                        "save targets",
                        Move::SaveTargets { conditional: None },
                        targets.clone(),
                    );
                    let lost_damage = DockState {
                        action: action(true, None, vec![]),
                        amount: if active && rolled { empty } else { "9".into() },
                        ..targets
                    };
                    check(
                        "conditional",
                        Move::SaveTargets {
                            conditional: Some(&[1]),
                        },
                        DockState {
                            badges: if active {
                                BTreeMap::new()
                            } else {
                                before.badges.clone()
                            },
                            ..lost_damage.clone()
                        },
                    );
                    check(
                        "leave save",
                        Move::LeaveSave,
                        DockState {
                            saves: if active {
                                BTreeMap::new()
                            } else {
                                before.saves.clone()
                            },
                            ..lost_damage
                        },
                    );
                    check(
                        "save",
                        Move::Save(
                            1,
                            TargetSave {
                                result: Save::Roll(3),
                                share: Share::Full,
                            },
                        ),
                        DockState {
                            saves: BTreeMap::from([(
                                1,
                                TargetSave {
                                    result: Save::Roll(3),
                                    share: Share::Full,
                                },
                            )]),
                            amount_refused: None,
                            ..before.clone()
                        },
                    );
                    check(
                        "no damage",
                        Move::NoDamage(&[1]),
                        DockState {
                            badges: BTreeMap::from([(
                                1,
                                "No damage · see the text".to_owned().into(),
                            )]),
                            action: action(true, None, vec![]),
                            reroll: None,
                            ..clear.clone()
                        },
                    );
                    let kinds = vec![(5, Some("Fire".into()))];
                    check(
                        "save damage",
                        Move::SaveDamage {
                            targets: &[1],
                            total: 5,
                            kinds: &kinds,
                        },
                        DockState {
                            action: action(true, Some(5), kinds.clone()),
                            amount_source: AmountSource::Action,
                            badges: BTreeMap::new(),
                            ..before.clone()
                        },
                    );
                    check(
                        "save amount",
                        Move::SaveAmount(4),
                        DockState {
                            amount: if rolled {
                                "4".into()
                            } else {
                                before.amount.clone()
                            },
                            ..before.clone()
                        },
                    );
                    let saves = BTreeMap::from([(
                        2,
                        TargetSave {
                            result: Save::Roll(16),
                            share: Share::Full,
                        },
                    )]);
                    let badges = BTreeMap::from([(2, "Miss".to_owned().into())]);
                    check(
                        "resume",
                        Move::Resume {
                            armed: fresh.clone(),
                            saves: saves.clone(),
                            badges: badges.clone(),
                            amount: "5".into(),
                            source: AmountSource::Action,
                        },
                        DockState {
                            action: Action::Armed(fresh.clone()),
                            saves,
                            badges,
                            amount: "5".into(),
                            amount_source: AmountSource::Action,
                            hit_offer: None,
                            ..no_roll.clone()
                        },
                    );
                    check("prune none", Move::Prune(3), before.clone());
                    check("prune shown", Move::Prune(2), no_roll.clone());
                    // The roller left, but the row the roll is shown on stays.
                    let mut gone = Dock::seeded(DockState {
                        reroll: Some(Reroll {
                            actor: 2,
                            shown: 1,
                            ..before.reroll.clone().unwrap()
                        }),
                        ..before.clone()
                    });
                    gone.step(Move::Prune(2));
                    assert_eq!(
                        &*gone, &no_roll,
                        "dock drops a roll whose roller left, from {start:?}, {source:?}, save roll {save_roll}"
                    );
                    check(
                        "prune all",
                        Move::Prune(1),
                        DockState {
                            saves: BTreeMap::new(),
                            badges: BTreeMap::new(),
                            ..no_roll
                        },
                    );
                    check(
                        "sync",
                        Move::ReviewSync,
                        DockState {
                            saves: BTreeMap::new(),
                            reroll: None,
                            ..clear
                        },
                    );
                }
            }
        }
    }

    fn attack() -> RollLink {
        RollLink::D20 {
            what: D20::Attack,
            bonus: 4,
            label: "Spear".into(),
            damage: vec![DamagePart {
                dice: "2d6+2".into(),
                kind: Some("Piercing".into()),
                when: None,
            }],
        }
    }

    fn ask(link: RollLink, roller: usize) -> Ask {
        Ask {
            intent: rolls::Intent::Action,
            link,
            occurrence: None,
            mode: Mode::Normal,
            roller: Some(roller),
            entry: rolls::RollSource::text("Guard"),
            inspired: false,
        }
    }

    /// Row `row` as a party member whose synced sheet says they have inspiration.
    fn inspired_player(run: &mut Run, row: usize) {
        run.fight.fixture_state().participants[row].side = "party".into();
        inspired_sync(run, row);
        assert!(run.inspiration.is_none() || run.has_inspiration(row));
    }

    /// A sync for `row` whose read says the character has inspiration.
    fn inspired_sync(run: &mut Run, row: usize) {
        use crate::combat_sync::{CombatSync, SyncState};
        let mut sync = CombatSync::simulated_state(SyncState::Matching, 7, 30, 0);
        sync.simulate_sheet(
            7,
            30,
            &serde_json::json!({"id":7,"canEdit":true,"removedHitPoints":0,"temporaryHitPoints":0,"deathSaves":{"successCount":0,"failCount":0},"conditions":[],"inspiration":true}),
        );
        run.fight.fixture_syncs().insert(row, sync);
    }

    #[test]
    fn spent_inspiration_stays_with_the_run_until_the_sheet_shows_none() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        run.fight.fixture_state().participants[0].side = "party".into();
        // No sync: the last read of the sheet says they have it.
        run.note_sheet_inspiration(0, true);
        assert!(run.has_inspiration(0));
        run.spend_inspiration(0);
        assert!(!run.has_inspiration(0));
        let key = run.fight.state().participants[0].key.clone();
        assert!(
            run.fight.spent_inspiration().contains(&key),
            "saved with the run"
        );
        let dir = tempfile::tempdir().unwrap();
        let campaign = uuid::Uuid::new_v4();
        run.configure_storage(campaign, dir.path(), Default::default())
            .unwrap();
        run.save().unwrap();
        let reopened = Run::open(run.path().unwrap(), campaign).unwrap();
        assert!(
            reopened.fight.spent_inspiration().contains(&key),
            "reopening keeps the pending spend"
        );
        // A read that still says they have it is older than the spend.
        run.note_sheet_inspiration(0, true);
        assert!(!run.has_inspiration(0));
        // The sheet caught up; a later grant counts again.
        run.note_sheet_inspiration(0, false);
        assert!(run.fight.spent_inspiration().is_empty());
        run.note_sheet_inspiration(0, true);
        assert!(run.has_inspiration(0));
    }

    #[test]
    fn a_sync_that_starts_later_is_sent_the_spent_inspiration() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        run.fight.fixture_state().participants[0].side = "party".into();
        run.note_sheet_inspiration(0, true);
        run.spend_inspiration(0);
        // The sync's first read still shows inspiration on the sheet.
        inspired_sync(&mut run, 0);
        assert!(
            !run.has_inspiration(0),
            "the run's spend wins over the read"
        );
        run.settle_spent_inspiration();
        let sync = &run.fight.syncs()[&0];
        assert_eq!(sync.values()["inspiration"]["inspiration"], false);
        assert!(sync.dirty(), "the change waits to be sent");
        // A value that waits to be sent is not a confirmation: a run saved and reopened now
        // must still know the spend, or the old sheet would give the inspiration back.
        run.settle_spent_inspiration();
        run.settle_spent_inspiration();
        assert_eq!(
            run.fight.spent_inspiration().len(),
            1,
            "kept until confirmed"
        );
        assert!(!run.has_inspiration(0));
        // D&D Beyond confirms that the sheet shows none.
        run.fight.fixture_syncs().get_mut(&0).unwrap().simulate_sheet(
            7,
            30,
            &serde_json::json!({"id":7,"canEdit":true,"removedHitPoints":0,"temporaryHitPoints":0,"deathSaves":{"successCount":0,"failCount":0},"conditions":[],"inspiration":false}),
        );
        run.settle_spent_inspiration();
        assert!(
            run.fight.spent_inspiration().is_empty(),
            "the sheet has it now"
        );
    }

    fn log_has(run: &Run, words: &str) -> bool {
        run.fight
            .state()
            .log
            .iter()
            .any(|line| line.contains(words))
    }

    fn check() -> RollLink {
        RollLink::d20(D20::Check, 2, "Strength")
    }

    #[test]
    fn without_an_inspiration_rule_nobody_has_inspiration() {
        let mut run = live();
        inspired_player(&mut run, 0);
        assert!(!run.has_inspiration(0));
        run.roll_link(Ask {
            inspired: true,
            ..ask(check(), 0)
        });
        assert!(!log_has(&run, "inspiration"));
    }

    #[test]
    fn a_rule_of_advantage_spends_inspiration_before_the_roll() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Advantage);
        inspired_player(&mut run, 0);
        run.roll_link(Ask {
            inspired: true,
            ..ask(check(), 0)
        });
        assert!(log_has(&run, "expends inspiration for advantage"));
        assert!(log_has(&run, "2d20kh1"), "{:?}", run.fight.state().log);
        assert!(!run.has_inspiration(0), "it is spent");
        assert!(run.dock.reroll.is_none(), "this rule has no reroll");
    }

    #[test]
    fn inspiration_pays_for_advantage_on_one_roll_of_an_armed_action() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Advantage);
        let actor = run.current().unwrap();
        let others = other_rows(actor);
        inspired_player(&mut run, actor);
        // The tile's menu: `Roll with inspiration (advantage)`.
        run.roll_link(Ask {
            mode: Mode::Advantage,
            inspired: true,
            ..ask(attack(), actor)
        });
        let advantage_rolls = |run: &Run| {
            run.fight
                .state()
                .log
                .iter()
                .filter(|line| line.contains("2d20kh1"))
                .count()
        };
        let spends = |run: &Run| {
            run.fight
                .state()
                .log
                .iter()
                .filter(|line| line.contains("expends inspiration"))
                .count()
        };
        run.target(others[0], None);
        run.armed_action(ArmedAction::RollForThem);
        assert_eq!((advantage_rolls(&run), spends(&run)), (1, 1));
        run.target(others[1], None);
        run.armed_action(ArmedAction::RollForThem);
        assert_eq!(
            (advantage_rolls(&run), spends(&run)),
            (1, 1),
            "the second attack has no advantage: {:?}",
            run.fight.state().log
        );
    }

    #[test]
    fn a_rows_menu_rolls_a_targets_save_again_and_keeps_every_target() {
        let (mut run, actor, others) = live_with_targets();
        let save = fire_breath();
        // Targets with a stat block that has a Dexterity save to roll.
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let aboleth = std::sync::Arc::new(Entry::parse("Aboleth.md", source).unwrap());
        for row in &others {
            run.fight.fixture_state().participants[*row].definition = aboleth.clone();
        }
        run.roll_link(ask(save, actor));
        run.target(others[0], None);
        run.target(others[1], None);
        assert_eq!(run.dock.saves.len(), 2, "each new target rolls its save");
        let targets = |run: &Run| {
            let mut rows = run.targets();
            rows.sort_unstable();
            rows
        };
        assert_eq!(targets(&run), others);
        // The menu on each target, the dock's first one too, rolls one new save.
        for row in &others {
            let lines = run.fight.state().log.len();
            run.row_choice(*row, RowChoice::Roll(Mode::Advantage, false));
            assert_eq!(targets(&run), others, "row {row} stays a target");
            assert_eq!(run.fight.state().log.len(), lines + 1, "one new save");
            assert!(run.fight.state().log.last().unwrap().contains("2d20kh1"));
        }
        assert_eq!(run.dock.saves.len(), 2);
        // Click or Space removes the target and its save, including the last one.
        run.target(others[0], None);
        assert_eq!(targets(&run), vec![others[1]]);
        assert!(!run.dock.saves.contains_key(&others[0]));
        run.toggle_key_row_target();
        assert_eq!((targets(&run), run.page.selected()), (vec![], actor));
    }

    /// A save armed by `actor` against the other two rows, which have a Dexterity save.
    fn armed_save(run: &mut Run, actor: usize) -> (Armed, Vec<usize>) {
        let others = other_rows(actor);
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let aboleth = std::sync::Arc::new(Entry::parse("Aboleth.md", source).unwrap());
        for row in &others {
            run.fight.fixture_state().participants[*row].definition = aboleth.clone();
        }
        let save = dex_save("Burning Hands", "3d6", "Fire");
        run.roll_link(ask(save, actor));
        run.target(others[0], None);
        run.target(others[1], None);
        (run.armed().cloned().unwrap(), others)
    }

    fn offers_reroll(run: &Run, row: usize) -> bool {
        run.row_menu_sections(row)
            .iter()
            .any(|(heading, _)| heading.starts_with("Inspiration"))
    }

    #[test]
    fn a_save_reroll_ends_when_its_action_stops_or_its_targets_change() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        inspired_player(&mut run, actor);
        let (armed, others) = armed_save(&mut run, actor);
        roll_damage(&mut run, &armed, [1, 2, 3, 6]);
        assert!(offers_reroll(&run, others[0]) && offers_reroll(&run, others[1]));
        let die = run.dock.reroll.as_ref().unwrap().outcome.dice()[0].1;
        // A target taken away: the roll was for both, so no row offers it now. Making it a
        // target again does not bring the roll back, by the menu or by the choice itself.
        let mut kept = run.dock.reroll.clone();
        run.target(others[0], None);
        assert!(!offers_reroll(&run, others[0]) && !offers_reroll(&run, others[1]));
        run.target(others[0], None);
        assert_eq!(run.sorted_save_targets(), others);
        assert!(!offers_reroll(&run, others[0]) && !offers_reroll(&run, others[1]));
        let lines = run.fight.state().log.len();
        run.row_choice(others[1], RowChoice::Reroll(die));
        assert_eq!(run.fight.state().log.len(), lines, "nothing rolls");
        assert!(run.has_inspiration(actor), "nothing was spent");
        // Stop, then select the caster: a reroll must not put the damage on the caster.
        run.dock.step(Move::KeepReroll(&mut kept));
        run.disarm();
        run.select(actor);
        assert!(!offers_reroll(&run, others[1]));
        run.row_choice(others[1], RowChoice::Reroll(die));
        assert_eq!(run.dock.amount, "");
        assert_eq!(run.dock.badges.get(&actor), None);
        assert!(run.has_inspiration(actor), "nothing was spent");
    }

    #[test]
    fn a_grant_that_waits_to_be_sent_can_be_spent_only_once() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        run.fight.fixture_state().participants[0].side = "party".into();
        inspired_sync(&mut run, 0);
        // D&D Beyond confirms none; then the DM grants it here, and it waits to be sent.
        let sync = run.fight.fixture_syncs().get_mut(&0).unwrap();
        sync.simulate_sheet(
            7,
            30,
            &serde_json::json!({"id":7,"canEdit":true,"removedHitPoints":0,"temporaryHitPoints":0,"deathSaves":{"successCount":0,"failCount":0},"conditions":[],"inspiration":false}),
        );
        sync.set_group("inspiration", serde_json::json!({"inspiration": true}));
        assert!(run.has_inspiration(0));
        run.spend_inspiration(0);
        run.settle_spent_inspiration();
        run.settle_spent_inspiration();
        assert!(!run.has_inspiration(0), "the grant was spent with it");
        assert_eq!(
            run.fight.syncs()[&0].values()["inspiration"]["inspiration"],
            false
        );
    }

    #[test]
    fn amount_follows_the_targets_the_saves_and_the_half_marks() {
        let (mut run, actor) = live_actor();
        let (armed, others) = armed_save(&mut run, actor);
        run.set_save_total(others[0], 9);
        run.set_save_total(others[1], 14);
        assert_eq!(
            run.page.halved(),
            &[others[1]].into(),
            "meeting the DC suffices"
        );
        roll_damage(&mut run, &armed, [1, 2, 3]);
        assert_eq!(run.dock.amount, "6");
        // The first target is taken away: the one left made its save, and takes half.
        run.target(others[0], None);
        assert_eq!(run.targets(), vec![others[1]]);
        assert_eq!(
            run.dock.amount, "3",
            "Enter applies Amount as it is to one target"
        );
        // Its save rolled again fails: the half mark from the save before goes.
        run.fight.fixture_state().random = Random::controlled([1]);
        run.row_choice(others[1], RowChoice::Roll(Mode::Normal, false));
        assert!(run.save_on_row(others[1]).unwrap().1 < 14);
        assert!(!run.page.halved().contains(&others[1]));
        assert_eq!(run.dock.amount, "6");
        // With both targets again, `Half` marks only who is at or above the DC now.
        run.row_choice(others[0], RowChoice::Roll(Mode::Normal, false));
        run.set_save_total(others[0], 20);
        run.page.mark_half(others[1], true);
        run.half_made();
        assert_eq!(
            run.page.halved().iter().copied().collect::<Vec<_>>(),
            vec![others[0]]
        );
        // Applied damage is not put in Amount again by a later change of targets.
        run.apply(Command::Damage(others[0], 3)).unwrap();
        run.dock.step(Move::ClearAmount);
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "");
    }

    #[test]
    fn a_save_with_no_success_rule_needs_a_ruling_before_applying_damage() {
        let (mut run, actor, others) = live_with_targets();
        let mut link = fire_breath();
        if let RollLink::SaveDc { success, .. } = &mut link {
            *success = OnSave::Unknown;
        }
        run.toggle_target(others[1]);
        run.roll_link(ask(link, actor));
        let before = health(&run);
        run.edit_amount("9".into());
        run.use_amount(super::super::dock::Press::Damage);
        assert_eq!(run.amount_refusal(), Some("Choose a target first."));
        assert_eq!(health(&run), before);
        let row = others[0];
        run.target(row, None);
        run.set_save_total(row, 20);
        assert_eq!(run.row_badge(row).as_deref(), Some("Saved · choose damage"));
        run.target(others[1], None);
        run.set_save_total(others[1], 18);
        assert!(run.page.halved().is_empty());
        run.use_amount(super::super::dock::Press::Enter);
        assert_eq!(
            health(&run),
            before,
            "unresolved saves block the whole step"
        );
        run.row_choice(others[1], RowChoice::Share(Share::Full));
        run.toggle_key_row_half();
        assert_eq!(
            run.row_badge(row).as_deref(),
            Some("Saved · 4 damage (half)")
        );
        assert_eq!(health(&run), before);
        run.use_amount(super::super::dock::Press::Damage);
        assert_eq!(
            run.row_badge(row).as_deref(),
            Some("Saved · 4 damage (half)")
        );
        assert_eq!(
            run.row_badge(others[1]).as_deref(),
            Some("Saved · 9 damage")
        );
        run.undo();
        assert_eq!(health(&run), before);
        assert!(run.takes_half(row));
        assert_eq!(run.dock.amount, "9");

        // One target leaves. The other keeps its half of the physical dice.
        run.target(others[1], None);
        assert!(
            run.targets() == [row]
                && run.amount() == "9"
                && run.row_badge(row).as_deref() == Some("Saved · 4 damage (half)")
                && run
                    .armed_view()
                    .unwrap()
                    .status
                    .contains("Enter deals 4 damage")
                && run
                    .target_hint(super::super::Panel::Conditions)
                    .is_some_and(|s| s.starts_with("Enter deals 4 damage")),
            "the survivor keeps half the typed total on the row, card and Conditions panel"
        );
        run.toggle_key_row_half();
        let full = run.row_badge(row);
        run.toggle_key_row_half();
        assert_eq!(
            (full.as_deref(), run.row_badge(row).as_deref()),
            (Some("Saved · 9 damage"), Some("Saved · 4 damage (half)")),
            "H switches the survivor to full damage and back without a roll"
        );
        run.row_choice(others[1], RowChoice::Save(false));
        assert_eq!(
            [row, others[1]].map(|r| run.row_badge(r)),
            [
                Some("Saved · 4 damage (half)".into()),
                Some("Failed · 9 damage".into())
            ],
            "adding a target back uses the original typed total"
        );
        run.target(others[1], None);
        run.enter();
        let mut expected = before;
        expected[row] = (Some(16), 0);
        assert_eq!(
            health(&run),
            expected,
            "only the survivor takes its four damage"
        );
    }

    #[test]
    fn ice_knife_can_include_its_caster_and_a_player_with_no_damage_on_success() {
        let (mut run, actor, others) = live_with_targets();
        let [player, failed] = [others[0], others[1]];
        inspired_player(&mut run, player);
        let mut link = dex_save("Ice Knife", "2d6", "Cold");
        if let RollLink::SaveDc { success, .. } = &mut link {
            *success = OnSave::NoDamage;
        }
        run.roll_link(ask(link, actor));
        run.target(actor, None);
        let choices = run.row_menu_sections(actor).remove(0).1;
        assert!(
            run.targets() == [actor]
                && run.row_badge(actor).as_deref() == Some("Save needed")
                && choices
                    .iter()
                    .any(|(_, choice)| *choice == RowChoice::Save(true))
                && !choices
                    .iter()
                    .any(|(_, choice)| matches!(choice, RowChoice::Roll(..))),
            "the caster alone has no Dexterity score and needs a manual save"
        );
        run.set_save_total(actor, 15);
        run.target(player, None);
        run.row_choice(failed, RowChoice::Save(false));
        let before = health(&run);
        run.edit_amount("9".into());
        run.enter();
        assert_eq!(
            (run.row_badge(player).as_deref(), health(&run)),
            (Some("Save needed"), before.clone()),
            "a missing save is not a full hit"
        );
        run.row_choice(player, RowChoice::Save(true));
        run.enter();
        let mut expected = before.clone();
        expected[failed] = (Some(11), 0); // 3 temporary HP absorb the first 3 of 9.
        assert_eq!(health(&run), expected, "only the failure takes damage");
        run.undo();
        assert_eq!(
            (
                health(&run),
                run.targets().len(),
                run.row_badge(player).as_deref()
            ),
            (before, 3, Some("Saved · 0 damage")),
            "Undo restores the mixed cast"
        );
        let absent = &mut run.fight.fixture_state().participants[player];
        absent.present = false;
        absent.set_hp(None);
        let name = absent.shown_name();
        let before = health(&run);
        run.row_choice(player, RowChoice::Save(false));
        run.enter();
        assert_eq!(
            run.amount_refusal(),
            Some(format!("{name} · Set current HP first.").as_str()),
            "name the blocked target"
        );
        run.row_choice(player, RowChoice::Save(true));
        run.enter();
        assert_eq!(
            [player, failed].map(|row| health(&run)[row]),
            [(None, 3), (Some(11), 0)],
            "zero leaves unknown HP alone"
        );
        run.undo();
        assert_eq!(health(&run), before, "undo with an absent target");
        run.disarm();
    }

    #[test]
    fn a_step_that_applies_no_amount_and_a_typed_amount_leave_the_saves_damage_right() {
        let (mut run, actor) = live_actor();
        let (armed, others) = armed_save(&mut run, actor);
        run.set_save_total(others[0], 9);
        run.set_save_total(others[1], 15);
        run.half_made();
        roll_damage(&mut run, &armed, [1, 2, 3]);
        assert_eq!(run.dock.amount, "6");
        // A note is a step of the run, but it applies no amount.
        run.apply(Command::Note(actor, "Out of breath.".into()))
            .unwrap();
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "3", "the one target left made its save");
        // A step that is refused changes nothing either.
        assert!(run.apply(Command::Damage(99, 1)).is_err());
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "6");
        // An amount that the DM typed over the run's own stays through a change: the same
        // digits as the run's own too, which the DM cleared and typed again.
        run.dock.step(Move::ClearAmount);
        run.edit_amount("6".into());
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "6", "typed, so not made into 3");
        run.edit_amount("11".into());
        run.toggle_key_row_half();
        let half = run.row_badge(others[1]);
        run.row_choice(others[1], RowChoice::Share(Share::Full));
        let full = run.row_badge(others[1]);
        run.toggle_key_row_half();
        assert_eq!(
            (
                half.as_deref(),
                full.as_deref(),
                run.amount(),
                run.takes_half(others[1])
            ),
            (
                Some("Saved · 5 damage (half)"),
                Some("Saved · 11 damage"),
                "11",
                true
            ),
            "half and full use the edited amount even after an earlier roll"
        );
        run.dock.step(Move::Amount("12".into()));
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "12");
        // A new roll of the damage takes the place of a typed amount.
        roll_damage(&mut run, &armed, [1, 1, 1]);
        assert_eq!(run.dock.amount, "3");
        // Exhaustion is a batch of conditions: it applies no amount, so the damage stays.
        run.apply(Command::Several(vec![Command::Condition(
            actor,
            "Exhaustion 1".into(),
        )]))
        .unwrap();
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "1", "half of 3 for the one target left");

        // Half on save also resets a success recorded from physical dice.
        let [manual, rolled] = [others[0], others[1]];
        run.row_choice(manual, RowChoice::Save(true));
        run.row_choice(manual, RowChoice::Share(Share::Full));
        run.set_save_total(rolled, 9);
        run.edit_amount("9".into());
        let before = health(&run);
        run.armed_action(ArmedAction::HalfMade);
        assert_eq!(
            [manual, rolled].map(|row| run.row_badge(row)),
            [
                Some("Saved · 4 damage (half)".into()),
                Some("Failed · 9 damage".into())
            ],
            "reset the recorded success only"
        );
        run.enter();
        assert_eq!(
            [manual, rolled].map(|row| health(&run)[row]),
            [(Some(16), 0), (Some(11), 0)],
            "apply the mixed shares"
        );
        run.undo();
        assert_eq!(health(&run), before, "undo both shares");
    }

    #[test]
    fn a_selection_by_the_keyboard_ends_the_saves_damage_and_its_reroll() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        inspired_player(&mut run, actor);
        let (armed, others) = armed_save(&mut run, actor);
        run.target(others[1], None);
        assert_eq!(run.targets(), vec![others[0]]);
        roll_damage(&mut run, &armed, [1, 2, 3, 6]);
        assert!(offers_reroll(&run, others[0]));
        let die = run.dock.reroll.as_ref().unwrap().outcome.dice()[0].1;
        // The arrow keys select another row, then the first target again.
        run.select(others[1]);
        run.select(others[0]);
        assert_eq!(run.targets(), vec![others[0]], "the same targets as before");
        assert!(!offers_reroll(&run, others[0]));
        let lines = run.fight.state().log.len();
        run.row_choice(others[0], RowChoice::Reroll(die));
        assert_eq!(run.fight.state().log.len(), lines, "nothing rolls");
        assert!(run.has_inspiration(actor), "nothing was spent");
        // The damage is not put in Amount again for a row the keys selected.
        run.row_choice(others[0], RowChoice::Roll(Mode::Normal, false));
        assert_eq!(run.dock.amount, "");
    }

    #[test]
    fn a_selection_by_the_keyboard_does_not_keep_damage_a_condition_settled() {
        let link = death_glare();
        let (mut run, actor, others) = live_with_targets();
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let aboleth = std::sync::Arc::new(Entry::parse("Aboleth.md", source).unwrap());
        for row in &others {
            run.fight.fixture_state().participants[*row].definition = aboleth.clone();
        }
        run.fight.fixture_state().participants[others[0]].set_hp(Some(30));
        run.fight.fixture_state().participants[others[1]].set_hp(Some(20));
        run.roll_link(ask(link, actor));
        let armed = run.armed().cloned().unwrap();
        run.target(others[0], None);
        roll_damage(&mut run, &armed, [2, 3, 4]);
        assert_eq!(run.dock.amount, "9");
        // The keys select the target that takes no damage; its save is rolled from its menu.
        run.select(others[1]);
        run.fight.fixture_state().random = Random::controlled([10]);
        run.row_choice(others[1], RowChoice::Roll(Mode::Normal, false));
        assert!(run.dock.saves.contains_key(&others[1]), "its save rolled");
        assert_eq!(run.dock.amount, "", "the 9 was for the target before");
    }

    #[test]
    fn damage_that_a_condition_settled_is_rolled_again_for_new_targets() {
        let link = death_glare();
        let (mut run, actor, others) = live_with_targets();
        run.fight.fixture_state().participants[others[0]].set_hp(Some(30));
        run.fight.fixture_state().participants[others[1]].set_hp(Some(20));
        run.roll_link(ask(link, actor));
        let armed = run.armed().cloned().unwrap();
        run.target(others[0], None);
        roll_damage(&mut run, &armed, [2, 3, 4]);
        assert_eq!(run.dock.amount, "9");
        // The other target takes no damage by the condition, and the first is taken away:
        // the 9 was settled for the first, so it must not wait for Enter.
        run.target(others[1], None);
        assert_eq!(run.dock.amount, "");
        assert_eq!(run.dock.badges.get(&others[0]), None);
        run.target(others[0], None);
        assert_eq!(run.targets(), vec![others[1]]);
        assert_eq!(run.dock.amount, "");
    }

    #[test]
    fn a_rule_of_reroll_rerolls_the_d20_after_the_roll() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        inspired_player(&mut run, 0);
        // Asking for it before the roll does nothing under this rule.
        run.fight.fixture_state().random = Random::controlled([3, 17]);
        run.roll_link(Ask {
            inspired: true,
            ..ask(check(), 0)
        });
        assert!(!log_has(&run, "expends"));
        assert_eq!(
            run.dock.badges.get(&0).map(|badge| badge.words.as_str()),
            Some("5 Strength check")
        );
        let kept = run.dock.reroll.clone().unwrap();
        assert_eq!(kept.shown, 0);
        let dice = kept.outcome.dice();
        assert_eq!(dice.len(), 1);
        assert_eq!(dice[0].0, "3 on the d20");
        run.row_choice(0, RowChoice::Reroll(dice[0].1));
        assert!(log_has(
            &run,
            "expends inspiration to reroll a die: 3 becomes 17."
        ));
        assert_eq!(
            run.dock.badges.get(&0).map(|badge| badge.words.as_str()),
            Some("19 Strength check")
        );
        assert!(!run.has_inspiration(0), "it is spent");
        assert!(run.dock.reroll.is_none());
    }

    #[test]
    fn a_rule_of_reroll_rerolls_any_die_of_a_roll_made_for_a_player() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        let target = (0..3).find(|row| *row != actor).unwrap();
        inspired_player(&mut run, actor);
        // An AC the roll meets, so its damage goes in Amount.
        run.fight.fixture_state().participants[target].armor_class = Some(5);
        run.roll_link(ask(attack(), actor));
        // A player's tile only targets; `Roll for them` rolls: d20 11, damage 1 and 5.
        run.target(target, None);
        assert!(run.dock.reroll.is_none());
        run.fight.fixture_state().random = Random::controlled([11, 1, 5, 6]);
        run.row_choice(target, RowChoice::Roll(Mode::Normal, false));
        assert_eq!(run.dock.amount, "8");
        let words: Vec<String> = run
            .dock
            .reroll
            .as_ref()
            .unwrap()
            .outcome
            .dice()
            .into_iter()
            .map(|(words, _)| words)
            .collect();
        assert_eq!(
            words,
            [
                "11 on the d20",
                "1 on 2d6+2 piercing",
                "5 on 2d6+2 piercing"
            ]
        );
        let lines = run.fight.state().log.len();
        let die = run.dock.reroll.as_ref().unwrap().outcome.dice()[1].1;
        run.row_choice(target, RowChoice::Reroll(die));
        assert!(log_has(&run, "reroll a die: 1 becomes 6."));
        assert_eq!(
            run.fight.state().log.len(),
            lines + 2,
            "only the damage is said again"
        );
        assert_eq!(run.dock.amount, "13", "the new damage is in Amount");
        assert!(run.row_badge(target).unwrap().ends_with("13 damage"));
        assert!(!run.has_inspiration(actor));
    }

    #[test]
    fn a_players_target_keeps_its_mode_and_all_its_damage_dice() {
        let (mut run, actor, others) = live_with_targets();
        run.inspiration = Some(Inspiration::Reroll);
        inspired_player(&mut run, actor);
        let target = others[0];
        run.fight.fixture_state().participants[target].armor_class = Some(5);
        let mut link = attack();
        if let RollLink::D20 { damage, .. } = &mut link {
            damage[0].dice = "8d8".into();
            damage.push(DamagePart {
                dice: "1d6".into(),
                kind: Some("Fire".into()),
                when: None,
            });
        }
        run.roll_link(ask(link, actor));
        for (mode, notation) in [
            (Mode::Advantage, "2d20kh1"),
            (Mode::Disadvantage, "2d20kl1"),
        ] {
            run.target(target, Some(mode));
            run.fight.fixture_state().random =
                Random::controlled([11, 13, 1, 2, 3, 4, 5, 6, 7, 8, 1, 6]);
            run.armed_action(ArmedAction::RollForThem);
            assert!(log_has(&run, notation), "takeover rolls {notation}");
        }
        let choice = run
            .row_menu_sections(target)
            .into_iter()
            .flat_map(|(_, items)| items)
            .find(|(words, _)| words == "1 on 1d6 fire")
            .expect("the last damage component")
            .1;
        run.row_choice(target, choice);
        assert_eq!(
            run.dock.amount, "42",
            "the last die changed from one to six"
        );
    }

    #[test]
    fn applied_damage_ends_the_chance_to_reroll() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        let target = (0..3).find(|row| *row != actor).unwrap();
        inspired_player(&mut run, actor);
        // An AC every roll but a natural 1 meets, so its damage goes in Amount.
        run.fight.fixture_state().participants[target].armor_class = Some(1);
        run.fight.fixture_state().random = Random::controlled([11, 1, 5, 6]);
        run.roll_link(ask(attack(), actor));
        run.target(target, None);
        run.row_choice(target, RowChoice::Roll(Mode::Normal, false));
        assert!(run.dock.reroll.is_some());
        // Enter applies the amount. A reroll after it would put damage in Amount again.
        let amount = run.dock.amount.parse().unwrap();
        run.apply(Command::Damage(target, amount)).unwrap();
        assert!(run.dock.reroll.is_none());
    }

    #[test]
    fn a_players_save_damage_can_reroll_a_die_for_all_of_its_targets() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        let others = other_rows(actor);
        inspired_player(&mut run, actor);
        let save = dex_save("Burning Hands", "3d6", "Fire");
        run.roll_link(ask(save, actor));
        run.target(others[0], None);
        run.target(others[1], None);
        run.set_save_total(others[0], 15);
        run.set_save_total(others[1], 9);
        let armed = run.armed().cloned().unwrap();
        run.half_made();
        roll_damage(&mut run, &armed, [1, 2, 3, 6]);
        assert_eq!(run.dock.amount, "6");
        // Each target's row offers the one roll's dice.
        for row in &others {
            let sections = run.row_menu_sections(*row);
            let (_, items) = sections
                .iter()
                .find(|(heading, _)| heading.starts_with("Inspiration"))
                .expect("a reroll section");
            assert_eq!(items[0].0, "1 on 3d6 fire");
        }
        let die = run.dock.reroll.as_ref().unwrap().outcome.dice()[0].1;
        run.row_choice(others[1], RowChoice::Reroll(die));
        assert_eq!(run.dock.amount, "11");
        // Each row says what Enter gives it from the new amount.
        assert_eq!(
            run.row_badge(others[0]).as_deref(),
            Some("Saved · 5 damage (half)")
        );
        assert_eq!(
            run.row_badge(others[1]).as_deref(),
            Some("Failed · 11 damage")
        );
        assert_eq!(
            run.page.halved().iter().copied().collect::<Vec<_>>(),
            vec![others[0]],
            "the half marks stay"
        );
        let mut targets = run.targets();
        targets.sort_unstable();
        assert_eq!(targets, others, "the targets stay");
        assert!(!run.has_inspiration(actor));
    }

    fn bloodied_bite() -> RollLink {
        let text = "Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Piercing damage, or 6 (1d8 + 2) Piercing damage if the target is Bloodied.";
        dice_text::find(text, "Bite")
            .into_iter()
            .find_map(|span| matches!(span.link, RollLink::D20 { .. }).then_some(span.link))
            .unwrap()
    }

    #[test]
    fn a_condition_the_run_can_tell_picks_the_damage() {
        let (mut run, actor) = live_actor();
        let target = (0..3).find(|row| *row != actor).unwrap();
        run.roll_link(ask(bloodied_bite(), actor));
        run.target(target, None);
        assert!(log_has(&run, "1d4"), "{:?}", run.fight.state().log);
        let max = run.fight.state().participants[target].max_hp.unwrap();
        run.fight.fixture_state().participants[target].set_hp(Some(max / 2));
        run.target(target, None);
        assert!(log_has(&run, "1d8"), "{:?}", run.fight.state().log);
        assert!(run.asking().is_none());
    }

    #[test]
    fn a_condition_only_the_dm_knows_asks_before_the_roll() {
        let (mut run, actor) = live_actor();
        let target = (0..3).find(|row| *row != actor).unwrap();
        let text = "Melee Attack Roll: +4, reach 5 ft. Hit: 9 (2d6 + 2) Bludgeoning damage, or 11 (2d8 + 2) Bludgeoning damage if the goat moved 20+ feet straight toward the target immediately before the hit.";
        let link = dice_text::find(text, "Ram")
            .into_iter()
            .find_map(|span| matches!(span.link, RollLink::D20 { .. }).then_some(span.link))
            .unwrap();
        run.roll_link(ask(link, actor));
        let lines = run.fight.state().log.len();
        run.target(target, None);
        assert_eq!(
            run.fight.state().log.len(),
            lines,
            "nothing rolls before the answer"
        );
        let asking = run.asking().cloned().unwrap();
        assert_eq!(
            asking.question,
            "The goat moved 20+ feet straight toward the target immediately before the hit:"
        );
        assert_eq!(asking.choices[0].0, "Yes · 2d8+2 bludgeoning");
        assert_eq!(asking.choices[1].0, "No · 2d6+2 bludgeoning");
        run.row_choice(target, RowChoice::Damage(0));
        assert!(log_has(&run, "2d8"), "{:?}", run.fight.state().log);
        assert!(run.asking().is_none());
        assert!(
            !run.dock.amount.is_empty() || run.hit_offer().is_some(),
            "the damage is in Amount, or offered when the total is short of the AC"
        );
    }

    #[test]
    fn the_chance_to_hit_counts_natural_ones_and_twenties_and_advantage() {
        assert_eq!(hit_chance(4, 13, Mode::Normal), 60);
        assert_eq!(hit_chance(4, 30, Mode::Normal), 5);
        assert_eq!(hit_chance(14, 10, Mode::Normal), 95);
        assert_eq!(hit_chance(4, 13, Mode::Advantage), 84);
        assert_eq!(hit_chance(4, 13, Mode::Disadvantage), 36);
        assert_eq!(
            [
                chance_words(hit_chance(14, 10, Mode::Advantage)),
                chance_words(hit_chance(4, 30, Mode::Disadvantage))
            ],
            [">99%", "<1%"]
        );
    }

    #[test]
    fn an_armed_attack_rolls_against_each_clicked_row_and_its_damage_fills_amount() {
        let (mut run, actor) = live_actor();
        run.roll_link(ask(attack(), actor));
        assert_eq!(run.panel_row(), actor);
        let target = (0..3).find(|row| *row != actor).unwrap();
        assert!(run.row_badge(target).unwrap().ends_with("% to hit"));
        run.fight.fixture_state().random = Random::controlled([20, 3, 4, 5, 6]);
        let steps = run.fight.history().len();
        assert!(run.target(target, None));
        assert_eq!(
            run.fight.history().len(),
            steps,
            "a roll is not an Undo step"
        );
        assert_eq!(
            run.page.selected(),
            target,
            "the target takes the dock's amount"
        );
        assert_eq!(run.panel_row(), actor, "the panel stays on the attacker");
        // A natural 20 doubles the dice and adds the bonus once.
        assert_eq!(run.dock.amount, "20");
        let armor = run.fight.state().participants[target].armor_class.unwrap();
        assert_eq!(
            run.row_badge(target).unwrap(),
            format!("Natural 20 · 24 vs AC {armor} · 20 damage"),
            "iter-19-R-ST2: the comparison stays beside the damage"
        );
        // Typed damage against a target that resists it: the row says so with the damage
        // after it, and its menu puts that in Amount; the DM decides. Another row's own
        // defence does not show here.
        let other = (0..3).find(|row| *row != actor && *row != target).unwrap();
        let text = |words: &str| serde_yaml_ng::Value::String(words.into());
        super::super::tests::with_field(
            &mut run,
            other,
            "splat_creature",
            "resistances_text",
            text("Piercing"),
        );
        assert_eq!(run.defence(other), None, "no roll against it");
        super::super::tests::with_field(
            &mut run,
            target,
            "splat_creature",
            "resistances_text",
            text("Cold; Piercing"),
        );
        assert_eq!(
            run.row_badge(target).unwrap(),
            format!("Natural 20 · 24 vs AC {armor} · 20 damage · Resists piercing: 10")
        );
        assert!(run.row_menu_sections(target).contains(&(
            "Resists piercing".to_owned(),
            vec![("Use 10 in Amount".to_owned(), RowChoice::Defended(10))]
        )));
        // The same hit against a resistance with words that limit it: the row says them and
        // both numbers, never one as fact.
        super::super::tests::with_field(
            &mut run,
            target,
            "splat_creature",
            "resistances_text",
            text("Cold; Piercing damage from magic weapons"),
        );
        let limited = "Resists piercing from magic weapons";
        assert_eq!(
            run.row_badge(target).unwrap(),
            format!("Natural 20 · 24 vs AC {armor} · 20 damage · {limited}: 10 or 20")
        );
        assert!(run.row_menu_sections(target).contains(&(
            limited.to_owned(),
            vec![
                (
                    "Use 10 in Amount: it holds".to_owned(),
                    RowChoice::Defended(10)
                ),
                (
                    "Use 20 in Amount: it does not".to_owned(),
                    RowChoice::Defended(20)
                ),
            ]
        )));
        run.row_choice(target, RowChoice::Defended(10));
        assert_eq!(run.dock.amount, "10");
        run.dock.step(Move::Amount("20".into()));
        assert!(
            run.armed().is_some(),
            "the action stays armed for the next attack"
        );
        // One meaning per state: armed, a Ctrl+click rolls with disadvantage and adds no
        // target; with nothing armed, it adds a target and rolls nothing.
        let other = (0..3).find(|row| *row != actor && *row != target).unwrap();
        let disadvantage = |run: &Run| {
            run.fight
                .state()
                .log
                .iter()
                .filter(|line| line.contains("2d20kl1"))
                .count()
        };
        run.fight.fixture_state().random = Random::controlled([2, 9, 3, 4, 5, 6]);
        run.row_click(other, super::super::view::RowClick::Ctrl);
        assert_eq!(disadvantage(&run), 1);
        assert!(
            run.page.also().is_empty(),
            "an armed Ctrl+click adds no target"
        );
        run.disarm();
        run.select(target);
        run.row_click(other, super::super::view::RowClick::Ctrl);
        assert_eq!(disadvantage(&run), 1, "an unarmed Ctrl+click rolls nothing");
        assert!(run.page.also().contains(&other));
        run.select(target);
        assert_eq!(run.panel_row(), target);
        run.apply(Command::Next).unwrap();
        assert!(run.dock.badges.is_empty() && run.armed().is_none());
    }

    #[test]
    fn a_save_applies_each_targets_damage_and_keeps_its_result() {
        let (mut run, actor) = live_actor();
        let save = fire_breath();
        run.roll_link(ask(save, actor));
        let others = other_rows(actor);
        run.target(others[0], None);
        run.target(others[1], None);
        let mut targets = run.targets();
        targets.sort_unstable();
        assert_eq!(targets, others);
        let [saved, failed] = [others[0], others[1]];
        run.set_save_total(saved, 15);
        run.set_save_total(failed, 9);
        let armed = run.armed().cloned().unwrap();
        assert_eq!(
            run.page.halved().iter().copied().collect::<Vec<_>>(),
            [saved]
        );
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        assert_eq!(run.dock.amount, "10");
        let badges = |run: &Run| [saved, failed].map(|row| run.row_badge(row));
        let expected = [
            Some("Saved · 5 damage (half)".into()),
            Some("Failed · 10 damage".into()),
        ];
        assert_eq!(badges(&run), expected);
        // Each target's own defences against the save's typed damage, on its own share.
        let set_defence = |run: &mut Run, row, field, words: &str| {
            super::super::tests::with_field(run, row, "splat_creature", field, words.into());
        };
        let defences = [
            (saved, "resistances_text", "Fire"),
            (failed, "immunities_text", "Poison, Fire; Charmed"),
        ];
        for (row, field, words) in defences {
            set_defence(&mut run, row, field, words);
        }
        assert_eq!(
            badges(&run),
            [
                Some("Saved · 5 damage (half) · Resists fire: 2".into()),
                Some("Failed · 10 damage · Immune to fire: 0".into())
            ]
        );
        // A manual override changes the amount shown and its defence calculation together.
        let key = run.fight.state().participants[saved].key.clone();
        run.toggle_half(&key);
        assert_eq!(
            run.row_badge(saved).as_deref(),
            Some("Saved · 10 damage · Resists fire: 5")
        );
        run.edit_amount("13".into());
        assert_eq!(run.row_badge(saved).as_deref(), Some("Saved · 13 damage"));
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        assert_eq!(
            run.row_badge(saved).as_deref(),
            Some("Saved · 10 damage · Resists fire: 5"),
            "the reroll keeps the DM’s mark and supplies new damage types"
        );
        run.half_made();
        for (row, field, _) in defences {
            set_defence(&mut run, row, field, "");
        }
        // What damage takes: temporary HP first, then HP.
        let hp = |run: &Run| {
            [saved, failed].map(|row| {
                let p = &run.fight.state().participants[row];
                p.hp().unwrap() + p.temporary_hp
            })
        };
        // Temporary HP takes damage first: the row and the Log still name what the row took.
        run.fight.fixture_state().participants[saved].temporary_hp = 0;
        run.fight.fixture_state().participants[failed].temporary_hp = 3;
        let before = hp(&run);
        let log = run.fight.state().log.len();
        // Enter: the dock applies Amount to its targets, then clears both.
        enter(&mut run);
        let after = hp(&run);
        assert_eq!(
            [before[0] - after[0], before[1] - after[1]],
            [5.min(before[0]), 10.min(before[1])],
            "each row loses its own amount"
        );
        assert_eq!(badges(&run), expected, "the result stays after Enter");
        let lines = run.fight.state().log[log..].join("\n");
        assert!(
            lines.contains("5 damage applied;")
                && lines.contains("10 damage applied (3 absorbed by temporary HP)"),
            "the Log names each row's own amount, as the row does: {lines}"
        );
        // iter-19-R2-2: a later step on a target is not the save's result. The save's
        // damage is spent, so no row shows save words for it, and the first result stays.
        run.page.select_row(failed);
        run.dock.step(Move::Amount("4".into()));
        assert_eq!(
            badges(&run),
            expected,
            "typing an amount keeps both results"
        );
        run.apply(Command::Damage(failed, 4)).unwrap();
        run.dock.step(Move::ClearAmount);
        assert_eq!(
            badges(&run),
            expected,
            "a later damage step keeps the save results"
        );
        run.page.select_row(actor);
        run.dock.step(Move::Amount("4".into()));
        assert_eq!(run.row_badge(actor), None, "no save words on another row");
        run.dock.step(Move::ClearAmount);

        run.undo();
        assert_eq!(badges(&run), expected);
        run.undo();
        assert_eq!(hp(&run), before, "Undo gives each row back its own HP");
        assert!(
            run.fight.state().roll_results.is_empty(),
            "Undo takes the applied results with the step"
        );
        assert_eq!(
            run.dock.amount, "10",
            "the save's damage is in Amount again"
        );
        assert_eq!(
            badges(&run),
            expected,
            "the armed save previews its damage again"
        );

        // Choose a defence before adding a second target. It remains a row decision.
        set_defence(&mut run, saved, "resistances_text", "Fire");
        run.target(failed, None);
        let resist = |run: &Run| {
            run.row_menu_sections(saved)
                .into_iter()
                .flat_map(|(_, choices)| choices)
                .find(|(label, _)| label == "Use 2 for this target")
                .expect("offer the resistance")
                .1
        };
        run.row_choice(saved, resist(&run));
        run.row_choice(failed, RowChoice::Save(false));
        let defended = [
            Some("Saved · 2 damage (defence) · Resists fire: 2".into()),
            Some("Failed · 10 damage".into()),
        ];
        assert_eq!(badges(&run), defended, "adding a target keeps the defence");
        run.row_choice(saved, resist(&run));
        // A sync review interrupts both targets after the DM has chosen resistance.
        super::super::tests::linked(&mut run, actor, "11");
        run.fight.fixture_syncs().insert(
            actor,
            crate::combat_sync::CombatSync::simulated_conflict(11, 10, 1),
        );
        assert_eq!(run.review_conflict(None), Some(actor), "review the caster");
        assert!(run.armed().is_none(), "review disarms the save");
        assert!(run.amount().is_empty(), "review clears the pending damage");
        run.resume_action();
        assert_eq!(badges(&run), defended, "Resume keeps each target’s defence");
        let log = run.fight.state().log.len();
        run.enter();
        assert_eq!(
            hp(&run),
            [before[0] - 2, before[1] - 10],
            "apply the defence to one row"
        );
        let lines = run.fight.state().log[log..].join("\n");
        assert!(
            lines.contains("2 damage applied;"),
            "log the resisted amount"
        );
        assert!(lines.contains("10 damage applied"), "log the other amount");
        run.undo();
        assert_eq!(
            (hp(&run), badges(&run)),
            (before, defended),
            "restore the defence"
        );
        run.edit_amount("14".into());
        assert_eq!(
            run.row_badge(saved).as_deref(),
            Some("Saved · 7 damage (half)"),
            "typed damage replaces the defence"
        );

        // A creature's listed spells that roll follow its own actions, in the panel, on the
        // action bar and by Ctrl+number, with its spell save DC. Druidcraft and Speak with
        // Animals roll nothing, and Longstrider has no save.
        run.disarm();
        let row = run.panel_row();
        let druid = "definitions/creatures/druid.md";
        let source = splat::content::definitions::source_file(druid).unwrap();
        let source = source.replacen(
            "1/Day Each: Animal Messenger",
            "1/Day Each: Thunderwave, Animal Messenger",
            1,
        );
        run.fight.fixture_state().participants[row].definition =
            std::sync::Arc::new(Entry::parse(druid, &source).unwrap());
        run.content = Some(std::sync::Arc::new(
            crate::lookup::ContentIndex::load(&[], None).unwrap(),
        ));
        let actions = run.chips(row);
        let labels: Vec<_> = actions.iter().map(|chip| chip.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Vine Staff +5",
                "Verdant Wisp +5",
                "Entangle DC 13",
                "Thunderwave DC 13",
                "Thunderwave DC 13",
                "Animal Messenger DC 13",
                "Moonbeam DC 13"
            ]
        );
        run.arm_by_number(4);
        assert_eq!(
            run.armed().map(|armed| &armed.link),
            Some(&RollLink::SaveDc {
                label: "Thunderwave".into(),
                ability: "Constitution".into(),
                dc: 13,
                success: OnSave::Half,
                damage: vec![DamagePart {
                    dice: "2d8".into(),
                    kind: Some("Thunder".into()),
                    when: None,
                }],
            })
        );

        let thunderwave = run.armed().unwrap().link.clone();
        let first = actions[3].spell_occurrence.unwrap();
        let last = actions[4].spell_occurrence.unwrap();
        assert_ne!(first, last);
        assert_eq!(run.armed().unwrap().occurrence, Some(first));
        run.arm_by_number(5);
        let second = run.armed().unwrap();
        assert_eq!(
            (&second.link, second.occurrence),
            (&thunderwave, Some(last))
        );
        let view = run.armed_view().unwrap();
        assert!(view.marks(&actions[4]) && !view.marks(&actions[3]));
        // A spell that needs concentration marks its caster, as a step with its own Undo;
        // Thunderwave needs none.
        let concentrating = |run: &Run| run.fight.state().participants[row].concentrates();
        assert!(!concentrating(&run), "Thunderwave needs no concentration");
        run.arm_by_number(7);
        assert!(!concentrating(&run), "arming Moonbeam does not cast it");
        run.row_choice(row, RowChoice::Save(true));
        assert!(concentrating(&run), "Moonbeam marks its caster");
        let name = run.fight.state().participants[row].name.clone();
        let on = |run: &Run| {
            run.fight.state().participants[row]
                .conc_spell()
                .map(str::to_owned)
        };
        assert_eq!(on(&run).as_deref(), Some("Moonbeam"));
        assert_eq!(
            run.undo_label(),
            format!("Undo: concentration on Moonbeam for {name}")
        );
        assert!(
            run.fight
                .state()
                .log
                .last()
                .unwrap()
                .ends_with("Concentrating on Moonbeam."),
            "a Log line: {:?}",
            run.fight.state().log.last()
        );
        // The same spell again is no step.
        let steps = run.fight.history().len();
        run.arm_by_number(7);
        run.row_choice(row, RowChoice::Save(true));
        assert_eq!(
            run.fight.history().len(),
            steps,
            "Moonbeam again is no step"
        );
        // A hit owes a save; a second spell (a Cast) ends Moonbeam and its save, as one step.
        // Undo of an unrelated step after it leaves the second spell; Undo of the second
        // spell puts back Moonbeam with its save.
        let other = (0..run.fight.state().participants.len())
            .find(|r| *r != row)
            .unwrap();
        run.apply(Command::Damage(row, 30)).unwrap();
        assert_eq!(run.fight.state().participants[row].conc_saves(), [15]);
        // Moonbeam is still armed: the Cast that ends it retires it in the same step.
        let moonbeam = run.armed().map(|armed| armed.occurrence);
        assert!(moonbeam.is_some(), "Moonbeam is armed");
        run.concentrate_on(row, "Hold Person");
        assert!(
            run.armed().is_none(),
            "the spell that ended is no longer armed"
        );
        assert_eq!(on(&run).as_deref(), Some("Hold Person"));
        assert!(
            run.fight.state().participants[row].conc_saves().is_empty(),
            "the first spell's save ends with it"
        );
        assert!(
            run.fight
                .state()
                .log
                .last()
                .unwrap()
                .ends_with("Concentration on Moonbeam ends. Concentrating on Hold Person."),
            "{:?}",
            run.fight.state().log.last()
        );
        run.apply(Command::Note(other, "Unrelated".into())).unwrap();
        run.undo();
        assert!(run.fight.state().participants[other].notes.is_empty());
        run.undo();
        assert_eq!(
            on(&run).as_deref(),
            Some("Moonbeam"),
            "Undo puts back Moonbeam"
        );
        assert_eq!(
            run.armed().map(|armed| armed.occurrence),
            moonbeam,
            "Undo arms Moonbeam again"
        );
        assert_eq!(run.fight.state().participants[row].conc_saves(), [15]);
        run.apply(Command::Concentration(row, false)).unwrap();
        // The end of concentration ends its spell: `Concentration::Off` has none.
        assert!(!concentrating(&run));
        run.row_choice(other, RowChoice::Save(true));
        assert!(
            !concentrating(&run),
            "a later target cannot restart a broken spell"
        );
        run.undo();
        run.undo();
        run.undo();
        assert!(!concentrating(&run));
        run.concentrate_on(row, "Hold Person");
        run.apply(Command::Damage(row, 12)).unwrap();
        let before = run.fight.state().log.clone();
        run.select(row);
        run.arm_by_number(7);
        run.disarm();
        assert_eq!(
            (&run.fight.state().log, run.fight.rows()[row].conc_saves()),
            (&before, &[10][..]),
            "Stop keeps the old spell and its save"
        );

        // The player rolls Vampiric Touch at the table. Keep the old spell and
        // its save until a hit, a miss or an applied amount commits the cast.
        let source = source.replace("Moonbeam", "Vampiric Touch");
        let caster = &mut run.fight.fixture_state().participants[row];
        caster.definition = std::sync::Arc::new(Entry::parse(druid, &source).unwrap());
        caster.side = "party".into();
        let arm = |run: &mut Run| {
            run.select(row);
            run.arm_by_number(7);
            run.target(other, None);
        };
        arm(&mut run);
        run.edit_amount("9".into());
        run.disarm();
        assert_eq!(
            run.fight.state().log,
            before,
            "typed damage and Stop do not cast"
        );
        arm(&mut run);
        let old_hp = health(&run);
        let target = &mut run.fight.fixture_state().participants[other];
        target.present = false;
        target.set_hp(None);
        run.edit_amount("9".into());
        run.enter();
        assert_eq!(run.fight.state().log, before, "a refused hit does not cast");
        let target = &mut run.fight.fixture_state().participants[other];
        target.present = true;
        target.set_hp(old_hp[other].0);
        run.enter();
        assert_eq!(
            on(&run).as_deref(),
            Some("Vampiric Touch"),
            "physical damage starts concentration"
        );
        assert_eq!(health(&run)[other], (Some(8), 0), "physical damage landed");
        run.undo();
        assert_eq!(
            (health(&run), run.fight.rows()[row].conc_saves()),
            (old_hp, &[10][..]),
            "undo the whole physical hit"
        );
        for (words, badge) in [
            ("Record hit", "Hit · type the damage"),
            ("Record miss", "Miss"),
        ] {
            arm(&mut run);
            let choice = run
                .row_menu_sections(other)
                .remove(0)
                .1
                .into_iter()
                .find(|(label, _)| label == words)
                .expect("physical attack ruling")
                .1;
            run.row_choice(other, choice);
            assert_eq!(
                on(&run).as_deref(),
                Some("Vampiric Touch"),
                "{words} starts concentration"
            );
            assert_eq!(
                run.row_badge(other).as_deref(),
                Some(badge),
                "{words} shows the ruling"
            );
            run.undo();
            run.edit_amount("1".into());
            run.enter();
            assert_eq!(
                on(&run).as_deref(),
                Some("Hold Person"),
                "{words} respects Undo"
            );
            run.undo();
        }
    }

    fn fire_breath() -> RollLink {
        dex_save("Fire Breath", "4d6", "Fire")
    }

    #[track_caller]
    fn enter(run: &mut Run) {
        assert!(!run.dock.amount.is_empty(), "there is save damage to apply");
        run.use_amount(super::super::dock::Press::Enter);
        assert!(
            run.dock.amount.is_empty(),
            "Enter clears the applied amount: {:?}",
            run.error
        );
    }

    /// Each row's HP and temporary HP.
    fn health(run: &Run) -> Vec<(Option<i64>, i64)> {
        run.fight
            .state()
            .participants
            .iter()
            .map(|p| (p.hp(), p.temporary_hp))
            .collect()
    }

    /// iter-20-R-FT1, and the transition table's save rows: arm, target, roll the damage,
    /// apply, Undo, apply again, next turn, and Undo of the turn.
    #[test]
    fn a_save_finishes_when_its_damage_applies_and_undo_arms_it_again() {
        let (mut run, actor, others) = live_with_targets();
        let (saved, failed) = (others[0], others[1]);
        run.roll_link(ask(fire_breath(), actor));
        run.target(saved, None);
        run.target(failed, None);
        run.set_save_total(saved, 15);
        run.set_save_total(failed, 9);
        let armed = run.armed().cloned().unwrap();
        run.half_made();
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        let before = health(&run);
        let shown = [run.row_badge(saved), run.row_badge(failed)];
        assert_eq!(
            shown,
            [
                Some("Saved · 5 damage (half)".to_owned()),
                Some("Failed · 10 damage".to_owned())
            ]
        );
        assert!(run.armed_view().unwrap().status.starts_with("2 targets."));

        // Apply: one Undo step; the save is finished.
        let steps = run.fight.history().len();
        enter(&mut run);
        let applied = health(&run);
        assert_eq!(run.fight.history().len(), steps + 1);
        assert!(
            run.armed().is_none(),
            "iter-20-R-FT1: the save tile disarms"
        );
        assert_eq!(
            [run.save_on_row(saved), run.save_on_row(failed)],
            [None, None],
            "the rows show their AC again"
        );
        assert_eq!(
            [run.row_badge(saved), run.row_badge(failed)],
            shown,
            "each row keeps its result"
        );
        // Must stay true: the panel stays on the caster, and nothing waits on the dock.
        assert_eq!(run.panel_row(), actor);
        assert_eq!(run.targets(), vec![actor]);
        assert!(run.dock.amount.is_empty());

        // Undo: HP back, and the save is armed again as it stood, with its results.
        run.undo();
        assert_eq!(health(&run), before);
        assert!(run.fight.state().roll_results.is_empty());
        let armed = run
            .armed()
            .expect("iter-20-R-FT1: Undo arms the save again");
        assert_eq!(armed.damage, Some(10));
        assert_eq!(run.dock.amount, "10");
        assert_eq!(run.save_on_row(saved), Some(("DEX".to_owned(), 15)));
        assert_eq!(run.save_on_row(failed), Some(("DEX".to_owned(), 9)));
        assert_eq!([run.row_badge(saved), run.row_badge(failed)], shown);
        let view = run.armed_view().unwrap();
        assert!(view.status.starts_with("2 targets."), "{}", view.status);
        assert!(
            view.actions
                .iter()
                .any(|(_, action)| *action == ArmedAction::RollDamage)
        );
        assert_eq!(run.panel_row(), actor);

        // Redo: the run is as the step left it, Amount and the targets too, so Enter after it
        // damages no one. Undo then arms the save again, as the first time.
        run.redo();
        assert_eq!(health(&run), applied);
        assert!(run.armed().is_none());
        assert_eq!(run.panel_row(), actor);
        assert_eq!(run.targets(), vec![actor]);
        assert!(
            run.dock.amount.is_empty(),
            "Redo spends the damage in Amount"
        );
        run.use_amount(super::super::dock::Press::Enter);
        assert_eq!(health(&run), applied, "Enter after Redo damages no one");
        run.undo();
        assert_eq!(health(&run), before);
        assert_eq!(run.dock.amount, "10");

        // Apply again: the same amounts, and the save finishes again.
        enter(&mut run);
        assert_eq!(health(&run), applied);
        assert!(run.armed().is_none());
        assert_eq!([run.row_badge(saved), run.row_badge(failed)], shown);

        // Next turn: the results go. Undo of the turn brings back the applied results, which
        // belong to the step, but not the armed save.
        run.apply(Command::Next).unwrap();
        assert_eq!([run.row_badge(saved), run.row_badge(failed)], [None, None]);
        run.undo();
        assert_eq!([run.row_badge(saved), run.row_badge(failed)], shown);
        assert!(run.armed().is_none());
        // Undo of the damage step after that arms the save again, once.
        run.undo();
        assert!(run.armed().is_some());

        run.redo();
        let before = run.fight.state().clone();
        run.reconcile_sync_history(&before, &[failed], &[]);
        assert!(
            run.casts.is_empty(),
            "a sheet update retires the dropped save"
        );
    }

    /// The transition table's attack rows: roll, apply, the next target, Stop, the next
    /// action, and next turn.
    #[test]
    fn an_attacks_results_end_with_the_next_action_or_turn_and_not_with_stop() {
        let (mut run, actor, others) = live_with_targets();
        // X4, review of PR 292: a recharge roll's result, before the attack.
        run.apply(Command::Condition(actor, "Fire Breath recharge 5-6".into()))
            .unwrap();
        let at = run.fight.state().participants[actor].conditions.len() - 1;
        run.apply(Command::Recharge(actor, at)).unwrap();
        run.fight.fixture_state().random = Random::controlled([3]);
        run.apply(Command::Recharge(actor, at)).unwrap();
        assert!(
            run.recharge_result()
                .is_some_and(|recharged| recharged.words.ends_with("still spent."))
        );
        run.roll_link(ask(attack(), actor));
        run.fight.fixture_state().random = Random::controlled([12, 3, 4]);
        run.target(others[0], None);
        let first = run.row_badge(others[0]).unwrap();
        assert!(first.ends_with(" damage"), "{first}");
        // The attack is the next act: the recharge's die and footer line go with it.
        assert!(
            run.recharge_result().is_none() && run.dock_roll().is_none(),
            "{:?}",
            run.dock_roll()
        );
        // Apply: Undo has the step; the attack stays armed for the next target.
        enter(&mut run);
        assert!(run.armed().is_some());
        assert_eq!(run.row_badge(others[0]).as_deref(), Some(first.as_str()));
        // The next target: its own result, and the first keeps its own.
        run.fight.fixture_state().random = Random::controlled([15, 5, 6]);
        run.target(others[1], None);
        let second = run.row_badge(others[1]).unwrap();
        assert!(second.ends_with(" damage") && second != first, "{second}");
        assert_eq!(run.row_badge(others[0]).as_deref(), Some(first.as_str()));
        // Undo of the apply: HP back, and a roll is history, so the results stay.
        run.undo();
        assert!(run.armed().is_some());
        assert_eq!(run.row_badge(others[0]).as_deref(), Some(first.as_str()));
        // Stop: disarmed, and the results stay until the next action or turn.
        run.disarm();
        assert!(run.armed().is_none());
        assert_eq!(run.row_badge(others[1]).as_deref(), Some(second.as_str()));
        // The next action: the results of the last one go.
        run.roll_link(ask(attack(), actor));
        assert!(run.row_badge(others[1]).unwrap().ends_with("% to hit"));
        run.fight.fixture_state().random = Random::controlled([12, 3, 4]);
        run.target(others[0], None);
        // Next turn: disarmed, and no row keeps a result.
        run.apply(Command::Next).unwrap();
        assert!(
            run.amount().is_empty(),
            "rolled damage cannot follow the new turn"
        );
        assert!(run.armed().is_none());
        assert!((0..3).all(|row| run.row_badge(row).is_none()));
    }

    fn frost_breath() -> RollLink {
        dex_save("Frost Breath", "2d6", "Cold")
    }

    /// Save A applied to both others, then Next turn. Returns the row that is not the new
    /// actor, A's result on it, and the new actor.
    fn save_applied_then_next_turn(run: &mut Run) -> (usize, String, usize) {
        let actor = run.current().unwrap();
        let others = other_rows(actor);
        run.roll_link(ask(fire_breath(), actor));
        for row in &others {
            run.target(*row, None);
            run.set_save_total(*row, 1);
        }
        let armed = run.armed().cloned().unwrap();
        roll_damage(run, &armed, [1, 1, 1, 1]);
        enter(run);
        let results = run.fight.state().roll_results.clone();
        run.apply(Command::Next).unwrap();
        let actor = run.current().unwrap();
        let row = *others.iter().find(|row| **row != actor).unwrap();
        let result = results.get(&row).cloned().unwrap();
        assert!(run.row_badge(row).is_none(), "Next turn clears the rows");
        (row, result, actor)
    }

    /// Review repair 2, on the live path: save A applied, Next turn, save B armed and its
    /// damage rolled, then Undo of the turn brings A's applied result back into the state.
    /// B's target shows what Enter gives it now, not A's result.
    #[test]
    fn undo_of_the_turn_never_shows_an_older_result_over_a_new_saves_words() {
        let mut run = live();
        let (row, older, actor) = save_applied_then_next_turn(&mut run);
        run.roll_link(ask(frost_breath(), actor));
        run.target(row, None);
        run.set_save_total(row, 1);
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [6, 6]);
        assert_eq!(run.dock.amount, "12");
        run.undo();
        assert_eq!(
            run.fight.state().roll_results.get(&row),
            Some(&older),
            "Undo of the turn brings A's applied result back into the state"
        );
        assert_eq!(
            run.row_badge(row).as_deref(),
            Some("Failed · 12 damage"),
            "B's target shows the Amount words, not A's {older:?}"
        );
    }

    /// Review repair 2: B's damage, rolled after Undo brought A's result back, takes that
    /// result off B's target, so it does not show again when B stops.
    #[test]
    fn a_new_saves_damage_takes_an_older_result_off_its_target() {
        let mut run = live();
        let (row, older, actor) = save_applied_then_next_turn(&mut run);
        run.roll_link(ask(frost_breath(), actor));
        run.target(row, None);
        run.set_save_total(row, 1);
        run.undo();
        assert_eq!(run.fight.state().roll_results.get(&row), Some(&older));
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [6, 6]);
        assert_eq!(run.row_badge(row).as_deref(), Some("Failed · 12 damage"));
        assert_eq!(run.fight.state().roll_results.get(&row), None);
        run.disarm();
        assert_eq!(run.row_badge(row), None, "A's {older:?} does not come back");

        // Re-check finding 3: a rolled attack's dice belong to its own badge. Two rows show an
        // attack each, with its dice. A later result on the first row with the very same words
        // (a save's applied result) shows no attack dice; the second row keeps its own.
        let others: Vec<usize> = (0..run.fight.state().participants.len())
            .filter(|other| *other != actor)
            .collect();
        let (first, second) = (others[0], others[1]);
        for target in [first, second] {
            let outcome = crate::rolls::make(
                "Rival",
                &attack(),
                Mode::Normal,
                (1, 0),
                None,
                &mut Random::controlled([10, 3, 3, 3, 3, 3]),
            )
            .unwrap();
            run.show_attack(target, &outcome);
        }
        let words = run.row_badge(first).unwrap();
        assert!(run.row_badge_detail(first).is_some(), "the attack's dice");
        run.fight
            .fixture_state()
            .roll_results
            .insert(first, words.clone());
        assert_eq!(run.row_badge(first), Some(words), "the same words");
        assert_eq!(
            run.row_badge_detail(first),
            None,
            "a later result with equal words shows no attack's dice"
        );
        assert!(
            run.row_badge_detail(second).is_some(),
            "another row's attack keeps its own"
        );

        // Re-check 3: a save applied on two targets, Next turn, an attack armed, Undo of the
        // turn (the save's results come back), then the attack rolled on one target. That row
        // shows the attack with its dice and Amount its damage; the other keeps its save.
        let mut run = live();
        let (row, older, actor) = save_applied_then_next_turn(&mut run);
        run.roll_link(ask(attack(), actor));
        run.undo();
        let saved = run.fight.state().roll_results.clone();
        assert_eq!(saved.get(&row), Some(&older), "Undo brings the save back");
        assert!(run.armed().is_some(), "the attack stays armed");
        run.fight.fixture_state().random = Random::controlled([12, 3, 4, 3, 4]);
        run.row_choice(row, RowChoice::Roll(Mode::Normal, false));
        let shown = run.row_badge(row).unwrap();
        assert_ne!(shown, older, "the fresh attack, not the save: {shown}");
        assert!(
            shown.ends_with(&format!("{} damage", run.dock.amount)),
            "{shown}"
        );
        assert!(run.row_badge_detail(row).is_some(), "with its dice");
        let other = saved.keys().find(|other| **other != row).copied().unwrap();
        assert_eq!(
            run.row_badge(other),
            saved.get(&other).cloned(),
            "the other target keeps its save"
        );

        // #1089: arming takes the run's older results away. They are not saved
        // (`State::roll_results`), so arm, a step, Undo and Redo leave the file and the run the
        // same.
        let dir = tempfile::tempdir().unwrap();
        let campaign = uuid::Uuid::new_v4();
        let mut run = live();
        let actor = run.current().unwrap();
        let row = (0..3).find(|row| *row != actor).unwrap();
        run.roll_link(ask(fire_breath(), actor));
        run.target(row, None);
        run.set_save_total(row, 1);
        let armed = run.armed().cloned().unwrap();
        run.fight.fixture_state().random = Random::controlled([1, 1, 1, 1]);
        run.save_damage(&armed).unwrap();
        enter(&mut run);
        run.configure_storage(campaign, dir.path(), Default::default())
            .unwrap();
        run.save().unwrap();
        let path = run.path().unwrap().to_path_buf();
        assert!(
            !run.fight.state().roll_results.is_empty(),
            "the save's results"
        );
        run.roll_link(ask(attack(), actor));
        assert!(
            run.fight.state().roll_results.is_empty(),
            "arming took them away"
        );
        run.apply(Command::Damage(row, 1)).unwrap();
        run.save().unwrap();
        let state = |run: &Run| serde_json::to_value(run.fight.state()).unwrap();
        let on_disk = |path: &std::path::Path| state(&Run::open(path, campaign).unwrap());
        run.undo();
        assert_eq!(
            on_disk(&path),
            state(&run),
            "after Undo, disk and memory agree"
        );
        run.redo();
        assert_eq!(
            on_disk(&path),
            state(&run),
            "after Redo, disk and memory agree"
        );
    }

    /// Review repair 3: Undo of a save's damage step arms the save again as it stood. A
    /// later action's result and its kept reroll were not part of it, and go.
    #[test]
    fn undo_of_a_saves_damage_takes_a_later_actions_result_and_reroll_away() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        let others = other_rows(actor);
        let (target, player) = (others[0], others[1]);
        inspired_player(&mut run, player);
        run.roll_link(ask(fire_breath(), actor));
        run.target(target, None);
        run.set_save_total(target, 1);
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        let save_words = run.row_badge(target);
        assert!(save_words.is_some());
        enter(&mut run);
        // A later action: the player's attack, rolled for them against the caster.
        run.roll_link(ask(attack(), player));
        run.fight.fixture_state().random = Random::controlled([12, 3, 4]);
        run.row_choice(actor, RowChoice::Roll(Mode::Normal, false));
        assert!(run.row_badge(actor).unwrap().ends_with(" damage"));
        assert!(offers_reroll(&run, actor));
        run.undo();
        assert!(
            run.armed()
                .is_some_and(|armed| matches!(armed.link, RollLink::SaveDc { .. }))
        );
        assert_eq!(run.row_badge(actor), None, "the attack's result goes");
        assert!(!offers_reroll(&run, actor), "its reroll goes");
        // Must stay true: the save's own target shows its words again.
        assert_eq!(run.row_badge(target), save_words);
    }

    /// The transition table's last rows, and the carried row-index limit: a result belongs to
    /// a participant. Rows only join at the end of the roster, so a move keeps each result on
    /// its own participant, and a row that Undo takes away takes its result and target too.
    #[test]
    fn a_result_stays_with_its_participant_when_rows_move_or_go() {
        let (mut run, actor) = live_actor();
        run.apply(Command::AddGroup(
            super::super::tests::guard_group("Tied", 2),
            Some(15),
        ))
        .unwrap();
        assert_eq!(run.fight.state().participants.len(), 5);
        let (old, new) = ((0..3).find(|row| *row != actor).unwrap(), 3);
        let names = [old, new].map(|row| run.fight.state().participants[row].name.clone());
        run.roll_link(ask(fire_breath(), actor));
        run.row_choice(old, RowChoice::Save(false));
        run.row_choice(new, RowChoice::Save(false));
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        enter(&mut run);
        let results = [old, new].map(|row| run.row_badge(row).unwrap());
        // A move changes the order, not the rows: each result stays with its participant.
        let order = run.fight.state().order.clone();
        run.apply(Command::MoveArrivalBefore(new, 1)).unwrap();
        assert_ne!(run.fight.state().order, order, "the arrival moved");
        for (at, row) in [old, new].into_iter().enumerate() {
            assert_eq!(run.fight.state().participants[row].name, names[at]);
            assert_eq!(run.row_badge(row).as_deref(), Some(results[at].as_str()));
        }
        // Undo the move, then the save's step: the save is armed again on both rows.
        run.undo();
        run.undo();
        assert!(run.page.also().contains(&new) || run.page.selected() == new);
        assert!(run.row_badge(new).is_some());
        // Undo of the arrival takes its rows away, with the save's target and result there.
        run.undo();
        assert_eq!(run.fight.state().participants.len(), 3);
        assert!(
            run.page
                .also()
                .iter()
                .chain(run.page.halved())
                .all(|row| *row < 3)
        );
        assert!(
            run.dock
                .saves
                .keys()
                .chain(run.dock.badges.keys())
                .all(|row| *row < 3)
        );
        assert!(run.page.selected() < 3);
        assert_eq!(run.fight.state().participants[old].name, names[0]);
        assert!(
            run.row_badge(old).is_some(),
            "the other target keeps its result"
        );
        // Amount names only rows that are still here.
        let amount = run.dock.amount.parse().unwrap();
        assert!(
            run.apply(run.amount_command(amount, super::super::dock::Act::Damage))
                .is_ok()
        );
        // If the first target leaves instead, the remaining target gets the exact share
        // it had in the preview. The caster cannot take the removed row's place.
        run.apply(Command::AddGroup(
            super::super::tests::guard_group("More", 2),
            Some(15),
        ))
        .unwrap();
        run.roll_link(ask(fire_breath(), actor));
        run.target(new, None);
        run.target(old, None);
        run.set_save_total(old, 20);
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [1, 2, 3, 5]);
        assert_eq!(run.dock.amount, "11");
        run.undo();
        assert_eq!(run.page.selected(), old);
        assert_eq!(run.targets(), [old]);
        assert_eq!(run.dock.amount, "5");
        assert_eq!(
            run.row_badge(old).as_deref(),
            Some("Saved · 5 damage (half)")
        );
    }

    #[test]
    fn a_lone_target_that_saves_is_given_its_half_and_its_row_says_so() {
        let (mut run, actor) = live_actor();
        let save = fire_breath();
        run.roll_link(ask(save, actor));
        let target = (0..3).find(|row| *row != actor).unwrap();
        run.target(target, None);
        run.set_save_total(target, 16);
        let armed = run.armed().cloned().unwrap();
        assert_eq!(run.row_badge(target), None, "no result before the damage");
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        assert_eq!(run.dock.amount, "5");
        assert!(
            run.armed_view()
                .unwrap()
                .status
                .contains("Enter applies half damage")
        );
        assert_eq!(
            run.row_badge(target).as_deref(),
            Some("Saved · 5 damage (half)")
        );
        // A DM who types another amount sees what Enter gives.
        run.toggle_key_row_half();
        assert_eq!(run.dock.amount, "10");
        assert_eq!(run.row_badge(target).as_deref(), Some("Saved · 10 damage"));
        run.toggle_key_row_half();
        assert_eq!(run.dock.amount, "5");
        run.edit_amount("7".into());
        assert!(
            run.armed_view()
                .unwrap()
                .status
                .contains("Enter applies Amount")
        );
        assert_eq!(run.row_badge(target).as_deref(), Some("Saved · 7 damage"));
        run.apply(run.amount_command(7, super::super::dock::Act::Damage))
            .unwrap();
        run.dock.step(Move::ClearAmount);
        assert_eq!(run.row_badge(target).as_deref(), Some("Saved · 7 damage"));
        // A row outside the save's targets says nothing.
        let other = (0..3).find(|row| *row != actor && *row != target).unwrap();
        assert_eq!(run.row_badge(other), None);
    }

    #[test]
    fn an_attack_armed_with_advantage_states_its_mode_once_in_the_hint() {
        let (mut run, actor) = live_actor();
        let target = (0..3).find(|row| *row != actor).unwrap();
        let mut advantage = ask(attack(), actor);
        advantage.mode = Mode::Advantage;
        run.roll_link(advantage);
        let view = run.armed_view().unwrap();
        assert!(
            view.status.starts_with("With advantage. Click a target"),
            "iter-19-R-FT2: {}",
            view.status
        );
        assert!(run.row_badge(target).unwrap().ends_with("% to hit"));
        let mut disadvantage = ask(attack(), actor);
        disadvantage.mode = Mode::Disadvantage;
        run.roll_link(disadvantage);
        assert!(
            run.armed_view()
                .unwrap()
                .status
                .starts_with("With disadvantage. ")
        );
        assert!(run.row_badge(target).unwrap().ends_with("% to hit"));
        // A plain roll names no mode.
        run.roll_link(ask(attack(), actor));
        assert!(
            run.armed_view()
                .unwrap()
                .status
                .starts_with("Click a target")
        );
        assert!(run.row_badge(target).unwrap().ends_with("% to hit"));
    }

    #[test]
    fn an_attack_shows_its_total_against_the_rows_ac_with_no_verdict() {
        let (mut run, actor) = live_actor();
        let target = (0..3).find(|row| *row != actor).unwrap();
        let armor = run.fight.state().participants[target].armor_class.unwrap();
        run.roll_link(ask(attack(), actor));
        // Below the AC, at it, and a natural 1: each the same plain comparison, for the DM to
        // rule on. At or above the AC Amount gets the damage; short of it Amount stays empty,
        // so Enter deals nothing, and the dock offers the damage instead.
        for (face, meets) in [(armor - 5, false), (armor - 4, true), (1, false)] {
            run.fight.fixture_state().random = Random::controlled([face as u32, 1, 1]);
            run.target(target, None);
            let badge = run.row_badge(target).unwrap();
            let condition = if meets { "" } else { "if it hits, " };
            assert!(
                badge.ends_with(&format!("{} vs AC {armor} · {condition}4 damage", face + 4))
                    && !badge.contains("Hits")
                    && !badge.contains("Misses"),
                "iter-19-R-ST2: {face}: {badge}"
            );
            if meets {
                assert_eq!((run.dock.amount.as_str(), run.hit_offer()), ("4", None));
            } else {
                assert_eq!(run.dock.amount, "", "{face}");
                assert_eq!(run.hit_offer().map(|offer| offer.damage), Some(4));
            }
        }
        assert!(run.armed_view().unwrap().status.starts_with("Natural 1."));
        // One press puts the offer in Amount; the offer then ends.
        run.take_hit_offer();
        assert_eq!((run.dock.amount.as_str(), run.hit_offer()), ("4", None));
        // The offer is its attack's: another act of the DM ends it.
        run.dock.step(Move::ClearAmount);
        run.fight.fixture_state().random = Random::controlled([1, 1, 1]);
        run.target(target, None);
        assert!(run.hit_offer().is_some());
        let other = (0..3).find(|row| *row != actor && *row != target).unwrap();
        run.apply(Command::Note(other, "Unrelated".into())).unwrap();
        assert_eq!(run.hit_offer(), None);
        // One attack's damage lands on one participant. Miss, disarm, add another target, take
        // it back: the offer ended with the disarm and stays ended.
        let miss = |run: &mut super::Run| {
            run.roll_link(ask(attack(), actor));
            run.fight.fixture_state().random = Random::controlled([1, 1, 1]);
            run.target(target, None);
            assert!(run.hit_offer().is_some());
        };
        let hps = |run: &super::Run| {
            (
                run.fight.state().participants[target].hp(),
                run.fight.state().participants[other].hp(),
            )
        };
        let enter = |run: &mut super::Run| {
            run.take_hit_offer();
            run.use_amount(super::super::dock::Press::Enter);
        };
        let before = hps(&run);
        miss(&mut run);
        run.disarm();
        assert_eq!(run.hit_offer(), None, "a disarm ends it");
        run.toggle_target(other);
        enter(&mut run);
        assert_eq!(hps(&run), before, "I and Enter after a disarm deal nothing");
        run.clear_targets();
        miss(&mut run);
        run.toggle_target(other);
        assert_eq!(run.hit_offer(), None, "another target ends it");
        run.toggle_target(other);
        assert_eq!(run.hit_offer(), None, "and it does not come back");
        enter(&mut run);
        assert_eq!(hps(&run), before);
        // Typed words, then deleted: the edit ended it.
        miss(&mut run);
        run.edit_amount("7".into());
        run.edit_amount(String::new());
        assert_eq!(run.hit_offer(), None, "an edit of Amount ends it");

        // An improvised participant can have HP but no AC.
        run.fight.fixture_state().participants[target].armor_class = None;
        run.fight.fixture_state().random = Random::controlled([12, 1, 1]);
        run.target(target, None);
        run.use_amount(super::super::dock::Press::Enter);
        assert!(
            hps(&run) == before
                && run.amount().is_empty()
                && run.hit_offer().map(|offer| offer.damage) == Some(4)
                && run.armed_view().unwrap().status.starts_with("AC unknown."),
            "an ordinary attack with no AC waits for a ruling"
        );
        run.fight.fixture_state().random = Random::controlled([20, 1, 1, 1, 1]);
        run.target(target, None);
        assert_eq!(run.amount(), "6", "a natural 20 needs no AC");
    }

    #[test]
    fn a_saves_damage_follows_its_condition_or_asks_when_the_targets_differ() {
        let link = death_glare();
        let (mut run, actor, others) = live_with_targets();
        run.roll_link(ask(link, actor));
        let armed = run.armed().cloned().unwrap();
        // One target above the limit: the damage rolls.
        run.fight.fixture_state().participants[others[0]].set_hp(Some(30));
        run.target(others[0], None);
        roll_damage(&mut run, &armed, [2, 3, 4]);
        assert_eq!(run.dock.amount, "9");
        // At the limit or under it: no damage rolls, and the row says so.
        run.fight.fixture_state().participants[others[0]].set_hp(Some(20));
        let lines = run.fight.state().log.len();
        run.save_damage(&armed).unwrap();
        assert_eq!(run.fight.state().log.len(), lines);
        assert_eq!(
            run.dock.amount, "",
            "the 9 from before must not wait for Enter"
        );
        assert_eq!(
            run.dock
                .badges
                .get(&others[0])
                .map(|badge| badge.words.as_str()),
            Some("No damage · see the text")
        );
        // Two targets that differ: one roll cannot be both, so the DM says.
        run.fight.fixture_state().participants[others[1]].set_hp(Some(30));
        run.target(others[1], None);
        run.save_damage(&armed).unwrap();
        let asking = run.asking().cloned().unwrap();
        assert_eq!(asking.question, "The target has more than 20 Hit Points:");
        assert_eq!(asking.choices[0].0, "Yes · 3d8 psychic");
        assert_eq!(asking.choices[1].0, "No · no dice");
        run.fight.fixture_state().random = Random::controlled([1, 1, 1]);
        run.row_choice(asking.row, RowChoice::Damage(0));
        assert_eq!(run.dock.amount, "3");
        assert!(run.asking().is_none());
    }

    // The next three tests are the reviewer's own probes of the merge with main's save results.

    #[test]
    fn a_target_added_after_the_roll_shows_what_enter_gives_it_not_an_older_result() {
        let (mut run, actor) = live_actor();
        let (armed, others) = armed_save(&mut run, actor);
        for row in &others {
            run.set_save_total(*row, 1);
        }
        run.fight.fixture_state().random = Random::controlled([1, 2, 3]);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.dock.amount, "6");
        enter(&mut run);
        let later = *others
            .iter()
            .find(|row| **row != run.page.selected())
            .unwrap();
        assert_eq!(run.row_badge(later).as_deref(), Some("Failed · 6 damage"));
        // iter-20-R-FT1: the applied save is finished. Armed again, it starts afresh: the
        // applied result goes, and a target added after the new roll shows what Enter gives.
        assert!(run.armed().is_none());
        run.roll_link(ask(armed.link.clone(), actor));
        assert_eq!(run.row_badge(later), None, "the applied result goes");
        let first = *others.iter().find(|row| **row != later).unwrap();
        run.target(first, None);
        run.set_save_total(first, 1);
        run.fight.fixture_state().random = Random::controlled([4, 4, 4]);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.dock.amount, "12");
        assert_eq!(
            run.row_badge(run.page.selected()).as_deref(),
            Some("Failed · 12 damage")
        );
        run.fight.fixture_state().random = Random::controlled([1]);
        run.target(later, None);
        assert_eq!(run.dock.amount, "12");
        assert!(
            run.save_results(&run.amount_command(12, super::super::dock::Act::Damage))
                .contains(&(later, "Failed · 12 damage".into()))
        );
        assert_eq!(
            run.row_badge(later).as_deref(),
            Some("Failed · 12 damage"),
            "the added target must show what Enter will apply"
        );
    }

    #[test]
    fn no_damage_takes_the_place_of_a_result_applied_before() {
        let link = death_glare();
        let (mut run, actor) = live_actor();
        let (_, others) = armed_save(&mut run, actor);
        run.roll_link(ask(link.clone(), actor));
        let target = others[0];
        run.fight.fixture_state().participants[target].set_hp(Some(25));
        run.row_choice(target, RowChoice::Save(false));
        run.fight.fixture_state().random = Random::controlled([2, 3, 4]);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.dock.amount, "9");
        enter(&mut run);
        assert!(run.fight.state().participants[target].hp().unwrap() <= 20);
        assert!(run.row_badge(target).unwrap().contains("9 damage"));
        // iter-20-R-FT1: the applied save is finished; the DM arms it again at the target.
        assert!(run.armed().is_none());
        run.roll_link(ask(link, actor));
        run.target(target, None);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.dock.amount, "");
        assert_eq!(run.armed().unwrap().damage, None);
        assert_eq!(
            run.dock
                .badges
                .get(&target)
                .map(|badge| badge.words.as_str()),
            Some("No damage · see the text")
        );
        assert_eq!(
            run.row_badge(target).as_deref(),
            Some("No damage · see the text"),
            "the row must show the condition's new result"
        );
    }

    #[test]
    fn a_second_roll_and_a_reroll_keep_the_current_damage_and_the_half_marks() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        inspired_player(&mut run, actor);
        let (_, others) = armed_save(&mut run, actor);
        run.set_save_total(others[0], 15);
        run.set_save_total(others[1], 1);
        run.half_made();
        run.fight.fixture_state().random = Random::controlled([1, 2, 3, 4, 4, 4, 6]);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.armed().unwrap().damage, Some(6));
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.armed().unwrap().damage, Some(12));
        let kept = run.dock.reroll.as_ref().unwrap();
        assert_eq!(
            kept.save.as_ref().unwrap().0.damage,
            Some(6),
            "snapshot has old damage, intentionally not identity"
        );
        assert!(run.reroll_stands(kept));
        let die = kept.outcome.dice()[0].1;
        run.row_choice(others[0], RowChoice::Reroll(die));
        assert_eq!(run.armed().unwrap().damage, Some(14));
        assert_eq!(run.dock.amount, "14");
        assert_eq!(
            run.row_badge(others[0]).as_deref(),
            Some("Saved · 7 damage (half)")
        );
        assert_eq!(
            run.row_badge(others[1]).as_deref(),
            Some("Failed · 14 damage")
        );
        assert!(!run.has_inspiration(actor));
        let before: Vec<_> = others
            .iter()
            .map(|row| run.fight.state().participants[*row].hp())
            .collect();
        enter(&mut run);
        assert!(
            run.armed().is_none(),
            "iter-20-R-FT1: the applied save is finished"
        );
        run.undo();
        assert_eq!(
            others
                .iter()
                .map(|row| run.fight.state().participants[*row].hp())
                .collect::<Vec<_>>(),
            before
        );
        // The applied results go with their step; the save is armed again with the damage
        // it had, the rerolled 14, and each row says again what Enter gives it.
        assert!(run.fight.state().roll_results.is_empty());
        assert_eq!(run.armed().unwrap().damage, Some(14));
        assert_eq!(
            run.row_badge(others[0]).as_deref(),
            Some("Saved · 7 damage (half)")
        );
        assert_eq!(
            run.row_badge(others[1]).as_deref(),
            Some("Failed · 14 damage")
        );
        // The reroll was spent, and a step ends a kept roll for good.
        assert!(run.dock.reroll.is_none());
    }

    #[test]
    fn a_check_rolls_at_once_onto_the_actors_row_and_a_save_falls_back_to_the_modifier() {
        let (mut run, actor) = live_actor();
        run.fight.fixture_state().random = Random::controlled([12]);
        run.roll_link(ask(RollLink::d20(D20::Check, 2, "Dexterity"), actor));
        assert_eq!(
            run.dock
                .badges
                .get(&actor)
                .map(|badge| badge.words.as_str()),
            Some("14 Dexterity check")
        );
        assert!(run.armed().is_none());
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let entry = Entry::parse("Aboleth.md", source).unwrap();
        assert!(save_bonus(&entry, "Dexterity").is_some());
    }
}
