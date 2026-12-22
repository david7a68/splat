//! Loot at the end of a fight: each `Roll` line rolls once, and the rewards list it.
use super::{Command, Run, State};
use crate::design::memo::Revision;
use crate::library::view::Links;
use crate::roll_table::TableRoll;
use splat::content::loot::Loot;
pub use splat_session_records::rewards::{Holder, Rewards, place, plain_roll};
use splat_session_records::rewards::{and_list, holders, note_lines, reward_holders};

use splat_campaign::encounter_run::Found;
use splat_campaign::loot::Sources;
use std::sync::Arc;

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
        if self.revision != run.revision.revision() {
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
            roll: index.roll_table(&self.key)?,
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

#[derive(Clone, Debug)]
pub struct LootRoll {
    pub(super) place: String,
    pub(super) owner: String,
    pub(super) roll: TableRoll,
    pub(super) times: u32,
}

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

/// The step's words.
pub(crate) fn describe(rolls: &[LootRoll]) -> String {
    let words = match rolls.iter().map(|roll| roll.times).sum() {
        1 => "loot roll".to_owned(),
        times => format!("{times} loot rolls"),
    };
    match rolls {
        [one] => format!("{words} on {}", one.roll.key),
        _ => words,
    }
}

impl Run {
    pub fn holders(&self) -> Vec<Holder> {
        holders(&self.name, self.prep().0, &self.state)
    }

    pub fn rewards(&self) -> Rewards {
        Rewards::of(&self.name, self.prep().0, &self.state)
    }

    pub fn reward_holders(&self) -> Vec<Holder> {
        reward_holders(self.holders(), &self.state)
    }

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
            if let Some(found) = self.state.loot.get(&place) {
                return LootLine::Found { key, times, found };
            }
            LootLine::Waiting(LootPick {
                revision: self.revision.revision(),
                sources: sources.clone(),
                place,
                owner: holder.name.clone(),
                key,
                times,
            })
        })
    }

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

    pub fn roll_loot(&mut self, picks: &[LootPick]) {
        let rolls: Result<Vec<_>, _> = picks.iter().map(|pick| pick.prepare(self)).collect();
        match rolls {
            Ok(rolls) if !rolls.is_empty() => self.run_command(Command::Loot(rolls)),
            Ok(_) => {}
            Err(error) => self.error = Some(error),
        }
    }

    pub fn loot_markdown(&self, holders: &[Holder]) -> String {
        let mut out = String::new();
        for holder in holders {
            out.push_str(&format!("**{}**\n", holder.name));
            for (line, _) in note_lines(&self.state, holder) {
                out.push_str(&format!("- {line}\n"));
            }
            out.push('\n');
        }
        out.trim_end().to_owned()
    }
}

pub fn found_values(found: &[Found]) -> String {
    let words: Vec<String> = found.iter().map(|f| f.value.to_string()).collect();
    and_list(&words)
}
