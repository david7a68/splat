//! Synthetic worlds for the GUI tests and the content integration tests. Every file lives in a
//! temporary folder, every name is invented, and the only other content is the built-in SRD.
//! The ids, dice and captures of the tests come from these files: compare the bytes of each seed
//! before and after a change here.
use crate::{
    Splat,
    campaigns::Campaigns,
    content_workspace::{CampaignDocument, EntryRef, PackageSelection, Selection},
    encounter_run::{Participant, write_ended_run_with, write_in_progress_run_marked},
    hermetic,
    persistence::{Campaign, Module, Store, UserData},
    test_support::sheets::{HEROES, Hero},
    timeline::{self, RunFact},
};
use serde_json::json;
use serde_yaml_ng::Mapping;
use splat::{
    character::{Cache, EntitySnapshot, campaign_package::Destinations, stable_id},
    content::{Entry, overrides::Overrides},
    memo::Memo,
};
use splat_campaign::file_batch::outside;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};
use uuid::Uuid;

pub use crate::test_support::sheets::REMOTE_CAMPAIGN;

pub const CAMPAIGN: &str = "The Emberfall Marches";
pub const QUIET_CAMPAIGN: &str = "Quiet Harbor";
const ACTIVE_FOLDER: &str = "emberfall";
pub const MODULE: &str = "Ashen Marches";
pub const RUN: &str = "Bridge Ambush";
pub const RUN_12: &str = "Border Skirmish";
pub const RUN_20: &str = "Siege of Emberfall";
pub const RUN_ARENA: &str = "Arena Final";
pub const RUN_VAULT: &str = "Sunken Vault";
pub const GROUP_RIVALS: &str = "Rival Team";
pub const GROUP_GOBLINS: &str = "Goblin Wave";
pub const GROUP_WATCH: &str = "Watch Detail";
/// The plain campaign's played fight, with loot and a title longer than its row.
pub const PLAIN_PLAYED: &str = "Wolves at the Ford Below the Burning Shrine Road";
pub const PLAIN_LAST: &str = "The Road to Emberfall";
/// A fight played before `PLAIN_PLAYED`, in the same session.
pub const PLAIN_OLDER: &str = "The Toll Bridge Brawl";
pub const PLAIN_TONIGHT: &str = "The Crossing";

const WOLF: &str = "Creatures/Cinder Wolf.md";
const CULTIST: &str = "Creatures/Ember Cultist.md";
const GOBLIN: &str = "{key: 'dnd2024:creatures/goblin_warrior'}";

#[derive(Clone, Copy, PartialEq)]
pub enum Seed {
    /// First launch: no settings file, campaigns or modules.
    Empty,
    /// One active campaign with content, a party and a run in progress, plus a
    /// linked campaign with no characters and an unlinked one.
    Campaign,
    /// `Campaign`, plus saved runs with rosters of 12 and 20.
    LargeRosters,
    /// `Campaign`, plus encounter groups, and an encounter and a run with overrides.
    Groups,
    /// `Campaign`, plus plain world notes with links, headings and a roll table.
    World,
    /// `World`, with creature, spell and item tables, and one malformed property.
    Formats,
    /// `Groups`, plus a timeline and a group whose table has an invalid cell.
    ListFormats,
    /// `Campaign`, plus ended runs: one on the timeline under a session, one with no event.
    History,
    /// `Groups`, plus groups that belong to an encounter, and one whose encounter is gone.
    OwnedGroups,
    /// `Campaign`, plus a run with the encounter's loot, a creature at 0 HP that carries loot,
    /// and the roll table its loot names.
    Loot,
    /// `Campaign`, plus what a DM has between two sessions: played fights, old plans, a journey.
    Plain,
}

#[derive(Clone)]
pub struct World {
    settings: PathBuf,
}

impl World {
    /// `scenario` keeps this world's campaigns apart from others in the shared character cache.
    pub fn build(root: &Path, cache: &Path, scenario: &str, seed: Seed) -> Self {
        fs::create_dir_all(root).unwrap();
        let world = Self::existing(root);
        if seed != Seed::Empty {
            seed_campaigns(root, cache, scenario, &world.settings, seed);
        }
        world
    }

    /// The world that a `build` of `root` made before, as it is now (a restart).
    pub fn existing(root: &Path) -> Self {
        Self {
            settings: root.join("settings").join("settings.json"),
        }
    }

    /// What a `build` writes outside its `root`: the sheets in the shared character cache.
    pub fn cache_sheets(cache: &Path, scenario: &str, seed: Seed) {
        if seed != Seed::Empty {
            PARTY.cache(campaign_id(scenario, ACTIVE_FOLDER), cache);
        }
    }

    pub fn app(&self) -> Splat {
        Splat {
            campaigns: Campaigns::at(self.settings.clone()),
            ui_store: crate::ui_state::Store::at(self.settings.with_file_name("ui-state.json")),
            ..Default::default()
        }
    }
}

fn campaign_id(scenario: &str, folder: &str) -> Uuid {
    stable_id(&format!("visual:{scenario}:{folder}"))
}

pub(crate) fn module_entry_id(name: &str) -> Uuid {
    stable_id(&format!("visual:module:{name}"))
}

