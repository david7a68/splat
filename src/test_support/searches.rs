//! What a DM types in a search and expects to see first. Each page that searches entries checks
//! its own rows of this one table, so the pages agree.
use super::write_note_fixture;
use std::path::Path;

/// The words, and the pages that check them: `L`ibrary, the creature `F`inder, Loo`K`up, the files
/// of `W`orld and the canvas.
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
    row("fireball", "LK", FIREBALL),
    row("firebll", "LK", FIREBALL),
    row("grappel", "LK", GRAPPLE),
    row("how does grapple work", "LK", GRAPPLE),
    row("how far can i jump", "LK", &["Jump", "Jumping"]),
    row("cr 3 undead", "LFK", UNDEAD),
    row("undead cr:3", "LFK", UNDEAD),
    row(
        "lvl 3 spell fire",
        "LK",
        &["Fireball", "Glyph of Warding", "Protection from Energy"],
    ),
    row("ooze that splits", "LK", &["Black Pudding", "Ochre Jelly"]).only(),
    row("abbess", "LKW", &["Sister Maelis Thorne"]).only(),
    row("what did the abbess say", "LKW", &["Sister Maelis Thorne"]).only(),
    row(
        "dc 15",
        "LK",
        &["The Long Causeway", "Alchemist’s Supplies (50 GP)"],
    ),
    // The words as typed come before another form of them.
    row("healing potion", "LK", &["Potion of Healing (50 GP)"]),
    row("potoin of healng", "LK", &["Potion of Healing (50 GP)"]),
    // A name that reads as something else.
    row("spell scroll", "LK", &["Spell Scroll"]),
    row("level 3: fiend", "LK", &["Level 3: Fiend Spells"]),
    row("the who", "LKW", &["The Who"]),
    row("The Raven", "LK", &["The Raven", "Raven", "Raven"]),
    row("raven", "LK", &["Raven", "Raven", "The Raven"]),
    // A plural finds its name before a longer name, and before a piece of another word.
    row("ogres", "LFK", &["Ogre"]),
    row("skeletons", "LFK", &["Skeleton"]),
    row("zombies", "LFK", &["Zombie"]),
    row("rats", "LFK", &["Rat"]),
    row("wolfs", "LFK", &["Wolf"]),
    row("wolves", "LFK", &["Wolf"]),
    row("dire wolves", "LFK", &["Dire Wolf"]),
    // A number with its name is a fact, or the words together. It is not two words apart.
    row("cr 3", "LK", &["CR 3"]).never(STEP),
    row("cr 1/4", "LK", &["Animated Flying Sword", "Axe Beak"]).never(STEP),
    row("cr 3-5 undead", "LFK", &["Ghost", "Mummy"]),
    row("ac 14 undead", "LFK", &["Skeleton", "Wight"]).only(),
    row("level 0 fire", "LK", &["Fire Bolt"]),
    row("ledger cr 3", "LKW", &["Keeper’s ledger"]).only(),
    row("ledger 3", "LKW", &["Keeper’s ledger"]),
    row("swim env:underdark cr:5-10", "F", &["Aboleth"]).only(),
    row("darkvision deep", "F", &["Aboleth", "Chuul"]),
    row("darkvision fire", "F", &["Adult Brass Dragon"]).never(&["Aboleth"]),
    // A number has its sign, and it is no part of the version of a source.
    row("+1", "LK", MAGIC).never(&["Longsword"]),
    row(
        "+1 longsword",
        "LK",
        &[
            "Magic Item Categories",
            "Figurine of Wondrous Power",
            "Luck Blade",
        ],
    )
    .only(),
    row("fireball 8d6", "LK", &["Fireball"]).only(),
    row("srd 5.2.1 longsword", "LK", &["Longsword"]),
    row("flying dragon", "LFK", &["Adult Black Dragon"]),
    // The price `1 SP` is no form of the word.
    row("spy", "LK", &["Spy"]).never(&["Club"]),
    // Words that the DM has not finished.
    row("cr", "LK", &["CR 3"]),
    row("dragon a", "LK", &["Adult Black Dragon"]),
    // The finder of an encounter gives the lower CR first.
    row("dragon a", "F", &["Adult Brass Dragon"]),
    row("\"delayed blast", "LK", &["Delayed Blast Fireball"]),
    // A kind is a word.
    row("monster ooze", "LFK", &["Black Pudding"]),
    row("npc abbess", "LKW", &["Sister Maelis Thorne"]).only(),
    // A filter of World, alone and with words.
    row(
        "type:npc",
        "KW",
        &["Raven", "Sister Maelis Thorne", "The Raven", "The Who"],
    )
    .only(),
    row("type:npc ledger", "KW", &["Sister Maelis Thorne"]).only(),
    row("type:npc room", "KW", &[]).only(),
    // `type:` takes a kind and a creature type too.
    row("type:undead cr:3", "LFK", UNDEAD),
    row("type:spell fireball", "LK", FIREBALL.split_at(2).0),
    row("type:monsters ooze", "LK", &["Gray Ooze", "Black Pudding"]),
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
