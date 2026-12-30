//! How a creature starts: rolled or fixed initiative, rolled or average HP, and its tag.
use super::command::{initiative_blocks, roll_blocks};
use super::{Grouping, Participant, State};
use splat::content::overrides::Base;
use splat::dice::Dice;
use splat_combat::encounter_run::Phase;
pub use splat_combat::encounter_run::{HpBy, InitiativeBy, TAG_LIMIT};

pub fn creature_rows(state: &State, index: usize) -> Vec<usize> {
    let Some(row) = state.participants.get(index).filter(|p| p.npc) else {
        return Vec::new();
    };
    let id = row.definition.id;
    let same = state.here().filter(|(_, p)| p.npc && p.definition.id == id);
    same.map(|(at, _)| at).collect()
}

/// The same rows supply the change, its Log line and its Undo subject.
fn setup_rows(state: &State, index: usize) -> Result<(Vec<usize>, String), String> {
    let rows = creature_rows(state, index);
    if state.phase != Phase::Setup || !rows.contains(&index) {
        return Err("Choose how an NPC starts before combat.".into());
    }
    let p = &state.participants[index];
    let who = if rows.len() == 1 {
        p.shown_name()
    } else {
        let times = crate::encounters::times(rows.len() as u64);
        format!("{times}{}", p.definition.name)
    };
    Ok((rows, format!(" for {who}")))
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

pub(super) fn initiative_by(
    state: &mut State,
    index: usize,
    by: InitiativeBy,
) -> Result<(String, String), String> {
    let (rows, who) = setup_rows(state, index)?;
    for i in &rows {
        state.participants[*i].initiative_by = by;
    }
    let line = roll_blocks(state, rows, Grouping::Identical)?;
    Ok((who, line))
}

pub(super) fn hp_by(state: &mut State, index: usize, by: HpBy) -> Result<(String, String), String> {
    let (rows, who) = setup_rows(state, index)?;
    if let Some(why) = hp_refusal(state, &rows, by) {
        return Err(why);
    }
    let dice = common(state, &rows, hp_dice);
    let mut parts = Vec::new();
    for i in rows {
        let p = &mut state.participants[i];
        let total = match by {
            HpBy::Average => average_hp(p).unwrap_or_default(),
            HpBy::Rolled => {
                let own = hp_dice(p).unwrap_or_default();
                let rolled = Dice::parse(&own)?.roll(&mut state.random, false)?;
                rolled.total.max(1)
            }
        };
        p.set_health(Some(total), Some(total))?;
        p.hp_by = by;
        parts.push(format!("{} {total}", p.name));
    }
    let parts = parts.join(", ");
    let line = match (by, dice) {
        (HpBy::Rolled, Some(dice)) => format!("HP rolled from {dice}: {parts}."),
        _ => parts,
    };
    Ok((who, line))
}

/// A menu can show one value only when it applies to every target.
pub fn common<T: PartialEq>(
    state: &State,
    rows: &[usize],
    value: impl Fn(&Participant) -> Option<T>,
) -> Option<T> {
    let (first, rest) = rows.split_first()?;
    let first = value(&state.participants[*first])?;
    rest.iter()
        .all(|&i| value(&state.participants[i]).as_ref() == Some(&first))
        .then_some(first)
}

pub fn creature_hp_refusal(state: &State, index: usize, by: HpBy) -> Option<String> {
    hp_refusal(state, &creature_rows(state, index), by)
}

fn hp_refusal(state: &State, rows: &[usize], by: HpBy) -> Option<String> {
    rows.iter().find_map(|&i| {
        let p = &state.participants[i];
        let set = p.changes.as_ref().and_then(|c| c.overrides.max_hp.as_ref());
        let what = match by {
            _ if set.is_some() => {
                return Some(format!("{} has a maximum HP that was set by hand.", p.name));
            }
            HpBy::Rolled if hp_dice(p).is_none() => "HP dice",
            HpBy::Average if average_hp(p).is_none() => "HP",
            _ => return None,
        };
        Some(format!("The stat block of {} has no {what}.", p.name))
    })
}

pub fn creature_initiative_refusal(
    state: &State,
    rows: &[usize],
    by: InitiativeBy,
) -> Option<String> {
    let blocks = initiative_blocks(state, rows.iter().copied(), Grouping::Identical, |_| by);
    let mut leaders = blocks.iter().map(|block| &state.participants[block[0]]);
    let without = leaders.find(|p| p.initiative_bonus.is_none())?;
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
        return Err(format!("A short note has at most {TAG_LIMIT} characters."));
    }
    Ok(tag)
}