fn encounter_id(name: &str) -> Uuid {
    let name = if name == RUN_ARENA { "arena" } else { name };
    stable_id(&format!("visual:encounter:{name}"))
}

fn write(root: &Path, relative: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    outside::write(path, bytes).unwrap();
}

/// The text must read as a note.
fn write_note(root: &Path, relative: &str, text: &str) {
    write(root, relative, text);
    Entry::parse_generated(relative, text).unwrap();
}

fn note_text(path: &str, id: Uuid, kind: &str, name: &str, fields: &str, body: &str) -> String {
    static MODELS: Memo<String> = Memo::new(64);
    let head = format!("splat_id: {id}\nsplat_kind: {kind}\nsplat_name: {name}\n{fields}");
    let inputs = [path.as_bytes(), head.as_bytes(), body.as_bytes()];
    let build = || splat::content::formats::fixture(path, &head, body).unwrap();
    MODELS.get_or(&inputs, build)
}

fn model(root: &Path, path: &str, id: Uuid, kind: &str, name: &str, fields: &str, body: &str) {
    write_note(root, path, &note_text(path, id, kind, name, fields, body));
}

fn yaml(text: &str) -> Mapping {
    serde_yaml_ng::from_str(text).unwrap()
}

/// `roster` is YAML: the encounter's slots.
fn write_encounter(root: &Path, name: &str, roster: &str, body: &str) {
    let fields = format!(
        "splat_encounter:\n  roster:{roster}\n  sides:\n    party: {{hostile_to: [enemies]}}\n    enemies: {{hostile_to: [party]}}\n  assumptions: []\n  completion: {{mode: manual}}\n  limits: {{rounds: 20, resolution_events: 10000}}\n"
    );
    let path = format!("Encounters/{name}.md");
    let body = format!("\n{body}\n");
    model(
        root,
        &path,
        encounter_id(name),
        "encounter",
        name,
        &fields,
        &body,
    );
}

/// `head` and `members` are YAML: the group's side and encounter, and its creatures.
fn write_group(root: &Path, id: &str, name: &str, head: &str, members: &[&str], body: &str) {
    let members = members.join("\n  - creature: ");
    let fields = format!("splat_encounter_group:\n  {head}\n  members:\n  - creature: {members}\n");
    let path = format!("Encounter Groups/{name}.md");
    let id = stable_id(&format!("visual:group:{id}"));
    model(root, &path, id, "encounter_group", name, &fields, body);
}

fn seed_campaigns(root: &Path, cache: &Path, scenario: &str, settings: &Path, seed: Seed) {
    let module = write_module(&root.join("modules/ashen-marches"));
    let campaign = |name: &str, folder: &str, remote: Option<&str>| {
        let campaign = Campaign {
            id: campaign_id(scenario, folder),
            name: name.into(),
            path: root.join("campaigns").join(folder),
            dndbeyond_campaign_id: remote.map(str::to_owned),
            dndbeyond_campaign_name: remote.map(|_| format!("{name} (D&D Beyond)")),
        };
        fs::create_dir_all(&campaign.path).unwrap();
        CampaignDocument::save_metadata(&campaign, None).unwrap();
        campaign
    };
    let active = campaign(CAMPAIGN, ACTIVE_FOLDER, Some(REMOTE_CAMPAIGN));
    let quiet = campaign(QUIET_CAMPAIGN, "quiet-harbor", Some("7700002"));
    let unlinked = campaign("Hollow Keep", "hollow-keep", None);

    let chosen = [
        "cinder_wolf",
        "ember_cultist",
        "ashfall",
        "veilglass_lantern",
    ];
    let mut document = CampaignDocument::load(&active).unwrap();
    document.selections.push(PackageSelection {
        name: None,
        package: EntryRef::id(module.id),
        selection: Selection::Selected {
            entries: chosen
                .map(|entry| EntryRef::id(module_entry_id(entry)))
                .to_vec(),
        },
    });
    document.save().unwrap();

    PARTY.join(&active, cache);
    write_campaign_notes(&active.path);
    let fights = Fights {
        campaign: &active,
        module: &module.path,
    };
    fights.start_against(RUN, &[(2, 17), (1, 9)]);
    match seed {
        Seed::Empty | Seed::Campaign => {}
        Seed::LargeRosters => {
            fights.start_against(RUN_12, &[(5, 15), (2, 7)]);
            fights.start_against(RUN_20, &[(12, 15), (3, 7)]);
        }
        Seed::Groups | Seed::OwnedGroups | Seed::ListFormats => write_groups(&fights),
        Seed::History => write_history(&fights),
        Seed::Loot => write_loot(&fights),
        Seed::World | Seed::Formats => write_world_notes(&active.path),
        Seed::Plain => write_plain(&fights),
    }
    match seed {
        Seed::OwnedGroups => write_owned_groups(&active.path),
        Seed::Formats => write_format_notes(&active.path),
        Seed::ListFormats => write_list_formats(&active),
        _ => {}
    }
    write_timeline(&quiet, &[]);

    let mut store = Store::at(settings.to_path_buf());
    store.load().unwrap();
    let data = UserData {
        active_campaign_id: Some(active.id),
        campaigns: vec![active, quiet, unlinked],
        modules: vec![module],
        ..UserData::default()
    };
    store.save(&data).unwrap();
}

