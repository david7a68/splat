use super::dice_text::{D20, DamagePart, RollLink, ability, damage_kind, dice_at, plain_dice};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caster {
    pub dc: Option<i64>,
    pub attack: Option<i64>,
    pub modifier: Option<i64>,
}

impl Caster {
    pub fn attack_in(words: &str) -> Option<i64> {
        let at = words.find(" to hit with spell attack")?;
        let head = words[..at].trim_end();
        let start = head.rfind(['+', '-', '\u{2212}'])?;
        let digits = &head[start..]
            .trim_start_matches(['+', '-', '\u{2212}'])
            .trim();
        let value: i64 = digits.parse().ok()?;
        Some(if head[start..].starts_with('+') {
            value
        } else {
            -value
        })
    }
}

pub fn spell_roll(
    name: &str,
    rules: &str,
    level: u32,
    cast: u32,
    caster: &Caster,
) -> Option<RollLink> {
    spell_rolls(name, rules, level, cast, caster)
        .into_iter()
        .next()
}

pub fn spell_rolls(
    name: &str,
    rules: &str,
    level: u32,
    cast: u32,
    caster: &Caster,
) -> Vec<RollLink> {
    let scaling = super::spell::Scaling::of(rules);
    let text = scaling
        .base
        .lines()
        .map(|line| line.trim().trim_end_matches('\\').trim_end())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let lower = text.to_ascii_lowercase();
    let attack = ["melee spell attack", "ranged spell attack"]
        .iter()
        .filter_map(|words| lower.find(words))
        .min();
    let save = save_at(&text);
    let damage_at_cast = |effect: &str| {
        let mut damage = damage_after(effect, caster.modifier);
        if level == 0 && scaling.cantrip_upgrade.is_some() && !damage.is_empty() {
            return None;
        }
        if let Some(upcast) = scaling.higher_slot {
            grow(&mut damage, upcast, level, cast);
        }
        Some(damage)
    };
    let mut rolls = Vec::new();
    if let Some(at) = attack.filter(|&at| save.is_none_or(|(save, _)| at < save)) {
        // A later save can be an alternative mode (Arcane Hand). Only the explicit
        // trigger makes it a separate effect of this attack (Ice Knife).
        let end = save.map_or(text.len(), |(end, _)| end);
        let follow_up = lower[at..end].find("hit or miss");
        let hit = &text[at..follow_up.map_or(end, |offset| at + offset)];
        let (Some(bonus), Some(damage)) = (caster.attack, damage_at_cast(hit)) else {
            return rolls;
        };
        rolls.push(RollLink::D20 {
            what: D20::Attack,
            bonus,
            label: name.to_owned(),
            damage,
        });
        if follow_up.is_none() {
            return rolls;
        }
    }
    if let (Some((at, ability)), Some(dc)) = (save, caster.dc) {
        // A later save belongs to another effect, including its damage on success.
        let after = &text[at..];
        let own = ability.len() + " saving throw".len();
        let effect = save_at(&after[own..]).map_or(after, |(next, _)| &after[..own + next]);
        if let Some(damage) = damage_at_cast(effect) {
            rolls.push(RollLink::SaveDc {
                label: name.to_owned(),
                ability: ability.to_owned(),
                dc,
                success: super::dice_text::on_save(effect, &damage),
                damage,
            });
        }
    }
    rolls
}

const DAMAGE_TYPES: [&str; 13] = [
    "Acid",
    "Bludgeoning",
    "Cold",
    "Fire",
    "Force",
    "Lightning",
    "Necrotic",
    "Piercing",
    "Poison",
    "Psychic",
    "Radiant",
    "Slashing",
    "Thunder",
];

fn save_at(text: &str) -> Option<(usize, &'static str)> {
    text.match_indices(" saving throw").find_map(|(at, words)| {
        if text[at + words.len()..].starts_with('s') {
            return None;
        }
        let head = &text[..at];
        let word = &head[head.rfind(' ').map_or(0, |space| space + 1)..];
        let before = head[..head.len() - word.len()].trim_end();
        let own_dc = before
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .ends_with("DC ")
            && before.ends_with(|c: char| c.is_ascii_digit());
        ability(word)
            .filter(|_| !own_dc)
            .map(|ability| (at - word.len(), ability))
    })
}

