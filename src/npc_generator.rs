use crate::roll_table::Table;
use splat::dice::Random;
pub const ATTRIBUTES: [&str; 3] = ["Look", "Manner", "Want"];
const MARKERS: [&str; 4] = ["npc-name", "npc-look", "npc-manner", "npc-want"];
const NAMES: &[&str] = &[
    "Abra Quell",
    "Aldous Venn",
    "Bexley Marrow",
    "Brannoch Tull",
    "Caddis Oake",
    "Corvane Pell",
    "Dessa Holloway",
    "Dunmar Reck",
    "Elowen Strake",
    "Emeric Sallow",
    "Fenna Lark",
    "Garrick Ashlow",
    "Hesper Thorne",
    "Idris Calloway",
    "Jessamy Crane",
    "Kestrin Vale",
    "Lorcan Dray",
    "Maren Gault",
    "Nessa Brock",
    "Oswin Tarn",
    "Perrin Howe",
    "Quilla Stade",
    "Rook Ambry",
    "Sabeth Noor",
    "Tamsin Rill",
    "Ulric Fenn",
    "Vesper Lode",
    "Wren Hallam",
    "Yorick Maddox",
    "Zella Korrin",
];
const LOOKS: &[&str] = &[
    "A burn scar across one palm, kept under a glove",
    "One eye clouded white, and a habit of turning the head to look",
    "Mismatched boots, both of excellent quality",
    "Ink on every fingertip",
    "A broken nose, set badly and worn proudly",
    "A coat with too many pockets, all of them full",
    "Very clean hands in very dirty clothes",
    "Teeth filed flat on one side",
    "A shaved head with a fresh tattoo still healing",
    "A heavy limp, and a walking stick with a steel tip",
    "A ring worn on a cord around the neck",
    "A smell of smoke that never quite washes out",
    "Sleeves rolled to the elbow in any weather",
    "A missing ear, and long hair combed to hide it",
    "Spectacles repaired with wire",
    "An old military coat with the badges cut off",
    "Sun-cracked lips and pale eyes",
    "A small dried flower pinned to the collar",
    "A laugh line on one side of the mouth only",
    "Bitten nails, and rings too large for the fingers",
];
const MANNERS: &[&str] = &[
    "Answers every question with a price",
    "Never finishes a sentence if a nod will do",
    "Calls everyone by the wrong name, on purpose",
    "Counts things under their breath",
    "Stands too close, and doesn't notice",
    "Keeps one hand on a weapon, even when eating",
    "Agrees with everything, and does none of it",
    "Tells the same story, with a new ending each time",
    "Apologizes before giving bad news, and smiles after",
    "Speaks only to the person in charge",
    "Laughs a moment too late",
    "Writes down everything you say",
    "Whispers, so that you have to lean in",
    "Offers food to everyone, and watches them eat it",
    "Corrects small errors, and ignores large ones",
    "Refuses to sit with their back to a door",
    "Talks to their tools as if they were people",
    "Asks the same question twice, to compare the answers",
    "Won't touch money with bare hands",
    "Goes silent when anyone mentions family",
];
const WANTS: &[&str] = &[
    "To clear a debt before the collector finds out where they live",
    "A letter delivered, with no questions about who it is for",
    "To see a rival lose in public, and to be there when it happens",
    "Enough money to leave and never come back",
    "To find out who sold them out",
    "A license, a pardon, or anything else with a seal on it",
    "To get a child out of an apprenticeship",
    "To be asked for advice, just once",
    "A cure, and the name of the person who caused the sickness",
    "To buy back something they pawned",
    "The job of the person above them",
    "A witness who will say that they were somewhere else",
    "To keep a secret for one more week",
    "To hear what happened to someone who went away",
    "To be paid in full, on the day, in front of people",
    "A safe place to hide something heavy",
    "To make a dead friend's name mean something",
    "Revenge, but only if it looks like an accident",
    "To retire, and to choose who takes over",
    "One honest answer from someone in power",
];
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TableProblem {
    pub path: String,
    pub marker: String,
    pub message: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tables {
    parts: [Option<Table>; 4],
    pub problems: Vec<TableProblem>,
    pub sources: Vec<String>,
}
impl Tables {
    /// A reroll of one field changes only that field's source and warning.
    pub fn update_sources(
        mut self,
        action: Reroll,
        sources: &mut Vec<String>,
        problems: &mut Vec<TableProblem>,
    ) {
        if let Reroll::Part(part) = action {
            let marker = MARKERS[part.index()];
            let changed = |source: &str| {
                source
                    .split_once(": ")
                    .is_some_and(|(key, _)| key == marker)
            };
            sources.retain(|source| !changed(source));
            problems.retain(|problem| problem.marker != marker);
            self.sources.retain(|source| changed(source));
            self.problems.retain(|problem| problem.marker == marker);
            sources.extend(self.sources);
            problems.extend(self.problems);
        } else {
            *sources = self.sources;
            *problems = self.problems;
        }
    }

    pub fn read<'a>(notes: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut tables = Self::default();
        for table in crate::roll_table::tables_in(notes) {
            let key = &table.key;
            let Some(at) = MARKERS.iter().position(|k| k == key) else {
                continue;
            };
            let path = &table.path;
            if let Some(error) = &table.problem {
                let label = Part::ALL[at].label().to_lowercase();
                let cause = error.replacen("the table", &format!("the {label} table"), 1);
                let what = if at == 0 { "names" } else { "attributes" };
                let cause = splat::content::layout::cause_words(&cause);
                tables.problems.push(TableProblem {
                    message: format!("{path}: {cause} Built-in {what} stand in until it is fixed."),
                    path: path.clone(),
                    marker: key.clone(),
                });
            } else {
                tables.sources.push(format!("{key}: {path}"));
                tables.parts[at] = Some(table);
            }
        }
        tables
    }
}
#[derive(Clone, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Generated {
    pub name: String,
    pub attributes: [String; 3],
}
impl Generated {
    pub fn details(&self) -> String {
        ATTRIBUTES
            .iter()
            .zip(&self.attributes)
            .map(|(label, text)| format!("- **{label}:** {text}\n"))
            .collect()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Name,
    Attribute(Attribute),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Attribute {
    Look,
    Manner,
    Want,
}
impl Attribute {
    pub fn label(self) -> &'static str {
        ATTRIBUTES[self as usize]
    }
}
impl Part {
    fn index(self) -> usize {
        match self {
            Self::Name => 0,
            Self::Attribute(attribute) => 1 + attribute as usize,
        }
    }