fn write_module(root: &Path) -> Module {
    let module = Module {
        id: stable_id("visual:module"),
        name: MODULE.into(),
        path: root.to_path_buf(),
    };
    model(
        root,
        "Package.md",
        module.id,
        "package",
        MODULE,
        "splat_namespace: ashen_marches\n",
        &format!("\n# {MODULE}\n\nHomebrew creatures, spells and hazards for a burned frontier.\n"),
    );
    let entry = |folder: &str, slug: &str, name: &str, kind: &str, fields: &str, body: &str| {
        let keys = if kind == "creature" {
            "creatures"
        } else {
            kind
        };
        let kind = format!("{kind}\nsplat_key: ashen_marches:{keys}/{slug}");
        let fields = format!("{fields}\n");
        let path = format!("{folder}/{name}.md");
        let body = format!("\n# {name}\n\n{body}\n");
        model(
            root,
            &path,
            module_entry_id(slug),
            &kind,
            name,
            &fields,
            &body,
        );
    };
    // A full attribute table, so the wolf's checks and saves roll.
    let wolf = "\n  strength: {value: 13}\n  dexterity: {value: 15}\n  constitution: {value: 14}\n  intelligence: {value: 3}\n  wisdom: {value: 12}\n  charisma: {value: 6}";
    for (slug, name, [hp, ac, init], identity, requires, scores, prose) in [
        (
            "cinder_wolf",
            "Cinder Wolf",
            [22, 13, 2],
            "beast",
            "",
            wolf,
            "Bite. Melee Attack Roll: +4, reach 5 ft. Hit: 7 (2d4 + 2) Piercing damage plus 3 (1d6) Fire damage.",
        ),
        (
            "ember_cultist",
            "Ember Cultist",
            [33, 12, 1],
            "humanoid",
            "splat_requires:\n- key: ashen_marches:rule/ash_exposure\n",
            "",
            "Scorching Sickle. Melee Attack Roll: +3, reach 5 ft. Hit: 5 (1d6 + 2) Slashing damage, or 9 (2d6 + 2) Slashing damage if the cultist moved 10+ feet straight toward the target immediately before the hit.\n\nEmber Burst. Dexterity Saving Throw: DC 12, each creature in a 10-foot Emanation originating from the cultist. Failure: 7 (2d6) Fire damage. Success: Half damage.\n\nSpellcasting. The cultist casts Ashfall, using Wisdom as the spellcasting ability.\n\nCinder Dart. Ranged Attack Roll: +3, range 30/90 ft. Hit: 4 (1d4 + 2) Fire damage.",
        ),
        (
            "ash_wraith",
            "Ash Wraith",
            [45, 14, 3],
            "undead",
            "",
            "",
            "Choking Touch. Melee Attack Roll: +5, reach 5 ft. Hit: 10 (2d6 + 3) Necrotic damage.",
        ),
    ] {
        let fields = format!(
            "{requires}splat_creature: {{size: medium, type: {identity}, cr_text: '1 (XP 200; PB +2)', movement_text: '30 ft.', hit_points_text: '{hp} (4d8 + 4)'}}\nsplat_stats:\n  speed: {{value: 30, unit: ft}}\n  max_hp: {{value: {hp}}}\n  armor_class: {{value: {ac}}}\n  initiative: {{value: {init}}}{scores}"
        );
        let passive = 10 + init;
        let body = format!(
            "## Source text\n\nMedium {identity}, Unaligned\\\nAC {ac}  Initiative +{init} ({passive})\\\nHP {hp} (4d8 + 4)\\\nSpeed 30 ft.\\\nCR 1 (XP 200; PB +2)\\\n\n### Actions\n\n{prose}"
        );
        entry("Creatures", slug, name, "creature", &fields, &body);
    }
    // The spell needs concentration and rolls nothing: the run's Cast marks it.
    entry(
        "Spells",
        "ashfall",
        "Ashfall",
        "spell",
        "splat_spell: {duration: 'Concentration, up to 1 minute', concentration: true}",
        "Hot ash falls in a 20-foot-radius Sphere. Each creature there makes a Constitution saving throw or has the Blinded condition until the end of its next turn.",
    );
    entry(
        "Items",
        "veilglass_lantern",
        "Veilglass Lantern",
        "item",
        "splat_item: {}",
        "This lantern of smoked glass sheds Dim Light in a 15-foot radius. Creatures in that light can see through ash and smoke.",
    );
    entry(
        "Rules",
        "ash_exposure",
        "Ash Exposure",
        "rule",
        "splat_rule: {}",
        "At the end of each hour in the ash fields, a creature without a face covering makes a DC 12 Constitution saving throw or gains one level of Exhaustion.\n\n## Recovery\n\nA Long Rest in clean air removes one level of Exhaustion gained this way.",
    );

    write(
        root,
        "Art/cinder-wolf.png",
        picture(480, 640, [190, 96, 52]),
    );
    write(
        root,
        "Art/type-humanoid.png",
        picture(320, 320, [84, 118, 170]),
    );
    let index = json!({
        "splat_art": 1,
        "entries": {"ashen_marches:creatures/cinder_wolf": "Art/cinder-wolf.png"},
        "creature_types": {"humanoid": "Art/type-humanoid.png"},
    });
    write(
        root,
        splat::content::art::ART_FILE,
        format!("# Art Index\n\n```json\n{index}\n```\n"),
    );
    module
}