fn sentence_end(text: &str, at: usize) -> usize {
    let line = text[at..].find('\n').map_or(text.len(), |n| at + n);
    text[at..line]
        .match_indices(". ")
        .next()
        .map_or(line, |(n, _)| at + n + 1)
}

fn damage_after(text: &str, modifier: Option<i64>) -> Vec<DamagePart> {
    // The next sentence may start the next line: `... makes a Wisdom saving throw.` then
    // `On a failed save, the target takes 10d12 Psychic damage`.
    let first = sentence_end(text, 0);
    let next = text[first..]
        .find(|c: char| !c.is_whitespace())
        .map_or(text.len(), |n| first + n);
    let end = if next >= text.len() {
        first
    } else {
        sentence_end(text, next)
    };
    let scope = &text[..end];
    let mut parts = Vec::new();
    let mut last = 0;
    let mut at = 0;
    // `Fire damage equal to 3d6 plus your spellcasting ability modifier`.
    if let Some(equal) = scope.find(" damage equal to ") {
        let head = &scope[..equal];
        let kind = head[head.rfind(' ').map_or(0, |n| n + 1)..].to_owned();
        let dice_start = equal + " damage equal to ".len();
        if let Some(dice_end) = dice_at(scope, dice_start) {
            let mut dice = plain_dice(&scope[dice_start..dice_end]);
            if let Some(modifier) = modifier.filter(|_| {
                scope[dice_end..].starts_with(" plus your spellcasting ability modifier")
            }) {
                dice = format!("{dice}{modifier:+}");
            }
            parts.push(DamagePart {
                dice,
                kind: damage_kind(&format!("{kind} damage")).flatten(),
                when: None,
            });
            return parts;
        }
    }
    while at < scope.len() {
        let starts_term = scope.as_bytes()[at].is_ascii_digit()
            && (at == 0 || !scope.as_bytes()[at - 1].is_ascii_alphanumeric());
        // Dice, or a flat amount with a type: `20 Radiant damage`. A flat amount with no
        // type (`a total of 60 damage`) is no roll.
        let term_end = starts_term
            .then(|| {
                dice_at(scope, at).or_else(|| {
                    let digits = scope[at..]
                        .find(|c: char| !c.is_ascii_digit())
                        .map_or(scope.len(), |n| at + n);
                    damage_kind(&scope[digits..]).flatten().map(|_| digits)
                })
            })
            .flatten();
        let Some(term_end) = term_end else {
            at += 1;
            continue;
        };
        if let Some(kind) = damage_kind(&scope[term_end..]) {
            let between = &scope[last..at];
            // The clause of this part ends where the next part or sentence part starts.
            let rest = &scope[term_end..];
            let clause_end = [",", ";", ".", " and ", " plus ", " or "]
                .iter()
                .filter_map(|stop| rest.find(stop))
                .min()
                .map_or(scope.len(), |n| term_end + n);
            let clause = &scope[term_end..clause_end];
            let later = clause.contains(" at the end of")
                || clause.contains(" at the start of")
                || clause.contains(" when ");
            let conditional = clause.contains(" if ");
            let another_choice = !parts.is_empty() && between.contains(" or ");
            if !later && !conditional && !another_choice {
                parts.push(DamagePart {
                    dice: plain_dice(&scope[at..term_end]),
                    kind,
                    when: None,
                });
            }
            last = term_end;
        }
        at = term_end;
    }
    parts
}

