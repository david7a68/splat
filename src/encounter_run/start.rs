//! How a creature's rows start in Setup: initiative by a roll or by the stat block's score
//! (10 + its bonus), and HP by the stat block's average or rolled from its dice. The choice is
//! kept on each row (`Participant::initiative_by`, `Participant::hp_by`), and its default is
//! a roll and the average, as a run without the choice has. One choice covers the rows of one
//! creature (`creature_rows`), and each row takes its value from its own stat block.
use super::{Grouping, Participant, Run, State};
use crate::encounter_settings::GroupingWords;
use splat::content::overrides::Base;
use splat::execution::dice::Dice;
pub use splat_campaign::encounter_run::{HpBy, InitiativeBy, TAG_LIMIT};
use splat_campaign::encounter_run::{Phase, roll_initiative};
use std::collections::BTreeMap;

/// The rows of the creature of the row at `index`: every NPC row of the run with its stat
/// block (`definition.id`), whatever group or arrival brought it. The menu's words, its
/// checks and the step all take this one set.
pub fn creature_rows(state: &State, index: usize) -> Vec<usize> {
    let Some(row) = state.participants.get(index).filter(|p| p.npc) else {
        return Vec::new();
    };
    let id = row.definition.id;
    state
        .participants
        .iter()
        .enumerate()
        .filter(|(_, p)| p.npc && p.definition.id == id)
        .map(|(at, _)| at)
        .collect()
}

/// Preserve first appearance so the same dice go to the same rows.
fn blocks(state: &State, rows: &[usize], grouping: Grouping) -> Vec<Vec<usize>> {
    let mut blocks = Vec::new();
    let mut positions = BTreeMap::new();
    for &i in rows {
        let key = Run::roll_key(&state.participants[i], grouping);
        let at = *positions.entry(key).or_insert_with(|| {
            blocks.push(Vec::new());
            blocks.len() - 1
        });
        blocks[at].push(i);
    }
    blocks
}

/// Each shared initiative belongs to the first participant in the block.
/// The whole block receives the same total and the same roll identity.
pub(super) fn share_total(
    participants: &mut [Participant],
    rows: impl Iterator<Item = usize>,
    total: i64,
) {
    let mut key = None;
    for i in rows {
        let p = &mut participants[i];
        let leader = key.get_or_insert_with(|| p.key.clone());
        p.initiative = Some(total);
        p.shared_roll = Some(leader.clone());
    }
}

/// Each block rolls once, using its first member's bonus and mode.
fn roll_block(state: &mut State, rows: &[usize]) -> Result<(i64, i64, i64), String> {
    let leader = &state.participants[rows[0]];
    let bonus = leader
        .initiative_bonus
        .ok_or_else(|| format!("Set an initiative bonus for {}.", leader.name))?;
    let (die, total) = roll_initiative(&mut state.random, bonus, leader.initiative_mode)?;
    share_total(&mut state.participants, rows.iter().copied(), total);
    Ok((die, bonus, total))
}

/// The grouping is for this roll only. The campaign setting is outside the combat state.
pub(super) fn roll_npcs(state: &mut State, grouping: Grouping) -> Result<String, String> {
    if state.phase != Phase::Setup {
        return Err("Initiative is fixed during combat.".into());
    }
    let mut rolled = Vec::new();
    let mut scored: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, p) in state.participants.iter().enumerate().filter(|(_, p)| p.npc) {
        match p.initiative_by {
            InitiativeBy::Score => scored
                .entry(Run::roll_key(p, Grouping::Identical))
                .or_default()
                .push(i),
            InitiativeBy::Roll => rolled.push(i),
        }
    }
    if rolled.is_empty() && scored.is_empty() {
        return Err("No NPCs are marked for initiative.".into());
    }
    let mut results = Vec::new();
    for rows in scored.values() {
        results.push(take_scores(state, rows)?);
    }
    for rows in blocks(state, &rolled, grouping) {
        let (die, bonus, total) = roll_block(state, &rows)?;
        let names: Vec<_> = rows
            .iter()
            .map(|&i| state.participants[i].shown_name())
            .collect();
        results.push(format!(
            "{}: {die} {} = {total}",
            names.join(", "),
            crate::design::signed(bonus)
        ));
    }
    Ok(format!(
        "NPC initiative — {}. {}",
        grouping.label(),
        results.join("; ")
    ))
}

/// The initiative score of a row: 10 + its bonus.
pub fn score(bonus: i64) -> i64 {
    10 + bonus
}

/// The dice of a creature's hit points, from its stat block's words (`22 (4d8 + 4)`).
pub fn hp_dice(p: &Participant) -> Option<String> {
    let text = p
        .definition
        .fields
        .get("splat_creature")?
        .get("hit_points_text")?
        .as_str()?;
    let inside = text.split_once('(')?.1.split_once(')')?.0.trim();
    let dice = inside.replace('−', "-");
    Dice::parse(&dice).ok().map(|_| dice)
}

/// The stat block's average HP of a row, before any change by its encounter.
pub fn average_hp(p: &Participant) -> Option<i64> {
    Base::of(&p.definition, &p.side).max_hp
}

fn setup_only(state: &State) -> Result<(), String> {
    if state.phase == Phase::Setup {
        Ok(())
    } else {
        Err("Choose how a creature starts before combat.".into())
    }
}

