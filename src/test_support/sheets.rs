//! Synthetic sheets for Party tests and the visual suite.
use crate::hermetic;
use serde_json::{Value, json};
use splat_character::character::EntitySnapshot;

pub const REMOTE_CAMPAIGN: &str = "7700001";

/// One party member's sheet, for a test that needs a sheet and not a whole campaign.
pub fn sample_sheet() -> EntitySnapshot {
    HEROES[0].snapshot().expect("The first hero makes a sheet")
}

impl Hero {
    pub fn portrait_color(&self) -> [u8; 3] {
        let seed = self.name.bytes().fold(7_u32, |sum, b| {
            sum.wrapping_mul(31).wrapping_add(u32::from(b))
        });
        [
            70 + (seed % 150) as u8,
            70 + (seed / 150 % 150) as u8,
            70 + (seed / 22500 % 150) as u8,
        ]
    }
}

pub struct Hero {
    pub id: &'static str,
    name: &'static str,
    species: &'static str,
    class: &'static str,
    level: u64,
    hp: (i64, i64),
    temp: i64,
    armor: i64,
    initiative: i64,
    /// STR, DEX, CON, INT, WIS, CHA
    scores: [i64; 6],
    proficient: &'static [&'static str],
    /// `name: to-hit dice type`, and `Reach` or `Range` with its feet when the sheet gives one.
    attacks: &'static [&'static str],
    /// `level name: text`. Nine spells make the long-list filter show.
    spells: &'static [&'static str],
    /// `name: text`
    features: &'static [&'static str],
    /// `count name: text`
    items: &'static [&'static str],
    conditions: &'static [&'static str],
}

