//! Loot in a run. The encounter's loot is its note's `## Loot` list as the run began, and a
//! creature's is what its roster row or group member gave it. A creature's card shows one line
//! of it until the creature drops to 0 HP, then the whole list. The ended view lists the
//! encounter's loot and each downed creature's. A roll's result takes the place of its button,
//! the saved run keeps it, and Undo takes it back.
use super::{Command, Run, State};
use crate::design::memo::Revision;
use crate::library::view::Links;
use crate::roll_table::TableRoll;
use splat::content::loot::Loot;
#[cfg(test)]
pub(crate) use splat_session_records::rewards::checked_rewards;
pub use splat_session_records::rewards::{Holder, Rewards, place};
use splat_session_records::rewards::{and_list, holders, note_lines, plain_roll, reward_holders};

use splat_campaign::encounter_run::Found;
use splat_campaign::loot::Sources;
use std::sync::Arc;

/// A pending press owns just its line, never the holder's other loot. A new
/// step or a reload of the campaign tables ends it, including across Undo.
pub struct LootPick {
    revision: Revision,
    sources: Option<(Revision, Arc<Sources>)>,
    place: String,
    owner: String,
    key: String,
    times: u32,
}

impl LootPick {
    pub fn words(&self) -> String {
        plain_roll(self.times, &self.key)
    }

    pub fn problem(&self) -> Option<String> {
        let (_, sources) = self.sources.as_ref()?;
        sources.problem(&self.key)
    }

    pub fn dice(&self) -> Option<&str> {
        let (_, sources) = self.sources.as_ref()?;
        Some(&sources.table(&self.key)?.dice)
    }

    fn prepare(&self, run: &Run) -> Result<LootRoll, String> {
        if self.revision != run.fight.revision().revision() {
            return Err("The fight changed. Choose the loot again.".into());
        }
        let (Some((revision, _)), Some(index)) = (&self.sources, &run.content) else {
            return Err("The campaign’s notes are still loading. Roll again in a moment.".into());
        };
        if *revision != index.revision() {
            return Err("The loot tables changed. Choose the loot again.".into());
        }
        Ok(LootRoll {
            place: self.place.clone(),
            owner: self.owner.clone(),
            roll: index.loot_sources().roll(&self.key)?,
            times: self.times,
        })
    }
}

pub enum LootLine<'a> {
    Text(&'a str),
    Found {
        key: String,
        times: u32,
        found: &'a [Found],
    },
    Waiting(LootPick),
}

#[derive(Default)]
pub struct PendingLoot {
    pub ready: Vec<LootPick>,
    pub rolls: usize,
    pub blocked: usize,
}

/// One loot line to roll, with the table it rolls on.
#[derive(Clone, Debug)]
pub struct LootRoll {
    /// The line's place: see `place`.
    pub(super) place: String,
    pub(super) owner: String,
    pub(super) roll: TableRoll,
    pub(super) times: u32,
}

/// Make each roll on the run's dice, keep what it found, and give the log a line for each.
pub(crate) fn roll(state: &mut State, rolls: Vec<LootRoll>) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for loot in rolls {
        if state.loot.contains_key(&loot.place) {
            return Err("This loot has its roll. Undo it to roll again.".into());
        }
        let mut found = Vec::new();
        for _ in 0..loot.times {
            let (value, text) = loot.roll.draw(&mut state.random)?;
            lines.push(format!(
                "Loot for {}, {}: {value} on {}, {text}",
                loot.owner, loot.roll.key, loot.roll.dice
            ));
            found.push(Found {
                value,
                dice: loot.roll.dice.clone(),
                text,
            });
        }
        state.loot.insert(loot.place, found);
    }
    Ok(lines)
}

/// The Undo words for these rolls. Short, because the ended view's header holds them.
pub(crate) fn describe(rolls: &[LootRoll]) -> String {
    match rolls {
        [one] => step_words(one.times, Some(&one.roll.key)),
        all => step_words(all.iter().map(|roll| roll.times).sum(), None),
    }
}