fn names(state: &State, rows: &[usize]) -> String {
    rows.iter()
        .map(|i| state.participants[*i].name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The first reason in these rows that stops a choice, by each row's own check.
fn first_refusal(
    state: &State,
    rows: &[usize],
    check: impl Fn(&Participant) -> Option<String>,
) -> Result<(), String> {
    match rows.iter().find_map(|i| check(&state.participants[*i])) {
        Some(reason) => Err(reason),
        None => Ok(()),
    }
}

/// Set these rows to their own score, each block as one: the result's words for the log. Every
/// row is checked before any changes.
fn take_scores(state: &mut State, rows: &[usize]) -> Result<String, String> {
    first_refusal(state, rows, initiative_refusal)?;
    let mut parts = Vec::new();
    for block in blocks(state, rows, Grouping::Identical) {
        let leader = block[0];
        let total = score(
            state.participants[leader]
                .initiative_bonus
                .unwrap_or_default(),
        );
        share_total(&mut state.participants, block.iter().copied(), total);
        parts.push(format!("{}: score {total}", names(state, &block)));
    }
    Ok(parts.join("; "))
}

/// The rows of the creature of the row at `index` take their initiative this way: each its
/// own score, or one roll for each block, on its own bonus. The log's words. The caller sorts
/// the order, as Roll NPCs does.
pub fn initiative_by(state: &mut State, index: usize, by: InitiativeBy) -> Result<String, String> {
    setup_only(state)?;
    let rows = creature_rows(state, index);
    if rows.is_empty() {
        return Err("Choose the initiative of an NPC only.".into());
    }
    let line = match by {
        InitiativeBy::Score => take_scores(state, &rows)?,
        InitiativeBy::Roll => {
            first_refusal(state, &rows, initiative_refusal)?;
            let mut parts = Vec::new();
            for block in blocks(state, &rows, Grouping::Identical) {
                let (die, bonus, total) = roll_block(state, &block)?;
                parts.push(format!(
                    "{}: {die} {} = {total}",
                    names(state, &block),
                    crate::design::signed(bonus)
                ));
            }
            parts.join("; ")
        }
    };
    for i in &rows {
        state.participants[*i].initiative_by = by;
    }
    Ok(format!("Initiative by {}. {line}.", initiative_word(by)))
}

/// The rows of the creature of the row at `index` take their HP this way: each row rolls its
/// own from its stat block's dice, or takes its stat block's average. Every row is checked
/// before any changes. The log's words.
pub fn hp_by(state: &mut State, index: usize, by: HpBy) -> Result<String, String> {
    setup_only(state)?;
    let rows = creature_rows(state, index);
    if rows.is_empty() {
        return Err("Choose the HP of an NPC only.".into());
    }
    first_refusal(state, &rows, |p| hp_refusal(p, by))?;
    let mut parts = Vec::new();
    let mut dice_words = Vec::new();
    for i in &rows {
        let p = &state.participants[*i];
        let total = match by {
            HpBy::Rolled => {
                let words = hp_dice(p).unwrap_or_default();
                let total = Dice::parse(&words)?
                    .roll(&mut state.random, false)?
                    .total
                    .max(1);
                if !dice_words.contains(&words) {
                    dice_words.push(words);
                }
                total
            }
            HpBy::Average => average_hp(p).unwrap_or_default(),
        };
        let p = &mut state.participants[*i];
        p.set_health(Some(total), Some(total))?;
        p.hp_by = by;
        parts.push(format!("{} {total}", p.name));
    }
    Ok(match by {
        HpBy::Rolled => format!(
            "HP rolled from {}: {}.",
            dice_words.join(" or "),
            parts.join(", ")
        ),
        HpBy::Average => format!("Average HP: {}.", parts.join(", ")),
    })
}

/// Why a row cannot take its HP this way, or nothing: the one check of each row, for the
/// menu's choice and the step.
pub fn hp_refusal(p: &Participant, by: HpBy) -> Option<String> {
    if p.changes
        .as_ref()
        .is_some_and(|c| c.overrides.max_hp.is_some())
    {
        return Some(format!("The encounter sets the maximum HP of {}.", p.name));
    }
    match by {
        HpBy::Rolled if hp_dice(p).is_none() => {
            Some(format!("The stat block of {} has no HP dice.", p.name))
        }
        HpBy::Average if average_hp(p).is_none() => {
            Some(format!("The stat block of {} has no HP.", p.name))
        }
        _ => None,
    }
}

/// Why a row cannot take its initiative by roll or score, or nothing.
pub fn initiative_refusal(p: &Participant) -> Option<String> {
    p.initiative_bonus
        .is_none()
        .then(|| format!("Set an initiative bonus for {} first.", p.name))
}

/// Why the rows of the creature of the row at `index` cannot take their HP this way: the
/// first row's reason. The menu shows it, and the step refuses with it.
pub fn creature_hp_refusal(state: &State, index: usize, by: HpBy) -> Option<String> {
    first_refusal(state, &creature_rows(state, index), |p| hp_refusal(p, by)).err()
}

/// The same for initiative.
pub fn creature_initiative_refusal(state: &State, index: usize) -> Option<String> {
    first_refusal(state, &creature_rows(state, index), initiative_refusal).err()
}

pub fn initiative_word(by: InitiativeBy) -> &'static str {
    match by {
        InitiativeBy::Roll => "roll",
        InitiativeBy::Score => "score",
    }
}

pub fn hp_word(by: HpBy) -> &'static str {
    match by {
        HpBy::Average => "average",
        HpBy::Rolled => "rolled",
    }
}

/// A tag as it is kept: trimmed, and at most `TAG_LIMIT` characters.
pub fn tag_words(typed: &str) -> Result<String, String> {
    let tag = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if tag.chars().count() > TAG_LIMIT {
        return Err(format!("A tag has at most {TAG_LIMIT} characters."));
    }
    Ok(tag)
}
