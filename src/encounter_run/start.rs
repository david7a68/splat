//! How a creature starts: rolled or fixed initiative, rolled or average HP, and its tag.
use super::command::roll_blocks;
use super::{Grouping, Participant, State};
use splat::content::overrides::Base;
use splat::execution::dice::Dice;
use splat_campaign::encounter_run::Phase;
pub use splat_campaign::encounter_run::{HpBy, InitiativeBy, TAG_LIMIT};

pub fn creature_rows(state: &State, index: usize) -> Vec<usize> {
    let Some(row) = state.participants.get(index).filter(|p| p.npc) else {
        return Vec::new();
    };
    let id = row.definition.id;
    let rows = state.participants.iter().enumerate();
    let same = rows.filter(|(_, p)| p.npc && p.definition.id == id);
    same.map(|(at, _)| at).collect()
}

fn setup_rows(state: &State, index: usize) -> Result<Vec<usize>, String> {
    let rows = creature_rows(state, index);
    if state.phase != Phase::Setup || rows.is_empty() {
        return Err("Choose how an NPC starts before combat.".into());
    }
    Ok(rows)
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

pub fn initiative_by(state: &mut State, index: usize, by: InitiativeBy) -> Result<String, String> {
    let rows = setup_rows(state, index)?;
    for i in &rows {
        state.participants[*i].initiative_by = by;
    }
    let line = roll_blocks(state, rows, Grouping::Identical)?;
    Ok(format!("Initiative by {}. {line}.", initiative_word(by)))
}

pub fn hp_by(state: &mut State, index: usize, by: HpBy) -> Result<String, String> {
    let rows = setup_rows(state, index)?;
    if let Some(why) = creature_hp_refusal(state, index, by) {
        return Err(why);
    }
    let dice = hp_dice(&state.participants[index]).unwrap_or_default();
    let mut parts = Vec::new();
    for i in rows {
        let p = &mut state.participants[i];
        let total = match by {
            HpBy::Average => average_hp(p).unwrap_or_default(),
            HpBy::Rolled => {
                let rolled = Dice::parse(&dice)?.roll(&mut state.random, false)?;
                rolled.total.max(1)
            }
        };
        p.set_health(Some(total), Some(total))?;
        p.hp_by = by;
        parts.push(format!("{} {total}", p.name));
    }
    let parts = parts.join(", ");
    Ok(match by {
        HpBy::Rolled => format!("HP rolled from {dice}: {parts}."),
        HpBy::Average => format!("Average HP: {parts}."),
    })
}

pub fn creature_hp_refusal(state: &State, index: usize, by: HpBy) -> Option<String> {
    let mut rows = creature_rows(state, index).into_iter();
    rows.find_map(|i| {
        let p = &state.participants[i];
        let set = p.changes.as_ref().and_then(|c| c.overrides.max_hp.as_ref());
        let what = match by {
            _ if set.is_some() => {
                return Some(format!("The encounter sets the maximum HP of {}.", p.name));
            }
            HpBy::Rolled if hp_dice(p).is_none() => "HP dice",
            HpBy::Average if average_hp(p).is_none() => "HP",
            _ => return None,
        };
        Some(format!("The stat block of {} has no {what}.", p.name))
    })
}

pub fn creature_initiative_refusal(state: &State, index: usize) -> Option<String> {
    let rows = creature_rows(state, index).into_iter();
    let mut rows = rows.map(|i| &state.participants[i]);
    let without = rows.find(|p| p.initiative_bonus.is_none())?;
    let name = &without.name;
    Some(format!("Set an initiative bonus for {name} first."))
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