pub const HEROES: [Hero; 5] = [
    Hero {
        id: "9100001",
        name: "Brannoch Vale",
        species: "Dwarf",
        class: "Fighter",
        level: 6,
        hp: (58, 62),
        temp: 5,
        armor: 19,
        initiative: 1,
        scores: [18, 12, 16, 10, 13, 8],
        proficient: &["Athletics", "Intimidation", "Perception", "Survival"],
        attacks: &[
            "Longsword: 7 1d8 Slashing Reach 5",
            "Heavy Crossbow: 4 1d10 Piercing Range 100",
        ],
        spells: &[],
        features: &[
            "Second Wind: Regain Hit Points as a Bonus Action. Short Rest recovers one use.",
            "Action Surge: Take one additional action on your turn.",
            "Extra Attack: Attack twice when you take the Attack action.",
            "Tactical Mind: Spend a use of Second Wind to add 1d10 to a failed ability check.",
        ],
        items: &[
            "1 Plate Armor: Heavy armor. AC 18.",
            "1 Shield: +2 to Armor Class.",
            "1 Longsword: Versatile (1d10). Sap mastery.",
            "5 Rations: One day of food.",
        ],
        conditions: &[],
    },
    Hero {
        id: "9100002",
        name: "Iselle Marrowind",
        species: "Elf",
        class: "Wizard",
        level: 6,
        hp: (27, 38),
        temp: 0,
        armor: 13,
        initiative: 3,
        scores: [8, 16, 14, 18, 12, 10],
        proficient: &["Arcana", "History", "Investigation", "Insight"],
        attacks: &[
            "Dagger: 6 1d4 Piercing Reach 5",
            "Fire Bolt: 7 2d10 Fire Range 120",
        ],
        spells: &[
            "0 Fire Bolt: Hurl a mote of fire at a creature or object.",
            "0 Mage Hand: A spectral hand appears within range.",
            "0 Light: A small object gives light.",
            "1 Shield: Reaction. +5 to AC until the start of your next turn.",
            "1 Magic Missile: Three glowing darts strike creatures of your choice.",
            "2 Misty Step: Teleport up to 30 feet to an unoccupied space you can see.",
            "2 Web: Conjure a mass of sticky webbing in a 20-foot Cube.",
            "3 Fireball: A bright streak blossoms into an explosion in a 20-foot-radius Sphere.",
            "3 Counterspell: Attempt to interrupt a creature casting a spell.",
        ],
        features: &[
            "Arcane Recovery: Recover expended spell slots on a Short Rest.",
            "Ritual Adept: Cast any Wizard spell with the Ritual tag from your spellbook.",
            "Scholar: Gain Expertise in one skill.",
        ],
        items: &[
            "1 Spellbook: Holds your Wizard spells.",
            "1 Quarterstaff: Versatile (1d8). Topple mastery.",
        ],
        conditions: &[],
    },
    Hero {
        id: "9100003",
        name: "Kestrel Dunmoor",
        species: "Halfling",
        class: "Rogue",
        level: 5,
        hp: (11, 41),
        temp: 0,
        armor: 15,
        initiative: 4,
        scores: [10, 18, 14, 13, 12, 14],
        proficient: &["Acrobatics", "Deception", "Sleight of Hand", "Stealth"],
        attacks: &[
            "Shortsword: 7 1d6 Piercing Reach 5",
            "Shortbow: 7 1d6 Piercing Range 80",
        ],
        spells: &[],
        features: &[
            "Sneak Attack: Once per turn, deal an extra 3d6 damage to one creature you hit.",
            "Cunning Action: Dash, Disengage or Hide as a Bonus Action.",
            "Uncanny Dodge: Reaction. Halve the damage of an attack you can see.",
        ],
        items: &[
            "1 Studded Leather Armor: Light armor. AC 12 + Dexterity.",
            "1 Thieves' Tools: Pick locks and disarm traps.",
        ],
        conditions: &["Poisoned"],
    },
    Hero {
        id: "9100004",
        name: "Oren Thistlewick",
        species: "Human",
        class: "Cleric",
        level: 6,
        hp: (45, 45),
        temp: 0,
        armor: 18,
        initiative: 0,
        scores: [14, 10, 14, 11, 18, 13],
        proficient: &["Insight", "Medicine", "Religion", "Persuasion"],
        attacks: &["Mace: 5 1d6 Bludgeoning"],
        spells: &[
            "0 Guidance: Add 1d4 to one ability check.",
            "1 Cure Wounds: Touch a creature to restore Hit Points.",
            "1 Bless: Up to three creatures add 1d4 to attack rolls and saving throws.",
            "2 Spiritual Weapon: Create a floating spectral weapon within range.",
            "3 Spirit Guardians: Protective spirits flit around you in a 15-foot Emanation.",
        ],
        features: &[
            "Channel Divinity: Channel divine energy to fuel magical effects.",
            "Sear Undead: Add Wisdom-based Radiant damage when you Turn Undead.",
        ],
        items: &[
            "1 Chain Mail: Heavy armor. AC 16.",
            "1 Holy Symbol: A spellcasting focus.",
        ],
        conditions: &[],
    },
    Hero {
        id: "9100005",
        name: "Sable Harrowgate",
        species: "Tiefling",
        class: "Warlock",
        level: 5,
        hp: (32, 38),
        temp: 3,
        armor: 14,
        initiative: 2,
        scores: [8, 14, 14, 12, 10, 18],
        proficient: &["Deception", "Intimidation", "Arcana", "Nature"],
        attacks: &["Eldritch Blast: 7 1d10 Force Range 120"],
        spells: &[
            "0 Eldritch Blast: A beam of crackling energy streaks toward a creature.",
            "1 Hex: Curse a creature you can see within range.",
            "1 Armor of Agathys: Spectral frost grants Temporary Hit Points.",
            "2 Hold Person: A Humanoid makes a Wisdom save or has the Paralyzed condition.",
            "3 Hunger of Hadar: Open a gateway to the darkness between the stars.",
        ],
        features: &[
            "Eldritch Invocations: Fragments of forbidden knowledge grant lasting abilities.",
            "Pact of the Tome: Stitch together a Book of Shadows.",
        ],
        items: &["1 Leather Armor: Light armor. AC 11 + Dexterity."],
        conditions: &[],
    },
];

