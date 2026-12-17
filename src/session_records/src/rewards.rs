use splat::content::loot::{self, Loot};
use splat::content::sides::Role;
use splat_campaign::encounter_run::{State, read_saved_bytes, reopen_file};
/// Whose loot: the encounter's, or one participant's.
#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    /// `encounter`, or the participant's key, which a name change does not move.
    pub key: String,
    pub name: String,
    pub lines: Vec<String>,
    /// The encounter, or a creature at 0 HP. The ended view lists these first.
    pub open: bool,
}

/// The owner key of the encounter's own loot. A participant's key is never this word alone.
const ENCOUNTER: &str = "encounter";

/// Where one line's results are kept. Two lines with the same table keep their own.
pub fn place(holder: &str, line: usize) -> String {
    format!("{holder}#{line}")
}

pub use splat_campaign::and_list;

/// `gems`, or `2 × gems`, as the roster and Arrivals count creatures.
pub fn plain_roll(times: u32, key: &str) -> String {
    if times == 1 {
        key.to_owned()
    } else {
        format!("{times} × {key}")
    }
}

/// Everyone with loot: the encounter first, then participants in turn order. `prep` is the
/// run's read-aloud text and notes, whose `## Loot` list is the encounter's.
pub fn holders(name: &str, prep: &str, state: &State) -> Vec<Holder> {
    let mut holders = Vec::new();
    let own = loot::items(prep);
    if !own.is_empty() {
        holders.push(Holder {
            key: ENCOUNTER.into(),
            name: name.to_owned(),
            lines: own,
            open: true,
        });
    }
    for &index in &state.order {
        let p = &state.participants[index];
        let lines = p.loot_lines();
        if !lines.is_empty() {
            holders.push(Holder {
                key: p.key.clone(),
                name: p.name.clone(),
                lines,
                open: p.hp() == Some(0),
            });
        }
    }
    holders
}

/// The loot a fight gives as its reward, for `Copy loot` and `Add rewards` alike: the
/// encounter's, each creature's at 0 HP, and each standing creature with a line the DM rolled.
/// A rolled roll is a reward the DM chose to make, so it is never left out of the record; the
/// standing creature's other lines stay with it (`note_lines`).
pub fn reward_holders(holders: Vec<Holder>, state: &State) -> Vec<Holder> {
    let (open, standing): (Vec<Holder>, Vec<Holder>) =
        holders.into_iter().partition(|holder| holder.open);
    let rolled = standing.into_iter().filter(|holder| {
        (0..holder.lines.len()).any(|at| state.loot.contains_key(&place(&holder.key, at)))
    });
    open.into_iter().chain(rolled).collect()
}

/// One holder's loot as lines for a session note: each roll's results, or the roll with
/// `(not rolled)`, and words as the note has them. The flag marks a roll not made. A creature
/// still standing gives only its rolled lines' results: its items and its rolls not made are
/// still its own.
pub fn note_lines(state: &State, holder: &Holder) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for (at, line) in holder.lines.iter().enumerate() {
        let found = state.loot.get(&place(&holder.key, at));
        if !holder.open && found.is_none() {
            continue;
        }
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

/// What an ended fight gives its session note (F7), read from its saved run: the creatures
/// against the party at 0 HP, also one marked absent, and what still stood, each with its XP
/// when Splat knows it; the characters who were there; and the fight's loot
/// (`reward_holders`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rewards {
    pub downed: Vec<(String, Option<u64>)>,
    pub standing: Vec<Option<u64>>,
    pub characters: usize,
    pub loot: Vec<String>,
    /// How many loot rolls were not made.
    pub not_rolled: usize,
}

/// The rewards of the run saved at `path`, read now.
pub fn rewards(
    path: &std::path::Path,
    campaign: uuid::Uuid,
    run: uuid::Uuid,
) -> Result<Rewards, String> {
    checked_rewards(path, campaign, run, None)
}