/// A plain picture, drawn here, so that the scenes use no published art.
fn picture(width: u32, height: u32, color: [u8; 3]) -> Arc<[u8]> {
    static PICTURES: Memo<Arc<[u8]>> = Memo::new(16);
    let inputs = [&width.to_le_bytes()[..], &height.to_le_bytes(), &color];
    PICTURES.get_or(&inputs, || {
        let (cx, cy) = (width as f32 / 2.0, height as f32 * 0.4);
        let radius = width.min(height) as f32 * 0.32;
        let image = image::RgbImage::from_fn(width, height, |x, y| {
            let inside = (x as f32 - cx).hypot(y as f32 - cy) < radius;
            let ground = 0.35 + 0.25 * (y as f32 / height as f32);
            let shade = if inside { 1.0 } else { ground };
            image::Rgb(color.map(|part| (part as f32 * shade) as u8))
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner().into()
    })
}

/// Plain notes, as a DM writes them in Obsidian, with no Splat fields.
fn write_world_notes(root: &Path) {
    write(
        root,
        "Setting.md",
        "# Setting\n\nA cold war around an inner sea.\n\n[[Verori|The home country]]\n",
    );
    write(
        root,
        "Powers/Verori.md",
        "# Verori\n\nNo ruler, only a law code.\n",
    );
    write(
        root,
        "Gate Mechanics.md",
        "# Gate Mechanics\n\n## Forced trips\n\nEvery forced trip rolls here.\n\n\
         <!-- splat:rolls key=forced_trip dice=1d20 -->\n\n\
         | d20 | Result |\n| --- | --- |\n| 1-5 | No connection. |\n\
         | 6-10 | Rough arrival. |\n| 11-20 | Clean arrival. |\n\n\
         ## Reliability\n\nA field gate fails on a low roll.\n",
    );
}

fn write_format_notes(root: &Path) {
    let wolf = note_text(
        "Creatures/Slate Wolf.md",
        stable_id("slate-wolf"),
        "creature",
        "Slate Wolf",
        "splat_creature: {size: medium, type: beast, alignment: Unaligned, hit_points_text: '22 (4d8 + 4)', cr_text: '1 (XP 200; PB +2)'}\nsplat_stats: {max_hp: {value: 22}, armor_class: {value: 13}, initiative: {value: 2}, speed: {value: 40, unit: ft}, strength: {value: 12}, dexterity: {value: 15}}\n",
        "\n# Slate Wolf\n\n## Actions\n\nBite. Melee Attack Roll: +4, reach 5 ft. Hit: 7 Piercing damage.\n",
    );
    write_note(root, "Creatures/Slate Wolf.md", &wolf);
    let id = |name: &str| stable_id(name).to_string();
    let flagged = wolf
        .replace(&id("slate-wolf"), &id("flagged-wolf"))
        .replace("Slate Wolf", "Flagged Wolf")
        .replace(
            "| Hit Points | 22 (4d8 + 4) |",
            "| Hit Points | about twenty |",
        );
    write_note(root, "Creatures/Flagged Wolf.md", &flagged);
    let spell = note_text(
        "Spells/Flagged Spark.md",
        stable_id("flagged-spark"),
        "spell",
        "Flagged Spark",
        "splat_spell: {level: 1, range_text: Self}\n",
        "\n# Flagged Spark\n\nKeep the spark effect.\n",
    );
    let spell = spell.replace("| Level | 1 |", "| Level | many |");
    write_note(root, "Spells/Flagged Spark.md", &spell);
    model(
        root,
        "Items/Bound Charm.md",
        stable_id("bound-charm"),
        "item",
        "Bound Charm",
        "splat_item: {category: wondrous_item, rarity: uncommon, equipment: {attunement: required}}\n",
        "\n# Bound Charm\n\nKeep the charm effect.\n",
    );
    model(
        root,
        "NPCs/Rook.md",
        stable_id("NPCs/Rook.md"),
        "world",
        "Rook",
        "splat_world: {type: npc, status: alive, aliases: [The Veteran]}\n",
        "\n# Rook\n\nA note for tonight.\n",
    );
    // Typed by hand, one with a bad value.
    for (path, name, data) in [
        (
            "Locations/Undercroft.md",
            "Undercroft",
            "splat_type: location\naliases: [The Cellar]",
        ),
        (
            "NPCs/Malformed.md",
            "Malformed",
            "splat_type: npc\nsplat_status: [alive]",
        ),
    ] {
        let id = stable_id(path);
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\n{data}\n---\n\n# {name}\n\nA note for tonight.\n"
        );
        write_note(root, path, &text);
    }
}

fn write_campaign_notes(root: &Path) {
    model(
        root,
        "Notes/Captain Varra.md",
        stable_id("visual:note:varra"),
        "creature",
        "Captain Varra",
        "splat_creature: {size: medium, type: humanoid}\nsplat_stats:\n  max_hp: {value: 52}\n  armor_class: {value: 16}\n  initiative: {value: 2}\n",
        "\n# Captain Varra\n\nThe last commander of the Emberfall watch. She trusts the party until they side with the cult.\n\n## Actions\n\nLongsword. Melee Attack Roll: +5, reach 5 ft. Hit: 7 (1d8 + 3) Slashing damage.\n",
    );
    model(
        root,
        "Notes/Emberfall Rumours.md",
        stable_id("visual:note:rumours"),
        "rule",
        "Emberfall Rumours",
        "splat_rule: {}\n",
        "\n# Emberfall Rumours\n\n- The bridge toll collectors have not been paid in a month.\n- Someone lights signal fires on the old shrine at night.\n- Wolves with burning eyes follow the ash line south.\n",
    );
    let enemies = |slots: &[(&str, &str)]| {
        let slots = slots
            .iter()
            .map(|(key, creature)| enemy_slot(key, creature));
        format!("\n{}{}", PARTY.slots, slots.collect::<String>())
    };
    write_encounter(
        root,
        RUN,
        enemies(&[
            ("actor_wolf_1", "cinder_wolf"),
            ("actor_wolf_2", "cinder_wolf"),
            ("actor_cultist", "ember_cultist"),
        ])
        .trim_end(),
        "Wolves hold the far bank while the cultist burns the ropes.",
    );
    write_encounter(
        root,
        "Shrine of Cinders",
        enemies(&[
            ("actor_cultist_1", "ember_cultist"),
            ("actor_cultist_2", "ember_cultist"),
        ])
        .trim_end(),
        "The cultists retreat once the signal fire goes out.",
    );
}

fn slot(key: &str, creature: Uuid, side: &str, role: &str) -> String {
    format!(
        "  - key: {key}\n    creature: {{id: {creature}}}\n    side: {side}\n    controller: {{kind: manual, role: {role}}}\n"
    )
}

fn enemy_slot(key: &str, creature: &str) -> String {
    slot(key, module_entry_id(creature), "enemies", "gm")
}

/// Groups that belong to one encounter, and one whose encounter this campaign no longer has.
fn write_owned_groups(root: &Path) {
    let wolf = format!("{{id: {}}}", module_entry_id("cinder_wolf"));
    for (name, encounter, creature) in [
        ("Shrine Reserve", "Shrine of Cinders", GOBLIN),
        ("Arena Beasts", RUN_ARENA, &wolf),
        ("Cellar Rats", "gone", &wolf),
    ] {
        let head = format!(
            "side: enemies\n  encounter: {{id: {}}}",
            encounter_id(encounter)
        );
        let members = format!("{creature}\n    count: 2");
        write_group(root, name, name, &head, &[&members], "");
    }
}

/// The same changes go to a group's member, an encounter's slot and a run in progress.
fn write_groups(fights: &Fights) {
    const RIVAL_CHANGES: &str = "{name: Rival Captain, max_hp: {add: 10}, armor_class: {set: 15}, attack_bonus: {add: 1}, damage_bonus: {add: 1}, speed: {set: 40}, conditions: [Blessed], note: Gained a seal in the last round}";
    let root = &fights.campaign.path;
    let id = |id: Uuid| format!("{{id: {id}}}");
    let wolf = id(module_entry_id("cinder_wolf"));
    let captain = id(module_entry_id("ember_cultist"));
    write_group(
        root,
        "rivals",
        GROUP_RIVALS,
        "side: rivals",
        &[
            &format!("{captain}\n    count: 1\n    overrides: {RIVAL_CHANGES}"),
            &format!("{wolf}\n    count: 2"),
        ],
        "\nThey come through the east gate at the horn.\n",
    );
    let goblins = format!("{GOBLIN}\n    count: 3");
    write_group(
        root,
        "goblins",
        GROUP_GOBLINS,
        "side: enemies",
        &[&goblins],
        "",
    );
    // This group cannot be added: a creature gone, and a change this one cannot take.
    write_group(
        root,
        "lost",
        "Lost Patrol",
        "side: enemies",
        &[
            &id(stable_id("visual:group:lost:creature")),
            &format!("{wolf}\n    overrides: {{max_hp: {{add: -50}}}}"),
            GOBLIN,
        ],
        "",
    );
    // This creature's text gives no XP, which must not count as none.
    let varra = id(stable_id("visual:note:varra"));
    write_group(root, "watch", GROUP_WATCH, "side: party", &[&varra], "");
    let roster = format!(
        "\n{}{}    overrides: {RIVAL_CHANGES}",
        PARTY.slots,
        enemy_slot("actor_rival", "ember_cultist")
    );
    write_encounter(root, RUN_ARENA, &roster, "The last fight of the season.");
    let rival = foe(
        "actor_rival",
        &fights.creature(CULTIST),
        "{}",
        RIVAL_CHANGES,
    );
    fights.start(RUN_ARENA, vec![(rival, 15)], BY_HAND, &[]);
}

/// A run in progress whose encounter has loot, with a guard at 0 HP that carries some, and the
/// campaign table both roll on.
fn write_loot(fights: &Fights) {
    write(
        &fights.campaign.path,
        "Treasure.md",
        "# Treasure\n\n<!-- splat:rolls key=gems dice=1d4 -->\n\n| d4 | Gem |\n| --- | --- |\n| 1 | A cracked garnet (10 gp) |\n| 2 | A river pearl (50 gp) |\n| 3 | A smoky quartz (50 gp) |\n| 4 | A star ruby (100 gp) |\n",
    );
    let guard = foe(
        "actor_guard",
        &fights.creature(CULTIST),
        "{hp: 0}",
        "{name: Vault Guard, loot: Vault key; Roll gems}",
    );
    let hound = foe("actor_hound", &fights.creature(WOLF), "{}", "{}");
    fights.start(
        RUN_VAULT,
        vec![(guard, 15), (hound, 9)],
        "Water to the knees.\n\n## Loot\n\n- 120 gp in a locked coffer\n- [[Veilglass Lantern]]\n- Roll 2× gems\n",
        &[],
    );
}

const BY_HAND: &str = "Phases and completion are resolved manually.";

/// `state` and `changes` are YAML.
fn foe(key: &str, creature: &Entry, state: &str, changes: &str) -> Participant {
    let changes = Overrides::parse(&yaml(changes)).unwrap();
    let side = "enemies".into();
    Participant::with_overrides(
        key.into(),
        side,
        creature.clone(),
        &yaml(state),
        &changes,
        true,
    )
    .unwrap()
}

/// Writes the active campaign's runs.
struct Fights<'a> {
    campaign: &'a Campaign,
    module: &'a Path,
}