const ABILITIES: [&str; 6] = ["str", "dex", "con", "int", "wis", "cha"];
const SKILLS: [(&str, usize); 18] = [
    ("Athletics", 0),
    ("Acrobatics", 1),
    ("Sleight of Hand", 1),
    ("Stealth", 1),
    ("Arcana", 3),
    ("History", 3),
    ("Investigation", 3),
    ("Nature", 3),
    ("Religion", 3),
    ("Animal Handling", 4),
    ("Insight", 4),
    ("Medicine", 4),
    ("Perception", 4),
    ("Survival", 4),
    ("Deception", 5),
    ("Intimidation", 5),
    ("Performance", 5),
    ("Persuasion", 5),
];

fn described(text: &str) -> (&str, String) {
    let (name, text) = text.split_once(": ").unwrap();
    (name, format!("<p>{text}</p>"))
}

fn numbered(text: &str) -> (u64, &str, String) {
    let (number, text) = text.split_once(' ').unwrap();
    let (name, text) = described(text);
    (number.parse().unwrap(), name, text)
}

impl Hero {
    pub fn snapshot(&self) -> Result<EntitySnapshot, String> {
        let bonus = 2 + (self.level as i64 - 1) / 4;
        let modifier = |index: usize| (self.scores[index] - 10).div_euclid(2);
        let saves = |index: usize| if index == 0 || index == 2 { bonus } else { 0 };
        let abilities = ABILITIES.iter().enumerate().map(|(index, name)| {
            json!({
                "name": name,
                "score": self.scores[index],
                "modifier": modifier(index),
                "save": modifier(index) + saves(index),
            })
        });
        let abilities: Value = abilities.collect();
        let trained = |name: &str| self.proficient.contains(&name);
        let skills = SKILLS.iter().map(|(name, ability)| {
            json!({
                "name": name,
                "modifier": modifier(*ability) + if trained(name) { bonus } else { 0 },
                "isProficient": trained(name),
                "isExpert": false,
                "isHalfProficient": false,
                "isAdvantage": false,
                "isDisadvantage": false,
            })
        });
        let skills: Value = skills.collect();
        let perception = 10 + modifier(4) + if trained("Perception") { bonus } else { 0 };
        let fixed = modifier(0).max(modifier(1));
        let attacks = self.attacks.iter().map(|attack| {
            let (name, rest) = attack.split_once(": ").unwrap();
            let words: Vec<_> = rest.split(' ').collect();
            let feet = |at: usize| words[at].parse::<u64>().unwrap();
            json!({
                "name": name,
                "toHit": words[0].parse::<i64>().unwrap(),
                "damage": {"value": {"diceString": words[1], "fixedValue": fixed}, "type": words[2]},
                "range": match words.get(3) {
                    Some(&"Reach") => json!({"label": "Reach", "value": feet(4)}),
                    Some(_) => json!({"origin": "Ranged", "value": feet(4)}),
                    None => Value::Null,
                },
            })
        });
        let attacks: Value = attacks.collect();
        let best = self.scores.iter().max().map_or(0, |score| (score - 10) / 2);
        let casting = if self.spells.is_empty() {
            json!({})
        } else {
            json!({
                "saveDcs": [{"value": 8 + bonus + best, "sources": [self.class]}],
                "spellAttacks": [{"value": bonus + best, "sources": [self.class]}],
            })
        };
        let spells = self.spells.iter().map(|spell| {
            let (level, name, text) = numbered(spell);
            json!({"prepared": true, "definition": {"name": name, "level": level, "description": text}})
        });
        let spells: Value = spells.collect();
        let features = self.features.iter().zip(1..).map(|(feature, id)| {
            let (name, text) = described(feature);
            json!({"definition": {"id": id, "name": name, "requiredLevel": 1, "description": text}})
        });
        let features: Value = features.collect();
        let inventory = self.items.iter().zip(1..).map(|(item, id)| {
            let (quantity, name, text) = numbered(item);
            json!({
                "id": id,
                "quantity": quantity,
                "equipped": !["Rations", "Thieves' Tools"].contains(&name),
                "definition": {"id": id, "entityTypeId": 1, "name": name, "description": text},
            })
        });
        let inventory: Value = inventory.collect();
        let conditions = self.conditions.iter().map(|name| json!({"name": name}));
        let conditions: Value = conditions.collect();
        let id: u64 = self
            .id
            .parse()
            .map_err(|e: std::num::ParseIntError| e.to_string())?;
        let campaign: u64 = REMOTE_CAMPAIGN.parse().unwrap();
        // One hero has no portrait, as many D&D Beyond characters have none.
        let portrait = (self.name != "Oren Thistlewick")
            .then(|| format!("https://www.dndbeyond.com/avatars/visual/{}.png", self.id));
        let raw = json!({
            "id": id,
            "name": self.name,
            "decorations": {"avatarUrl": portrait},
            "campaign": {"id": campaign},
            "race": {"sizeId": 4, "creatureTypeId": 11, "racialTraits": [
                {"definition": {"name": format!("{} Resilience", self.species), "description": "<p>Your ancestry grants advantage against one kind of harm.</p>"}},
            ]},
            "classes": [{
                "id": 1,
                "level": self.level,
                "hitDiceUsed": 1,
                "definition": {"name": self.class},
                "classFeatures": features,
            }],
            "inventory": inventory,
            "currencies": {"cp": 12, "sp": 40, "ep": 0, "gp": 215, "pp": 1},
            "spells": {"class": spells},
            "actions": {"class": [{
                "id": 10,
                "name": format!("{} Reserve", self.class),
                "limitedUse": {"maxUses": 3, "numberUsed": 1},
            }]},
            "background": {"hasCustomBackground": false, "definition": {
                "id": 1, "definitionKey": "1669830167:1",
                "name": if self.spells.is_empty() { "Soldier" } else { "Sage" },
                "description": "<p>Years before the road, this life shaped how you see a fight and a friend.</p>",
                "grantedFeats": [], "featureIsFeat": false,
                "featureName": "Old Contacts",
                "featureDescription": "<p>Someone in most towns remembers you and will share news.</p>",
            }},
            "alignmentId": 2,
            "lifestyleId": 5,
            "faith": "The Lantern Keeper",
            "gender": "Any",
            "age": 30 + self.level,
            "height": "5'8\"",
            "weight": 160,
            "eyes": "Grey",
            "hair": "Brown",
            "username": "player_one",
            "traits": {
                "personalityTraits": format!("{} checks every exit before sitting down.", self.name),
                "ideals": "Loyalty. The party comes home together.",
                "bonds": "A debt owed to the ferry captain at Salt Road.",
                "flaws": "Trusts a coin toss more than a plan.",
            },
            "notes": {
                "otherNotes": "",
                "backstory": format!("{} left home after the floods.\n\nThe road has been kinder than the river.", self.name),
                "allies": "The ferry captain at Salt Road",
            },
        });
        let computed = json!({
            "characterId": id,
            "name": self.name,
            "campaign": {"id": campaign},
            "level": self.level,
            "armorClass": self.armor,
            "proficiencyBonus": bonus,
            "initiativeBonus": self.initiative,
            "passivePerception": perception,
            "passiveInsight": 10 + modifier(4),
            "passiveInvestigation": 10 + modifier(3),
            "abilities": abilities,
            "skills": skills,
            "hitPointInfo": {"maximum": self.hp.1, "current": self.hp.0, "temp": self.temp},
            "deathSaveInfo": {"successCount": 0, "failCount": 0},
            "speeds": [{"name": "Walking", "distance": 30}],
            "race": {"name": self.species},
            "classes": [{"name": self.class, "level": self.level}],
            "attacks": attacks,
            "castingInfo": casting,
            "senses": [{"name": "Darkvision", "distance": "60 ft."}],
            "proficiencyGroups": [
                {"group": "Armor", "values": "Light, Medium, Shields"},
                {"group": "Weapons", "values": "Simple, Martial"},
                {"group": "Languages", "values": "Common, Dwarvish, Sylvan"},
            ],
            "resistances": [{"name": "Fire"}],
            "conditions": conditions,
            "inspiration": self.temp > 0,
        });
        // Fetched three hours before the fixed test clock.
        let fetched = hermetic::closed::FIXED_NOW - 3 * 3600;
        EntitySnapshot::from_beyond(raw, computed, REMOTE_CAMPAIGN, self.id, fetched, fetched)
    }
}