pub fn checked_rewards(
    path: &std::path::Path,
    campaign: uuid::Uuid,
    run: uuid::Uuid,
    shown: Option<&crate::encounter_run::RunTarget>,
) -> Result<Rewards, String> {
    let bytes = read_saved_bytes(path)?;
    if shown.is_some_and(|target| !target.matches(path, run, &bytes)) {
        return Err(format!(
            "Check {}. The saved fight changed.",
            path.display()
        ));
    }
    let saved = reopen_file(path, &bytes, campaign)?;
    if saved.id != run
        || !matches!(
            saved.state.phase,
            splat_campaign::encounter_run::Phase::Ended { .. }
        )
    {
        return Err("This file no longer holds the ended fight.".into());
    }
    Ok(Rewards::from_saved(&saved))
}

impl Rewards {
    pub fn copy_text(&self) -> String {
        std::iter::once(self.xp_words())
            .chain(self.loot.iter().map(|line| format!("- {line}")))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn from_saved(saved: &splat_campaign::encounter_run::SavedRun) -> Self {
        let prep = crate::encounter_run::prep_parts(&saved.setup_details).0;
        Self::of(&saved.name, prep, &saved.state)
    }

    /// The rewards of a fight named `name`, with its prep text, from its state: the saved run
    /// (`rewards`) and the open run's ended view read this one function.
    pub fn of(name: &str, prep: &str, state: &State) -> Self {
        let mut out = Rewards::default();
        for p in &state.participants {
            let role = state.sides.role(&p.side);
            if role == Role::Neutral {
                continue;
            }
            let xp = crate::difficulty::creature_xp(&p.definition);
            if role == Role::Party {
                let character = crate::difficulty::character_level(&p.definition).is_some();
                out.characters += usize::from(character && p.present);
            } else if p.hp() == Some(0) {
                out.downed.push((p.name.clone(), xp));
            } else if p.present {
                out.standing.push(xp);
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

    /// The XP line, from the one XP answer (`Scale::weigh`): what it counted, each character's
    /// share and what still stood, as `XP 400 for 2 at 0 HP · 80 each for 5 · 1 still stood
    /// (XP 200)`. A creature whose XP Splat does not know is named, and its amount is left out
    /// of every sum, never counted as zero. With the line: its XP, and the count of those
    /// awards not known.
    pub fn xp_line(&self) -> (String, u64, u64) {
        self.xp(true)
    }

    /// The XP line as the ended fight shows it: the note's line, with a creature whose XP is not
    /// known named, but no award to enter, as there is no note there.
    pub fn xp_words(&self) -> String {
        self.xp(false).0
    }

    /// The XP line; `note` asks the DM to enter an award in the note for an XP not known.
    fn xp(&self, note: bool) -> (String, u64, u64) {
        let scale = crate::difficulty::Scale::default();
        let downed = scale.weigh(&[], self.downed.iter().map(|(_, xp)| *xp));
        let grouped = crate::encounter_run::grouped_number;
        let known = self.downed.len() as u64 - downed.unknown;
        // Round 27 FM4: with nothing counted, the line says so in words, not `XP 0 for 0 at 0 HP`.
        let mut line = if known == 0 && downed.unknown == 0 {
            "XP 0 · no foe at 0 HP".to_owned()
        } else if known == 0 {
            "XP 0".to_owned()
        } else {
            format!("XP {} for {known} at 0 HP", grouped(downed.xp))
        };
        if downed.unknown > 0 {
            let names: Vec<&str> = self
                .downed
                .iter()
                .filter(|(_, xp)| xp.is_none())
                .map(|(name, _)| name.as_str())
                .collect();
            let tail = if note { ": enter an award here." } else { "." };
            line.push_str(&format!(". XP not known for {}{tail}", and_list(&names)));
            return (line, downed.xp, downed.unknown);
        }
        if self.characters > 0 && downed.xp > 0 {
            line.push_str(&format!(
                " · {} each for {}",
                grouped(downed.xp / self.characters as u64),
                self.characters
            ));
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