impl Fights<'_> {
    fn creature(&self, file: &str) -> Entry {
        let text = fs::read_to_string(self.module.join(file)).unwrap();
        Entry::parse_generated(file, &text).unwrap()
    }

    fn runs(&self) -> PathBuf {
        self.campaign.path.join("Encounter Runs")
    }

    /// The whole party against `foes`, each with its initiative. `marks` are conditions in the
    /// DM's words, by place in the roster.
    fn start(
        &self,
        name: &str,
        foes: Vec<(Participant, i64)>,
        words: &str,
        marks: &[(usize, &str)],
    ) {
        let mut all = PARTY.participants.clone();
        all.extend(foes);
        let details = format!("# {name}\n\n{words}");
        write_in_progress_run_marked(
            self.campaign.id,
            &self.runs(),
            name,
            encounter_id(name),
            all,
            &details,
            marks,
        )
        .unwrap();
    }

    /// `(count, initiative)` of the wolves, then of the cultists.
    fn start_against(&self, name: &str, enemies: &[(usize, i64)]) {
        let mut foes = Vec::new();
        for (kind, (&(count, total), file)) in enemies.iter().zip([WOLF, CULTIST]).enumerate() {
            let mut entry = self.creature(file);
            let path = self.module.join(file).to_string_lossy().to_string();
            for (field, value) in [
                ("splat_run_source_path", path.as_str()),
                ("splat_run_source_owner", MODULE),
            ] {
                entry.fields.insert(field.into(), value.into());
            }
            foes.extend((0..count).map(|index| {
                let key = format!("actor_enemy_{kind}_{index}");
                (foe(&key, &entry, "{}", "{}"), total)
            }));
        }
        self.start(name, foes, BY_HAND, &[]);
    }

    fn end(&self, name: &str, outcome: &str, all: Vec<Participant>, details: &str) -> RunFact {
        write_ended_run_with(
            self.campaign.id,
            &self.runs(),
            name,
            encounter_id(name),
            outcome,
            all,
            details,
        )
        .unwrap()
    }

    /// The campaign's timeline after `record`, over a session folder that exists.
    fn timeline(&self, sessions: &Path, record: impl FnOnce(&mut timeline::Book)) {
        let mut book = timeline::Book::default();
        book.open(Some(sessions));
        record(&mut book);
        book.save();
    }
}

