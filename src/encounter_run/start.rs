//! How a creature starts: rolled or fixed initiative, rolled or average HP, and its tag.
use super::command::{roll_block, roll_key};
use super::{Grouping, Participant, State};
use splat::content::overrides::Base;
use splat::execution::dice::Dice;
use splat_campaign::encounter_run::Phase;
pub use splat_campaign::encounter_run::{HpBy, InitiativeBy, TAG_LIMIT};

const SETUP_ONLY: &str = "Choose how a creature starts before combat.";

/// The rows of the same creature as this row.
pub fn creature_rows(state: &State, index: usize) -> Vec<usize> {
    let Some(row) = state.participants.get(index).filter(|p| p.npc) else {
        return Vec::new();
    };
    let id = row.definition.id;
    let rows = state.participants.iter().enumerate();
    let same = rows.filter(|(_, p)| p.npc && p.definition.id == id);
    same.map(|(at, _)| at).collect()
}

fn blocks(state: &State, rows: &[usize]) -> Vec<Vec<usize>> {
    let mut blocks: Vec<(String, Vec<usize>)> = Vec::new();
    for &i in rows {
        let key = roll_key(&state.participants[i], Grouping::Identical);
        match blocks.iter_mut().find(|(k, _)| *k == key) {
            Some((_, block)) => block.push(i),
            None => blocks.push((key, vec![i])),
        }
    }
    blocks.into_iter().map(|(_, block)| block).collect()
}

pub fn score(bonus: i64) -> i64 {
    10 + bonus
}

pub fn hp_dice(p: &Participant) -> Option<String> {
    let block = p.definition.fields.get("splat_creature")?;
    let text = block.get("hit_points_text")?.as_str()?;
    let inside = text.split_once('(')?.1.split_once(')')?.0.trim();
    let dice = inside.replace('−', "-");
    Dice::parse(&dice).ok().map(|_| dice)
}

pub fn average_hp(p: &Participant) -> Option<i64> {
    Base::of(&p.definition, &p.side).max_hp
}

fn names(state: &State, rows: &[usize]) -> String {
    rows.iter()
        .map(|i| state.participants[*i].name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn first_refusal(
    state: &State,
    rows: &[usize],
    check: impl Fn(&Participant) -> Option<String>,
) -> Result<(), String> {
    let mut reasons = rows.iter().filter_map(|i| check(&state.participants[*i]));
    reasons.next().map_or(Ok(()), Err)
}

pub fn take_scores(state: &mut State, rows: &[usize]) -> Result<String, String> {
    first_refusal(state, rows, initiative_refusal)?;
    let mut parts = Vec::new();
    for block in blocks(state, rows) {
        let leader = &state.participants[block[0]];
        let total = score(leader.initiative_bonus.unwrap_or_default());
        let key = leader.key.clone();
        for i in &block {
            let p = &mut state.participants[*i];
            p.initiative = Some(total);
            p.shared_roll = Some(key.clone());
        }
        parts.push(format!("{}: score {total}", names(state, &block)));
    }
    Ok(parts.join("; "))
}

pub fn initiative_by(state: &mut State, index: usize, by: InitiativeBy) -> Result<String, String> {
    if state.phase != Phase::Setup {
        return Err(SETUP_ONLY.into());
    }
    let rows = creature_rows(state, index);
    if rows.is_empty() {
        return Err("Choose the initiative of an NPC only.".into());
    }
    let line = match by {
        InitiativeBy::Score => take_scores(state, &rows)?,
        InitiativeBy::Roll => {
            first_refusal(state, &rows, initiative_refusal)?;
            let mut parts = Vec::new();
            for block in blocks(state, &rows) {
                parts.push(roll_block(state, &block, |p| p.name.clone())?);
            }
            parts.join("; ")
        }
    };
    for i in &rows {
        state.participants[*i].initiative_by = by;
    }
    Ok(format!("Initiative by {}. {line}.", initiative_word(by)))
}

pub fn hp_by(state: &mut State, index: usize, by: HpBy) -> Result<String, String> {
    if state.phase != Phase::Setup {
        return Err(SETUP_ONLY.into());
    }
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

pub fn hp_refusal(p: &Participant, by: HpBy) -> Option<String> {
    let changes = p.changes.as_ref();
    if changes.is_some_and(|c| c.overrides.max_hp.is_some()) {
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

pub fn initiative_refusal(p: &Participant) -> Option<String> {
    p.initiative_bonus
        .is_none()
        .then(|| format!("Set an initiative bonus for {} first.", p.name))
}

pub fn creature_hp_refusal(state: &State, index: usize, by: HpBy) -> Option<String> {
    first_refusal(state, &creature_rows(state, index), |p| hp_refusal(p, by)).err()
}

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

pub fn tag_words(typed: &str) -> Result<String, String> {
    let tag = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if tag.chars().count() > TAG_LIMIT {
        return Err(format!("A tag has at most {TAG_LIMIT} characters."));
    }
    Ok(tag)
}
