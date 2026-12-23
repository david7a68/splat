//! What a DM types in a search and expects to see first. Each page that searches entries checks
//! its own rows of this one table, so the pages agree.
use super::write_note_fixture;
use std::path::Path;

/// A page that searches: `L`ibrary, Loo`K`up, the creature `F`inder.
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
const GRAPPLE: &[&str] = &["Grappled", "Grappler", "Grappling"];
const UNDEAD: &[&str] = &["Mummy", "Swarm of Crawling Claws", "Wight"];
const STEP: &[&str] = &["Creating a Background"];

pub const SEARCHES: &[Search] = &[
    // The words of a DM.
    row("fireball", "LK", FIREBALL),
    row("firebll", "LK", FIREBALL),
    row("grappel", "LK", GRAPPLE),
    row("how does grapple work", "LK", GRAPPLE),
    row("cr 3 undead", "LKF", UNDEAD),
    row("undead cr:3", "LF", UNDEAD),
    row(
        "lvl 3 spell fire",
        "LK",
        &["Fireball", "Glyph of Warding", "Protection from Energy"],
    ),
    row("ooze that splits", "LK", &["Black Pudding", "Ochre Jelly"]).only(),
    row("abbess", "L", &["Sister Maelis Thorne"]).only(),
    row("what did the abbess say", "L", &["Sister Maelis Thorne"]).only(),
    row(
        "abbess",
        "K",
        &["Sister Maelis Thorne", "Session 6", "Session 5"],
    ),
    row(
        "what did the abbess say",
        "K",
        &["Sister Maelis Thorne", "Session 6", "Session 5"],
    ),
    row(
        "dc 15",
        "LK",
        &[
            "The Long Causeway",
            "Alchemist’s Supplies",
            "Amulet of the Planes",
        ],
    ),
    // A name that reads as something else.
    row("spell scroll", "LK", &["Spell Scroll"]),
    row("level 3: fiend", "LK", &["Level 3: Fiend Spells"]),
    row("the who", "LK", &["The Who"]),
    // A pair is a fact, or the words together. It is not two words apart.
    row("cr 3", "LK", &["CR 3"]).never(STEP),
    row("cr 1/4", "LK", &[]).never(STEP),
    row("cr 3-5 undead", "LF", &["Banshee"]),
    row("ac 15 undead", "LF", &["Skeleton"]),
    row("level 0 fire", "L", &["Fire Bolt"]),
    row("ledger cr 3", "LK", &["Keeper’s ledger"]).only(),
    // Words that the DM has not finished.
    row("cr", "L", &[]),
    row("dragon a", "LKF", &["Adult Black Dragon"]),
    row("\"delayed blast", "LK", &["Delayed Blast Fireball"]).only(),
    // A kind is a word.
    row("monster ooze", "LK", &["Black Pudding"]),
    row("npc abbess", "LK", &["Sister Maelis Thorne"]).only(),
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
