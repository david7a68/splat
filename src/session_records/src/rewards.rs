//! What an ended fight gives: its loot and its XP.
use splat::content::loot::{self, Loot};
use splat::content::sides::Role;
pub use splat_campaign::and_list;
use splat_combat::encounter_run::{
    Participant, Phase, SavedRun, State, read_saved_bytes, reopen_file,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    pub key: String,
    pub name: String,
    pub lines: Vec<String>,
    pub open: bool,
}

pub fn place(holder: &str, line: usize) -> String {
    format!("{holder}#{line}")
}

pub fn plain_roll(times: u32, key: &str) -> String {
    if times == 1 {
        key.to_owned()
    } else {
        format!("{times} × {key}")
    }
}

pub fn holders(name: &str, prep: &str, state: &State) -> Vec<Holder> {
    let own = Holder {
        key: "encounter".into(),
        name: name.to_owned(),
        lines: loot::items(prep),
        open: true,
    };
    let holder = |p: &Participant| Holder {
        key: p.key.clone(),
        name: p.name.clone(),
        lines: p.loot_lines(),
        open: p.hp() == Some(0),
    };
    let turns = state.order.iter().map(|&at| &state.participants[at]);
    // One that was taken out of the list still leaves its reward, as its XP counts.
    let rows = state.participants.iter().enumerate();
    let gone = rows.filter(|(at, _)| !state.has(*at)).map(|(_, p)| p);
    let gone = gone.map(holder).filter(|it| is_reward(it, state));
    std::iter::once(own)
        .chain(turns.map(holder))
        .chain(gone)
        .filter(|holder| !holder.lines.is_empty())
        .collect()
}

impl Holder {
    /// The results page, clipboard and session note include the same lines.
    pub fn awards(&self, state: &State, at: usize) -> bool {
        self.open || state.loot.contains_key(&place(&self.key, at))
    }
}

fn is_reward(holder: &Holder, state: &State) -> bool {
    (0..holder.lines.len()).any(|at| holder.awards(state, at))
}

pub fn reward_holders(mut holders: Vec<Holder>, state: &State) -> Vec<Holder> {
    holders.retain(|holder| is_reward(holder, state));
    holders.sort_by_key(|holder| !holder.open);
    holders
}

pub fn note_lines(state: &State, holder: &Holder) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for (at, line) in holder.lines.iter().enumerate() {
        if !holder.awards(state, at) {
            continue;
        }
        let found = state.loot.get(&place(&holder.key, at));
        match (Loot::parse(line), found) {
            (Loot::Roll { .. }, Some(found)) => {
                out.extend(found.iter().map(|one| (one.text.clone(), false)));
            }
            (Loot::Roll { times, key }, None) => {
                out.push((format!("{} (not rolled)", plain_roll(times, &key)), true));
            }
            (Loot::Text(text), _) => out.push((text, false)),
        }
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rewards {
    pub downed: Vec<(String, Option<u64>)>,
    pub standing: Vec<Option<u64>>,
    pub characters: usize,
    pub loot: Vec<String>,
    pub not_rolled: usize,
}

pub fn checked_rewards(
    path: &std::path::Path,
    campaign: uuid::Uuid,
    run: uuid::Uuid,
    shown: Option<&crate::encounter_run::RunTarget>,
) -> Result<Rewards, String> {
    let bytes = read_saved_bytes(path)?;
    if shown.is_some_and(|target| !target.matches(path, run, &bytes)) {
        let path = path.display();
        return Err(format!("Check {path}. The saved fight changed."));
    }
    let saved = reopen_file(path, &bytes, campaign)?;
    if saved.id != run || !matches!(saved.state.phase, Phase::Ended { .. }) {
        return Err("This file no longer holds the ended fight.".into());
    }
    Ok(Rewards::from_saved(&saved))
}

impl Rewards {
    pub fn copy_text(&self) -> String {
        let loot = self.loot.iter().map(|line| format!("\n- {line}"));
        std::iter::once(self.xp_words()).chain(loot).collect()
    }

    pub fn from_saved(saved: &SavedRun) -> Self {
        let prep = crate::encounter_run::prep_parts(&saved.setup_details).0;
        Self::of(&saved.name, prep, &saved.state)
    }

    pub fn of(name: &str, prep: &str, state: &State) -> Self {
        let mut out = Rewards::default();
        for p in &state.participants {
            let xp = crate::difficulty::creature_xp(&p.definition);
            match state.sides.role(&p.side) {
                Role::Neutral => {}
                Role::Party => {
                    let character = crate::difficulty::character_level(&p.definition).is_some();
                    out.characters += usize::from(character && p.present);
                }
                _ if p.hp() == Some(0) => out.downed.push((p.name.clone(), xp)),
                _ if p.present => out.standing.push(xp),
                _ => {}
            }
        }
        for holder in &reward_holders(holders(name, prep, state), state) {
            for (line, not_rolled) in note_lines(state, holder) {
                out.loot.push(line);
                out.not_rolled += usize::from(not_rolled);
            }
        }
        out
    }

    pub fn xp_line(&self) -> (String, u64, u64) {
        self.xp(": enter an award here.")
    }

    pub fn xp_words(&self) -> String {
        self.xp(".").0
    }

    fn xp(&self, unknown_tail: &str) -> (String, u64, u64) {
        let scale = crate::difficulty::Scale::default();
        let downed = scale.weigh(&[], self.downed.iter().map(|(_, xp)| *xp));
        let grouped = crate::encounter_run::grouped_number;
        let mut line = match self.downed.len() as u64 - downed.unknown {
            0 if downed.unknown == 0 => "XP 0 · no foe at 0 HP".to_owned(),
            0 => "XP 0".to_owned(),
            known => format!("XP {} for {known} at 0 HP", grouped(downed.xp)),
        };
        if downed.unknown > 0 {
            let unknown = self.downed.iter().filter(|(_, xp)| xp.is_none());
            let names: Vec<&str> = unknown.map(|(name, _)| name.as_str()).collect();
            let names = and_list(&names);
            line.push_str(&format!(". XP not known for {names}{unknown_tail}"));
            return (line, downed.xp, downed.unknown);
        }
        if self.characters > 0 && downed.xp > 0 {
            let each = grouped(downed.xp / self.characters as u64);
            line.push_str(&format!(" · {each} each for {}", self.characters));
        }
        if !self.standing.is_empty() {
            let standing = scale.weigh(&[], self.standing.iter().copied());
            line.push_str(&format!(" · {} still stood", self.standing.len()));
            if standing.unknown == 0 {
                line.push_str(&format!(" (XP {})", grouped(standing.xp)));
            }
        }
        (line, downed.xp, 0)
    }
}
