//! How a creature's rows start in Setup: initiative by a roll or by the stat block's score
//! (10 + its bonus), and HP by the stat block's average or rolled from its dice. The choice is
//! kept on each row (`Participant::initiative_by`, `Participant::hp_by`), and its default is
//! a roll and the average, as a run without the choice has. One choice covers a creature's
//! rows that roll as one (`Grouping::Identical`): one group.
use super::{Grouping, Run, State};
use splat::content::overrides::Base;
use splat::execution::dice::Dice;
pub use splat_campaign::encounter_run::{HpBy, InitiativeBy, TAG_LIMIT};
use splat_campaign::encounter_run::{Phase, roll_initiative};

/// The rows of the creature group that the row at `index` belongs to: the NPC rows that roll
/// as one with it.
pub fn group_rows(state: &State, index: usize) -> Vec<usize> {
    let Some(row) = state.participants.get(index) else {
        return Vec::new();
    };
    let key = Run::roll_key(row, Grouping::Identical);
    state
        .participants
        .iter()
        .enumerate()
        .filter(|(_, p)| p.npc && Run::roll_key(p, Grouping::Identical) == key)
        .map(|(at, _)| at)
        .collect()
}

/// The initiative score of a row: 10 + its bonus.
pub fn score(bonus: i64) -> i64 {
    10 + bonus
}

/// The dice of a creature's hit points, from its stat block's words (`22 (4d8 + 4)`).
pub fn hp_dice(p: &super::Participant) -> Option<String> {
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
pub fn average_hp(p: &super::Participant) -> Option<i64> {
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

/// Set these rows to their score, as one block: the result's words for the log.
pub fn take_scores(state: &mut State, rows: &[usize]) -> Result<String, String> {
    let Some(&first) = rows.first() else {
        return Ok(String::new());
    };
    let leader = &state.participants[first];
    if let Some(reason) = initiative_refusal(leader) {
        return Err(reason);
    }
    let total = score(leader.initiative_bonus.unwrap_or_default());
    let block = leader.key.clone();
    for i in rows {
        let p = &mut state.participants[*i];
        p.initiative = Some(total);
        p.shared_roll = Some(block.clone());
    }
    Ok(format!("{}: score {total}", names(state, rows)))
}

/// The group of the row at `index` takes its initiative this way: by score at once, or by one
/// roll for the group. The log's words. The caller sorts the order, as Roll NPCs does.
pub fn initiative_by(state: &mut State, index: usize, by: InitiativeBy) -> Result<String, String> {
    setup_only(state)?;
    let rows = group_rows(state, index);
    if rows.is_empty() {
        return Err("Only an NPC's initiative can be chosen here.".into());
    }
    let line = match by {
        InitiativeBy::Score => take_scores(state, &rows)?,
        InitiativeBy::Roll => {
            let leader = &state.participants[rows[0]];
            if let Some(reason) = initiative_refusal(leader) {
                return Err(reason);
            }
            let bonus = leader.initiative_bonus.unwrap_or_default();
            let mode = leader.initiative_mode;
            let block = leader.key.clone();
            let (die, total) = roll_initiative(&mut state.random, bonus, mode)?;
            for i in &rows {
                let p = &mut state.participants[*i];
                p.initiative = Some(total);
                p.shared_roll = Some(block.clone());
            }
            format!(
                "{}: {die} {} = {total}",
                names(state, &rows),
                crate::design::signed(bonus)
            )
        }
    };
    for i in &rows {
        state.participants[*i].initiative_by = by;
    }
    Ok(format!("Initiative by {}. {line}.", initiative_word(by)))
}

/// The group of the row at `index` takes its HP this way: each row rolls its own from the
/// stat block's dice, or each takes the stat block's average. A group whose encounter changes
/// its maximum HP keeps it. The log's words.
pub fn hp_by(state: &mut State, index: usize, by: HpBy) -> Result<String, String> {
    setup_only(state)?;
    let rows = group_rows(state, index);
    let Some(&first) = rows.first() else {
        return Err("Only an NPC's HP can be chosen here.".into());
    };
    let leader = &state.participants[first];
    if let Some(reason) = hp_refusal(leader, by) {
        return Err(reason);
    }
    let line = match by {
        HpBy::Rolled => {
            let words = hp_dice(leader).unwrap_or_default();
            let dice = Dice::parse(&words)?;
            let mut parts = Vec::new();
            for i in &rows {
                let total = dice.roll(&mut state.random, false)?.total.max(1);
                let p = &mut state.participants[*i];
                p.set_health(Some(total), Some(total))?;
                parts.push(format!("{} {total}", p.name));
            }
            format!("HP rolled from {words}: {}.", parts.join(", "))
        }
        HpBy::Average => {
            let average = average_hp(leader).unwrap_or_default();
            for i in &rows {
                state.participants[*i].set_health(Some(average), Some(average))?;
            }
            format!("Average HP: {} {average}.", names(state, &rows))
        }
    };
    for i in &rows {
        state.participants[*i].hp_by = by;
    }
    Ok(line)
}

/// Why a creature's group cannot take its HP this way, or nothing: the one check for the
/// menu's choice and the step.
pub fn hp_refusal(p: &super::Participant, by: HpBy) -> Option<String> {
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

/// Why a creature's group cannot take its initiative this way, or nothing.
pub fn initiative_refusal(p: &super::Participant) -> Option<String> {
    p.initiative_bonus
        .is_none()
        .then(|| format!("Set an initiative bonus for {} first.", p.name))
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

/// A row's name as the roster shows it: with its tag, when it has one.
pub fn shown_name(p: &super::Participant) -> String {
    if p.tag.is_empty() {
        p.name.clone()
    } else {
        format!("{} · {}", p.name, p.tag)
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
