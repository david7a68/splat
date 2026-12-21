use crate::roll_table::Table;
use splat::execution::dice::Random;
pub const ATTRIBUTES: [&str; 3] = ["Look", "Manner", "Want"];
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
    pub fn read<'a>(notes: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut tables = Self::default();
        for table in crate::roll_table::tables_in(notes) {
            let key = &table.key;
            let Some(at) = ["npc-name", "npc-look", "npc-manner", "npc-want"]
                .iter()
                .position(|k| k == key)
            else {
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
    pub const ALL: [Self; 3] = [Self::Look, Self::Manner, Self::Want];
    pub fn label(self) -> &'static str {
        ATTRIBUTES[self as usize]
    }
}
impl Part {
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
        let (at, field) = match part {
            Part::Name => (0, &mut self.name),
            Part::Attribute(a) => (1 + a as usize, &mut self.attributes[a as usize]),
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
    fn set_tables(&mut self, tables: Tables);
}
impl Card for Generated {
    fn npc_mut(&mut self) -> &mut Generated {
        self
    }
    fn set_tables(&mut self, _: Tables) {}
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
    pub fn map<U>(self, convert: impl Fn(T) -> U) -> OpenCard<U> {
        OpenCard {
            current: convert(self.current),
            before: self.before.map(|prior| Box::new(convert(*prior))),
        }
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
        next.set_tables(tables);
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
    fn with_no_tables_the_built_in_lists_give_a_name_and_three_attributes() {
        let npc = generate(&Tables::default(), &mut Random::seeded(7)).unwrap();
        assert!(NAMES.contains(&npc.name.as_str()));
        assert!(LOOKS.contains(&npc.attributes[0].as_str()));
        assert!(MANNERS.contains(&npc.attributes[1].as_str()));
        assert!(WANTS.contains(&npc.attributes[2].as_str()));
        assert_eq!(
            npc.details().lines().count(),
            3,
            "one line for each attribute"
        );
        assert!(npc.details().starts_with("- **Look:** "));
    }

    /// A part's reroll changes that part and keeps the others (#1104); a rename changes only
    /// the name. Fixed dice: the reroll gives other words than the roll did.
    #[test]
    fn a_reroll_changes_one_part_and_keeps_the_others() {
        let tables = Tables::default();
        let npc = generate(&tables, &mut Random::controlled([1, 1, 1, 1])).unwrap();
        assert_eq!(
            (npc.name.as_str(), npc.attributes.clone()),
            (
                NAMES[0],
                [LOOKS[0], MANNERS[0], WANTS[0]].map(str::to_owned)
            )
        );
        for part in Part::ALL {
            let mut again = npc.clone();
            again
                .reroll(part, &tables, &mut Random::controlled([2]))
                .unwrap();
            for other in Part::ALL {
                if other == part {
                    assert_ne!(again.part(other), npc.part(other), "{part:?} rolled again");
                } else {
                    assert_eq!(again.part(other), npc.part(other), "{other:?} stays");
                }
            }
        }
        let mut renamed = npc.clone();
        renamed.rename("Orla Venn");
        assert_eq!(renamed.name, "Orla Venn");
        assert_eq!(renamed.attributes, npc.attributes);

        let mut card = OpenCard::new(renamed.clone());
        let name = Reroll::Part(Part::Name);
        card.reroll_with(name, tables.clone(), &mut Random::controlled([2]))
            .unwrap();
        let rolled = card.current().clone();
        assert_ne!(rolled.name, renamed.name);
        assert_eq!(
            serde_json::to_value(&card).unwrap(),
            serde_json::to_value(&rolled).unwrap(),
            "recovery stores just the current NPC, without Undo"
        );
        let mut broken = tables.clone();
        let mut table=crate::roll_table::tables_in([("test","<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | Tally |\n")]).pop().unwrap();
        table.rows.clear();
        broken.parts[0] = Some(table);
        assert!(
            card.reroll_with(name, broken, &mut Random::controlled([1]))
                .is_err()
        );
        assert_eq!(card.current(), &rolled);
        assert!(card.undo());
        assert_eq!(card.current(), &renamed);
        assert!(!card.undo());
        card.reroll_with(Reroll::All, tables, &mut Random::controlled([1, 1, 1, 1]))
            .unwrap();
        assert!(card.can_undo());
        card.edit().rename("Bells");
        assert!(!card.undo());
        assert_eq!(card.current().name, "Bells");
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

    #[test]
    fn the_first_table_wins_and_other_keys_are_left_alone() {
        let one = "<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | First |\n";
        let two = "<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | Second |\n\n<!-- splat:rolls key=gifts dice=1d2 -->\n\n| d2 | Gift |\n|---|---|\n| 1-2 | Knife |\n";
        let tables = Tables::read([("A.md", one), ("B.md", two)]);
        let npc = generate(&tables, &mut Random::seeded(3)).unwrap();
        assert_eq!(npc.name, "First");
        assert!(tables.problems.is_empty());
    }
}