/// An encounter a run has ended, its event on the timeline under a session, and an ended run
/// with no event, whose encounter is gone.
fn write_history(fights: &Fights) {
    const PAST: &str = "Goblin Crossing";
    const OLD: &str = "Old Mill Raid";
    write_encounter(&fights.campaign.path, PAST, " []", "They held the ford.");
    let wolf = fights.creature(WOLF);
    let end = |name: &str, outcome: &str, key: &str| {
        let wolf = foe(key, &wolf, "{}", "{}");
        fights.end(name, outcome, vec![wolf], &format!("# {name}"))
    };
    let past = end(PAST, "Party won", "actor_past");
    end(OLD, "Party fled", "actor_old");
    let session = stable_id("visual:session:past");
    let sessions = crate::sessions::folder(fights.campaign).unwrap();
    write(
        &sessions,
        "Session 7.md",
        format!(
            "---\nsession_id: {session}\nsession_number: 7\nsession_title: The Road North\nsession_date: 2026-01-01\n---\n\nNotes.\n"
        ),
    );
    fights.timeline(&sessions, |book| {
        book.record_run(&past, Some(session), false);
    });
}

/// What a DM has between two sessions: old task lines under `## Plan for tonight`, words typed as
/// conditions, a marked roll table, a played fight with loot, NPCs with and without a stat block,
/// a session with a recap and one without, a Travel event, a long participant name, and 12
/// participants in one fight.
fn write_plain(fights: &Fights) {
    // Long stat blocks, so these readers scroll in Lookup.
    const ACTIONS: &str = "Longsword. Melee Attack Roll: +5, reach 5 ft. Hit: 7 (1d8 + 3) Slashing damage.\n\n\
        Crossbow. Ranged Attack Roll: +4, range 80/320 ft. Hit: 6 (1d8 + 2) Piercing damage.\n\n\
        Parry. Reaction: +2 AC against one melee attack that would hit.\n\n";
    let root = &fights.campaign.path;
    let id = |kind: &str, name: &str| stable_id(&format!("visual:plain:{kind}:{name}"));
    for name in [
        "Hobb the Miller",
        "Captain Varra",
        "Oren Thistlewick",
        "Captain Varra Black",
    ] {
        model(
            root,
            &format!("NPCs/{name}.md"),
            id("npc", name),
            "world",
            name,
            "splat_world: {type: npc, status: alive}\n",
            &format!("\n# {name}\n\nKeeps watch on the road to the ford.\n"),
        );
    }
    for name in ["Oren Thistlewick", "Captain Varra Black"] {
        let actions = ACTIONS.repeat(4);
        model(
            root,
            &format!("Notes/{name}.md"),
            id("creature", name),
            "creature",
            name,
            "splat_creature: {size: medium, type: humanoid}\nsplat_stats:\n  max_hp: {value: 33}\n  armor_class: {value: 14}\n  initiative: {value: 1}\n",
            &format!("\n# {name}\n\nA sword for hire on the ford road.\n\n## Actions\n\n{actions}"),
        );
    }
    write(
        root,
        "World/Road Encounters.md",
        "# Road Encounters\n\n<!-- splat:rolls key=road dice=1d6 -->\n\n| d6 | Encounter |\n| --- | --- |\n\
         | 1-2 | [[Bridge Ambush]] |\n| 3-5 | Nothing on the road. |\n| 6 | A cart stuck in the mud. |\n",
    );

    let loot = "Wolves wait at the ford.\n\n## Loot\n\n- 30 gp\n- A wolf-tooth charm";
    write_encounter(root, PLAIN_PLAYED, " []", loot);
    let wolf = fights.creature(WOLF);
    let end = |name: &str, wolves: &[&str], details: &str| {
        let heroes = PARTY.participants.iter().map(|(hero, _)| hero.clone());
        let wolves = wolves.iter().map(|key| foe(key, &wolf, "{hp: 0}", "{}"));
        fights.end(name, "Party won", heroes.chain(wolves).collect(), details)
    };
    let older = end(
        PLAIN_OLDER,
        &["actor_toll_wolf"],
        &format!("# {PLAIN_OLDER}"),
    );
    let played = end(
        PLAIN_PLAYED,
        &["actor_ford_wolf_0", "actor_ford_wolf_1"],
        &format!("# {PLAIN_PLAYED}\n\n{loot}\n"),
    );

    let long_name = "{name: \"Ashfang, Eldest Wolf of the Southern Ridge\"}";
    let cultist = fights.creature(CULTIST);
    let wolves = (0..5).map(|index| {
        let changes = if index == 0 { long_name } else { "{}" };
        let key = format!("actor_rope_wolf_{index}");
        (foe(&key, &wolf, "{}", changes), 15)
    });
    let cultists = (0..2).map(|index| {
        let key = format!("actor_rope_cultist_{index}");
        (foe(&key, &cultist, "{}", "{}"), 7)
    });
    fights.start(
        "Ambush at the Ropes",
        wolves.chain(cultists).collect(),
        "The ferry ropes are cut at dusk.",
        &[(0, "Bless 10 rounds"), (5, "Hexed until the hag dies")],
    );

    let sessions = crate::sessions::folder(fights.campaign).unwrap();
    let last = stable_id("visual:plain:session:7");
    let tonight = stable_id("visual:plain:session:8");
    let today = hermetic::today();
    write(
        &sessions,
        "Session 7.md",
        format!(
            "---\nsession_id: {last}\nsession_number: 7\nsession_title: {PLAIN_LAST}\nsession_date: 2025-12-25\n---\n\n\
             # Session 7: {PLAIN_LAST}\n\n## Recap of last time\n\nThe party left Emberfall at dawn with the miller's warning.\n\n\
             ## Plan for tonight\n\n- [x] Meet [[Hobb the Miller]] at the mill\n- [ ] Ask about the toll\n\n\
             ## What happened\n\nWolves at the ford. Hobb said the toll collectors were not paid.\n\n\
             ## Open threads\n\n- Who cuts the ferry ropes?\n"
        ),
    );
    write(
        &sessions,
        "Session 8.md",
        format!(
            "---\nsession_id: {tonight}\nsession_number: 8\nsession_title: {PLAIN_TONIGHT}\nsession_date: {today}\n---\n\n\
             # Session 8: {PLAIN_TONIGHT}\n\n## Recap of last time\n\n## Plan for tonight\n\n\
             - [ ] Talk to [[Hobb the Miller]] about the ropes\n- [x] Read [[Emberfall Rumours]]\n- [[Shrine of Cinders]]\n\n\
             ## What happened\n\n## Open threads\n\n"
        ),
    );
    fights.timeline(&sessions, |book| {
        book.record_run(&older, Some(last), false);
        book.record_run(&played, Some(last), false);
        let road = book.add(timeline::Kind::Travel, Some(tonight));
        book.edit_event(&road, |event| {
            event.title = "Road to the ford".into();
            event.duration = "half a day".into();
        });
    });
}

