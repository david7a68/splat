//! What a DM types in a search and expects to see first. Each page that searches entries checks
//! its own rows of this one table, so the pages agree.
use super::write_note_fixture;
use std::path::Path;

/// The words, and the pages that check them: `L`ibrary, the creature `F`inder.
pub struct Search {
    pub words: &'static str,
    pages: &'static str,
    /// The first rows, in order.
    pub first: &'static [&'static str],
    /// The search finds nothing else.
    pub only: bool,
    /// Names that must not be there.
    pub never: &'static [&'static str],
}

const fn row(words: &'static str, pages: &'static str, first: &'static [&'static str]) -> Search {
    Search {
        words,
        pages,
        first,
        only: false,
        never: &[],
    }
}

impl Search {
    const fn only(mut self) -> Self {
        self.only = true;
        self
    }

    const fn never(mut self, never: &'static [&'static str]) -> Self {
        self.never = never;
        self
    }
}

const FIREBALL: &[&str] = &[
    "Fireball",
    "Delayed Blast Fireball",
    "Necklace of Fireballs",
];
const MAGIC: &[&str] = &[
    "Ammunition, +1, +2, or +3",
    "Armor, +1, +2, or +3",
    "Shield, +1, +2, or +3",
];
const GRAPPLE: &[&str] = &["Grappled [Condition]", "Grappler", "Grappling"];
const UNDEAD: &[&str] = &["Mummy", "Swarm of Crawling Claws", "Wight"];
const STEP: &[&str] = &["Creating a Background, Step 3: Choose Skill Proficiencies"];

pub const SEARCHES: &[Search] = &[
    // The words of a DM.
    row("fireball", "L", FIREBALL),
    row("firebll", "L", FIREBALL),
    row("grappel", "L", GRAPPLE),
    row("how does grapple work", "L", GRAPPLE),
    row("cr 3 undead", "LF", UNDEAD),
    row("undead cr:3", "LF", UNDEAD),
    row(
        "lvl 3 spell fire",
        "L",
        &["Fireball", "Glyph of Warding", "Protection from Energy"],
    ),
    row("ooze that splits", "L", &["Black Pudding", "Ochre Jelly"]).only(),
    row("abbess", "L", &["Sister Maelis Thorne"]).only(),
    row("what did the abbess say", "L", &["Sister Maelis Thorne"]).only(),
    row(
        "dc 15",
        "L",
        &["The Long Causeway", "Alchemist’s Supplies (50 GP)"],
    ),
    // A name that reads as something else.
    row("spell scroll", "L", &["Spell Scroll"]),
    row("level 3: fiend", "L", &["Level 3: Fiend Spells"]),
    row("the who", "L", &["The Who"]),
    row("The Raven", "L", &["The Raven", "Raven", "Raven"]),
    row("raven", "L", &["Raven", "Raven", "The Raven"]),
    // A pair is a fact, or the words together. It is not two words apart.
    row("cr 3", "L", &["CR 3"]).never(STEP),
    row("cr 1/4", "L", &["Animated Flying Sword", "Axe Beak"]).never(STEP),
    row("cr 3-5 undead", "LF", &["Ghost", "Mummy"]),
    row("ac 14 undead", "LF", &["Skeleton", "Wight"]).only(),
    row("level 0 fire", "L", &["Fire Bolt"]),
    row("ledger cr 3", "L", &["Keeper’s ledger"]).only(),
    row("swim env:underdark cr:5-10", "F", &["Aboleth"]).only(),
    row("darkvision deep", "F", &["Aboleth", "Chuul"]),
    row("darkvision fire", "F", &["Adult Brass Dragon"]).never(&["Aboleth"]),
    // A number has its sign, and it is no part of the version of a source.
    row("+1", "L", MAGIC).never(&["Longsword"]),
    row(
        "+1 longsword",
        "L",
        &[
            "Magic Item Categories",
            "Figurine of Wondrous Power",
            "Luck Blade",
        ],
    )
    .only(),
    row("fireball 8d6", "L", &["Fireball"]).only(),
    row("srd 5.2.1 longsword", "L", &["Longsword"]),
    row("flying dragon", "LF", &["Adult Black Dragon"]),
    // The price `1 SP` is no form of the word.
    row("spy", "L", &["Spy"]).never(&["Club"]),
    // Words that the DM has not finished.
    row("cr", "L", &["CR 3"]),
    row("dragon a", "LF", &["Adult Black Dragon"]),
    row("\"delayed blast", "L", &["Delayed Blast Fireball"]),
    // A kind is a word.
    row("monster ooze", "LF", &["Black Pudding"]),
    row("npc abbess", "L", &["Sister Maelis Thorne"]).only(),
];

pub fn write_campaign(root: &Path) {
    let world = |path: &str, name: &str, fields: &str, body: &str| {
        let id = splat_character::character::stable_id(path);
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: \"{name}\"\n{fields}---\n\n# {name}\n\n{body}\n"
        );
        write_note_fixture(root, path, None, &text).unwrap();
    };
    world(
        "NPCs/Sister Maelis Thorne.md",
        "Sister Maelis Thorne",
        "splat_type: npc\nsplat_occupation: Abbess\n",
        "Keeps the ledger of the drowned.",
    );
    for name in ["Raven", "The Raven"] {
        let path = format!("NPCs/{name}.md");
        world(&path, name, "splat_type: npc\n", "A thief of the port.");
    }
    world(
        "NPCs/The Who.md",
        "The Who",
        "splat_type: npc\n",
        "A voice behind a door.",
    );
    world(
        "Rooms/CR 3.md",
        "CR 3",
        "splat_type: location\n",
        "The third room of the crypt.",
    );
    world(
        "Handouts/Ledger.md",
        "Keeper’s ledger",
        "splat_type: item\n",
        "The last ghoul was a CR 3.",
    );
    world(
        "Travel/The Long Causeway.md",
        "The Long Causeway",
        "splat_type: location\n",
        "- DC 15 to notice the loose plank.\n- DC 16 to hear the bell.",
    );
}

/// Compare each search of a page with the table, and name every one that differs.
pub fn check(page: char, mut find: impl FnMut(&str) -> Vec<String>) {
    let mut wrong = Vec::new();
    for search in SEARCHES.iter().filter(|search| search.pages.contains(page)) {
        let found = find(search.words);
        let first = &found[..found.len().min(search.first.len().max(3))];
        let starts = search
            .first
            .iter()
            .eq(found.iter().take(search.first.len()));
        let alone = !search.only || found.len() == search.first.len();
        let clear = !found
            .iter()
            .any(|name| search.never.contains(&name.as_str()));
        if !(starts && alone && clear) {
            wrong.push(format!(
                "| `{}` | {} | {} ({}) |",
                search.words,
                search.first.join(" · "),
                first.join(" · "),
                found.len(),
            ));
        }
    }
    assert!(wrong.is_empty(), "{page}:\n{}", wrong.join("\n"));
}