    pub const ALL: [Self; 4] = [
        Self::Name,
        Self::Attribute(Attribute::Look),
        Self::Attribute(Attribute::Manner),
        Self::Attribute(Attribute::Want),
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Attribute(attribute) => attribute.label(),
        }
    }
}
impl Generated {
    fn reroll(&mut self, part: Part, tables: &Tables, random: &mut Random) -> Result<(), String> {
        let at = part.index();
        let field = match part {
            Part::Name => &mut self.name,
            Part::Attribute(a) => &mut self.attributes[a as usize],
        };
        *field = if let Some(table) = &tables.parts[at] {
            table.roll(None)?.draw(random)?.1
        } else {
            let list = [NAMES, LOOKS, MANNERS, WANTS][at];
            list[random.die(list.len() as u32)? as usize - 1].into()
        };
        Ok(())
    }
}
pub fn generate(tables: &Tables, random: &mut Random) -> Result<Generated, String> {
    let mut npc = Generated::default();
    for part in Part::ALL {
        npc.reroll(part, tables, random)?
    }
    Ok(npc)
}
#[derive(Clone, Copy)]
pub enum Reroll {
    All,
    Part(Part),
}
pub trait Card: Clone {
    fn npc_mut(&mut self) -> &mut Generated;
    fn set_tables(&mut self, tables: Tables, action: Reroll);
}
// A live card must keep its sources. Only the isolated dice test uses bare words.
#[cfg(test)]
impl Card for Generated {
    fn npc_mut(&mut self) -> &mut Generated {
        self
    }
    fn set_tables(&mut self, _: Tables, _: Reroll) {}
}
#[derive(Clone, Debug, serde::Serialize)]
#[serde(transparent)]
pub struct OpenCard<T> {
    current: T,
    #[serde(skip)]
    before: Option<Box<T>>,
}
impl<T: Card> OpenCard<T> {
    pub fn new(current: T) -> Self {
        Self {
            current,
            before: None,
        }
    }
    pub fn current(&self) -> &T {
        &self.current
    }
    pub fn into_current(self) -> T {
        self.current
    }
    pub fn edit(&mut self) -> &mut T {
        self.before = None;
        &mut self.current
    }
    pub fn reroll(&mut self, action: Reroll, tables: Tables) -> Result<(), String> {
        self.reroll_with(action, tables, &mut fresh())
    }
    fn reroll_with(
        &mut self,
        action: Reroll,
        tables: Tables,
        random: &mut Random,
    ) -> Result<(), String> {
        let mut next = self.current.clone();
        match action {
            Reroll::All => *next.npc_mut() = generate(&tables, random)?,
            Reroll::Part(part) => next.npc_mut().reroll(part, &tables, random)?,
        }
        next.set_tables(tables, action);
        self.before = Some(Box::new(std::mem::replace(&mut self.current, next)));
        Ok(())
    }
    pub fn can_undo(&self) -> bool {
        self.before.is_some()
    }
    pub fn undo(&mut self) -> bool {
        let Some(before) = self.before.take() else {
            return false;
        };
        self.current = *before;
        true
    }
    pub fn close(&mut self) {
        self.before = None;
    }
}
impl Generated {
    pub fn part(&self, part: Part) -> &str {
        match part {
            Part::Name => &self.name,
            Part::Attribute(attribute) => &self.attributes[attribute as usize],
        }
    }
    pub fn edit_attribute(&mut self, index: usize, words: &str) {
        if let Some(part) = self.attributes.get_mut(index) {
            words.clone_into(part)
        }
    }
    pub fn rename(&mut self, words: &str) {
        words.clone_into(&mut self.name)
    }
}
fn fresh() -> Random {
    Random::seeded(crate::hermetic::new_uuid().as_u128() as u64)
}
pub fn roll(tables: &Tables) -> Result<Generated, String> {
    generate(tables, &mut fresh())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reroll_only_one_part_and_undo_until_edited() {
        let t = Tables::default();
        let npc = generate(&t, &mut Random::controlled([1; 4])).unwrap();
        for part in Part::ALL {
            let mut card = OpenCard::new(npc.clone());
            let again = || Random::controlled([2]);
            card.reroll_with(Reroll::Part(part), t.clone(), &mut again())
                .unwrap();
            for other in Part::ALL {
                assert_eq!(npc.part(other) == card.current().part(other), other != part)
            }
            assert!(card.undo());
            assert_eq!(card.current(), &npc);
            card.reroll_with(Reroll::Part(part), t.clone(), &mut again())
                .unwrap();
            card.edit().rename("Bells");
            assert!(!card.undo());
        }
    }
    #[test]
    fn a_campaign_table_replaces_only_its_own_part() {
        let note = "<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1 | Tally |\n| 2 | Blot |\n\n<!-- splat:rolls key=npc-want dice=1d4 -->\n\n| d4 | Want |\n|---|---|\n| 1-4 | A clean writ |\n";
        let tables = Tables::read([("Names.md", note)]);
        assert!(tables.problems.is_empty(), "{:?}", tables.problems);
        let npc = generate(&tables, &mut Random::seeded(3)).unwrap();
        assert!(["Tally", "Blot"].contains(&npc.name.as_str()));
        assert!(LOOKS.contains(&npc.attributes[0].as_str()));
        assert!(MANNERS.contains(&npc.attributes[1].as_str()));
        assert_eq!(npc.attributes[2], "A clean writ");
    }
    #[test]
    fn a_bad_table_says_so_and_the_list_stands_in() {
        let note = "<!-- splat:rolls key=npc-name dice=1d6 -->\n\n| d6 | Name |\n|---|---|\n| 1 | Tally |\n";
        let later = "<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | Later |\n";
        let tables = Tables::read([("Names.md", note), ("Other names.md", later)]);
        assert_eq!(tables.problems.len(), 1);
        assert!(
            tables.problems[0]
                .message
                .contains("Names.md: The name table stops at 1, but 1d6 rolls up to 6.")
        );
        assert_eq!(tables.problems[0].marker, "npc-name");
        let npc = generate(&tables, &mut Random::seeded(3)).unwrap();
        assert!(NAMES.contains(&npc.name.as_str()));
    }
}
