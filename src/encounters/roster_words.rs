//! An encounter or a group in a reader: the roster of the Encounters page, as Markdown.

use super::*;
use splat::content::list_formats;

/// The words of each entry that a reader has shown.
pub(super) type RosterWords = HashMap<Uuid, Memo<Read, Option<Revised<Arc<str>>>>>;

/// The entry, the creatures and the HP that Party gives.
type Read = (Revision, Revision, Revision);

impl Encounters {
    /// The enemies first, each with the count, AC and HP that the fight starts with, then the
    /// party by name, the difficulty and the notes. The revision is that of the words.
    /// `None` before the campaign is read, and for a roster that Splat cannot read.
    pub fn roster_words(
        &mut self,
        entry: &Entry,
        revision: Revision,
    ) -> Option<(Arc<str>, Revision)> {
        if !matches!(entry.kind.as_str(), "encounter" | "encounter_group") {
            return None;
        }
        let snapshot = self.snapshot.as_ref()?;
        let kept = self.roster_words.entry(entry.id).or_default();
        let key = (revision, snapshot.revision, self.carry.revision());
        let words = kept.get_or(key, || {
            let words = words(snapshot, entry, &self.carry)?;
            Some(Revised::new(Arc::from(words)))
        });
        let words = words.as_ref()?;
        Some(((**words).clone(), words.revision()))
    }
}

fn words(snapshot: &Snapshot, entry: &Entry, carry: &Carry) -> Option<String> {
    let (rows, plan) = if entry.kind == "encounter" {
        let setup = doc::setup_of::<Setup>(entry, Plan::FIELD).ok()?;
        (setup.roster, setup.plan)
    } else {
        let group = doc::setup_of::<GroupSetup>(entry, Team::FIELD).ok()?;
        let rows = group.members.into_iter().map(|member| Row {
            side: group.team.side.clone(),
            ..member.row()
        });
        (rows.collect(), Plan::default())
    };
    let (roster, _) = snapshot.roster(&rows, &plan);
    let party = design::reader::human_label("party");
    let (party, others): (Vec<_>, Vec<_>) =
        roster.iter().partition(|(_, member)| member.side == party);
    let named = |(count, member): &(u64, Participant)| {
        let creature = member
            .creature
            .and_then(|id| snapshot.catalogue.entries.get(&id));
        let link = match (creature.map(|c| &c.entry), &member.file) {
            (Some(entry), Some(file)) => {
                format!("[[{}|{}]] · {file}", entry.id, member.name)
            }
            (Some(entry), None) if entry.name == member.name => format!("[[{}]]", entry.name),
            (Some(entry), None) => format!("[[{}|{}]]", entry.name, member.name),
            (None, _) => member.name.clone(),
        };
        match count {
            1 => link,
            _ => format!("{count} × {link}"),
        }
    };
    let mut body = String::new();
    for side in others.chunk_by(|(_, a), (_, b)| a.side == b.side) {
        let title = &side[0].1.side;
        body.push_str(&format!("| {title} | AC | HP |\n| --- | --- | --- |\n"));
        for row in side {
            let member = &row.1;
            let loot = member.loot.iter().flat_map(|loot| loot.lines());
            let loot = loot.map(|line| crate::loot_editor::plain(line.trim()));
            let more = member.note.iter().cloned().chain(loot);
            let cell = [named(row)].into_iter().chain(more);
            let cell = cell.collect::<Vec<_>>().join(" · ");
            let cell = cell.replace('\n', " ").replace('|', "\\|");
            let ac = design::or_unknown(member.ac);
            let hp = member.hp.words(carry);
            let hp = hp.as_deref().unwrap_or("?");
            body.push_str(&format!("| {cell} | {ac} | {hp} |\n"));
        }
        body.push('\n');
    }
    let mut line = |label: &str, words: String| {
        body.push_str(&format!("**{label}:** {words}\n\n"));
    };
    if !party.is_empty() {
        let names = party.into_iter().map(named).collect::<Vec<_>>();
        line("Party", names.join(", "));
    }
    if entry.kind == "encounter" {
        if let Some(difficulty) = snapshot.difficulty(&rows, &plan.sides, None).form() {
            line("Difficulty", difficulty);
        }
        // Splat writes a limit in each file. Only another one is the DM's.
        let rounds = |plan: &Plan| plan.limits.get("rounds").and_then(Value::as_u64);
        if let Some(limit) = rounds(&plan).filter(|limit| Some(*limit) != rounds(&Plan::default()))
        {
            line("Round limit", limit.to_string());
        }
    }
    body.push_str(&list_formats::prose(entry));
    Some(body)
}