fn grow(damage: &mut [DamagePart], upcast: &str, level: u32, cast: u32) {
    let Some((at, by)) = ["increases by ", "increase by "]
        .iter()
        .find_map(|words| upcast.find(words).map(|at| (at, words.len())))
    else {
        return;
    };
    let term = &upcast[at + by..];
    let Some(end) = dice_at(term, 0) else {
        return;
    };
    let Some((count, sides)) = plain_dice(&term[..end])
        .split_once('d')
        .and_then(|(c, s)| Some((c.parse::<u32>().ok()?, s.parse::<u32>().ok()?)))
    else {
        return;
    };
    let above = term[end..]
        .find("level above ")
        .and_then(|n| {
            let rest = &term[end + n + "level above ".len()..];
            rest[..rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len())]
                .parse::<u32>()
                .ok()
        })
        .unwrap_or(level);
    let extra = u64::from(cast.saturating_sub(above)) * u64::from(count);
    if extra == 0 {
        return;
    }
    let head = upcast[..at].to_lowercase();
    let named: Vec<&str> = DAMAGE_TYPES
        .into_iter()
        .filter(|kind| head.contains(&kind.to_lowercase()))
        .collect();
    for part in damage.iter_mut().filter(|part| {
        named.is_empty()
            || part
                .kind
                .as_deref()
                .is_some_and(|kind| named.iter().any(|named| kind.eq_ignore_ascii_case(named)))
    }) {
        let Some((dice, flat)) = split_flat(&part.dice) else {
            continue;
        };
        let Some((n, s)) = dice
            .split_once('d')
            .and_then(|(n, s)| Some((n.parse::<u32>().ok()?, s.parse::<u32>().ok()?)))
        else {
            continue;
        };
        if s == sides {
            part.dice = format!("{}d{s}{flat}", u64::from(n) + extra);
        }
    }
}

fn split_flat(dice: &str) -> Option<(&str, &str)> {
    let at = dice[1..].find(['+', '-']).map_or(dice.len(), |n| n + 1);
    Some((&dice[..at], &dice[at..]))
}

#[cfg(test)]
mod tests {
    use super::super::dice_text::OnSave;
    use super::*;

    const CASTER: Caster = Caster {
        dc: Some(13),
        attack: Some(5),
        modifier: Some(3),
    };

    fn part(dice: &str, kind: &str) -> DamagePart {
        DamagePart {
            dice: dice.into(),
            kind: Some(kind.into()),
            when: None,
        }
    }

    #[test]
    fn a_save_spell_rolls_its_failure_damage_with_the_casters_dc() {
        // SRD 5.2.1 text. A flat amount, and a type chosen from a list, are damage.
        let guardian = "Any enemy that moves to a space within 10 feet of the guardian for the first time on a turn or starts its turn there makes a Dexterity saving throw, taking 20 Radiant damage on a failed save or half as much damage on a successful one. The guardian vanishes when it has dealt a total of 60 damage.";
        let Some(RollLink::SaveDc {
            damage, success, ..
        }) = spell_roll("Guardian of Faith", guardian, 4, 4, &CASTER)
        else {
            panic!("Guardian of Faith saves");
        };
        assert_eq!(success, OnSave::Half);
        assert_eq!(damage, vec![part("20", "Radiant")]);
    }

    #[test]
    fn an_attack_spell_gains_damage_from_the_slot() {
        let bolt = "A flash of light streaks toward a creature of your choice within range. Make a ranged spell attack against the target. On a hit, it takes 4d6 Radiant damage, and the next attack roll made against it before the end of your next turn has Advantage.\n\nUsing a Higher-Level Spell Slot. The damage increases by 1d6 for each spell slot level above 1.";
        assert_eq!(
            spell_roll("Guiding Bolt", bolt, 1, 2, &CASTER),
            Some(RollLink::D20 {
                what: D20::Attack,
                bonus: 5,
                label: "Guiding Bolt".into(),
                damage: vec![part("5d6", "Radiant")],
            })
        );
        let no_bonus = Caster {
            dc: Some(13),
            attack: None,
            modifier: None,
        };
        assert_eq!(spell_roll("Guiding Bolt", bolt, 1, 1, &no_bonus), None);
    }
}