/// A loot step's words: `loot roll on gems`, `2 loot rolls on gems`, or, for several lines,
/// `3 loot rolls`.
fn step_words(times: u32, key: Option<&str>) -> String {
    let rolls = if times == 1 {
        "loot roll".to_owned()
    } else {
        format!("{times} loot rolls")
    };
    match key {
        Some(key) => format!("{rolls} on {key}"),
        None => rolls,
    }
}

/// `3`, `3 and 4`, `3, 4 and 1`.
fn values(found: &[Found]) -> String {
    let words: Vec<String> = found.iter().map(|f| f.value.to_string()).collect();
    and_list(&words)
}

impl Run {
    /// Everyone with loot: the encounter first, then participants in turn order.
    pub fn holders(&self) -> Vec<Holder> {
        holders(&self.name, self.prep().0, self.fight.state())
    }

    /// What this fight gives its session note, from its state now: the ended view's XP line
    /// is the one `Add rewards` writes (`Rewards::xp_line`).
    pub fn rewards(&self) -> splat_session_records::rewards::Rewards {
        splat_session_records::rewards::Rewards::of(&self.name, self.prep().0, self.fight.state())
    }

    /// The loot `Copy loot` copies, as `Add rewards` writes it (`reward_holders`).
    pub fn reward_holders(&self) -> Vec<Holder> {
        reward_holders(self.holders(), self.fight.state())
    }

    /// A single Roll and Roll all read the very same line and table.
    pub fn loot_lines<'a>(&'a self, holder: &'a Holder) -> impl Iterator<Item = LootLine<'a>> {
        let sources = self
            .content
            .as_ref()
            .map(|index| (index.revision(), index.loot_sources()));
        holder.lines.iter().enumerate().map(move |(at, line)| {
            let Loot::Roll { times, key } = Loot::parse(line) else {
                return LootLine::Text(line);
            };
            let place = place(&holder.key, at);
            if let Some(found) = self.fight.state().loot.get(&place) {
                return LootLine::Found { key, times, found };
            }
            LootLine::Waiting(LootPick {
                revision: self.fight.revision().revision(),
                sources: sources.clone(),
                place,
                owner: holder.name.clone(),
                key,
                times,
            })
        })
    }

    /// Standing creatures keep their unrolled loot. Their individual Roll still works.
    pub fn unrolled(&self, holders: &[Holder]) -> PendingLoot {
        let mut pending = PendingLoot::default();
        for holder in holders.iter().filter(|holder| holder.open) {
            for line in self.loot_lines(holder) {
                if let LootLine::Waiting(pick) = line {
                    if pick.problem().is_some() {
                        pending.blocked += 1;
                    } else {
                        pending.rolls += pick.times as usize;
                        pending.ready.push(pick);
                    }
                }
            }
        }
        pending
    }

    /// Prepare the whole selection before rolling any dice.
    pub fn roll_loot(&mut self, picks: &[LootPick]) {
        let rolls: Result<Vec<_>, _> = picks.iter().map(|pick| pick.prepare(self)).collect();
        match rolls {
            Ok(rolls) if !rolls.is_empty() => self.run_command(Command::Loot(rolls)),
            Ok(_) => {}
            Err(error) => self.error = Some(error),
        }
    }

    /// These holders' loot as a Markdown list, with each roll's result, for a session note.
    pub fn loot_markdown(&self, holders: &[Holder]) -> String {
        let mut out = String::new();
        for holder in holders {
            out.push_str(&format!("**{}**\n", holder.name));
            for (line, _) in note_lines(self.fight.state(), holder) {
                out.push_str(&format!("- {line}\n"));
            }
            out.push('\n');
        }
        out.trim_end().to_owned()
    }
}

/// A loot line's roll in words, `2 × gems`, for a view in any toolkit.
pub fn plain_roll_words(times: u32, key: &str) -> String {
    plain_roll(times, key)
}

/// What a line's rolls came to, `3 and 5`, for a view in any toolkit.
pub fn found_values(found: &[Found]) -> String {
    values(found)
}
