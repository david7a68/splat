//! What a spell rolls when a creature casts it, from the spell's printed rules: its attack,
//! its save, and its damage at the level it is cast. A stat block lists spells by name, and
//! the caster gives the numbers: its spell save DC and its bonus to hit with spell attacks.
use super::dice_text::{D20, DamagePart, RollLink, ability, damage_kind, dice_at, plain_dice};

/// A caster's numbers for its spells, as its Spellcasting gives them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caster {
    /// `spell save DC 13`.
    pub dc: Option<i64>,
    /// `+6 to hit with spell attacks`.
    pub attack: Option<i64>,
    /// The spellcasting ability modifier, for damage `plus your spellcasting ability
    /// modifier`: the attack bonus less the proficiency bonus.
    pub modifier: Option<i64>,
}

impl Caster {
    /// The bonus to hit in a Spellcasting paragraph's words: `+6 to hit with spell attacks`.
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

/// The first roll of a spell. Use [`spell_rolls`] for effects that follow an attack.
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

/// The attack or save when cast, followed by a save that applies hit or miss.
/// Each effect gets its own damage at `cast`, counting slot increases from `level`.
/// Omit rolls that need an unknown caster number or a cantrip's character level.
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

/// The damage types of the rules, as a growth sentence may name one.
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

/// The first `<Ability> saving throw`, and the ability.
/// Not `saving throws`, which a benefit names (`Advantage on Constitution saving throws`),
/// and not a save with its own DC (`make a DC 15 Intelligence saving throw`), which the caster
/// makes, not its targets.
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

/// The end of the sentence that holds `at`: after its full stop, or at the end of its line.
fn sentence_end(text: &str, at: usize) -> usize {
    let line = text[at..].find('\n').map_or(text.len(), |n| at + n);
    text[at..line]
        .match_indices(". ")
        .next()
        .map_or(line, |(n, _)| at + n + 1)
}

/// The damage that the attack's hit or the save's failure deals: each `2d6 Fire damage` in
/// the first sentence and the one after it. A part after `or` is another choice, and a
/// part that comes later (`at the end of its next turn`) or on a condition (`if it acts`) is
/// not part of this roll.
/// `modifier` is the caster's spellcasting ability modifier, for damage `equal to 3d6 plus
/// your spellcasting ability modifier`.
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

/// Add the dice that `Using a Higher-Level Spell Slot.` gives when the spell of `level` is
/// cast at `cast`: `The damage increases by 1d6 for each spell slot level above 2.` A sentence
/// that names a type (`The Cold damage increases`) adds only to that type.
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

/// `3d6+2` as `3d6` and `+2`.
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
        let unclear = "The target makes a Dexterity saving throw, taking 20 Radiant damage on a failed save. A nearby ally takes half as much damage.";
        assert!(matches!(
            spell_roll("Burst", unclear, 4, 4, &CASTER),
            Some(RollLink::SaveDc { success: OnSave::Unknown, damage, .. }) if damage == vec![part("20", "Radiant")]
        ));
        let glyph = "Explosive Rune. When triggered, the glyph erupts with magical energy in a 20-foot-radius Sphere centered on the glyph. Each creature in the area makes a Dexterity saving throw. A creature takes 5d8 Acid, Cold, Fire, Lightning, or Thunder damage (your choice when you create the glyph) on a failed save or half as much damage on a successful one.";
        let Some(RollLink::SaveDc { damage, .. }) =
            spell_roll("Glyph of Warding", glyph, 3, 3, &CASTER)
        else {
            panic!("Glyph of Warding saves");
        };
        assert_eq!(
            damage,
            vec![part("5d8", "Acid, Cold, Fire, Lightning, or Thunder")]
        );
        // A later effect's success is not this save's: no half.
        let storm = "Each creature under the cloud when it appears must succeed on a Constitution saving throw or take 2d6 Thunder damage and have the Deafened condition for the duration.\nTurn 2. Acidic rain falls. Each creature and object under the cloud takes 4d6 Acid damage.\nTurn 3. You call six bolts of lightning from the cloud to strike six different creatures or objects beneath it. Each target makes a Dexterity saving throw, taking 10d6 Lightning damage on a failed save or half as much damage on a successful one.";
        assert_eq!(
            spell_roll("Storm of Vengeance", storm, 9, 9, &CASTER),
            Some(RollLink::SaveDc {
                label: "Storm of Vengeance".into(),
                ability: "Constitution".into(),
                dc: 13,
                success: OnSave::NoDamage,
                damage: vec![part("2d6", "Thunder")],
            })
        );
        let moonbeam = "A silvery beam of pale light shines down in a 5-foot-radius, 40-foot-high Cylinder centered on a point within range.\n\nWhen the Cylinder appears, each creature in it makes a Constitution saving throw. On a failed save, a creature takes 2d10 Radiant damage, and if the creature is shape-shifted, it reverts to its true form. On a successful save, a creature takes half as much damage only.\n\nUsing a Higher-Level Spell Slot. The damage increases by 1d10 for each spell slot level above 2.";
        assert!(matches!(
            spell_roll("Moonbeam", moonbeam, 2, 2, &CASTER),
            Some(RollLink::SaveDc {
                ability,
                dc: 13,
                success: OnSave::Half,
                damage,
                ..
            }) if ability == "Constitution" && damage == [part("2d10", "Radiant")]
        ));
        for (increase, dice) in [("1d10", "4d10"), ("4294967295d10", "8589934592d10")] {
            let rules = moonbeam.replace("by 1d10", &format!("by {increase}"));
            assert!(matches!(
                spell_roll("Moonbeam", &rules, 2, 4, &CASTER),
                Some(RollLink::SaveDc { damage, .. }) if damage == [part(dice, "Radiant")]
            ));
        }
        // A failure and a success may each be on a line of their own.
        let befuddle = "You blast the mind of a creature. The target makes an Intelligence saving throw.\nOn a failed save, the target takes 10d12 Psychic damage and can’t cast spells.\nOn a successful save, the target takes half as much damage only.";
        assert!(matches!(
            spell_roll("Befuddlement", befuddle, 8, 8, &CASTER),
            Some(RollLink::SaveDc {
                ability,
                dc: 13,
                success: OnSave::Half,
                damage,
                ..
            }) if ability == "Intelligence" && damage == [part("10d12", "Psychic")]
        ));
        // A growth that names two types grows both.
        let burst = "Each creature makes a Dexterity saving throw, taking 2d10 Radiant damage and 2d10 Thunder damage on a failed save.\n\nUsing a Higher-Level Spell Slot. The Radiant and Thunder damage increase by 1d10 for each spell slot level above 5.";
        let Some(RollLink::SaveDc { damage, .. }) = spell_roll("Storm Burst", burst, 5, 6, &CASTER)
        else {
            panic!("Storm Burst saves");
        };
        assert_eq!(
            damage,
            vec![part("3d10", "Radiant"), part("3d10", "Thunder")]
        );
        // A type the caster chooses is one part.
        let wave = "Each creature makes a Constitution saving throw. On a failed save, a target takes 5d6 Thunder damage and 5d6 Radiant or Necrotic damage (your choice).";
        let Some(RollLink::SaveDc { damage, .. }) =
            spell_roll("Destructive Wave", wave, 5, 5, &CASTER)
        else {
            panic!("Destructive Wave saves");
        };
        assert_eq!(
            damage,
            vec![part("5d6", "Thunder"), part("5d6", "Radiant or Necrotic")]
        );
        // A caster with no save DC cannot cast it as a roll.
        assert_eq!(
            spell_roll("Moonbeam", moonbeam, 2, 2, &Caster::default()),
            None
        );
    }

    #[test]
    fn an_attack_spell_rolls_its_hit_at_the_level_cast() {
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
        // The Ancient Silver Dragon casts Ice Knife at level 2. Only the explosion grows.
        let knife = "Make a ranged spell attack against the target. On a hit, the target takes 1d10 Piercing damage. Hit or miss, the shard then explodes. The target and each creature within 5 feet of it must succeed on a Dexterity saving throw or take 2d6 Cold damage.\n\nUsing a Higher-Level Spell Slot. The Cold damage increases by 1d6 for each spell slot level above 1.";
        let dragon = Caster {
            attack: Some(15),
            dc: Some(23),
            modifier: Some(8),
        };
        let rolls = spell_rolls("Ice Knife", knife, 1, 2, &dragon);
        let [attack, save] = rolls.as_slice() else {
            panic!("Ice Knife needs an attack followed by a save, got {rolls:?}");
        };
        assert!(matches!(
            attack,
            RollLink::D20 {
                what: D20::Attack,
                bonus: 15,
                damage,
                ..
            } if damage == &[part("1d10", "Piercing")]
        ));
        assert!(matches!(
            save,
            RollLink::SaveDc {
                ability,
                dc: 23,
                success: OnSave::NoDamage,
                damage,
                ..
            } if ability == "Dexterity" && damage == &[part("3d6", "Cold")]
        ));
        assert_eq!(
            spell_rolls("Ice Knife", knife, 1, 2, &Caster { dc: None, ..dragon }).as_slice(),
            std::slice::from_ref(attack)
        );
        // Arcane Hand's save belongs to another action.
        let hand = "Clenched Fist. Make a melee spell attack. On a hit, the target takes 5d8 Force damage.\nForceful Hand. The target must succeed on a Strength saving throw, or the hand pushes the target.";
        assert!(matches!(
            spell_rolls("Arcane Hand", hand, 5, 5, &CASTER).as_slice(),
            [RollLink::D20 {
                what: D20::Attack,
                bonus: 5,
                damage,
                ..
            }] if damage == &[part("5d8", "Force")]
        ));
        // Damage `equal to` dice, plus the caster's spellcasting ability modifier when known.
        let blade = "As a Magic action, you can make a melee spell attack with the fiery blade. On a hit, the target takes Fire damage equal to 3d6 plus your spellcasting ability modifier.\n\nUsing a Higher-Level Spell Slot. The damage increases by 1d6 for each spell slot level above 2.";
        let Some(RollLink::D20 { damage, .. }) = spell_roll("Flame Blade", blade, 2, 2, &CASTER)
        else {
            panic!("Flame Blade attacks");
        };
        assert_eq!(damage, vec![part("3d6+3", "Fire")]);
        let Some(RollLink::D20 { damage, .. }) = spell_roll(
            "Flame Blade",
            blade,
            2,
            2,
            &Caster {
                modifier: None,
                ..CASTER
            },
        ) else {
            panic!("Flame Blade attacks");
        };
        assert_eq!(damage, vec![part("3d6", "Fire")]);
    }

    #[test]
    fn later_conditional_and_other_choice_damage_is_left_out() {
        let arrow = "Make a ranged spell attack against the target. On a hit, the target takes 4d4 Acid damage and 2d4 Acid damage at the end of its next turn. On a miss, the arrow splashes the target with acid for half as much of the initial damage only.";
        let Some(RollLink::D20 { damage, .. }) = spell_roll("Acid Arrow", arrow, 2, 2, &CASTER)
        else {
            panic!("Acid Arrow attacks");
        };
        assert_eq!(damage, vec![part("4d4", "Acid")]);
        let geas = "The target must succeed on a Wisdom saving throw or have the Charmed condition for the duration. The target automatically succeeds if it can’t understand your command.\nWhile Charmed, the creature takes 5d10 Psychic damage if it acts in a manner directly counter to your command.";
        let Some(RollLink::SaveDc {
            damage, success, ..
        }) = spell_roll("Geas", geas, 5, 5, &CASTER)
        else {
            panic!("Geas saves");
        };
        assert!(damage.is_empty() && success == OnSave::Unknown);
        let guardians = "the creature must make a Wisdom saving throw. On a failed save, the creature takes 3d8 Radiant damage (if you are good or neutral) or 3d8 Necrotic damage (if you are evil). On a successful save, the creature takes half as much damage.";
        let Some(RollLink::SaveDc { damage, .. }) =
            spell_roll("Spirit Guardians", guardians, 3, 3, &CASTER)
        else {
            panic!("Spirit Guardians saves");
        };
        assert_eq!(damage, vec![part("3d8", "Radiant")]);
        // Damage when something happens later is not part of the save's roll.
        let dream = "The target must make a Wisdom saving throw. On a failed save, the target gains no benefit from its rest, and it takes 3d6 Psychic damage when it wakes up.";
        let Some(RollLink::SaveDc { damage, .. }) = spell_roll("Dream", dream, 5, 5, &CASTER)
        else {
            panic!("Dream saves");
        };
        assert!(damage.is_empty());
        // Two types on a failure both count; a growth that names one type adds to it alone.
        let strike = "Each creature in a 10-foot-radius, 40-foot-high Cylinder centered on a point within range makes a Dexterity saving throw. A creature takes 5d6 Fire damage and 5d6 Radiant damage on a failed save or half as much damage on a successful one.\n\nUsing a Higher-Level Spell Slot. The Fire damage and the Radiant damage increase by 1d6 for each spell slot level above 5.";
        let Some(RollLink::SaveDc {
            damage, success, ..
        }) = spell_roll("Flame Strike", strike, 5, 6, &CASTER)
        else {
            panic!("Flame Strike saves");
        };
        assert_eq!(success, OnSave::Half);
        assert_eq!(damage, vec![part("6d6", "Fire"), part("6d6", "Radiant")]);
    }

    #[test]
    fn a_spell_with_no_attack_or_save_rolls_nothing() {
        let druidcraft = "Whispering to the spirits of nature, you create one of the following effects within range.";
        assert_eq!(spell_roll("Druidcraft", druidcraft, 0, 0, &CASTER), None);
        let hold = "Choose a Humanoid that you can see within range. The target must succeed on a Wisdom saving throw or have the Paralyzed condition for the duration.\n\nUsing a Higher-Level Spell Slot. You can target one additional Humanoid for each spell slot level above 2.";
        assert!(matches!(
            spell_roll("Hold Person", hold, 2, 2, &CASTER),
            Some(RollLink::SaveDc {
                ability,
                dc: 13,
                success: OnSave::Unknown,
                damage,
                ..
            }) if ability == "Wisdom" && damage.is_empty()
        ));
        // A cantrip's damage grows with a level a stat block does not give.
        let flame = "the target must succeed on a Dexterity saving throw or take 1d8 Radiant damage.\n\nCantrip Upgrade. The damage increases by 1d8 when you reach levels 5 (2d8), 11 (3d8), and 17 (4d8).";
        assert_eq!(spell_roll("Sacred Flame", flame, 0, 0, &CASTER), None);
        // A benefit that names saves is no save, and a save with its own DC is the caster's.
        let gaseous = "A willing creature you touch shape-shifts into a misty cloud. While in this form, the target has Advantage on Strength, Dexterity, and Constitution saving throws.";
        assert_eq!(spell_roll("Gaseous Form", gaseous, 3, 3, &CASTER), None);
        let contact = "When you cast this spell, make a DC 15 Intelligence saving throw. On a failed save, you take 6d6 Psychic damage.";
        assert_eq!(
            spell_roll("Contact Other Plane", contact, 5, 5, &CASTER),
            None
        );
    }

    #[test]
    fn a_casters_spell_attack_bonus_is_read_from_its_words() {
        assert_eq!(
            Caster::attack_in(
                "using Intelligence (spell save DC 14, +6 to hit with spell attacks):"
            ),
            Some(6)
        );
        assert_eq!(Caster::attack_in("(spell save DC 13):"), None);
    }
}