fn write_timeline(campaign: &Campaign, events: &[timeline::Event]) {
    let folder = crate::sessions::open_folder(campaign).unwrap();
    let text = timeline::formats::render(events, &Default::default());
    write(&folder, timeline::FILE, text);
}

fn write_list_formats(campaign: &Campaign) {
    let events: Vec<timeline::Event> = serde_yaml_ng::from_str(
        "- id: t-f3-day\n  kind: day\n  title: The crossing\n- id: t-f3-road\n  kind: travel\n  title: Old bridge\n  duration: 10 minutes\n  notes: The party argued about the toll.\n",
    )
    .unwrap();
    write_timeline(campaign, &events);
    let id = stable_id("visual:f3:guards");
    write_note(
        &campaign.path,
        "Encounter Groups/Bridge guards.md",
        &format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: encounter_group\nsplat_name: Bridge guards\nsplat_side: enemies\n---\n\nThe guards demand a toll.\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 1 | [Goblin](splat:dnd2024:creatures/goblin_warrior) | Scout | HP lots | Keep this row |\n| 2 | [Goblin](splat:dnd2024:creatures/goblin_warrior) | | | |\n"
        ),
    );
}

/// The heroes, made once: no campaign id, folder or roll goes into them.
struct Party {
    sheets: Vec<(Hero, EntitySnapshot)>,
    slots: String,
    participants: Vec<(Participant, i64)>,
}

static PARTY: LazyLock<Party> = LazyLock::new(|| {
    let mut party = Party {
        sheets: Vec::new(),
        slots: String::new(),
        participants: Vec::new(),
    };
    for (index, hero) in HEROES.into_iter().enumerate() {
        let sheet = hero.snapshot().unwrap();
        let key = format!("actor_hero_{}", sheet.source.character_id);
        party.slots += &slot(&key, sheet.definition.splat_id, "party", "player");
        let entry = sheet.entry().unwrap();
        let hero_of = Participant::new(key, "party".into(), entry, &Mapping::new(), true).unwrap();
        party.participants.push((hero_of, 18 - index as i64 * 2));
        party.sheets.push((hero, sheet));
    }
    party
});

impl Party {
    /// The sheets a player sees without a connection.
    fn cache(&self, campaign: Uuid, cache: &Path) {
        let cache = Cache::at(cache.to_path_buf());
        for (hero, sheet) in &self.sheets {
            cache.save(campaign, sheet).unwrap();
            if let Some(url) = sheet.portrait_url() {
                save_portrait(&cache, campaign, hero, url);
            }
        }
        let ids = HEROES.map(|hero| hero.id.to_string());
        cache.save_roster(campaign, REMOTE_CAMPAIGN, &ids).unwrap();
    }

    /// The cached sheets and their campaign copies.
    fn join(&self, active: &Campaign, cache: &Path) {
        self.cache(active.id, cache);
        // This computer has saved these sheets for a while, so its turn has settled. The test
        // clock does not move, so a new claim would never settle.
        let (device, name) = hermetic::device();
        let now = hermetic::now();
        let holder = crate::sheet_writer::Holder {
            device,
            name,
            since: now - 120,
            until: now + 300,
        };
        crate::sheet_writer::hold(&active.path, &holder);
        let destinations = Destinations::new(active.id, Vec::new());
        for (_, sheet) in &self.sheets {
            sheet
                .save_campaign_copy_to(&active.path, &destinations)
                .unwrap();
        }
    }
}

/// The cache resizes each picture. Doing that once, not in every scenario, saves about a tenth of
/// the suite's fixture time.
fn save_portrait(cache: &Cache, campaign: Uuid, hero: &Hero, url: &str) {
    static STORED: Memo<Arc<[u8]>> = Memo::new(HEROES.len());
    let path = cache
        .portrait_path(campaign, REMOTE_CAMPAIGN, hero.id, url)
        .unwrap();
    let bytes = STORED.get_or(&[hero.id.as_bytes()], || {
        let picture = picture(320, 320, hero.portrait_color());
        cache
            .save_portrait(campaign, REMOTE_CAMPAIGN, hero.id, url, &picture)
            .unwrap();
        fs::read(&path).unwrap().into()
    });
    write(
        path.parent().unwrap(),
        path.file_name().unwrap().to_str().unwrap(),
        bytes,
    );
}
