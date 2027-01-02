//! The write path, the conflicts and the Undo of encounters and groups, on real files.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;
use crate::encounter_run::{Command, RunFolderFault, Standing};
use crate::encounter_settings::{CombatFolder, Grouping};
use design::acts;
use splat::content::challenge::Rating;
use splat_content::recovery::Drafts;
use splat_content_ui::test_support::{temp_campaign, with_document, write_note_fixture};

const ARENA: &str = "Encounters/Arena.md";
const RIVALS: &str = "Encounter Groups/Rivals.md";
const TAGGED: &str = "tags: [DM]\nsplat_schema:";

/// A campaign with two creatures, and the page that has read it.
struct Desk {
    dir: tempfile::TempDir,
    active: Campaign,
    page: Encounters,
    scout: Uuid,
    guard: Uuid,
}

fn creature(root: &Path, name: &str) -> Uuid {
    let id = Uuid::new_v4();
    let fields = format!(
        "splat_id: {id}\nsplat_kind: creature\nsplat_name: {name}\nsplat_creature: {{cr_text: '1/4 (XP 50; PB +2)'}}\nsplat_stats:\n  max_hp: {{value: 10}}\n  armor_class: {{value: 15}}\n  initiative: {{value: 2}}\n"
    );
    let text = content::formats::fixture("Fixture.md", &fields, "").unwrap();
    write_note_fixture(root, &format!("{name}.md"), None, &text).unwrap();
    id
}

fn arena(root: &Path) -> Campaign {
    with_document(Campaign::local(Uuid::new_v4(), "Table", root))
}

#[test]
fn world_words_and_facts_keep_the_encounter_catalogue() {
    let (dir, campaign) = temp_campaign(arena);
    let id = Uuid::new_v4();
    let mut text = format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\nsplat_status: alive\ntags: [coast]\n---\n\nKeeps watch.\n"
    );
    let mut page = Encounters {
        active: Some(campaign.clone()),
        ..Default::default()
    };
    let mut before = None;
    let mut save = |what: &str, text: String, keep| {
        let basis = Basis::begin(&campaign, &[]);
        let entry =
            write_note_fixture(dir.path(), "NPCs/Rook.md", before.as_deref(), &text).unwrap();
        assert!(entry.flags.is_empty(), "{what}: {:?}", entry.flags);
        assert_eq!(basis.holds(&campaign, &[]), keep, "{what}");
        let held = page.snapshot.as_ref().map(|s| s.creatures.clone());
        let reads = content::work::reads_in(dir.path(), || {
            page.read_now().unwrap();
        });
        let same = matches!(what, "words" | "words with a stat block");
        let current = page.snapshot.as_ref().unwrap();
        assert_eq!(reads.catalogues, usize::from(!same), "{what}");
        assert_eq!(
            held.is_some_and(|old| Arc::ptr_eq(&old, &current.creatures)),
            same,
            "{what}"
        );
        assert!(reads.notes > 0, "{what} needs the disk check");
        before = Some(text);
    };
    save("new NPC", text.clone(), false);
    for (what, from, to, keep) in [
        ("words", "Keeps watch.", "Left town.", true),
        ("status", "alive", "missing", true),
        ("tags", "coast", "port", true),
        (
            "add a stat block",
            "tags:",
            "splat_stat_block: '[[Scout]]'\ntags:",
            false,
        ),
        ("words with a stat block", "Left town.", "Returned.", true),
        ("stat block", "Scout", "Guard", false),
        ("aliases", "tags:", "aliases: [Crow]\ntags:", false),
        ("name", "Rook", "Raven", false),
        ("type", "npc", "location", false),
        ("other note with a stat block", "port", "shore", true),
        (
            "remove the block",
            "splat_stat_block: '[[Guard]]'\n",
            "",
            false,
        ),
        ("type with no stat block", "location", "npc", true),
        ("date", "tags:", "splat_when: 3 days ago\ntags:", true),
        ("NPC name without a stat block", "Raven", "Jackdaw", false),
    ] {
        let next = text.replace(from, to);
        assert_ne!(next, text, "{what}");
        text = next;
        save(what, text.clone(), keep);
    }
}

#[test]
fn plain_words_keep_the_roster_for_save_and_fight() {
    use splat::content::uses::UseTarget;
    let mut desk = Desk::arena();
    let root = desk.dir.path().to_owned();
    let guide = "Guide.md";
    let note = |name: &str| format!("---\naliases: [Pilot]\n---\n\nVisit [[{name}]].\n");
    desk.write(guide, &note("Inn"));
    desk.read();
    desk.page.leave();
    let roster = |desk: &Desk| desk.page.snapshot.as_ref().unwrap().creatures.clone();
    let held = roster(&desk);
    desk.write(guide, &note("Quay"));
    desk.open(ARENA);
    desk.draft().notes.loaded("Wait for the bell.");
    let checked = content::work::reads_in(&root, || desk.saves());
    assert!(checked.notes > 0);
    assert_eq!(checked.catalogues, 0);
    assert!(Arc::ptr_eq(&held, &roster(&desk)));
    assert!(desk.text(ARENA).contains("Wait for the bell."));
    assert_eq!(desk.text(guide), note("Quay"));

    // The changed encounter still requires a new roster before the next edit.
    desk.page.read_now().unwrap();
    assert!(!Arc::ptr_eq(&held, &roster(&desk)));
    let held = roster(&desk);
    let before = desk.page.snapshot.as_ref().unwrap().catalogue.clone();
    desk.write(guide, &note("Castle"));
    let checked = content::work::reads_in(&root, || desk.page.start(false, &desk.active));
    assert!(desk.page.has_run());
    assert!(checked.notes > 0);
    assert_eq!(checked.catalogues, 0);
    assert!(Arc::ptr_eq(&held, &roster(&desk)));
    assert_eq!(desk.text(guide), note("Castle"));

    // A fresh reader must see the new links, even with the roster still open.
    let current = Catalogue::load(&[], Some(&desk.active)).unwrap();
    let links = |catalogue: &Catalogue, name: &str| {
        let folder = catalogue.campaign_files.as_ref().unwrap();
        folder
            .users(&UseTarget::Name(name.into()))
            .any(|path| path == guide)
    };
    assert!(links(&before, "quay"));
    assert!(!links(&current, "quay"));
    assert!(links(&current, "castle"));
}

#[test]
fn an_npcs_words_leave_only_the_roster_unchanged() {
    use crate::encounter_run::ad_hoc::AdHoc;
    use crate::library::note_text;
    let mut desk = Desk::arena();
    let shelf = tempfile::tempdir().unwrap();
    let book = note_text("Fen Book", "package", Some("fen_book"));
    fs::write(shelf.path().join("Package.md"), &book).unwrap();
    let module = Module {
        id: note_id(&book).unwrap(),
        name: "Fen Book".into(),
        path: shelf.path().into(),
    };
    let rook = "Rook.md";
    let id = Uuid::new_v4();
    let npc = format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\nsplat_stat_block: '[[Scout]]'\n---\n\nKeeps watch.\n"
    );
    desk.write(rook, &npc);
    desk.page.refresh_now(&desk.active, &[module]);
    let roster = |desk: &Desk| desk.page.snapshot.as_ref().unwrap().creatures.clone();
    let arrival = |desk: &Desk| {
        let list = desk.page.snapshot.as_ref().unwrap().run_creatures();
        let draft = AdHoc {
            picked: list.get(id).cloned(),
            hp: "12x".into(),
            ..Default::default()
        };
        serde_json::to_vec(&draft).unwrap()
    };
    let scout = desk.scout;
    let check = |saved: &[u8], words: &str| {
        let draft: AdHoc = serde_json::from_slice(saved).unwrap();
        let picked = draft.picked.unwrap();
        assert_eq!(draft.hp, "12x");
        assert!(picked.entry.body.contains(words));
        assert_eq!(picked.definition().id, scout);
    };
    let held = roster(&desk);
    let previous = arrival(&desk);
    let changed = npc.replace("Keeps watch.", "Left town.");
    desk.write(rook, &changed);
    desk.draft().notes.loaded("Open the gates.");
    let checked = content::work::reads_in(shelf.path(), || desk.saves());
    assert_eq!(checked.notes, 1, "reread the package");
    assert!(Arc::ptr_eq(&held, &roster(&desk)));
    assert!(desk.text(ARENA).contains("Open the gates."));
    assert_eq!(desk.text(rook), changed);
    let shown = desk.page.snapshot.as_ref().unwrap();
    assert_eq!(shown.own_file(id).unwrap().1, changed);
    check(&previous, "Keeps watch.");
    check(&arrival(&desk), "Left town.");

    // A fresh reader still gets the new words, including while Encounters holds the list.
    desk.page.read_now().unwrap();
    let held = roster(&desk);
    desk.write(rook, &npc);
    let current = Catalogue::load(&desk.page.modules, Some(&desk.active)).unwrap();
    assert_eq!(current.text_of(id).as_deref(), Some(npc.as_str()));
    desk.page.start(false, &desk.active);
    assert!(desk.page.has_run() && Arc::ptr_eq(&held, &roster(&desk)));
    let read = Catalogue::load(&desk.page.modules, Some(&desk.active)).unwrap();
    assert!(Arc::ptr_eq(&current, &read));
    desk.page.run_reads(Default::default());
    let run = desk.page.run_mut().unwrap();
    run.pick_creature(id);
    run.ad_hoc.hp = "12x".into();
    check(&serde_json::to_vec(&run.ad_hoc).unwrap(), "Keeps watch.");

    // Back to the original file. A previous choice keeps its own draft.
    desk.write(rook, &changed);
    desk.page.read_now().unwrap();
    assert!(Arc::ptr_eq(&held, &roster(&desk)));
    let read = Catalogue::load(&desk.page.modules, Some(&desk.active)).unwrap();
    assert_eq!(read.text_of(id).as_deref(), Some(changed.as_str()));
    assert_eq!(current.text_of(id).as_deref(), Some(npc.as_str()));
    desk.page.run_reads(Default::default());
    let run = desk.page.run_mut().unwrap();
    check(&serde_json::to_vec(&run.ad_hoc).unwrap(), "Keeps watch.");
    run.pick_creature(id);
    check(&serde_json::to_vec(&run.ad_hoc).unwrap(), "Left town.");

    let reload = |desk: &mut Desk, what: &str| {
        let held = roster(desk);
        desk.page.read_now().unwrap();
        assert!(!Arc::ptr_eq(&held, &roster(desk)), "{what}");
    };
    desk.write(rook, &npc);
    let manifest = shelf.path().join("Package.md");
    fs::write(&manifest, book.clone() + "New rule.\n").unwrap();
    reload(&mut desk, "package contents");
    fs::remove_file(&manifest).unwrap();
    reload(&mut desk, "missing package manifest");
    fs::write(&manifest, &book).unwrap();
    reload(&mut desk, "package repair");
    desk.page.modules[0].name = "Marshes".into();
    reload(&mut desk, "package settings");
    desk.page.active.as_mut().unwrap().dndbeyond_campaign_id = Some("1".into());
    reload(&mut desk, "campaign settings");
    desk.write(
        "Campaign.md",
        &(desk.text("Campaign.md") + "\nA new plan.\n"),
    );
    reload(&mut desk, "campaign file");
    let campaign = desk.text("Campaign.md");
    desk.write("Campaign.md", "No manifest.");
    assert!(desk.page.read_now().is_err());
    desk.write("Campaign.md", &campaign);
    let requires = npc.replace("splat_name:", "splat_requires: ['[[Scout]]']\nsplat_name:");
    desk.write(rook, &requires);
    reload(&mut desk, "requirement");
    desk.write(rook, &requires.replace("Keeps watch.", "Out fishing."));
    reload(&mut desk, "requirement resolved by the catalogue");
    desk.write(rook, &npc);
    reload(&mut desk, "requirement removed");
    desk.write("Guide.md", "A plain note.");
    reload(&mut desk, "new plain name");
    let held = roster(&desk);
    desk.write("Guide.md", "Another plain note.");
    desk.page.read_now().unwrap();
    assert!(Arc::ptr_eq(&held, &roster(&desk)));
    desk.rename("Guide.md", "Pilot.md");
    reload(&mut desk, "plain name");
    let duplicate = npc.replace(
        &id.to_string(),
        &crate::world::note_id("Pilot.md").to_string(),
    );
    desk.write("Copy.md", &duplicate);
    reload(&mut desk, "a typed note with the plain note’s id");
    desk.write("Pilot.md", "Left town.");
    reload(&mut desk, "plain words with a duplicate id");
    desk.remove("Copy.md");
    reload(&mut desk, "duplicate removed");
    for (front, check_body) in [
        ("aliases: [Guide]", false),
        ("aliases: [Scout]", false),
        ("tags: [quay]\naliases: [Scout]", false),
        ("aliases: [", true),
        ("session_id: 00000000-0000-0000-0000-000000000001", true),
    ] {
        let text = format!("---\n{front}\n---\n\nAnother plain note.");
        desk.write("Pilot.md", &text);
        reload(&mut desk, front);
        if check_body {
            desk.write("Pilot.md", &(text + " More."));
            reload(&mut desk, front);
        }
    }
    desk.remove("Pilot.md");
    reload(&mut desk, "removal");
    desk.rename(rook, "Captain.md");
    reload(&mut desk, "move");
    let other = npc.replace(&id.to_string(), &Uuid::new_v4().to_string());
    desk.write("Captain.md", &other);
    reload(&mut desk, "identity");
    let keyed = other.replace("splat_name:", "splat_key: 'harbour:rook'\nsplat_name:");
    desk.write("Captain.md", &keyed);
    reload(&mut desk, "resource key");
    let inventory = format!(
        "{keyed}\n<!-- splat:inventory -->\n\n| Key | Item | Quantity | Equipment |\n| --- | --- | --- | --- |\n| pack | test:pack | 1 | stored |\n"
    );
    assert_eq!(
        Entry::parse("Captain.md", &inventory)
            .unwrap()
            .inventory
            .len(),
        1
    );
    desk.write("Captain.md", &inventory);
    reload(&mut desk, "inventory in the body");
    desk.write("Captain.md", &other);
    reload(&mut desk, "no inventory");
    desk.write("Second.md", &other);
    reload(&mut desk, "duplicate identity");
    desk.write("Second.md", &other.replace("Keeps watch.", "Out fishing."));
    reload(&mut desk, "duplicate words");
    desk.remove("Second.md");
    reload(&mut desk, "duplicate removed");
    desk.write(
        "Captain.md",
        &other.replace("splat_type: npc", "splat_type: 22"),
    );
    reload(&mut desk, "warning");
    desk.write("Captain.md", "---\nsplat_id: missing\n---\n");
    reload(&mut desk, "broken note");
    desk.write("Captain.md", &npc);
    reload(&mut desk, "repair");
    desk.write("Captain.md", &changed);
    desk.write("Guard.md", &(desk.text("Guard.md") + "A new tactic.\n"));
    reload(&mut desk, "another change beside the prose edit");
    desk.write("Captain.md", &npc);
    desk.write(
        "Encounters/Game.md",
        &note_text("Old", "campaign", Some("old")),
    );
    reload(&mut desk, "another campaign");
    assert!(
        desk.page
            .snapshot
            .as_ref()
            .unwrap()
            .check_destination(ARENA)
            .is_err()
    );
}

impl Desk {
    /// The link for the session's plan, and the new name of a group in it.
    fn plan_asks(&mut self) -> (Option<String>, Option<(String, String)>) {
        let mut asked = (None, None);
        for ask in std::mem::take(&mut self.page.asks) {
            match ask {
                Ask::PlanLink(_, link) => asked.0 = Some(link.unwrap()),
                Ask::GroupRenamed(old, new) => asked.1 = Some((old, new)),
                _ => {}
            }
        }
        asked
    }

    fn new() -> Self {
        let (dir, active) = temp_campaign(arena);
        let [scout, guard] = ["Scout", "Guard"].map(|name| creature(dir.path(), name));
        let mut desk = Self {
            dir,
            active,
            page: Encounters::default(),
            scout,
            guard,
        };
        desk.read();
        desk
    }

    /// `Arena` with a scout, a guard and the group `Rivals`, saved and open.
    fn arena() -> Self {
        let mut desk = Self::new();
        let (scout, guard) = (desk.scout, desk.guard);
        desk.page.new_encounter();
        desk.page.open.draft.as_mut().unwrap().name = "Arena".into();
        desk.page.add_creature(Roster::Encounter, scout, true);
        desk.page.add_creature(Roster::Encounter, guard, true);
        desk.page.start_owned_group(None);
        desk.group().name = "Rivals".into();
        desk.page.add_creature(Roster::Encounter, scout, true);
        desk.saves();
        desk.read();
        desk
    }

    /// `Patrol`, a group for any encounter, saved and open.
    fn patrol() -> Self {
        let mut desk = Self::new();
        let scout = desk.scout;
        desk.page.new_group();
        desk.alone().name = "Patrol".into();
        desk.page.add_creature(Roster::Group, scout, true);
        assert!(desk.page.save(), "{:?}", desk.page.fault());
        desk.read();
        desk
    }

    fn read(&mut self) {
        let before = splat::content::work::folders_walked();
        self.page.refresh_now(&self.active, &[]);
        let walked = splat::content::work::folders_walked() - before;
        assert!(
            walked <= 2,
            "{walked}: one read of the campaign, and one for the runs"
        );
        self.page.read_owned_groups();
    }

    fn open(&mut self, path: &str) {
        self.page
            .list_act(ListAction::Edit(path.into()), &self.active);
        self.page.read_owned_groups();
    }

    /// The same campaign after a close of the app.
    fn restart(&mut self, drafts: &mut Drafts) {
        self.page.recover(drafts);
        drafts.restart();
        self.page = Encounters::default();
        self.read();
        self.page.recover(drafts);
    }

    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.dir.path().join(path)).unwrap()
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.dir.path().join(path), text).unwrap();
    }

    fn rename(&self, from: &str, to: &str) {
        fs::rename(self.dir.path().join(from), self.dir.path().join(to)).unwrap();
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.dir.path().join(path)).unwrap();
    }

    fn holds(&self, path: &str) -> bool {
        self.dir.path().join(path).exists()
    }

    fn group(&mut self) -> &mut Doc<Team> {
        &mut self.page.open.draft.as_mut().unwrap().groups[0]
    }

    fn draft(&mut self) -> &mut Encounter {
        self.page.open.draft.as_mut().unwrap()
    }

    fn owners(&self, words: &str, unsaved: bool) -> Vec<(Uuid, String)> {
        let choices = self.page.owner_choices(words, unsaved);
        (0..choices.len())
            .map(|at| {
                let row = choices.get(&self.page, at).unwrap();
                assert_eq!(choices.position(row.0), Some(at));
                row
            })
            .collect()
    }

    fn group_names(&mut self) -> Vec<String> {
        let groups = self.draft().groups.iter();
        groups.map(|group| group.name.clone()).collect()
    }

    /// The group that has the editor for itself.
    fn alone(&mut self) -> &mut Doc<Team> {
        self.page.open.group.as_mut().unwrap()
    }

    fn keys(&self) -> Vec<String> {
        let rows = self.page.rows(Table::Roster).iter();
        rows.map(|row| row.key.clone()).collect()
    }

    #[track_caller]
    fn saves(&mut self) {
        let saved = self.page.save();
        assert!(
            saved,
            "{:?} {:?}",
            self.page.save_error(),
            self.page.fault()
        );
    }

    #[track_caller]
    fn refuses(&mut self) {
        assert!(!self.page.save(), "this save must be refused");
        assert!(self.page.encounter_dirty(), "the draft keeps its changes");
    }

    /// Ctrl+Z on the rows.
    fn back(&mut self) -> Option<String> {
        let step = self.page.open.row_acts.next(false).unwrap().id;
        acts::undo(&mut self.page, |page| &mut page.open.row_acts, step)
    }

    #[track_caller]
    fn redo_row(&mut self) {
        assert_eq!(self.redo_card(), None);
    }

    #[track_caller]
    fn redo_ledger(&mut self) -> Option<String> {
        let step = self.page.acts.next(true).expect("the ledger kept its Redo");
        acts::undo(&mut self.page, |page| &mut page.acts, step.id)
    }

    #[track_caller]
    fn redo_card(&mut self) -> Option<String> {
        let step = self
            .page
            .open
            .row_acts
            .next(true)
            .expect("the card kept its Redo");
        acts::undo(&mut self.page, |page| &mut page.open.row_acts, step.id)
    }

    /// Press the Undo of this label. The answer is why it did nothing.
    #[track_caller]
    fn undo(&mut self, label: &str) -> Option<String> {
        type Store = fn(&mut Encounters) -> &mut Acts<Encounters>;
        let stores: [Store; 3] = [
            |page| &mut page.open.row_acts,
            |page| &mut page.acts,
            |page| page.settings_acts(),
        ];
        for store in stores {
            let mut acts = store(&mut self.page).newest_first();
            let found = acts.find(|act| act.undo.as_deref() == Some(label));
            if let Some(id) = found.map(|act| act.id) {
                drop(acts);
                return acts::undo(&mut self.page, store, id);
            }
        }
        let all = self.page.open.row_acts.newest_first();
        let all = all.chain(self.page.acts.newest_first());
        let all: Vec<_> = all.map(|act| &act.words).collect();
        panic!("no {label}: {all:?}");
    }
}

fn body(words: &str) -> impl FnOnce(&mut NoteBody) -> Option<()> {
    |body| {
        body.loaded(words);
        Some(())
    }
}

#[test]
fn a_side_key_takes_precedence_over_another_sides_label() {
    let mut desk = Desk::arena();
    let key = desk.keys()[0].clone();
    desk.page.set_hostility(Table::Roster, "Watch", true);
    desk.page.set_hostility(Table::Roster, "watch", false);
    desk.page.set_side(&key, "watch");
    let other = desk.keys()[1].clone();
    desk.page.set_side(&other, "cultists of Varra");
    desk.saves();
    desk.read();
    desk.open(ARENA);
    let row = desk.page.row(&key).unwrap();
    assert_eq!(
        row.side, "watch",
        "the exact key survives a save and a read"
    );
    assert_eq!(desk.page.hostility(Table::Roster, &row.side), Some(false));
    assert_eq!(desk.page.row(&other).unwrap().side, "cultists of Varra");
}

#[test]
fn a_new_encounter_and_its_group_stay_in_the_open_campaign() {
    let mut desk = Desk::new();
    desk.page.new_encounter();
    desk.draft().name = "Arena".into();
    desk.page.add_creature(Roster::Encounter, desk.scout, true);
    desk.page.start_owned_group(None);
    desk.group().name = "Rivals".into();
    desk.page.add_creature(Roster::Encounter, desk.guard, true);
    desk.page.new_creature();
    desk.save_owl();
    let owl = desk.group().rows[1].creature.as_ref().unwrap().id.unwrap();
    for file in [ARENA, RIVALS] {
        let folder = desk.active.path.join(file).parent().unwrap().to_owned();
        fs::create_dir_all(&folder).unwrap();
        let other = folder.join("Game.md");
        fs::write(
            &other,
            splat_content_ui::library::note_text("Old", "campaign", Some("old")),
        )
        .unwrap();
        desk.refuses();
        let why = desk.page.save_error().unwrap();
        assert!(
            why.contains(file) && why.contains("another campaign"),
            "{why}"
        );
        assert!(!desk.holds(ARENA) && !desk.holds(RIVALS));
        fs::remove_file(other).unwrap();
    }
    desk.saves();
    assert!(desk.holds(ARENA) && desk.holds(RIVALS));
    let other = "Encounter Groups/Game.md";
    desk.write(
        other,
        &splat_content_ui::library::note_text("Old", "campaign", Some("old")),
    );
    let why = desk.undo("Undo create Arena").unwrap();
    assert!(
        why.contains(RIVALS) && desk.holds(ARENA) && desk.holds(RIVALS),
        "{why}"
    );
    desk.remove(other);
    // The picker has rolled, but the DM has not added either result to the note.
    let scout = desk.draft().rows[0].key.clone();
    let guard = desk.group().rows[0].key.clone();
    desk.page.set_typed(&scout, ROLL, Some("coins".into()));
    desk.page.set_typed(&guard, ROLL, Some("rings".into()));
    assert_eq!(desk.undo("Undo create Arena"), None);
    assert!(!desk.holds(ARENA) && !desk.holds(RIVALS));
    desk.owl_stays_for_undo();
    let redo = desk.page.acts.next(true).unwrap();
    assert_eq!(
        acts::undo(&mut desk.page, |page| &mut page.acts, redo.id),
        None
    );
    assert!(desk.text(RIVALS).contains("Owl"));
    desk.open(ARENA);
    let scout = desk.draft().rows[0].key.clone();
    let guard = desk.group().rows[0].key.clone();
    assert_eq!(
        [scout, guard].map(|key| desk.page.typed(&key, ROLL)),
        [Some("coins"), Some("rings")],
        "pending rolls for the encounter and its saved group"
    );
    assert_eq!(desk.undo("Undo create Arena"), None);
    desk.page.new_group();
    desk.page.rename("Other work");
    assert_eq!(desk.page.draft_uses_creature(owl), None);
    assert!(desk.page.acts.next(true).is_none());
    assert_eq!(desk.undo("Undo make creature Owl"), None);
    assert_eq!(desk.alone().name, "Other work");
}

fn protect(path: &Path) -> fs::Permissions {
    let writable = fs::metadata(path).unwrap().permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    fs::set_permissions(path, locked).unwrap();
    writable
}

#[test]
fn a_save_keeps_every_word_that_splat_does_not_own() {
    let path = "Encounter Groups/Patrol.md";
    let mut desk = Desk::patrol();
    let original = desk.text(path);
    let named = original.replace("Scout]]", "The spy]]");
    desk.write(path, &named);
    desk.read();
    desk.page
        .list_act(ListAction::OpenGroup(path.into()), &desk.active);
    desk.page.add_creature(Roster::Group, desk.scout, true);
    let new = desk.alone().rows[1].key.clone();
    desk.page.move_row(&new, &RowMove::Up);
    let patrol = desk.dir.path().join(path);
    let writable = protect(&patrol);
    desk.refuses();
    assert_eq!(desk.text(path), named);
    assert!(
        desk.page
            .save_error()
            .unwrap()
            .contains("Patrol.md is read only")
    );
    fs::set_permissions(patrol, writable).unwrap();
    desk.saves();
    let line = original
        .lines()
        .find(|line| line.contains("[[Scout"))
        .unwrap();
    assert_eq!(
        desk.text(path),
        original.replace(
            line,
            &format!("{line}\n{}", line.replace("Scout]]", "The spy]]"))
        )
    );

    // A visible link wins over a stale backup even after a notes-only save.
    desk.write(path, &original.replace(r"[[Scout\|Scout]]", "[[Guard]]"));
    desk.read();
    desk.page
        .list_act(ListAction::OpenGroup(path.into()), &desk.active);
    let guard = desk.guard;
    assert_eq!(
        desk.alone().rows[0].creature.as_ref().unwrap().id,
        Some(guard)
    );
    desk.alone().notes.loaded("New notes.");
    desk.saves();
    assert_eq!(
        desk.alone().rows[0].creature.as_ref().unwrap().id,
        Some(guard)
    );

    // A protected group also keeps the encounter pending, with both edits.
    let mut desk = Desk::arena();
    let before = [desk.text(ARENA), desk.text(RIVALS)];
    let rivals = desk.dir.path().join(RIVALS);
    let writable = protect(&rivals);
    desk.draft().notes.loaded("Guard the gate.");
    desk.group().notes.loaded("Wait outside.");
    desk.refuses();
    assert!(
        desk.page
            .save_error()
            .unwrap()
            .contains("Rivals.md is read only")
    );
    assert_eq!([desk.text(ARENA), desk.text(RIVALS)], before);
    assert!(fs::metadata(&rivals).unwrap().permissions().readonly());
    fs::set_permissions(rivals, writable).unwrap();
    desk.saves();
    assert!(desk.text(ARENA).contains("Guard the gate."));
    assert!(desk.text(RIVALS).contains("Wait outside."));

    // The second save must use the path written by the first save.
    let mut desk = Desk::arena();
    desk.open(ARENA);
    let scout = desk.keys()[0].clone();
    desk.rename("Guard.md", "Keep.md");
    for count in [2, 3] {
        if count == 3 {
            desk.write(
                "Keep.md",
                &desk
                    .text("Keep.md")
                    .replace("splat_name: Guard", "splat_name: Sentinel"),
            );
            creature(desk.dir.path(), "Guard");
        }
        desk.read();
        desk.page.set_count(&scout, &Ok(count));
        desk.saves();
        let saved = desk.text(ARENA);
        let guard = desk.page.rows(Table::Roster)[1].creature.as_ref().unwrap();
        assert_eq!(guard.link.as_deref(), Some("[[Keep|Guard]]"));
        assert!(
            saved.contains(&format!(r"[[Keep\|Guard]] %% splat id={} %%", desk.guard)),
            "{saved}"
        );
    }
    desk.open(ARENA);
    assert_eq!(
        desk.page.rows(Table::Roster)[1]
            .creature
            .as_ref()
            .unwrap()
            .id,
        Some(desk.guard)
    );

    // Replace keeps just the visible name of a missing package creature.
    let mut desk = Desk::arena();
    desk.write(
        ARENA,
        &desk.text(ARENA).replace(
            &format!(r"[[Guard\|Guard]] %% splat id={} %%", desk.guard),
            "[The doorman](splat:book:creatures/warden)",
        ),
    );
    desk.read();
    desk.open(ARENA);
    let offer = desk
        .page
        .replacement_for(Table::Roster, &desk.keys()[1])
        .unwrap();
    desk.page.replace_creature(&offer, desk.scout, false);
    assert_eq!(desk.draft().rows[1].overrides["name"], "The doorman");

    let mut desk = Desk::arena();
    let by_hand = desk
        .text(ARENA)
        .replace("splat_schema:", TAGGED)
        .replace("Guard]]", "The king's spy]]")
        + "\nKept by hand.\n";
    let guard = by_hand
        .lines()
        .find(|line| line.contains("The king's spy"))
        .unwrap();
    desk.write(ARENA, &by_hand);
    let linked = desk.text(RIVALS);
    let at = linked.find("splat_encounter:").unwrap();
    let line = linked[at..].lines().next().unwrap();
    let linked = linked.replace(line, "splat_encounter: '[[Arena]]'") + "\n## Kept\nBy hand.\n";
    desk.write(RIVALS, &linked);
    desk.read();
    desk.open(ARENA);
    assert_eq!(desk.group().rows.len(), 1);

    // A change of the group alone does not write the encounter again.
    desk.group().name = "Rival team".into();
    desk.saves();
    assert_eq!(desk.text(ARENA), by_hand);
    let group = desk.text(RIVALS);
    assert!(group.contains("## Kept\nBy hand.") && group.contains("splat_encounter: '[[Arena]]'"));
    assert!(group.contains("splat_name: Rival team"));

    let id = desk.draft().id;
    let first = desk.keys()[0].clone();
    desk.draft().name = "Pit".into();
    desk.page.set_count(&first, &Ok(3));
    desk.page.set_side(&first, "Watch");
    desk.page.set_hostility(Table::Roster, "Watch", false);
    desk.saves();
    let saved = desk.text(ARENA);
    assert!(saved.contains(TAGGED) && saved.contains("Kept by hand."));
    assert_eq!(
        saved.lines().find(|line| line.contains("[[Guard")).unwrap(),
        guard
    );
    let form = (***desk.draft()).clone();
    desk.open(ARENA);
    assert_eq!((desk.draft().id, desk.draft().name.as_str()), (id, "Pit"));
    assert_eq!(***desk.draft(), form, "what was saved reads back the same");
    assert_eq!(desk.keys()[0], first);
    assert_eq!(desk.page.row(&first).unwrap().side, "Watch");
    assert_eq!(desk.page.hostility(Table::Roster, "Watch"), Some(false));

    // New notes replace the old ones and nothing else.
    let key = desk.draft().key;
    desk.page.edit_notes(key, body("Other words."));
    desk.saves();
    let saved = desk.text(ARENA);
    assert!(saved.contains("Other words.") && !saved.contains("Kept by hand."));
    assert!(saved.contains(TAGGED) && saved.contains("| 3 |"));

    // Splat owns only its call-out: the words before and after it stay in place.
    desk.page.set_hostility(Table::Roster, "rivals", false);
    desk.saves();
    let saved = desk.text(ARENA);
    let title = "> [!note]- Splat data";
    let words = saved.replace(title, &format!("Mine, before.\n\n{title}"));
    desk.write(ARENA, &format!("{words}\nMine, after.\n"));
    desk.read();
    desk.open(ARENA);
    assert_eq!(desk.page.hostility(Table::Roster, "rivals"), Some(false));
    let notes = desk.draft().notes.as_str().to_owned();
    assert!(notes.contains("Mine, before.") && !notes.contains("Splat data"));
    let key = desk.draft().key;
    desk.page.edit_notes(key, |notes| {
        notes.own(|text| text.push_str("\n\nLast words."));
        Some(())
    });
    desk.saves();
    let saved = desk.text(ARENA);
    for words in ["Mine, before.", "Mine, after.", "Last words.", title] {
        assert_eq!(saved.matches(words).count(), 1, "{words}: {saved}");
    }
    desk.open(ARENA);
    assert_eq!(desk.page.hostility(Table::Roster, "rivals"), Some(false));

    // Overwrite the notes and one setting. The file supplies the rest.
    desk.draft().notes.loaded("My new notes.");
    desk.draft().more.repeatable = true;
    let outside = saved
        .replace("splat_schema:", "splat_rounds: 12\nsplat_schema:")
        .replace("| 3 |", "| 4 |")
        + "\n## Loot\n\n- A ruby\n";
    desk.write(ARENA, &outside);
    desk.page.save();
    desk.page.disk_choice(id, true);
    let draft = desk.draft();
    assert_eq!(
        (
            draft.rows[0].number(),
            draft.loot.as_slice(),
            draft.dirty(None)
        ),
        (4, ["A ruby".to_owned()].as_slice(), false),
        "the editor keeps the outside count and loot"
    );
    assert!(
        draft.more.repeatable
            && draft.more.limits["rounds"].as_u64() == Some(12)
            && desk.text(ARENA).contains("splat_rounds: 12"),
        "Keep in Ready keeps the outside round limit"
    );

    // A linked player's unfinished HP goes dormant when sync comes back on.
    // Saving notes must leave even a handwritten label in the roster alone.
    let mut desk = Desk::arena();
    desk.active.dndbeyond_campaign_id = Some("42".into());
    let link = map("{provider: dndbeyond, campaign_id: '42', character_id: '17'}");
    let sheet = content::formats::patch_model(
        &desk.text("Scout.md"),
        &[("splat_external", Some(link.into()))],
    )
    .unwrap();
    desk.write("Scout.md", &sheet);
    desk.page.change_campaign(Some(desk.active.clone()));
    desk.read();
    desk.open(ARENA);
    let scout = desk.keys()[0].clone();
    desk.page.set_side(&scout, "party");
    desk.page.set_starting(&scout, "hp", Some(&Ok(9)));
    desk.draft().notes.loaded("Old words.");
    desk.saves();
    let labeled = desk
        .text(ARENA)
        .replace("Guard]]", "The king's spy]]")
        .replace(r"[[Scout\|Scout]]", "[[Scout]]");
    assert!(labeled.contains("The king's spy") && labeled.contains("[[Scout]]"));
    desk.write(ARENA, &labeled);
    desk.read();
    desk.open(ARENA);
    assert!(desk.page.starting(&scout).is_none());
    desk.page.type_in(&scout, ROLL, Some("coins".into()));
    desk.page.keep_rolls(None);
    desk.draft().more.combat_sync = false;
    assert_eq!(desk.page.starting(&scout).unwrap()[0].value, Some(9));
    desk.page
        .set_starting(&scout, "hp", Some(&Err("9-".into())));
    desk.draft().more.combat_sync = true;
    desk.page.take_rolls();
    desk.draft().notes.loaded("New words.");
    desk.saves();
    assert_eq!(
        desk.text(ARENA),
        labeled.replace("Old words.", "New words.")
    );
    assert_eq!(desk.page.typed(&scout, ROLL), Some("coins"));

    // Changing the player's value rewrites the table, but the Guard's line is still the DM's.
    desk.draft().more.combat_sync = false;
    desk.page.set_starting(&scout, "hp", Some(&Ok(8)));
    desk.page
        .set_starting(&scout, "hp", Some(&Err("8-".into())));
    desk.draft().more.combat_sync = true;
    desk.saves();
    let saved = desk.text(ARENA);
    let scout = saved.lines().find(|line| line.contains("[[Scout")).unwrap();
    assert!(scout.contains(r"[[Scout\|Scout]]") && scout.contains("Start HP 8"));
    let guard = |line: &&str| line.contains("[[Guard");
    assert_eq!(
        saved.lines().find(guard).unwrap(),
        labeled.lines().find(guard).unwrap()
    );
}

#[test]
fn the_loot_list_owns_a_plain_list_and_leaves_any_other_alone() {
    let mut desk = Desk::arena();
    let key = desk.draft().key;
    desk.page.edit_notes(key, body("Read this."));
    let lines = vec!["30 gp".into(), "Roll 2× gems".into()];
    desk.page.set_loot(&key.to_string(), lines.clone());
    desk.saves();
    let plain = desk.text(ARENA);
    assert!(plain.contains("Read this.\n\n## Loot\n\n- 30 gp\n- Roll 2× gems\n"));

    // With no unsaved edit after Undo, refresh takes the new list from disk.
    let reward = "Two seals with the gatekeeper’s private oath inside";
    let link = "[[Silver/Key|2× Key]]";
    let owner = key.to_string();
    assert!(desk.page.change_loot(
        &owner,
        None,
        vec![reward.into(), link.into()],
        "Added two rewards.".into(),
        "Undo add loot",
    ));
    let mut drafts = Drafts::new(Some(desk.active.id));
    desk.page.recover(&mut drafts);
    assert!(!drafts.is_empty());
    assert_eq!(desk.back(), None);
    desk.page.recover(&mut drafts);
    assert!(drafts.is_empty());
    let synced = plain.replace("30 gp", "A brass key");
    desk.write(ARENA, &synced);
    desk.read();
    desk.page.refresh_editor();
    assert_eq!(desk.page.loot(&owner), ["A brass key", "Roll 2× gems"]);
    let redo = desk.page.open.row_acts.next(true).unwrap();
    let why = acts::undo(&mut desk.page, |page| &mut page.open.row_acts, redo.id).unwrap();
    assert!(why.contains("The loot changed"), "{why}");
    assert_eq!(desk.text(ARENA), synced);
    assert_eq!(desk.page.loot(&owner), ["A brass key", "Roll 2× gems"]);
    let acts = &mut desk.page.open.row_acts;
    acts.take_refusal().unwrap();
    let (id, _, copy, _) = acts.copies().next().expect("the removed rewards");
    assert_eq!(id, redo.id);
    assert_eq!(&**copy, format!("{reward}\n{link}"));
    assert!(acts.refused_redo().is_none());
    desk.page.back();
    assert!(!desk.page.editor_open());
    let (id, _, copy, _) = desk
        .page
        .acts
        .copies()
        .next()
        .expect("copy after leaving the editor");
    assert_eq!(id, redo.id);
    assert_eq!(&**copy, format!("{reward}\n{link}"));
    desk.open(ARENA);
    assert!(desk.page.open.row_acts.next(true).is_none());

    let save = |desk: &mut Desk, text: &str, edit: fn(&mut Encounter)| {
        desk.write(ARENA, text);
        desk.read();
        desk.open(ARENA);
        edit(desk.draft());
        desk.saves();
        desk.text(ARENA)
    };
    // Cross the four local edits with the shapes Loot can take on disk and independent
    // outside changes to the prose and a row. Only the part named in the comparison may go.
    let original = "## Loot\n\n- 30 gp\n- Roll 2× gems";
    let base = plain.replace("Read this.", "Read this.\n\n## Notes\n\nWait here.");
    for section in [
        original,
        "## LOOT\n\n* 30 gp\n+ A ring",
        "## Loot\n\nIn the chest:\n- 30 gp",
        "## Loot\n\n- 30 gp\n\nBehind the door:\n- A key",
        "## Loot\n\n| Item | Cost |\n| --- | --- |\n| Coin | 30 gp |",
        "### Loot\n\n- 30 gp",
        "",
    ] {
        for (part, field) in [
            ("Read this.", "notes"),
            ("Wait here.", "notes"),
            ("30 gp", "loot"),
            ("Scout", "roster"),
        ] {
            for (from, to) in [
                ("Wait here.", "Outside words."),
                ("| enemies | 1 |", "| enemies | 3 |"),
            ] {
                desk.write(ARENA, &base);
                desk.open(ARENA);
                let id = desk.draft().id;
                match field {
                    "roster" => desk.page.set_count(&desk.keys()[0], &Ok(2)),
                    "loot" => desk.draft().loot[0] = "A map".into(),
                    _ => {
                        let notes = &mut desk.draft().notes;
                        notes.loaded(&notes.as_str().replace(part, "My words."));
                    }
                }
                let outside = base
                    .replace(original, section)
                    .replacen(from, to, 1)
                    .replace("splat_schema:", TAGGED);
                assert!(outside.contains(to), "{outside}");
                desk.write(ARENA, &outside);
                desk.refuses();
                let view = desk.page.disk_views().remove(0).1;
                assert!(
                    view.effect
                        .unwrap()
                        .contains(&format!("the {field} from your draft"))
                );
                desk.page.disk_choice(id, true);
                let result = desk.text(ARENA);
                if let Some(error) = desk.page.save_error() {
                    assert!(
                        error.contains("Loot") && desk.page.encounter_dirty(),
                        "{error}"
                    );
                    assert!(
                        field != "roster" && section != original && !section.starts_with("## LOOT")
                    );
                    assert_eq!(result, outside);
                    assert_eq!(desk.page.disk_views()[0].1.draft, view.draft);
                    desk.page.disk_choice(id, false);
                    continue;
                }
                let mine = match field {
                    "notes" => "My words.",
                    "loot" => "- A map",
                    _ => "| enemies | 2 |",
                };
                assert!(
                    !desk.page.encounter_dirty() && result.contains(mine),
                    "{result}"
                );
                for line in outside.lines().filter(|s| !s.is_empty()) {
                    let named = match field {
                        "notes" => ["Read this.", "Wait here.", "Outside words.", "## Notes"]
                            .contains(&line),
                        "loot" => {
                            (section == original || section.starts_with("## LOOT"))
                                && section.lines().any(|item| item == line)
                        }
                        _ => line.starts_with("| enemies |"),
                    };
                    assert!(
                        named || result.lines().any(|word| word == line),
                        "{field} dropped {line:?} from {section:?}\n{result}"
                    );
                }
            }
        }
    }
    // A section with more than a list stays in the notes.
    let mixed = plain.replace("- 30 gp\n", "In the chest:\n- 30 gp\n");
    // A pending reward also belongs to the list. Overwrite cannot hide its field.
    desk.write(ARENA, &plain);
    desk.open(ARENA);
    let id = desk.draft().id;
    let key = desk.draft().key.to_string();
    desk.page
        .type_in(&key, "loot", Some("An ivory token".into()));
    desk.write(ARENA, &mixed);
    desk.page.back();
    desk.read();
    assert!(desk.page.resume_draft(id));
    assert_eq!(desk.page.disk_views()[0].0, id);
    desk.page.disk_choice(id, true);
    assert!(desk.draft().loot_owned(), "keep the reward field visible");
    assert_eq!(desk.page.typed(&key, "loot"), Some("An ivory token"));
    assert_eq!(desk.text(ARENA), mixed);
    assert!(desk.page.save_error().unwrap().contains("Loot"));
    desk.page.disk_choice(id, false);
    let saved = save(&mut desk, &mixed, |draft| {
        assert!(!draft.loot_owned() && draft.notes.contains("In the chest:"));
        draft.notes.own(|text| text.push_str("\nMore."));
    });
    assert!(saved.contains("In the chest:\n- 30 gp\n- Roll 2× gems\nMore."));
    // A list between other sections keeps its place.
    let middle = plain.replace("gems\n", "gems\n\n## Tactics\n\nHide.\n");
    let saved = save(&mut desk, &middle, |draft| draft.loot.push("A map".into()));
    assert!(saved.contains("- Roll 2× gems\n- A map\n\n## Tactics\n\nHide."));
    // A second list, or a Loot heading in the notes, is never lost.
    let twice = middle.replace("Hide.", "Hide.\n\n## Loot\n\n- A second list");
    save(&mut desk, &twice, |draft| assert!(!draft.loot_owned()));
    desk.write(ARENA, &plain);
    desk.read();
    desk.open(ARENA);
    desk.draft().notes.loaded("## Loot\n\nIn the chest: a map");
    desk.refuses();
    assert!(desk.page.fault().unwrap().words.contains("Loot heading"));
    desk.draft().loot.push("A silver key".into());
    let outside = format!("{plain}\nOutside words.\n");
    desk.write(ARENA, &outside);
    desk.restart(&mut Drafts::new(Some(desk.active.id)));
    let copy = desk.page.disk_views().remove(0).1;
    assert!(
        copy.draft.contains("A silver key")
            && copy.draft.ends_with("## Loot\n\nIn the chest: a map"),
        "the list and the typed Loot section must both survive: {:?}",
        copy.draft
    );
    assert!(copy.differences.unwrap_err().contains("Loot heading"));
    assert_eq!(desk.text(ARENA), outside);
}

/// The three editors, each with a file of its own.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Editor {
    Encounter,
    Owned,
    Group,
}

impl Editor {
    fn undo_scout(self) -> &'static str {
        match self {
            Self::Encounter => "Undo remove Scout (row 1 of 2) · Campaign · Enemies",
            Self::Owned => "Undo remove Scout · Campaign · Enemies · Rivals",
            Self::Group => "Undo remove Scout · Campaign · Enemies · Patrol",
        }
    }

    fn open(self) -> (Desk, &'static str) {
        match self {
            Self::Encounter => (Desk::arena(), ARENA),
            Self::Owned => (Desk::arena(), RIVALS),
            Self::Group => (Desk::patrol(), "Encounter Groups/Patrol.md"),
        }
    }

    fn doc<T>(
        self,
        desk: &mut Desk,
        plan: impl FnOnce(&mut Doc<Plan>) -> T,
        team: impl FnOnce(&mut Doc<Team>) -> T,
    ) -> T {
        match self {
            Self::Encounter => plan(&mut desk.draft().doc),
            Self::Owned => team(desk.group()),
            Self::Group => team(desk.alone()),
        }
    }

    fn id(self, desk: &mut Desk) -> Uuid {
        self.doc(desk, |doc| doc.id, |doc| doc.id)
    }

    fn edit(self, desk: &mut Desk, words: &str) {
        self.doc(
            desk,
            |doc| doc.notes.loaded(words),
            |doc| doc.notes.loaded(words),
        );
    }

    fn words(self, desk: &mut Desk) -> String {
        self.doc(
            desk,
            |doc| doc.notes.as_str().to_owned(),
            |doc| doc.notes.as_str().to_owned(),
        )
    }

    fn rows(self, desk: &mut Desk) -> Vec<String> {
        let rows = self.doc(desk, |doc| doc.rows.clone(), |doc| doc.rows.clone());
        rows.into_iter().map(|row| row.key).collect()
    }
}

const EDITORS: [Editor; 3] = [Editor::Encounter, Editor::Owned, Editor::Group];

#[test]
fn the_file_and_draft_supply_the_parts_the_dm_chose() {
    fn edit(doc: &mut Doc<Plan>, parts: [bool; 5], mine: bool) {
        let words = if mine { "Mine" } else { "Theirs" };
        if parts[0] {
            doc.name = words.into();
        }
        if parts[1] {
            doc.rows[0].count = RowCount::new(if mine { 2 } else { 3 });
        }
        if parts[2] {
            if mine {
                doc.more.repeatable = true;
            } else {
                doc.more.combat_sync = false;
            }
        }
        if parts[3] {
            doc.notes.loaded(words);
        }
        if parts[4] {
            doc.loot = vec![words.into()];
        }
    }
    let values = |doc: &Doc<Plan>| ((**doc).clone(), doc.notes.as_str().to_owned());
    // Rotate neither, here, there and both through all five parts.
    for shift in 0..=4 {
        let here = std::array::from_fn(|i| shift != 4 && (i + shift) % 2 == 1);
        let there = std::array::from_fn(|i| shift == 4 || (i + shift) % 4 >= 2);
        for keep in [None, Some(true), Some(false)] {
            let mut desk = Desk::arena();
            let mut outside = desk.draft().doc.clone();
            edit(&mut outside, there, false);
            let text = outside.text(desk.page.snapshot.as_ref().unwrap()).unwrap();
            desk.write(ARENA, &text);
            edit(&mut desk.draft().doc, here, true);
            let mut expected = outside.clone();
            if let Some(keep) = keep {
                desk.page.save();
                desk.page.disk_choice(outside.id, keep);
                if keep {
                    edit(&mut expected, here, true);
                }
            } else {
                if desk.draft().dirty(None) {
                    expected = desk.draft().doc.clone();
                }
                desk.read();
                desk.page
                    .open
                    .refresh(desk.page.snapshot.as_ref().unwrap())
                    .unwrap();
            }
            let file = Encounter::open(desk.dir.path(), ARENA).unwrap();
            let written = if keep == Some(true) {
                &expected
            } else {
                &outside
            };
            assert_eq!(
                (values(&desk.draft().doc), values(&file.doc)),
                (values(&expected), values(written)),
                "each part follows the choice: {shift} {keep:?}"
            );
        }
    }
}

#[test]
fn a_cleared_roll_still_has_its_notice_after_the_second_comparison() {
    let mut desk = Desk::arena();
    let (own, group) = (desk.draft().id, desk.group().id);
    let key = desk.draft().key.to_string();
    desk.page.type_in(&key, ROLL, Some("coins".into()));
    let scout = desk.keys()[0].clone();
    desk.page.move_row(&scout, &RowMove::Down);
    desk.draft().notes.loaded("Open the gate");
    desk.group().notes.loaded("Arrive later");
    for path in [ARENA, RIVALS] {
        desk.write(path, &desk.text(path).replace("splat_schema:", TAGGED));
    }
    desk.refuses();
    for id in [own, group] {
        assert_eq!(desk.page.disk_views()[0].0, id);
        desk.page.disk_choice(id, true);
    }
    assert!(
        desk.text(ARENA).contains("Open the gate") && desk.text(RIVALS).contains("Arrive later")
    );
    assert!(desk.page.typed(&key, ROLL).is_none());
    assert!(
        !desk.page.row_results().any(|act| act.undo.is_some()),
        "saving still ends the move"
    );
    assert!(
        desk.page
            .row_results()
            .any(|act| act.words.contains("cleared its pending loot rolls")
                && matches!(act.attention, Some(design::Tone::Warning))),
        "both comparisons closed without a roll notice"
    );
}

#[test]
fn a_file_changed_outside_keeps_both_versions_until_the_dm_chooses() {
    // A reload can move the group out of this list. Only its file says what changed since.
    for (owner, changed_again) in [(None, false), (Some("Gate"), false), (None, true)] {
        let mut desk = Desk::arena();
        let (arena, group) = (desk.draft().id, desk.group().id);
        let gate = Uuid::new_v4();
        let other = desk
            .text(ARENA)
            .replace(&arena.to_string(), &gate.to_string());
        desk.write("Encounters/Gate.md", &other.replace("Arena", "Gate"));
        let file = desk.text(RIVALS);
        let at = file.find("splat_encounter:").unwrap();
        let link = file[at..].lines().next().unwrap();
        let new = owner.map_or_else(String::new, |name| format!("splat_encounter: '[[{name}]]'"));
        let outside = file.replace(link, &new);
        desk.group().notes.loaded("At the north gate.");
        desk.write(RIVALS, &outside);
        desk.refuses();
        desk.page.disk_choice(group, false);
        assert_eq!(desk.group().owner(), owner.map(|_| gate));
        desk.page.back();
        let outside = if changed_again {
            let latest = outside + "\nMore words.\n";
            desk.write(RIVALS, &latest);
            latest
        } else {
            outside
        };
        assert_eq!(desk.undo("Undo discard of Rivals"), None);
        assert_eq!(desk.draft().id, arena);
        assert_eq!(desk.group().notes.as_str(), "At the north gate.");
        let (id, view) = desk.page.disk_views().remove(0);
        assert_eq!(id, group);
        assert_eq!(view.disk, Some((RIVALS.into(), outside.clone())));
        assert_eq!(desk.text(RIVALS), outside);
    }

    for group_first in [true, false] {
        let mut desk = Desk::arena();
        let (arena, group) = (desk.draft().id, desk.group().id);
        let scout = desk.group().rows[0].key.clone();
        desk.draft().add_to = Some(group);
        desk.page.add_creature(Roster::Encounter, desk.guard, true);
        desk.page
            .type_in(&scout, "effect", Some("Hidden by fog".into()));
        desk.page.remove_row(&scout);
        desk.group().notes.loaded("On the roof.");
        desk.draft().notes.loaded("At dusk.");
        let mut order = [(group, RIVALS, "Rivals"), (arena, ARENA, "Arena")];
        if !group_first {
            order.reverse();
        }
        for (id, path, _) in order {
            desk.write(path, &desk.text(path).replace("splat_schema:", TAGGED));
            desk.refuses();
            assert_eq!(desk.page.disk_views()[0].0, id);
            desk.page.disk_choice(id, false);
            desk.page.end_discards();
        }
        desk.page.back();
        assert!(desk.page.editor(arena).is_none());
        for (_, _, name) in order.into_iter().rev() {
            assert_eq!(desk.undo(&format!("Undo discard of {name}")), None);
            desk.page.end_discards();
        }
        assert_eq!(desk.draft().notes.as_str(), "At dusk.");
        assert_eq!(desk.group().notes.as_str(), "On the roof.");
        assert_eq!(
            desk.undo("Undo remove Scout (row 1 of 2) · Campaign · Enemies · Rivals"),
            None
        );
        assert_eq!(desk.page.typed(&scout, "effect"), Some("Hidden by fog"));
    }

    // A clean reloaded editor can close. The old rows travel with the discarded draft.
    for editor in [Editor::Encounter, Editor::Group] {
        let (mut desk, path) = editor.open();
        let id = editor.id(&mut desk);
        if editor == Editor::Group {
            desk.page.add_creature(Roster::Group, desk.guard, true);
        }
        let key = editor.rows(&mut desk).remove(0);
        desk.page
            .change(&key, |row| row.note = Some("In ambush".into()));
        desk.page.remove_row(&key);
        let outside = desk.text(path).replace("splat_schema:", TAGGED);
        desk.write(path, &outside);
        desk.refuses();
        assert_eq!(desk.page.disk_views()[0].0, id);
        desk.page.disk_choice(id, false);
        let name = desk.page.open.title().unwrap().1;
        desk.page.back();
        assert!(desk.page.editor(id).is_none(), "the clean editor closed");
        desk.rename(path, "Moved.md");
        desk.read();
        assert_eq!(desk.undo(&format!("Undo discard of {name}")), None);
        assert_eq!(
            desk.undo(if editor == Editor::Group {
                "Undo remove Scout (row 1 of 2) · Campaign · Enemies · Patrol"
            } else {
                editor.undo_scout()
            }),
            None
        );
        let row = desk.page.row(&key).unwrap();
        assert_eq!(
            Overrides::parse(&row.overrides).unwrap().note.as_deref(),
            Some("In ambush")
        );
        assert_eq!(desk.text("Moved.md"), outside);
        desk.page.disk_choice(id, true);
        assert!(
            desk.text("Moved.md").contains("In ambush"),
            "{editor:?}: one Overwrite is enough after a move"
        );
    }

    for editor in EDITORS {
        let (mut desk, path) = editor.open();
        let id = editor.id(&mut desk);
        let outside = desk.text(path).replace("splat_schema:", TAGGED);
        desk.write(path, &outside);
        editor.edit(&mut desk, "My words");
        let other = desk.page.open.draft.is_some().then(|| desk.text(ARENA));
        assert!(!desk.page.save(), "{editor:?}");
        assert_eq!(desk.text(path), outside, "{editor:?}: the file stays");
        assert_eq!(editor.words(&mut desk), "My words");
        if editor == Editor::Owned {
            assert_eq!(Some(desk.text(ARENA)), other, "no part of the save ran");
        }
        let views = desk.page.disk_views();
        let [(owner, view)] = &views[..] else {
            panic!("{editor:?}: {views:?}")
        };
        assert_eq!(*owner, id);
        assert_eq!(view.disk, Some((path.to_owned(), outside.clone())));
        assert!(view.draft.contains("My words"));
        let name = editor.doc(
            &mut desk,
            |doc| std::mem::take(&mut doc.name),
            |doc| std::mem::take(&mut doc.name),
        );
        // The copy has every word of a draft with no name, and of one with an unfinished input.
        // No reader takes either for a note.
        let key = editor.doc(&mut desk, |doc| doc.key, |doc| doc.key);
        let copy = |desk: &mut Desk, field: &str, words: &str, line: &str| {
            desk.page
                .type_in(&key.to_string(), field, Some(words.into()));
            let copy = desk.page.disk_views().remove(0).1.copy_text();
            assert!(
                copy.contains("My words") && copy.contains(line),
                "{editor:?}: {copy}"
            );
            assert!(Entry::parse(path, &copy).is_err(), "{editor:?}: {copy}");
            desk.page.type_in(&key.to_string(), field, None);
        };
        let line = "Loot, not added — An ivory token";
        copy(&mut desk, "loot", "An ivory token", line);
        copy(&mut desk, "quantity", r#"{"Ok":2}"#, "Loot quantity — 2");
        let incomplete = desk.page.disk_views().remove(0).1;
        assert!(
            incomplete.differences.is_err() && incomplete.draft.ends_with("My words"),
            "{editor:?}: {incomplete:?}"
        );
        editor.doc(
            &mut desk,
            |doc| doc.name.clone_from(&name),
            |doc| doc.name.clone_from(&name),
        );
        let roll = crate::loot_editor::Roll {
            wrong: Some("2x".into()),
            ..Default::default()
        };
        let roll = serde_json::to_string(&roll).unwrap();
        copy(&mut desk, ROLL, &roll, "Loot rolls — 2x");
        let key = editor.rows(&mut desk)[0].clone();
        desk.page
            .type_in(&key, "effect", Some("  Mist at dawn  ".into()));
        let copy = desk.page.disk_views().remove(0).1.draft;
        assert!(
            copy.contains("  Mist at dawn  ") && copy.ends_with("My words"),
            "{editor:?}: {copy}"
        );
        desk.page.type_in(&key, "effect", None);

        // The file changes again under the open comparison: that text is shown first too.
        let later = outside.replace("[DM]", "[DM, late]");
        desk.write(path, &later);
        desk.page.disk_choice(id, true);
        assert_eq!(desk.text(path), later, "{editor:?}: the later words stay");
        assert!(!desk.page.disk_views().is_empty());
        desk.page.disk_choice(id, true);
        let saved = desk.text(path);
        assert!(saved.contains("[DM, late]") && saved.contains("My words"));
        assert!(desk.page.disk_views().is_empty() && !desk.page.encounter_dirty());

        // The other choice takes the file, and leaves the draft to Undo.
        let theirs = saved.replace("My words", "Their words");
        desk.write(path, &saved.replace("My words", "The first outside edit"));
        editor.edit(&mut desk, "My later words");
        if editor == Editor::Owned {
            desk.draft().name = "Pit".into();
        } else if editor == Editor::Encounter {
            desk.group().notes.loaded("Guard the gate.");
        }
        assert!(!desk.page.save());
        let rows = editor.rows(&mut desk);
        desk.page.remove_row(&rows[0]);
        let old = |act: &acts::Act<_>| act.undo.as_deref() == Some(editor.undo_scout());
        let removed = desk.page.row_results().find(|act| old(act)).unwrap().id;
        desk.write(path, &theirs);
        desk.page.disk_choice(id, false);
        assert_eq!(
            editor.words(&mut desk),
            "My later words",
            "{editor:?}: unseen file"
        );
        let view = desk.page.disk_views().remove(0).1;
        assert_eq!(view.disk, Some((path.to_owned(), theirs.clone())));
        assert_eq!(desk.text(path), theirs);
        assert!(desk.page.row_results().any(old));
        desk.page.disk_choice(id, false);
        assert_eq!(editor.words(&mut desk), "Their words", "{editor:?}");
        if editor == Editor::Encounter {
            assert_eq!(desk.group_names(), ["Rivals"]);
            assert_eq!(desk.group().notes.as_str(), "Guard the gate.");
            desk.group().notes.loaded("Watch the road.");
            desk.page.end_discards();
        }
        // The Undo of a row belongs to the draft that it was removed from.
        assert_eq!(editor.rows(&mut desk).len(), rows.len());
        assert!(!desk.page.row_results().any(old));
        if editor == Editor::Owned {
            // A click sent before the reload cannot act on the new rows.
            assert!(acts::undo(&mut desk.page, |page| &mut page.open.row_acts, removed).is_some());
            assert_eq!(editor.rows(&mut desk).len(), rows.len());
            assert_eq!(desk.draft().name, "Pit", "only the group is read again");
            desk.page.back();
            desk.open(ARENA);
            assert_eq!(editor.words(&mut desk), "Their words");
        }
        let name = editor.doc(&mut desk, |doc| doc.name.clone(), |doc| doc.name.clone());
        let label = format!("Undo discard of {name}");
        editor.edit(&mut desk, "Newer draft");
        assert!(desk.undo(&label).is_some(), "{editor:?}: a newer draft");
        assert_eq!(editor.words(&mut desk), "Newer draft");
        editor.edit(&mut desk, "Their words");
        let stranger = theirs.replace(&id.to_string(), &Uuid::new_v4().to_string());
        desk.write(path, &stranger);
        assert!(desk.undo(&label).is_some(), "{editor:?}: wrong file");
        assert_eq!(desk.text(path), stranger);
        assert_eq!(editor.words(&mut desk), "Their words");
        let theirs = theirs.replace("Their words", "After sync");
        desk.write(path, &theirs);
        assert_eq!(desk.undo(&label), None);
        assert_eq!(editor.words(&mut desk), "My later words", "{editor:?}");
        let (restored, view) = desk.page.disk_views().remove(0);
        assert_eq!(restored, id);
        assert_eq!(view.disk, Some((path.to_owned(), theirs.clone())));
        if editor == Editor::Encounter {
            assert_eq!(desk.group().notes.as_str(), "Watch the road.");
        }
        assert_eq!(desk.undo(editor.undo_scout()), None, "{editor:?}");
        assert_eq!(editor.rows(&mut desk), rows, "{editor:?}");
        assert_eq!(desk.text(path), theirs, "nothing was written");
        assert!(!desk.page.save(), "{editor:?}: still a conflict");
        assert_eq!(desk.text(path), theirs);
        // A restored draft in the list takes the place of the latest synced note.
        if editor != Editor::Owned {
            desk.page.back();
            desk.read();
            let ledger = desk.ledger();
            let found = desk.page.find_rows(&ledger, "later words");
            assert_eq!(found.len(), 1, "{editor:?}: find the restored draft");
            let row = &ledger.rows[*found.keys().next().unwrap()];
            assert_eq!(row.listed(), Some(Listed::Note(id)));
            assert_eq!(desk.page.row_notes(row), Some("My later words"));
            assert!(desk.page.find_rows(&ledger, "after sync").is_empty());
            assert_eq!(desk.text(path), theirs);
        }
    }
}

#[test]
fn redo_discard_keeps_clean_group_history_with_the_draft() {
    let mut desk = Desk::arena();
    let removed = remove_guard_from_rivals(&mut desk, Roster::Encounter);
    desk.draft().notes.loaded("Hold the line.");
    desk.page.discard();
    assert_eq!(desk.undo("Undo discard of Arena"), None);
    desk.page.read_owned_groups();
    assert_eq!(desk.draft().notes.as_str(), "Hold the line.");
    assert_eq!(desk.redo_ledger(), None);
    assert_eq!(desk.draft().notes.as_str(), "");
    assert_eq!(desk.undo("Undo discard of Arena"), None);
    assert_eq!(desk.back(), None);
    assert_eq!(desk.group().rows[1], removed);
}

#[test]
fn redo_take_disk_after_a_group_returns_uses_the_checked_version() {
    let mut desk = Desk::arena();
    let id = desk.group().id;
    desk.group().notes.loaded("Draft for Rivals.");
    desk.draft().notes.loaded("Other work.");
    let outside = format!("{}\nWord from outside.\n", desk.text(RIVALS));
    desk.write(RIVALS, &outside);
    desk.refuses();
    desk.page.disk_choice(id, false);
    assert!(desk.group().notes.as_str().contains("Word from outside."));
    desk.page.back();
    desk.remove(RIVALS);
    assert_eq!(desk.undo("Undo discard of Rivals"), None);
    assert_eq!(desk.group().notes.as_str(), "Draft for Rivals.");
    desk.write(RIVALS, &outside);
    assert_eq!(desk.redo_ledger(), None);
    assert_eq!(desk.draft().notes.as_str(), "Other work.");
    let card = desk.page.group(id).expect("the checked group came back");
    assert!(card.notes.as_str().contains("Word from outside."));
    assert_eq!(desk.text(RIVALS), outside);
}

#[test]
fn redo_take_disk_rechecks_only_the_chosen_note_and_keeps_its_row_history() {
    let mut desk = Desk::arena();
    let id = desk.group().id;
    let row = desk.group().rows[0].key.clone();
    desk.draft().add_to = Some(id);
    desk.page.add_creature(Roster::Encounter, desk.guard, true);
    desk.page.type_in(&row, "effect", Some("Unfinished".into()));
    desk.page.remove_row(&row);
    desk.group().notes.loaded("Wait here.");
    let outside = desk.text(RIVALS).replace("splat_schema:", TAGGED);
    desk.write(RIVALS, &outside);
    desk.refuses();
    desk.page.disk_choice(id, false);
    assert_eq!(desk.group().notes.as_str(), "");
    let undo = "Undo discard of Rivals";
    assert_eq!(desk.undo(undo), None);
    assert_eq!(desk.group().notes.as_str(), "Wait here.");
    desk.draft().notes.loaded("Other work.");
    desk.page.end_discards();
    assert_eq!(desk.redo_ledger(), None);
    assert_eq!(desk.draft().notes.as_str(), "Other work.");
    assert_eq!(desk.group().notes.as_str(), "");
    assert_eq!(desk.text(RIVALS), outside);
    assert_eq!(desk.undo(undo), None);
    let newer = format!("{outside}New words on disk.");
    desk.write(RIVALS, &newer);
    assert!(desk.redo_ledger().is_some_and(|why| why.contains(RIVALS)));
    assert_eq!(desk.text(RIVALS), newer);
    assert_eq!(desk.draft().notes.as_str(), "Other work.");
    assert_eq!(desk.group().notes.as_str(), "Wait here.");
    assert_eq!(
        desk.undo("Undo remove Scout (row 1 of 2) · Campaign · Enemies · Rivals"),
        None
    );
    assert_eq!(desk.page.typed(&row, "effect"), Some("Unfinished"));
}

#[test]
fn a_draft_follows_its_file_and_never_takes_another() {
    for editor in EDITORS {
        let (mut desk, path) = editor.open();
        let id = editor.id(&mut desk);
        let at = |desk: &mut Desk| editor.doc(desk, |doc| doc.path.clone(), |doc| doc.path.clone());
        // A moved file takes the save.
        desk.rename(path, "Moved.md");
        editor.edit(&mut desk, "My words");
        assert!(desk.page.save(), "{editor:?}");
        assert_eq!(at(&mut desk), "Moved.md");
        assert!(!desk.holds(path) && desk.text("Moved.md").contains("My words"));

        // Moved and changed at once: the comparison names the new path.
        let outside = desk.text("Moved.md").replace("splat_schema:", TAGGED);
        desk.remove("Moved.md");
        desk.write(path, &outside);
        editor.edit(&mut desk, "Again");
        assert!(!desk.page.save());
        assert_eq!(at(&mut desk), path);
        assert_eq!(desk.page.disk_views()[0].1.disk.as_ref().unwrap().0, path);
        for (from, to) in [(path, "Moved.md"), ("Moved.md", path)] {
            desk.rename(from, to);
            desk.page.disk_choice(id, false);
            assert_eq!(editor.words(&mut desk), "Again", "{editor:?}: moved again");
            assert_eq!(at(&mut desk), to);
            let view = desk.page.disk_views().remove(0).1;
            assert_eq!(view.disk, Some((to.to_owned(), outside.clone())));
        }
        desk.page.disk_choice(id, true);
        assert!(desk.text(path).contains("Again") && desk.text(path).contains(TAGGED));

        // A sync copy with the same identity, also one that does not parse: both files stay.
        let copies = [
            desk.text(path),
            format!("---\nsplat_id: {id}\nsplat_name: [broken\n---\n"),
        ];
        for copy in copies {
            desk.write("Copy.md", &copy);
            let before = desk.text(path);
            editor.edit(&mut desk, "Over a copy");
            assert!(!desk.page.save(), "{editor:?}");
            assert_eq!(desk.text(path), before);
            let facts = desk.page.disk_views()[0].1.facts.join(" ");
            assert!(facts.contains("Copy.md"), "{facts}");
            desk.page.disk_choice(id, true);
            assert!(desk.text(path).contains("Over a copy"), "{editor:?}");
            assert_eq!(desk.text("Copy.md"), copy);
            desk.remove("Copy.md");
            editor.edit(&mut desk, "After it");
            assert!(desk.page.save());
        }

        // Another note took the path. No choice may write over it.
        let mine = desk.text(path);
        let stranger = mine.replace(&id.to_string(), &Uuid::new_v4().to_string());
        desk.write(path, &stranger);
        editor.edit(&mut desk, "Mine");
        assert!(!desk.page.save());
        assert!(desk.page.disk_views().is_empty());
        desk.page.disk_choice(id, true);
        assert_eq!(desk.text(path), stranger, "{editor:?}");
        assert_eq!(editor.words(&mut desk), "Mine");

        // The file returns, then goes away after the clean editor closed.
        desk.write(path, &(mine + "\nAn update.\n"));
        desk.refuses();
        let name = editor.doc(&mut desk, |doc| doc.name.clone(), |doc| doc.name.clone());
        desk.page.disk_choice(id, false);
        desk.page.back();
        desk.remove(path);
        assert_eq!(desk.undo(&format!("Undo discard of {name}")), None);
        assert_eq!(editor.words(&mut desk), "Mine");
        let (restored, view) = desk.page.disk_views().remove(0);
        assert_eq!(restored, id);
        assert_eq!(view.disk, None);
        assert!(!desk.holds(path), "Undo keeps the file absent");
    }
}

#[test]
fn a_draft_whose_file_is_gone_can_be_saved_again_or_removed_with_undo() {
    let mut desk = Desk::arena();
    let id = desk.draft().id;
    let original = desk.text(ARENA);
    desk.remove(ARENA);
    desk.draft().name = "Unwritten".into();
    desk.group().notes.loaded("Guard the gate.");
    desk.page.save();
    desk.page.disk_choice(id, false);
    assert!(desk.page.save_error().unwrap().contains("Restore"));
    assert_eq!(desk.group().notes.as_str(), "Guard the gate.");
    desk.write(ARENA, &original);
    desk.page.disk_choice(id, true);
    assert!(
        desk.page
            .disk_views()
            .first()
            .is_some_and(|(_, view)| view.disk.is_some())
            && !desk.holds("Encounters/Unwritten.md")
            && desk.text(ARENA) == original,
        "a restored file needs a new choice"
    );
    for editor in EDITORS {
        for (keep, returned) in [(true, false), (false, false), (false, true)] {
            let (mut desk, path) = editor.open();
            let id = editor.id(&mut desk);
            let name = editor.doc(&mut desk, |doc| doc.name.clone(), |doc| doc.name.clone());
            let original = desk.text(path);
            desk.remove(path);
            editor.edit(&mut desk, "My words");
            assert!(!desk.page.save(), "{editor:?}");
            let view = desk.page.disk_views().remove(0).1;
            assert_eq!(view.disk, None);
            assert!(!desk.holds(path), "a save asks first");
            if !keep {
                desk.write(path, &original);
                desk.page.disk_choice(id, false);
                assert!(desk.page.editor_open(), "{editor:?}: the file came back");
                assert_eq!(editor.words(&mut desk), "My words");
                let view = desk.page.disk_views().remove(0).1;
                assert_eq!(view.disk, Some((path.to_owned(), original.clone())));
                desk.remove(path);
                desk.page.disk_choice(id, false);
                assert_eq!(editor.words(&mut desk), "My words");
                assert!(desk.page.disk_views().remove(0).1.disk.is_none());
            }
            desk.page.disk_choice(id, keep);
            if keep {
                assert!(desk.text(path).contains("My words"), "{editor:?}");
                continue;
            }
            assert!(!desk.holds(path));
            match editor {
                Editor::Owned => {
                    assert!(desk.draft().groups.is_empty());
                    desk.draft().name = "Pit".into();
                    if !returned {
                        desk.page.start_owned_group(None);
                        desk.group().name = "Later".into();
                    }
                }
                _ => assert!(!desk.page.editor_open()),
            }
            if returned {
                desk.write(path, &original);
            }
            assert_eq!(desk.undo(&format!("Undo remove {name}")), None);
            if editor == Editor::Owned && !returned {
                assert_eq!(desk.group_names(), ["Rivals", "Later"]);
            }
            assert_eq!(editor.words(&mut desk), "My words");
            if editor == Editor::Owned {
                assert_eq!(desk.draft().name, "Pit", "the other edit stays");
            }
            if returned {
                assert_eq!(desk.text(path), original, "Undo keeps the returned file");
            } else {
                assert!(!desk.holds(path), "Undo writes nothing");
            }
        }
    }
}

#[test]
fn a_removed_middle_group_keeps_its_place_through_save_and_recovery() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    enum Return {
        Restart,
        Open,
        Reopen,
        ParkClean,
        ParkEdited,
        Discard,
    }
    use Return::*;
    for route in [Restart, Open, Reopen, ParkClean, ParkEdited, Discard] {
        let mut desk = Desk::arena();
        for name in ["Second", "Third"] {
            desk.page.start_owned_group(None);
            desk.page.add_creature(Roster::Encounter, desk.scout, true);
            desk.draft().groups.last_mut().unwrap().name = name.into();
        }
        desk.saves();
        let middle = &mut desk.draft().groups[1];
        let edited = !matches!(route, ParkClean);
        let original = middle.notes.as_str().to_owned();
        if edited {
            middle.notes.loaded("Wait for the signal.");
        }
        let id = middle.id;
        if matches!(route, Discard) {
            let path = middle.path.clone();
            desk.remove(&path);
            desk.refuses();
            desk.page.disk_choice(id, false);
            desk.page.leave();
            desk.read();
            desk.open(ARENA);
            assert_eq!(desk.group_names(), ["Rivals", "Third"]);
            desk.page.start_owned_group(None);
            desk.draft().groups.last_mut().unwrap().name = "Later".into();
            desk.page.end_discards();
            assert_eq!(desk.undo("Undo remove Second"), None);
            assert_eq!(desk.group_names(), ["Rivals", "Second", "Third", "Later"]);
            assert_eq!(
                desk.page.group(id).unwrap().notes.as_str(),
                "Wait for the signal."
            );
            assert!(!desk.holds(&path));
            continue;
        }
        desk.page.delete_owned(id);
        if matches!(route, Reopen) {
            let first = desk.group().id;
            desk.page.delete_owned(first);
        }
        desk.draft().notes.loaded("Watch the west gate.");
        if !matches!(route, Restart) {
            let home = tempfile::tempdir().unwrap();
            set_test_trash(TestTrash {
                data: Some(home.path().into()),
                top: None,
            });
            desk.saves();
            set_test_trash(Default::default());
            if matches!(route, Reopen) {
                desk.page.new_group();
                desk.read();
                desk.open(ARENA);
                assert_eq!(desk.group_names(), ["Third"]);
            } else {
                assert_eq!(desk.group_names(), ["Rivals", "Third"]);
            }
            let parked = matches!(route, ParkClean | ParkEdited);
            if parked {
                desk.page.leave();
                desk.read();
                desk.open(ARENA);
                assert_eq!(desk.group_names(), ["Rivals", "Third"]);
                desk.draft().notes.loaded("The west gate is locked.");
                desk.page.leave();
            }
            assert_eq!(desk.undo("Undo delete group Second"), None);
            if parked {
                assert!(!desk.page.editor_open());
                desk.read();
                desk.open(ARENA);
            }
            if matches!(route, Reopen) {
                assert_eq!(desk.group_names(), ["Second", "Third"]);
                assert_eq!(desk.undo("Undo delete group Rivals"), None);
            }
        } else {
            let mut drafts = Drafts::new(Some(desk.active.id));
            desk.restart(&mut drafts);
            desk.page.read_owned_groups();
        }
        assert_eq!(desk.group_names(), ["Rivals", "Second", "Third"]);
        assert_eq!(
            desk.page.group(id).unwrap().notes.as_str(),
            if edited {
                "Wait for the signal."
            } else {
                &original
            }
        );
        let notes = match route {
            ParkClean | ParkEdited => "The west gate is locked.",
            _ => "Watch the west gate.",
        };
        assert_eq!(desk.draft().notes.as_str(), notes);
    }
}

#[test]
fn a_deleted_group_goes_with_the_save_and_only_its_own_file() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    let home = tempfile::tempdir().unwrap();
    set_test_trash(TestTrash {
        data: Some(home.path().into()),
        top: None,
    });
    // Undo restores both the saved group and its draft. Either can be Owl's last roster.
    for (on_disk, in_draft) in [(true, true), (true, false), (false, true)] {
        let mut desk = Desk::arena();
        let group = desk.group().id;
        desk.page.new_creature();
        desk.save_owl();
        let owl = desk.group().rows[1].clone();
        if on_disk {
            desk.saves();
        }
        if !in_draft {
            desk.page.remove_row(&owl.key);
        }
        let original = desk.text(RIVALS);
        desk.page.delete_owned(group);
        if !on_disk && in_draft {
            let id = owl.creature.as_ref().unwrap().id.unwrap().to_string();
            assert!(
                desk.page
                    .draft_uses()
                    .iter()
                    .any(|draft| draft.path == RIVALS && draft.words.contains(&id)),
                "the queued group can recover its unsaved row"
            );
        }
        desk.saves();
        assert!(!desk.holds(RIVALS));
        desk.draft().notes.loaded("Keep the gate shut.");
        let kept = desk
            .page
            .draft_uses_creature(owl.creature.as_ref().unwrap().id.unwrap());
        let why = desk.undo("Undo make creature Owl");
        assert_eq!(desk.undo("Undo delete group Rivals"), None);
        assert_eq!(desk.text(RIVALS), original);
        if on_disk && in_draft {
            assert!(desk.page.set_typed(&owl.key, ROLL, Some("silver".into())));
        }
        assert_eq!(desk.redo_ledger(), None);
        assert!(!desk.holds(RIVALS));
        assert!(desk.draft().groups.is_empty());
        assert_eq!(desk.draft().notes.as_str(), "Keep the gate shut.");
        assert_eq!(desk.undo("Undo delete group Rivals"), None);
        assert_eq!(desk.text(RIVALS), original);
        assert_eq!(desk.draft().notes.as_str(), "Keep the gate shut.");
        if on_disk && in_draft {
            assert_eq!(desk.page.typed(&owl.key, ROLL), Some("silver"));
        }
        assert!(
            why.is_some() && desk.holds("Creatures/Owl.md"),
            "the restored group needs Owl"
        );
        assert!(
            kept.is_some_and(|why| why.contains("Undo delete group Rivals")),
            "Library Undo must name the same action"
        );
        if in_draft {
            assert_eq!(desk.page.row(&owl.key), Some(&owl));
            assert_eq!(
                desk.page
                    .row(&owl.key)
                    .unwrap()
                    .name(desk.page.snapshot.as_ref().unwrap()),
                "Owl"
            );
            desk.page.remove_row(&owl.key);
        }
        desk.saves();
        assert_eq!(desk.undo("Undo make creature Owl"), None);
    }
    set_test_trash(Default::default());

    for undo_reload in [false, true] {
        let mut desk = Desk::arena();
        let (arena, group) = (desk.draft().id, desk.group().id);
        let original = desk.text(RIVALS);
        desk.page.delete_owned(group);
        desk.page.rename("Pit");
        desk.write(ARENA, &desk.text(ARENA).replace("splat_schema:", TAGGED));
        desk.refuses();
        desk.page.disk_choice(arena, false);
        assert_eq!(desk.draft().name, "Arena");
        if undo_reload {
            assert_eq!(desk.undo("Undo discard of Pit"), None);
            assert_eq!(desk.draft().name, "Pit");
        }
        assert!(
            desk.page.row_results().any(|act| {
                act.words == "Save to delete the group file for “Rivals”."
                    && act.undo.as_deref() == Some("Undo delete group Rivals")
            }),
            "the pending deletion must stay visible"
        );
        assert_eq!(desk.undo("Undo delete group Rivals"), None);
        assert_eq!(desk.group().id, group);
        if undo_reload {
            desk.page.disk_choice(arena, true);
        } else {
            desk.saves();
        }
        assert!(!desk.page.encounter_dirty());
        assert_eq!(desk.text(RIVALS), original);
    }

    let mut desk = Desk::arena();
    let (id, original) = (desk.group().id, desk.text(RIVALS));
    desk.group().notes.loaded("Arrive at night.");
    desk.page.delete_owned(id);
    assert!(desk.holds(RIVALS), "the file goes with the save");
    // A sync copy: which file to delete is not clear.
    desk.write("Copy.md", &original);
    desk.draft().name = "Pit".into();
    desk.refuses();
    assert_eq!(
        [desk.text(RIVALS), desk.text("Copy.md")],
        [original.clone(), original.clone()]
    );
    assert_eq!(desk.undo("Undo delete group Rivals"), None);
    assert_eq!(desk.group().notes.as_str(), "Arrive at night.");
    assert_eq!(desk.draft().name, "Pit", "the other edit stays");
    desk.remove("Copy.md");
    // A change, or another group at the path, is not deleted either.
    desk.page.delete_owned(id);
    let stranger = original.replace(&id.to_string(), &Uuid::new_v4().to_string());
    for text in [original.clone() + "\nBy hand.\n", stranger] {
        desk.write(RIVALS, &text);
        desk.refuses();
        assert!(desk.page.save_error().unwrap().contains("Rivals.md"));
        assert_eq!(desk.text(RIVALS), text);
        assert!(!desk.text(ARENA).contains("Pit"), "no part of the save ran");
    }
    desk.write(RIVALS, &original);
    let home = tempfile::tempdir().unwrap();
    set_test_trash(TestTrash {
        data: Some(home.path().into()),
        top: None,
    });
    desk.saves();
    set_test_trash(Default::default());
    assert!(!desk.holds(RIVALS) && desk.text(ARENA).contains("splat_name: Pit"));
    let trashed = home.path().join("Trash/files/Rivals.md");
    assert!(trashed.is_file(), "the group must go to Trash with Save");
    assert_eq!(fs::read_to_string(&trashed).unwrap(), original);
    let saved = desk.text(ARENA);
    desk.draft().notes.loaded("A new plan.");
    for (other, words) in [(RIVALS, "Another file"), ("Moved.md", original.as_str())] {
        desk.write(other, words);
        assert!(desk.undo("Undo delete group Rivals").is_some(), "{other}");
        assert_eq!(desk.text(other), words);
        assert!(desk.draft().groups.is_empty());
        desk.remove(other);
    }
    assert_eq!(desk.undo("Undo delete group Rivals"), None);
    assert_eq!(desk.text(ARENA), saved);
    assert_eq!(desk.draft().notes.as_str(), "A new plan.");
    assert_eq!(desk.text(RIVALS), original);
    assert_eq!(desk.group().notes.as_str(), "Arrive at night.");
    assert!(!trashed.exists());
    desk.saves();
    assert!(desk.text(RIVALS).contains("Arrive at night."));
    assert!(desk.text(ARENA).contains("A new plan."));
    // A write that failed belongs to its note. Another editor does not say it.
    save::FAIL_NEXT_WRITE.set(Some("The disk is full.".into()));
    desk.draft().name = "Arena".into();
    desk.refuses();
    assert_eq!(desk.page.save_error(), Some("The disk is full."));
    // It stays while the note waits, and a read of the folder does not end it.
    let arena = desk.draft().id;
    desk.page.new_group();
    desk.read();
    let ledger = desk.ledger();
    let waits = ledger
        .rows
        .iter()
        .find(|row| row.id == format!("draft:{arena}"))
        .unwrap();
    assert_eq!(
        waits.detail(),
        "Draft · Not saved",
        "the file did not change"
    );
    assert!(desk.page.resume_draft(arena));
    assert_eq!(desk.page.save_error(), Some("The disk is full."));
    // The file of a draft that waits no longer names its note, and then has its words again.
    desk.saves();
    desk.draft().name = "Fort".into();
    let text = desk.text(ARENA);
    for (words, error) in [("No note.", true), (&*text, false)] {
        desk.write(ARENA, words);
        desk.page.new_group();
        desk.read();
        assert!(desk.page.resume_draft(arena));
        let said = desk.page.save_error();
        assert_eq!(said.is_some(), error, "{said:?}");
    }
    desk.draft().name = "Pit".into();
    desk.page.new_group();
    assert_eq!(desk.page.save_error(), None);
}

#[test]
fn a_group_undo_after_overwrite_returns_only_that_group_to_a_parked_draft() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    let home = tempfile::tempdir().unwrap();
    let mut desk = Desk::arena();
    let (parent, first) = (desk.draft().id, desk.group().id);
    desk.page.start_owned_group(None);
    desk.page.add_creature(Roster::Encounter, desk.scout, true);
    desk.draft().groups[1].name = "Later".into();
    let second = desk.draft().groups[1].id;
    desk.saves();
    let later = "Encounter Groups/Later.md";
    let original = desk.text(later);
    desk.page
        .edit_group(second, |group| group.name = "Rivals".into());
    desk.page.delete_owned(first);
    desk.page.delete_owned(second);
    for path in [RIVALS, later] {
        let label = format!("Undo delete group Rivals · {path}");
        assert!(
            desk.page.row_results().any(|act| {
                act.words == format!("Save to delete the group file for “Rivals · {path}”.")
                    && act.undo.as_ref() == Some(&label)
            }),
            "{label}"
        );
    }
    assert_eq!(
        desk.undo(&format!("Undo delete group Rivals · {RIVALS}")),
        None
    );
    assert_eq!(desk.group().id, first);
    assert_eq!(desk.draft().deleted[0].id, second);
    assert_eq!(
        desk.undo(&format!("Undo delete group Rivals · {later}")),
        None
    );
    desk.page
        .edit_group(second, |group| group.name = "Later".into());
    desk.group().notes.loaded("Bring the torch.");
    desk.draft().groups[1].notes.loaded("After dark.");
    desk.page.delete_owned(first);
    desk.page.delete_owned(second);
    for name in ["Rivals", "Later"] {
        let label = format!("Undo delete group {name}");
        assert!(
            desk.page.row_results().any(|act| {
                act.words == format!("Save to delete the group file for “{name}”.")
                    && act.undo.as_ref() == Some(&label)
            }),
            "{name} has its own pending result and Undo"
        );
    }
    desk.page.rename("Pit");
    desk.write(ARENA, &desk.text(ARENA).replace("splat_schema:", TAGGED));
    desk.refuses();
    set_test_trash(TestTrash {
        data: Some(home.path().into()),
        top: None,
    });
    desk.page.disk_choice(parent, true);
    set_test_trash(Default::default());
    assert!(!desk.holds(RIVALS) && !desk.holds(later));
    let saved = desk.text(ARENA);
    assert!(saved.contains("Pit") && saved.contains(TAGGED));
    assert!(home.path().join("Trash/files/Rivals.md").exists());
    assert!(home.path().join("Trash/files/Later.md").exists());
    desk.draft().notes.loaded("An unrelated draft.");
    desk.page.new_group();
    desk.alone().name = "Another".into();
    assert_eq!(desk.undo("Undo delete group Later"), None);
    assert_eq!(desk.alone().name, "Another");
    assert_eq!(desk.text(later), original);
    assert!(!desk.holds(RIVALS));
    set_test_trash(TestTrash {
        data: Some(home.path().into()),
        top: None,
    });
    assert_eq!(desk.redo_ledger(), None);
    assert!(!desk.holds(later));
    assert_eq!(desk.alone().name, "Another");
    assert_eq!(desk.undo("Undo delete group Later"), None);
    set_test_trash(Default::default());
    assert!(desk.page.resume_draft(parent));
    assert_eq!(desk.group_names(), ["Later"]);
    assert_eq!(desk.group().notes.as_str(), "After dark.");
    assert_eq!(desk.draft().notes.as_str(), "An unrelated draft.");
    assert_eq!(desk.undo("Undo delete group Rivals"), None);
    assert_eq!(
        desk.page.group(first).unwrap().notes.as_str(),
        "Bring the torch."
    );
    assert_eq!(desk.text(ARENA), saved);

    // The original draft could be removed again. A later edit cannot.
    let rivals = desk.text(RIVALS);
    let card = desk.page.group_mut(first).unwrap();
    card.notes.loaded("Bring two torches.");
    assert!(
        desk.redo_ledger()
            .is_some_and(|why| why.contains(RIVALS) && why.contains("other edits"))
    );
    assert_eq!(desk.text(RIVALS), rivals);
    assert_eq!(
        desk.page.group(first).unwrap().notes.as_str(),
        "Bring two torches."
    );
    assert_eq!(
        desk.page.group(second).unwrap().notes.as_str(),
        "After dark."
    );
    assert_eq!(desk.draft().notes.as_str(), "An unrelated draft.");
}

#[test]
fn a_broken_group_stops_only_itself() {
    let mut desk = Desk::new();
    let scout = desk.scout;
    desk.page.new_encounter();
    desk.draft().name = "Arena".into();
    for name in ["A", "B", "C", "D", "E", "F"] {
        desk.page.start_owned_group(None);
        desk.draft().groups.last_mut().unwrap().name = name.into();
        desk.page.add_creature(Roster::Encounter, scout, true);
    }
    desk.saves();
    desk.read();
    let own = desk.draft().id;
    let path = |name: &str| format!("Encounter Groups/{name}.md");
    // After the list was read: moved, broken, another group’s bytes, a hand edit, a new owner.
    desk.rename(&path("A"), "Moved.md");
    let broken = "---\nsplat_id: [broken\n---\n";
    desk.write(&path("B"), broken);
    let other = desk.text(&path("E"));
    desk.write(&path("C"), &other);
    let hand = desk.text(&path("D")) + "\nBy hand.\n";
    desk.write(&path("D"), &hand);
    let moved = desk
        .text(&path("F"))
        .replace(&own.to_string(), &Uuid::new_v4().to_string());
    desk.write(&path("F"), &moved);
    desk.open(ARENA);
    assert_eq!(desk.group_names(), ["D", "E"]);
    let faults = desk.draft().group_faults.join("\n");
    for name in ["A", "B", "C", "F"] {
        assert!(faults.contains(&path(name)), "{name}: {faults}");
    }
    desk.group().name = "Ready".into();
    desk.saves();
    assert_eq!(desk.text(&path("B")), broken);
    assert_eq!(
        [desk.text(&path("C")), desk.text(&path("F"))],
        [other, moved]
    );
    assert!(!desk.holds(&path("A")));
    let saved = desk.text(&path("D"));
    assert!(saved.contains("splat_name: Ready") && saved.contains("By hand."));
}

fn map(text: &str) -> Mapping {
    serde_yaml_ng::from_str(text).unwrap()
}

#[test]
fn a_draft_with_a_fault_writes_nothing_and_says_where() {
    type Spoil = fn(&mut Desk);
    let faults: [(&str, Spoil); 14] = [
        ("Row 3 (Scout) shares its identity", |desk| {
            let copy = desk.draft().rows[0].clone();
            desk.draft().rows.push(copy);
        }),
        (
            "Row 1 (Scout): its starting HP must be a whole number, 0 or more.",
            |desk| {
                desk.draft().rows[0].initial = map("{hp: -1}");
            },
        ),
        (
            "Row 2 (Guard): its side is not in this encounter.",
            |desk| {
                desk.draft().rows[1].side = "missing".into();
            },
        ),
        ("Row 2 (Guard): unknown override level", |desk| {
            desk.draft().rows[1].overrides = map("{level: 3}");
        }),
        (
            "Row 1 (Scout): starting HP 9 is above the changed maximum of 5.",
            |desk| {
                desk.draft().rows[0].overrides = map("{max_hp: {set: 5}}");
                desk.draft().rows[0].initial = map("{hp: 9}");
            },
        ),
        ("Enter an encounter name.", |desk| {
            desk.draft().name = " ".into()
        }),
        ("Row 2 (Guard): Correct the count before saving.", |desk| {
            let key = desk.keys()[1].clone();
            desk.page.set_count(&key, &Err("2d".into()));
        }),
        (
            "Choose a replacement for the Guard row before you save or start a fight.",
            |desk| {
                desk.remove("Guard.md");
                desk.read();
            },
        ),
        ("Add a creature to Rivals first.", |desk| {
            desk.group().rows.clear()
        }),
        ("Enter a group name.", |desk| desk.group().name.clear()),
        (
            "Group Rivals: Enter a default side for this group.",
            |desk| {
                desk.group().more.side.clear();
            },
        ),
        ("Group Rivals: Scout: Maximum HP", |desk| {
            desk.group().rows[0].overrides = map("{max_hp: {add: -10}}");
        }),
        (
            "Group Rivals: Missing creature: Not in this campaign’s packages.",
            |desk| {
                desk.group().rows[0].creature = Some(EntryRef::id(Uuid::new_v4()));
            },
        ),
        ("Group arena: An encounter is named arena.", |desk| {
            desk.group().more.encounter = None;
            desk.group().name = "arena".into();
        }),
    ];
    for (words, spoil) in faults {
        let mut desk = Desk::arena();
        let before = [desk.text(ARENA), desk.text(RIVALS)];
        spoil(&mut desk);
        desk.draft().notes.loaded("Unsent");
        desk.refuses();
        let fault = desk.page.fault().expect(words).words;
        assert!(fault.starts_with(words), "{fault} / {words}");
        assert_eq!([desk.text(ARENA), desk.text(RIVALS)], before, "{words}");
    }

    // A new group: nothing is made, and its name must be its own.
    let mut desk = Desk::patrol();
    let scout = desk.scout;
    desk.page.new_group();
    desk.alone().name = " PATROL ".into();
    desk.page.add_creature(Roster::Group, scout, true);
    assert!(!desk.page.save());
    let words = desk.page.fault().unwrap().words;
    assert!(words.starts_with("Another group is named PATROL."));
    let folder = desk.dir.path().join("Encounter Groups");
    assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
    desk.alone().name = "Relief".into();
    assert!(desk.page.fault().is_none(), "the correction ends it");

    // A saved row that its creature's file makes wrong is named when it opens.
    let mut desk = Desk::arena();
    desk.draft().rows[1].overrides = map("{max_hp: {add: -5}}");
    desk.saves();
    let guard = desk.text("Guard.md");
    let weak = guard.replace("| Hit Points | 10 |", "| Hit Points | 5 |");
    desk.write("Guard.md", &weak);
    desk.read();
    desk.open(ARENA);
    let fault = desk.page.fault().expect("no hit points are left");
    assert!(fault.words.starts_with("Row 2 (Guard)"), "{}", fault.words);
    assert_eq!(fault.at, check::At::Row(desk.keys()[1].clone()));
}

#[test]
fn a_new_note_takes_a_free_name_in_the_folder_of_campaign_md() {
    let mut desk = Desk::new();
    let (scout, active, manifest) = (desk.scout, desk.active.clone(), desk.text("Campaign.md"));
    let folder = |desk: &mut Desk, value: &str| {
        let fields = format!("splat_schema: 2\nsplat_group_folder: {value}");
        desk.write(
            "Campaign.md",
            &manifest.replacen("splat_schema: 2", &fields, 1),
        );
        desk.read();
    };
    let taken = "Encounters/Bridge 2.md";
    fs::create_dir(desk.dir.path().join("Encounters")).unwrap();
    desk.write(taken, "Keep this note.");
    folder(&mut desk, "Encounters");
    desk.page.new_encounter();
    desk.draft().name = "Bridge".into();
    for _ in 0..2 {
        desk.page.start_owned_group(None);
        desk.draft().groups.last_mut().unwrap().name = "Bridge".into();
        desk.page.add_creature(Roster::Encounter, scout, true);
    }
    // Groups for any encounter need names of their own, also in one save.
    for name in ["bridge", "Élan"] {
        for (group, name) in desk.draft().groups.iter_mut().zip([name, "élan"]) {
            group.more.encounter = None;
            group.name = name.into();
        }
        desk.refuses();
        let words = desk.page.save_error().unwrap();
        assert!(words.contains("needs a name of its own"), "{words}");
        assert!(!desk.holds("Encounters/Bridge.md"));
    }
    let own = desk.draft().id;
    for group in &mut desk.draft().groups {
        group.more.encounter = Some(EntryRef::id(own));
        group.name = "Bridge".into();
    }
    desk.saves();
    let paths = desk.draft().groups.iter();
    let paths: Vec<_> = paths.map(|group| group.path.clone()).collect();
    assert_eq!(paths, ["Encounters/Bridge 3.md", "Encounters/Bridge 4.md"]);
    assert_eq!(desk.text(taken), "Keep this note.");
    // A folder that is wrong in the file is repaired with the unsaved group open.
    folder(&mut desk, "42");
    desk.page.new_group();
    desk.alone().name = "Relief".into();
    desk.page.add_creature(Roster::Group, scout, true);
    assert!(!desk.page.save());
    desk.rename("Campaign.md", "Winter.md");
    assert!(!desk.page.save());
    let why = desk.page.save_error().unwrap();
    assert!(why.contains("Winter.md"), "{why}");
    let notes = desk.page.folder_notes(CombatFolder::Groups, &active);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].words.contains("Winter.md"), "{}", notes[0].words);
    desk.rename("Winter.md", "Campaign.md");
    desk.read();
    desk.page.set_folder(CombatFolder::Groups, "Combat/Groups");
    desk.page.save_folder(CombatFolder::Groups, &active);
    assert!(desk.page.save() && desk.holds("Combat/Groups/Relief.md"));
    // A note that is saved already stays where it is.
    desk.page.set_folder(CombatFolder::Encounters, "Combat");
    desk.page.save_folder(CombatFolder::Encounters, &active);
    desk.read();
    desk.open("Encounters/Bridge.md");
    desk.draft().notes.loaded("Later");
    desk.saves();
    assert!(desk.text("Encounters/Bridge.md").contains("Later"));
    assert!(!desk.holds("Combat/Bridge.md"));
}

#[test]
fn a_fight_with_one_creature_uses_only_the_encounter_that_it_would_write() {
    let mut desk = Desk::new();
    let (active, scout) = (desk.active.clone(), desk.scout);
    let fight = crate::world::StartFight {
        name: "Scout".into(),
        creature: Some(scout),
        npc: None,
        count: 1,
    };
    let start = |desk: &mut Desk| {
        desk.page.start_fight_with(&fight, &active);
        let run = desk.page.run.take().expect("a fight");
        fs::remove_file(run.path().unwrap()).unwrap();
        let names = desk.page.saved_names();
        (run.source, names.len())
    };
    let path = "Encounters/Fight with Scout.md";
    let manifest = desk.text("Campaign.md");
    let broken = manifest.replace(
        "splat_schema: 2",
        "splat_schema: 2\nsplat_run_folder: ../Runs",
    );
    desk.write("Campaign.md", &broken);
    desk.read();
    desk.page.new_group();
    desk.alone().name = "Keep this group".into();
    desk.page.start_fight_with(&fight, &active);
    assert!(
        !desk.holds(path),
        "wrote an encounter before checking the run folder"
    );
    let why = desk.page.take_refusal().unwrap();
    assert_eq!(why, "Run folders cannot contain “..”.");
    assert_eq!(
        desk.page.unplanned_blocked(&fight).as_deref(),
        Some(why.as_str())
    );
    assert_eq!(desk.alone().name, "Keep this group");
    desk.page.discard();
    desk.write("Campaign.md", &manifest);
    desk.read();
    let first = start(&mut desk);
    assert_eq!(start(&mut desk), first, "the same encounter again");
    desk.open(path);
    let key = desk.keys()[0].clone();
    desk.page.set_count(&key, &Ok(3));
    desk.saves();
    let three = desk.text(path);
    let other = start(&mut desk);
    assert!(
        other.0 != first.0 && other.1 == 2,
        "three scouts are another fight"
    );
    assert_eq!(desk.text(path), three);
    desk.page.new_group();
    let group = desk.alone().id;
    desk.alone().name = "Keep this".into();
    let npc = crate::world::StartFight {
        name: "Stella".into(),
        creature: None,
        npc: Some(Uuid::new_v4()),
        count: 1,
    };
    desk.page.start_fight_with(&npc, &active);
    assert!(
        !desk.holds("Encounters/Fight with Stella.md"),
        "wrote an empty encounter"
    );
    assert_eq!(
        desk.page.take_refusal().as_deref(),
        Some("Add participants first.")
    );
    assert_eq!(desk.alone().id, group);
    assert_eq!(start(&mut desk), other);
    desk.page.new_from_plan(None);
    desk.page.new_group_from_plan("", Some(Uuid::new_v4()));
    assert!(desk.page.edit_from_plan(Uuid::new_v4(), None).is_err());
    assert!(desk.page.resume_draft(group));
    assert_eq!(desk.alone().name, "Keep this");
    assert!(
        desk.page.waiting.is_empty(),
        "untouched forms leave no draft"
    );

    // A blank form leaves no gap in the draft numbers when a reader creates a fight.
    let mut desk = Desk::new();
    desk.page.add_to_encounter(None, desk.guard, 1).unwrap();
    desk.page.new_encounter();
    desk.page.add_to_encounter(None, desk.scout, 1).unwrap();
    let (id, name) = desk.page.open_place().unwrap();
    assert_eq!(name, "New encounter · Draft 2");
    let result = desk.page.acts.newest_first().next().unwrap();
    assert!(result.words.contains(&name), "{}", result.words);
    desk.page.back();
    assert_eq!(desk.ledger().note(id).unwrap().name, name);

    let first = desk
        .owners("New encounter", true)
        .into_iter()
        .find(|(_, label)| label.ends_with("Draft 1"))
        .unwrap();
    assert!(desk.page.resume_draft(first.0));
    desk.page.discard();
    assert_eq!(desk.undo(&format!("Undo discard of {}", first.1)), None);
    assert_eq!(
        desk.page.open_place().unwrap(),
        first,
        "Undo changed the number"
    );
    // The second draft returns from the waiting list before the open first draft.
    let mut drafts = Drafts::new(Some(desk.active.id));
    desk.restart(&mut drafts);
    assert_eq!(
        desk.page.open_place().unwrap(),
        first,
        "restart changed the number"
    );
    desk.page.back();
    assert_eq!(desk.ledger().note(id).unwrap().name, name);
}

/// Enter in the question adds to the first encounter of the plan, also the second time. The result
/// of an add leads to the encounter, and a new one for a plan keeps its session.
#[test]
fn a_draft_keeps_its_place_in_the_plan() {
    use splat_session_records::encounters::{PlanForm, PlannedIn};
    let mut desk = Desk::arena();
    let scout = desk.scout;
    desk.page.back();
    let text = desk.text(ARENA);
    let id = note_id(&text).unwrap();
    let other = text.replace(&id.to_string(), &Uuid::from_u128(1).to_string());
    let other = other.replace("splat_name: Arena", "splat_name: Bridge");
    assert!(other.contains("splat_name: Bridge"), "{other}");
    desk.write("Encounters/Bridge.md", &other);
    desk.read();
    let session = Uuid::new_v4();
    let forms = ["Arena", "Bridge"].map(|name| PlanForm::Links(vec![name.into()]));
    let mut planned = PlannedIn::default();
    planned.put(session, 4, Path::new("Session 4.md"), forms.into());
    let planned = Revised::new(planned);
    let book = crate::timeline::Book::default();
    let places = |desk: &mut Desk| {
        let places = desk.page.add_places(&Story {
            events: &book,
            sessions: &Vec::new,
            planned: &planned,
            next: &[],
            revision: Some((book.revision(), 0, planned.revision())),
        });
        let places = places.into_iter();
        let places = places.map(|place| design::joined([place.name, place.detail]));
        places.collect::<Vec<_>>()
    };
    let plan = ["Arena", "Bridge"].map(|name| format!("{name} · Planned in Session 4"));
    assert_eq!(places(&mut desk), plan);
    desk.page.add_to_encounter(Some(id), scout, 1).unwrap();
    assert_eq!(
        places(&mut desk),
        [format!("{} · Draft", plan[0]), plan[1].clone()]
    );

    let bridge = note_id(&other).unwrap();
    desk.page.add_to_encounter(Some(bridge), scout, 1).unwrap();
    // The ids of the drafts never order them.
    for _ in 0..2 {
        desk.page.new_encounter();
        desk.page.add_creature(Roster::Encounter, scout, true);
        desk.page.back();
    }
    let twins = desk.ledger();
    let [a, b] = [0, 1].map(|at| &twins.rows[at]);
    assert_ne!(a.name, b.name, "two new drafts need different names");
    let found = desk.page.find_rows(&twins, "Draft 2");
    let hits: Vec<_> = found
        .into_iter()
        .map(|(at, by)| (twins.rows[at].name.as_str(), by))
        .collect();
    assert_eq!(hits, [("New encounter · Draft 2", FoundBy::Phrase)]);
    let choices = desk.owners("New encounter", true);
    assert_eq!(choices.len(), 2);
    assert_eq!(desk.owners("Draft 2", true), [choices[1].clone()]);
    for row in [a, b] {
        let RowKind::Draft { id, .. } = row.kind else {
            panic!("a new draft")
        };
        assert!(row.name.starts_with("New encounter"));
        assert!(!row.name.contains(&id.to_string()));
        assert!(choices.contains(&(id, row.name.clone())));
        assert!(places(&mut desk).contains(&row.name));
        assert!(desk.page.resume_draft(id));
        assert_eq!(desk.page.open_place().unwrap().1, row.name);
        assert_eq!(desk.page.library_destination().unwrap().1, row.name);
        desk.page.back();
    }
    desk.page.new_encounter();
    desk.page.add_creature(Roster::Encounter, scout, true);
    let (third, label) = desk.page.open_place().unwrap();
    assert_eq!(label, "New encounter · Draft 3");
    desk.page.back();
    for (id, label) in &choices {
        assert_eq!(desk.ledger().note(*id).unwrap().name, *label);
    }
    assert!(desk.page.resume_draft(third));
    desk.page.discard();
    desk.page.back();
    let waiting = desk.page.waiting.values_mut();
    let drafts = waiting.filter_map(|open| open.draft.as_mut());
    let new = drafts.filter(|draft| draft.baseline.is_none());
    for (draft, name) in new.zip(["Vale", "Moor"]) {
        draft.name = name.into();
    }
    desk.read();
    let plan = plan.map(|plan| format!("{plan} · Draft"));
    let new = ["Moor · Draft", "Vale · Draft"].map(str::to_owned);
    assert_eq!(places(&mut desk), [plan, new].concat());
    let check_owners = |desk: &Desk, filed: &[&str]| {
        let labels = |unsaved| {
            desk.owners("", unsaved)
                .into_iter()
                .map(|(_, name)| name)
                .collect::<Vec<_>>()
        };
        let waiting = ["Moor · Not saved yet", "Vale · Not saved yet"];
        assert_eq!(labels(false), filed);
        assert_eq!(labels(true), [filed, &waiting].concat());
    };
    check_owners(&desk, &["Arena", "Bridge"]);
    assert!(desk.owners("Not saved", true).is_empty());
    desk.page.new_from_plan(Some(session));
    desk.draft().name = "Ford".into();
    check_owners(&desk, &["Arena", "Bridge", "Ford"]);
    let (ford, ford_key) = (desk.draft().id, desk.draft().key.to_string());
    desk.page.add_to_encounter(Some(ford), scout, 1).unwrap();
    desk.page.offer_visit(ford);
    let result = desk.page.acts.newest_first().next().unwrap();
    let open = result.offers[0].1.clone();
    open(&mut desk.page);
    assert!(desk.page.save(), "{:?}", desk.page.fault());
    assert!(desk.plan_asks().0.is_some(), "the plan gets its link");
    let adds = |desk: &Desk| {
        let mut acts = desk.page.acts.newest_first();
        acts.any(|act| act.object.starts_with(&ford_key))
    };
    assert!(adds(&desk), "the open draft can still lose the row");
    desk.page.back();
    assert!(!adds(&desk), "no Undo is left that can only refuse");
    let mut left = desk.page.acts.newest_first();
    let bridge = left.any(|act| act.words.contains("“Bridge”"));
    assert!(bridge, "the draft that still waits keeps its result");

    // The list, picker and result keep the folder even with both files in drafts.
    let mut desk = Desk::arena();
    desk.page.back();
    let text = desk.text(ARENA);
    let id = note_id(&text).unwrap();
    for folder in ["North", "South"] {
        let path = format!("{folder}/Watch Post.md");
        let draft = Uuid::new_v4();
        let copy = text.replace(&id.to_string(), &draft.to_string());
        let copy = copy.replace("splat_name: Arena", "splat_name: Watch Post");
        write_note_fixture(desk.dir.path(), &path, None, &copy).unwrap();
    }
    desk.read();
    let choices = desk.owners("Watch Post", true);
    assert_eq!(choices.len(), 2);
    for (id, name) in &choices {
        desk.page
            .add_to_encounter(Some(*id), desk.guard, 1)
            .unwrap();
        let result = desk.page.acts.newest_first().next().unwrap();
        assert!(result.words.contains(name), "{}", result.words);
    }
    assert_eq!(choices, desk.owners("Watch Post", true));
    assert!(desk.owners("North", true).is_empty());
    for (id, name) in &choices {
        assert_eq!(desk.ledger().note(*id).unwrap().name, *name);
        assert!(matches!(
            name.as_str(),
            "Watch Post · North" | "Watch Post · South"
        ));
    }
    let renamed = choices[0].0;
    assert!(desk.page.resume_draft(renamed));
    desk.draft().name = "River Watch".into();
    assert_eq!(
        desk.owners("  wAtCh  ", false),
        [choices[1].clone(), (renamed, "River Watch".into())]
    );
    desk.page.back();
    assert_eq!(desk.page.owner_choices("Watch Post", true).len(), 1);
    assert_eq!(
        desk.owners("River Watch", true),
        [(renamed, "River Watch".into())]
    );
    assert_eq!(
        desk.owners("watch", false),
        [choices[1].clone(), (renamed, "River Watch".into())]
    );
    let draft = desk.page.waiting[&renamed].draft.as_ref().unwrap();
    desk.remove(&draft.path);
    desk.read();
    assert!(desk.page.owner_choices("River Watch", false).is_empty());
    assert_eq!(desk.page.encounter_label(renamed), None);
    assert_eq!(desk.ledger().note(renamed).unwrap().name, "River Watch");

    // The saved row in the next Add dialog follows the open editor’s name too.
    let mut desk = Desk::arena();
    desk.page.new_encounter();
    assert_eq!(places(&mut desk).len(), 2);
    desk.draft().name = "Arena".into();
    let current = places(&mut desk);
    assert!(current[1].starts_with("Arena · Encounters"), "{current:?}");
}

#[test]
fn summaries_and_group_replacement_keep_the_creature_file() {
    let mut desk = Desk::arena();
    let encounter = desk.draft().id;
    let group = desk.group().id;
    let read = desk.page.snapshot.as_ref().unwrap();
    let template = read.templates.first_with_id(encounter).unwrap();
    let summary = &template.summary.as_ref().unwrap().words;
    for choice in ["Scout · Campaign", "Guard · Campaign"] {
        assert!(summary.contains(choice), "{summary}");
    }
    let members = read.groups.by_id(group).unwrap().member_summary();
    assert!(members.contains("Scout · Campaign"), "{members}");

    let original = desk.group().rows[0].clone();
    desk.remove("Scout.md");
    desk.read();
    let offer = desk
        .page
        .replacement_for(Table::Group(group), &original.key)
        .unwrap();
    assert!(desk.page.replace_creature(&offer, desk.guard, false));
    let repaired = desk.group().rows[0].clone();
    assert_ne!(repaired, original);
    assert_eq!(desk.undo("Undo replace Scout with Guard · Campaign"), None);
    assert_eq!(desk.group().rows[0], original);
    desk.redo_row();
    assert_eq!(desk.group().rows[0], repaired);
}

#[test]
fn restoring_a_group_keeps_the_clean_parents_row_history() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    let home = tempfile::tempdir().unwrap();
    let mut desk = Desk::arena();
    let parent = desk.draft().id;
    let group = desk.group().id;
    desk.group().notes.loaded("Bring the torch.");
    desk.page.delete_owned(group);
    set_test_trash(TestTrash {
        data: Some(home.path().into()),
        top: None,
    });
    desk.saves();
    set_test_trash(Default::default());
    desk.page.add_creature(Roster::Encounter, desk.guard, true);
    let key = desk.draft().rows[2].key.clone();
    desk.page
        .change(&key, |values| values.note = Some("Watch the road.".into()));
    let removed = desk.page.row(&key).unwrap().clone();
    desk.page.remove_row(&key);
    let step = desk.page.open.row_acts.next(false).unwrap().id;
    desk.page.back();
    assert!(!desk.page.unsaved());
    assert_eq!(desk.undo("Undo delete group Rivals"), None);
    assert!(desk.page.resume_draft(parent));
    assert_eq!(desk.group().notes.as_str(), "Bring the torch.");
    assert_eq!(
        desk.page.open.row_acts.next(false).map(|act| act.id),
        Some(step),
        "restoring a group must keep the parent’s history"
    );
    assert_eq!(desk.back(), None);
    assert_eq!(desk.draft().rows[2], removed);
    assert_eq!(desk.group().notes.as_str(), "Bring the torch.");
}

fn remove_guard_from_rivals(desk: &mut Desk, roster: Roster) -> Row {
    let id = desk.page.all_groups().next().unwrap().id;
    if matches!(roster, Roster::Encounter) && desk.draft().add_to != Some(id) {
        desk.page.add_here(id);
    }
    assert_eq!(desk.page.add_creature(roster, desk.guard, true), None);
    let key = desk.page.group(id).unwrap().rows[1].key.clone();
    desk.page.change(&key, |values| {
        values.note = Some("Stop at the bridge.".into())
    });
    let row = desk.page.row(&key).unwrap().clone();
    desk.page.remove_row(&key);
    assert!(!desk.page.open.kept());
    row
}

#[test]
fn deleting_a_group_or_its_parent_releases_the_parked_card() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    let home = tempfile::tempdir().unwrap();
    for (row, path, undo) in [
        (
            format!("encounter:{ARENA}"),
            ARENA,
            "Undo delete encounter Arena",
        ),
        (
            format!("group:{RIVALS}"),
            RIVALS,
            "Undo delete group Rivals",
        ),
    ] {
        let mut desk = Desk::arena();
        let group = desk.group().id;
        let original = desk.text(path);
        let removed = remove_guard_from_rivals(&mut desk, Roster::Encounter);
        let step = desk.page.open.row_acts.next(false).unwrap().id;
        desk.page.back();
        // Typing ends keyboard Undo in the other draft only.
        desk.page.new_encounter();
        desk.page.rename("Watch");
        desk.page.back();
        desk.read();
        assert_eq!(desk.page.row_step(false, false).map(|s| s.id), Some(step));
        let ledger = desk.ledger();
        let at = ledger.row_of(&row).unwrap();
        let note = match &ledger.rows[at].kind {
            RowKind::Ready { note, .. } | RowKind::Group { note, .. } => note.clone(),
            _ => panic!("expected the saved note"),
        };
        set_test_trash(TestTrash {
            data: Some(home.path().into()),
            top: None,
        });
        desk.page.list_act(ListAction::Remove(note), &desk.active);
        set_test_trash(Default::default());
        assert!(!desk.holds(path));
        if path == RIVALS {
            desk.open(ARENA);
            assert!(
                desk.group_names().is_empty(),
                "the deleted card stayed in Arena"
            );
        } else {
            desk.page
                .list_act(ListAction::OpenGroup(RIVALS.into()), &desk.active);
            assert_eq!(
                desk.page.open.id(),
                Some(group),
                "Rivals must open on its own"
            );
        }
        assert!(desk.page.disk_views().is_empty());
        desk.page.back();
        assert_eq!(desk.undo(undo), None);
        assert_eq!(desk.text(path), original);
        assert_eq!(
            desk.page.row_step(false, false).map(|s| s.id),
            Some(step),
            "restoring {path} must keep the removed row in keyboard history"
        );
        desk.open(ARENA);
        set_test_trash(TestTrash {
            data: Some(home.path().into()),
            top: None,
        });
        assert_eq!(desk.redo_ledger(), None);
        set_test_trash(Default::default());
        assert!(!desk.holds(path));
        if path == ARENA {
            assert!(
                !desk.page.editor_open(),
                "Redo left the deleted editor open"
            );
        } else {
            assert!(
                desk.group_names().is_empty(),
                "Redo left the deleted card open"
            );
            // Render the open encounter once while the group file is gone.
            desk.page.read_owned_groups();
            assert!(desk.group_names().is_empty());
        }
        assert_eq!(desk.undo(undo), None);
        assert_eq!(desk.text(path), original);
        if path == RIVALS {
            desk.page.read_owned_groups();
            assert_eq!(
                desk.group_names(),
                ["Rivals"],
                "Undo must update open Arena"
            );
        }
        desk.open(ARENA);
        assert_eq!(desk.back(), None);
        assert_eq!(desk.group().rows[1], removed);
    }
}

#[test]
fn a_group_takes_its_row_history_into_its_parent() {
    let mut desk = Desk::arena();
    let group = desk.group().id;
    desk.page.back();
    desk.page
        .list_act(ListAction::OpenGroup(RIVALS.into()), &desk.active);
    assert_eq!(desk.alone().id, group);
    let removed = remove_guard_from_rivals(&mut desk, Roster::Group);
    let step = desk.page.open.row_acts.next(false).unwrap().id;
    desk.page.back();
    let outside = format!("{}\nReach the river.\n", desk.text(RIVALS));
    desk.write(RIVALS, &outside);
    desk.open(ARENA);
    assert_eq!(desk.group().id, group);
    assert!(desk.group().notes.as_str().contains("Reach the river."));
    assert_eq!(
        desk.page.open.row_acts.next(false).map(|s| s.id),
        Some(step),
        "the card in Arena owns the removal"
    );
    assert_eq!(desk.back(), None);
    assert_eq!(desk.group().rows[1], removed);
    assert!(desk.group().notes.as_str().contains("Reach the river."));
    assert_eq!(desk.text(RIVALS), outside);
    assert!(desk.page.parked_row_owner(step).is_none());
}

#[test]
fn a_discarded_group_returns_when_its_card_has_new_history() {
    for parked in [false, true] {
        let mut desk = Desk::arena();
        let group = desk.group().id;
        desk.page.back();
        desk.page
            .list_act(ListAction::OpenGroup(RIVALS.into()), &desk.active);
        assert_eq!(desk.alone().id, group);
        desk.alone().notes.loaded("Ambush after dusk.");
        desk.page.discard();
        desk.page.back();
        desk.open(ARENA);
        let guard = remove_guard_from_rivals(&mut desk, Roster::Encounter);
        let step = desk.page.open.row_acts.next(false).unwrap().id;
        desk.page.end_discards();
        if parked {
            desk.page.back();
        }
        let undo = "Undo discard of Rivals";
        assert_eq!(desk.undo(undo), None);
        assert_eq!(
            desk.page.group(group).unwrap().notes.as_str(),
            "Ambush after dusk."
        );
        assert!(!desk.text(RIVALS).contains("Ambush after dusk."));
        assert_eq!(
            desk.page.open.row_acts.next(false).map(|s| s.id),
            Some(step),
            "restoring the note must keep the card’s removal"
        );
        assert_eq!(desk.redo_ledger(), None);
        assert_eq!(desk.undo(undo), None);
        assert_eq!(desk.back(), None);
        assert_eq!(desk.alone().rows[1], guard);
        assert_eq!(desk.alone().notes.as_str(), "Ambush after dusk.");
        assert!(desk.page.parked_row_owner(step).is_none());
    }
}

#[test]
fn a_different_group_opening_cannot_replace_the_cards_history() {
    for disk in [false, true] {
        let mut desk = Desk::arena();
        let group = desk.group().id;
        desk.page.back();
        desk.page
            .list_act(ListAction::OpenGroup(RIVALS.into()), &desk.active);
        desk.alone().notes.loaded("Ambush after dusk.");
        if disk {
            let outside = format!("{}\nAt the ford.\n", desk.text(RIVALS));
            desk.write(RIVALS, &outside);
            desk.refuses();
            desk.page.disk_choice(group, false);
        } else {
            desk.page.add_creature(Roster::Group, desk.scout, true);
            desk.page.discard();
        }
        desk.page.back();
        desk.open(ARENA);
        let guard = remove_guard_from_rivals(&mut desk, Roster::Encounter);
        let step = desk.page.open.row_acts.next(false).unwrap().id;
        assert!(
            desk.undo("Undo discard of Rivals").is_some(),
            "keep both openings"
        );
        assert_eq!(desk.page.open.row_acts.next(false).unwrap().id, step);
        assert_eq!(desk.back(), None);
        assert_eq!(desk.group().rows[1], guard);
    }
}

#[test]
fn back_keeps_removed_words_without_creating_an_unsaved_draft() {
    let mut desk = Desk::patrol();
    let group = desk.alone().id;
    let path = "Encounter Groups/Patrol.md";
    let saved = desk.text(path);
    desk.page.add_creature(Roster::Group, desk.guard, true);
    let key = desk.alone().rows[1].key.clone();
    desk.page.change(&key, |values| {
        values.note = Some("Wait by the gate.".into())
    });
    desk.page.set_count(&key, &Err("2d".into()));
    let removed = desk.page.row(&key).unwrap().clone();
    assert_eq!(
        Overrides::parse(&removed.overrides)
            .unwrap()
            .note
            .as_deref(),
        Some("Wait by the gate.")
    );
    desk.page.remove_row(&key);
    let step = desk.page.open.row_acts.next(false).unwrap().id;
    assert!(!desk.page.open.kept());
    desk.page.back();
    let mut drafts = Drafts::new(Some(desk.active.id));
    desk.page.recover(&mut drafts);
    assert!(drafts.is_empty() && !desk.page.unsaved());
    assert!(!desk.page.has_draft(group));
    desk.page
        .list_act(ListAction::OpenGroup(path.into()), &desk.active);
    assert_eq!(desk.alone().id, group);
    assert_eq!(
        desk.page.open.row_acts.next(false).map(|step| step.id),
        Some(step),
        "Back must keep the removal even when the group matches disk"
    );
    assert_eq!(desk.back(), None);
    assert_eq!(desk.page.row(&key), Some(&removed));
    assert_eq!(desk.page.typed(&key, "count"), Some("2d"));
    assert_eq!(desk.text(path), saved);
    desk.redo_row();
    assert_eq!(desk.page.row(&key), None);
    assert_eq!(desk.page.typed(&key, "count"), None);
    assert_eq!(desk.back(), None);
    assert_eq!(desk.page.typed(&key, "count"), Some("2d"));
}

#[test]
fn back_keeps_a_removed_card_with_its_notes() {
    let mut desk = Desk::arena();
    desk.page.start_owned_group(None);
    let group = desk.draft().target().unwrap().id;
    desk.page
        .edit_group(group, |card| card.notes.loaded("Circle the tower."));
    desk.page.delete_owned(group);
    let step = desk.page.open.row_acts.next(false).unwrap().id;
    assert!(!desk.page.open.kept());
    desk.page.back();
    assert!(!desk.page.unsaved());
    desk.open(ARENA);
    assert_eq!(
        desk.page.open.row_acts.next(false).map(|s| s.id),
        Some(step)
    );
    assert_eq!(desk.back(), None);
    assert_eq!(
        desk.page.group(group).unwrap().notes.as_str(),
        "Circle the tower."
    );
}

#[test]
fn back_keeps_the_redo_of_encounter_loot() {
    let mut desk = Desk::arena();
    let key = desk.draft().key.to_string();
    assert!(desk.page.change_loot(
        &key,
        None,
        vec!["The warden’s key".into()],
        "Added a key.".into(),
        "Undo add loot"
    ));
    assert_eq!(desk.back(), None);
    assert!(desk.page.loot(&key).is_empty());
    desk.page.back();
    assert!(!desk.page.unsaved());
    desk.open(ARENA);
    desk.redo_row();
    assert_eq!(desk.page.loot(&key), ["The warden’s key"]);
}

#[test]
fn a_refused_parked_loot_redo_gives_the_campaign_the_only_copy() {
    let mut desk = Desk::arena();
    let owner = desk.draft().id;
    let key = desk.draft().key.to_string();
    assert!(desk.page.set_loot(&key, vec!["30 gp".into()]));
    desk.saves();
    let saved = desk.text(ARENA);
    let reward = "Sealed letter from the regent";
    assert!(desk.page.change_loot(
        &key,
        None,
        vec![reward.into()],
        "Added a letter.".into(),
        "Undo add loot"
    ));
    assert_eq!(desk.back(), None);
    let step = desk.page.open.row_acts.next(true).unwrap().id;
    desk.page.back();
    assert!(!desk.page.unsaved());
    let changed = saved.replace("30 gp", "A brass key");
    assert_ne!(saved, changed);
    desk.write(ARENA, &changed);
    desk.read();
    assert_eq!(desk.page.row_step(true, false).unwrap().id, step);
    let (_, why) = desk.page.take_parked_row(owner, step).unwrap();
    assert!(why.contains("The loot changed"), "{why}");
    assert_eq!(desk.text(ARENA), changed);
    assert!(!desk.page.editor_open() && !desk.page.unsaved());
    let (ticket, _, text, _) = desk
        .page
        .acts
        .copies()
        .next()
        .expect("copy after hidden Redo");
    assert_eq!(ticket, step);
    assert_eq!(&**text, reward);
}

#[test]
fn reader_results_end_on_row_edit_and_recheck_the_saved_row() {
    let mut desk = Desk::arena();
    let id = desk.draft().id;
    let reader = desk.page.add_to_encounter(Some(id), desk.scout, 2).unwrap();
    let key = desk.keys().pop().unwrap();
    let shown = |desk: &Desk, ticket| desk.page.acts.newest_first().any(|act| act.id == ticket);
    assert!(shown(&desk, reader));
    let guard = desk.keys()[1].clone();
    desk.page.set_count(&guard, &Ok(7));
    assert!(shown(&desk, reader));
    desk.page.set_count(&key, &Ok(3));
    assert!(
        !shown(&desk, reader),
        "the old reader count must leave Recent actions"
    );
    let second = desk.page.add_to_encounter(Some(id), desk.scout, 1).unwrap();
    assert!(shown(&desk, second));
    assert_eq!(desk.page.row(&key).unwrap().number(), 4);
    desk.saves();
    assert!(shown(&desk, second), "Save kept this count");
    assert_eq!(acts::undo(&mut desk.page, |p| &mut p.acts, second), None);
    assert_eq!(desk.page.row(&key).unwrap().number(), 3);
    assert_eq!(desk.page.row(&guard).unwrap().number(), 7);
    let redo = desk.page.acts.next(true).unwrap();
    assert_eq!(redo.id, second);
    assert_eq!(acts::undo(&mut desk.page, |p| &mut p.acts, redo.id), None);
    assert_eq!(desk.page.row(&key).unwrap().number(), 4);
    let saved = desk.text(ARENA);
    let changed = saved.replace("| 4 |", "| 5 |");
    assert_ne!(saved, changed);
    desk.write(ARENA, &changed);
    desk.read();
    desk.page.refresh_editor();
    assert_eq!(desk.page.row(&key).unwrap().number(), 5);
    assert!(!shown(&desk, second), "the newer file has another count");
    assert_eq!(desk.page.row(&guard).unwrap().number(), 7);
}

#[test]
fn a_whole_discard_cannot_displace_new_group_history() {
    let mut desk = Desk::arena();
    desk.draft().notes.loaded("After dusk.");
    desk.page.discard();
    desk.page.read_owned_groups();
    let guard = remove_guard_from_rivals(&mut desk, Roster::Encounter);
    let step = desk.page.row_step(false, false).unwrap().id;
    desk.page.back();
    assert!(
        desk.undo("Undo discard of Arena").is_some(),
        "the later history must stay"
    );
    let (owner, _) = desk.page.parked_row_owner(step).unwrap();
    assert_eq!(desk.page.take_parked_row(owner, step), None);
    assert!(desk.page.resume_draft(owner));
    assert_eq!(desk.group().rows[1], guard);
}

#[test]
fn a_reader_step_waits_with_the_discarded_opening() {
    // Taking the disk version trades one document. A closed editor returns whole.
    enum Opening {
        Visible,
        Released,
        RemovedRow,
        DeletedGroup,
    }
    use Opening::*;
    for opening in [Visible, Released, RemovedRow, DeletedGroup] {
        let mut desk = Desk::arena();
        let id = desk.draft().id;
        let guard = matches!(opening, RemovedRow)
            .then(|| remove_guard_from_rivals(&mut desk, Roster::Encounter));
        let deleted = matches!(opening, DeletedGroup).then(|| {
            desk.page.start_owned_group(None);
            let group = desk.draft().groups[1].id;
            desk.page
                .edit_group(group, |g| g.notes.loaded("At the ford."));
            desk.page.delete_owned(group);
            group
        });
        let prior = desk.page.row_step(false, false).map(|s| s.id);
        let before = desk.draft().rows.clone();
        let step = desk.page.add_to_encounter(Some(id), desk.scout, 2).unwrap();
        let made = desk.draft().rows.clone();
        let outside = desk.text(ARENA).replace("splat_schema:", TAGGED);
        desk.write(ARENA, &outside);
        desk.refuses();
        desk.page.disk_choice(id, false);
        assert_eq!(desk.page.acts.applied(step), None);
        assert_eq!(desk.keys().len(), 2);
        if !matches!(opening, Visible) {
            desk.page.back();
        }
        assert_eq!(desk.undo("Undo discard of Arena"), None);
        assert_eq!(desk.draft().rows, made);
        assert_eq!(
            desk.page.acts.applied(step),
            Some(true),
            "Undo must return the reader Add"
        );
        assert_eq!(acts::undo(&mut desk.page, |p| &mut p.acts, step), None);
        assert_eq!(desk.draft().rows, before);
        assert_eq!(desk.page.acts.next(true).unwrap().id, step);
        assert_eq!(acts::undo(&mut desk.page, |p| &mut p.acts, step), None);
        assert_eq!(desk.draft().rows, made);
        if guard.is_some() || deleted.is_some() {
            let prior = prior.unwrap();
            assert_eq!(desk.page.row_step(false, false).unwrap().id, prior);
            assert_eq!(desk.page.parked_row_owner(prior), None, "one open Arena");
            assert_eq!(desk.back(), None);
            if let Some(group) = deleted {
                assert_eq!(
                    desk.page.group(group).unwrap().notes.as_str(),
                    "At the ford."
                );
            }
            if let Some(guard) = guard {
                assert_eq!(desk.group().rows[1], guard);
            }
        }
        assert_eq!(desk.text(ARENA), outside);
    }

    let mut desk = Desk::arena();
    let id = desk.draft().id;
    let step = desk.page.add_to_encounter(Some(id), desk.scout, 2).unwrap();
    let made = desk.draft().rows.clone();
    desk.page.discard();
    assert_eq!(
        desk.page.acts.applied(step),
        None,
        "the replacement has no reader step"
    );
    assert_eq!(desk.keys().len(), 2);
    assert_eq!(desk.undo("Undo discard of Arena"), None);
    assert_eq!(desk.draft().rows, made);
    assert_eq!(desk.page.acts.applied(step), Some(true));
    assert_eq!(acts::undo(&mut desk.page, |p| &mut p.acts, step), None);
    assert_eq!(desk.keys().len(), 2);
    assert_eq!(desk.page.acts.next(true).unwrap().id, step);
    assert_eq!(acts::undo(&mut desk.page, |p| &mut p.acts, step), None);
    assert_eq!(desk.draft().rows, made);

    // The older Add can be the most recent Undo while a later Add still stands.
    let later = desk.page.add_to_encounter(Some(id), desk.guard, 1).unwrap();
    let both = desk.draft().rows.clone();
    assert_eq!(both.len(), 4);
    assert_eq!(desk.undo("Undo add Scout · Campaign"), None);
    assert_eq!(desk.keys().len(), 3);
    desk.saves();
    let saved = desk.text(ARENA);
    // Saving resolves the Guard’s file link. Keep that exact row through Redo.
    let mut expected = desk.draft().rows.clone();
    assert_eq!(expected[2].key, both[3].key);
    assert_eq!(expected[2].creature.as_ref().unwrap().id, Some(desk.guard));
    expected.insert(2, both[2].clone());
    assert!(desk.page.acts.pending_redo(step));
    assert_eq!(desk.page.acts.applied(later), Some(true));
    desk.page.back();
    assert!(!desk.page.unsaved());
    assert_eq!(
        desk.page.acts.next(true).map(|act| act.id),
        Some(step),
        "Back lost the named Undo behind a later reader Add"
    );
    assert_eq!(acts::undo(&mut desk.page, |p| &mut p.acts, step), None);
    assert!(desk.page.resume_draft(id));
    assert_eq!(desk.draft().rows, expected);
    assert!(desk.page.disk_views().is_empty());
    assert_eq!(desk.text(ARENA), saved);
}

#[test]
fn a_group_split_can_redo_without_overwriting_another_member() {
    let mut desk = Desk::patrol();
    let first = desk.alone().rows[0].key.clone();
    desk.page.set_count(&first, &Ok(2));
    desk.page.add_creature(Roster::Group, desk.guard, true);
    let other = desk.alone().rows[1].key.clone();
    let split = desk.page.change_one(&first).unwrap();
    let made = desk.page.row(&split).unwrap().clone();
    assert!(desk.page.change_loot(
        &other,
        None,
        vec!["A copper ring".into()],
        "Added a ring.".into(),
        "Undo add loot"
    ));
    assert_eq!(desk.page.loot(&other), ["A copper ring"]);
    let kept = desk.page.row(&other).unwrap().clone();
    let id = desk
        .page
        .row_results()
        .find(|act| {
            act.undo
                .as_deref()
                .is_some_and(|label| label.starts_with("Undo split "))
        })
        .unwrap()
        .id;
    assert_eq!(
        acts::undo(&mut desk.page, |p| &mut p.open.row_acts, id),
        None
    );
    assert_eq!(desk.page.row(&first).unwrap().number(), 2);
    assert_eq!(desk.page.row(&split), None);
    assert_eq!(desk.page.row(&other), Some(&kept));
    assert_eq!(
        desk.page.open.row_acts.applied(id),
        Some(false),
        "Undo must retain the split for Redo"
    );
    desk.redo_row();
    assert_eq!(desk.alone().rows[1], made);
    assert_eq!(desk.alone().rows[2], kept);
    assert_eq!(desk.page.row(&first).unwrap().number(), 1);

    desk.page.set_count(&first, &Ok(3));
    let new = desk.page.change_one(&first).unwrap();
    assert_eq!(desk.back(), None);
    let redo = desk.page.open.row_acts.next(true).expect("Redo split");
    desk.remove("Scout.md");
    desk.read();
    let before = desk.alone().rows.clone();
    assert!(acts::undo(&mut desk.page, |p| &mut p.open.row_acts, redo.id).is_some());
    assert_eq!(desk.alone().rows, before);
    assert_eq!(desk.page.row(&new), None);
    assert!(desk.page.open.row_acts.refusal().is_some());

    // The duplicate can own the only copy of a note after the source changes.
    let mut desk = Desk::patrol();
    let first = desk.alone().rows[0].key.clone();
    let words = "At dusk, signal the ferryman twice and hide the silver key.";
    desk.page
        .change(&first, |row| row.note = Some(words.into()));
    let loot = "A silver locket inscribed with the name of the last ferryman";
    desk.page
        .set_initiative_group(&first, "The ferryman’s escort");
    assert!(desk.page.set_loot(&first, vec![loot.into()]));
    desk.page.duplicate_row(&first);
    let ticket = desk.page.open.row_acts.next(false).unwrap().id;
    desk.page
        .change(&first, |row| row.note = Some("Stay here.".into()));
    desk.page.set_initiative_group(&first, "Local");
    assert!(desk.page.set_loot(&first, vec!["A coin".into()]));
    assert_eq!(desk.alone().rows[1].overrides["note"], words);
    assert_eq!(desk.alone().rows[1].overrides["loot"], loot);
    assert_eq!(
        desk.undo("Undo add Scout · Campaign · Enemies · Patrol"),
        None
    );
    assert_eq!(desk.alone().rows.len(), 1);
    assert_eq!(desk.alone().rows[0].overrides["note"], "Stay here.");
    desk.remove("Scout.md");
    desk.read();
    let redo = desk.page.open.row_acts.next(true).expect("Redo duplicate");
    assert_eq!(redo.id, ticket);
    let before = desk.alone().rows.clone();
    let why = acts::undo(&mut desk.page, |p| &mut p.open.row_acts, ticket).unwrap();
    assert_eq!(desk.alone().rows, before);
    desk.page.back();
    let (_, _, copy, _) = desk
        .page
        .acts
        .copies()
        .find(|(id, ..)| *id == ticket)
        .expect("a refused Redo must keep the duplicate’s only copy");
    assert!(copy.contains(words), "{copy}");
    assert!(
        copy.contains(loot),
        "the duplicate’s loot is missing from {copy}"
    );
    assert!(copy.contains("The ferryman’s escort"), "{copy}");
    assert!(why.contains("Copy the text"), "{why}");
}

#[test]
fn undo_replacement_keeps_the_rejected_number_until_its_field_returns() {
    let mut desk = Desk::arena();
    let key = desk.keys()[0].clone();
    desk.page.set_starting(&key, "hp", Some(&Ok(7)));
    desk.remove("Scout.md");
    desk.read();
    let offer = desk.page.replacement_for(Table::Roster, &key).unwrap();
    assert!(desk.page.replace_creature(&offer, desk.guard, false));
    desk.page
        .set_starting(&key, "hp", Some(&Err(String::new())));
    assert_eq!(desk.undo("Undo replace Scout with Guard · Campaign"), None);
    assert_eq!(desk.page.typed(&key, "hp"), Some(""));
    let fault = desk.page.fault().unwrap();
    assert_eq!(fault.at, check::At::Replace(key.clone()));
    assert!(
        fault
            .words
            .contains("Choose a replacement for the Scout row")
    );
    desk.page.set_count(&key, &Err("-".into()));
    assert!(
        desk.page
            .fault()
            .unwrap()
            .words
            .contains("Correct the count")
    );
    desk.page.set_count(&key, &Ok(1));
    assert!(desk.page.replace_creature(&offer, desk.guard, false));
    let fault = desk.page.fault().unwrap();
    assert_eq!(fault.at, check::At::Row(key.clone()));
    assert!(fault.words.contains("Correct the starting HP"));
    assert_eq!(desk.page.typed(&key, "hp"), Some(""));
    assert_eq!(desk.page.row(&key).unwrap().initial["hp"], 7);
}

#[test]
fn a_replacement_keeps_only_real_display_names() {
    let mut desk = Desk::arena();
    let lost = EntryRef::id(Uuid::new_v4());
    let keys = desk.keys();
    for row in &mut desk.draft().rows {
        row.creature = Some(lost.clone());
    }
    desk.page.rename_row(&keys[1], "Missing creature");
    let before = desk.draft().rows.clone();
    let offer = desk.page.replacement_for(Table::Roster, &keys[0]).unwrap();
    assert_eq!(
        offer.all_rows().as_deref(),
        Some("the 2 Missing creature rows")
    );
    assert!(desk.page.replace_creature(&offer, desk.guard, true));
    assert_eq!(
        desk.page.roster_names().unwrap(),
        ["Guard", "Missing creature"]
    );
    assert!(!desk.draft().rows[0].overrides.contains_key("name"));
    assert_eq!(desk.draft().rows[1].overrides, before[1].overrides);
    assert_eq!(desk.back(), None);
    assert_eq!(desk.draft().rows, before);
    assert!(desk.page.replace_creature(&offer, desk.guard, true));
    desk.saves();
    desk.read();
    desk.open(ARENA);
    assert_eq!(
        desk.page.roster_names().unwrap(),
        ["Guard", "Missing creature"]
    );
}

#[test]
fn a_copy_waits_for_the_numbers_of_its_own_row() {
    let mut desk = Desk::arena();
    let member = Table::Group(desk.group().id);
    for table in [Table::Roster, member] {
        let key = desk.page.rows(table)[0].key.clone();
        desk.page.set_count(&key, &Ok(3));
        let blocked = |desk: &mut Desk, why: &str| {
            let before = desk.page.rows(table).to_vec();
            assert_eq!(desk.page.copy_row_blocked(&key).as_deref(), Some(why));
            desk.page.duplicate_row(&key);
            assert_eq!(desk.page.rows(table), before, "Duplicate used an old value");
            assert_eq!(desk.page.change_one(&key), None);
            assert_eq!(
                desk.page.rows(table),
                before,
                "Change one changed the count"
            );
        };
        let ac = STATS.iter().find(|s| s.key == "armor_class").unwrap();
        desk.page
            .change_stat(&key, ac, Some((true, Err(String::new()))));
        blocked(&mut desk, "Correct AC first.");
        assert_eq!(desk.page.typed(&key, ac.key), Some("set "));
        desk.page.change_stat(&key, ac, Some((true, Ok(15))));
        if table == Table::Roster {
            for (field, why) in [
                ("hp", "Correct Starting HP first."),
                ("temporary_hp", "Correct Temp HP first."),
            ] {
                desk.page.set_starting(&key, field, Some(&Ok(7)));
                desk.page.set_starting(&key, field, Some(&Err("7-".into())));
                blocked(&mut desk, why);
                assert_eq!(desk.page.typed(&key, field), Some("7-"));
                desk.page.set_starting(&key, field, Some(&Ok(8)));
            }
        }
        assert_eq!(desk.page.copy_row_blocked(&key), None);
        let copy = desk.page.change_one(&key).unwrap();
        let copy = desk.page.row(&copy).unwrap();
        assert_eq!(copy.overrides, desk.page.row(&key).unwrap().overrides);
        assert_eq!(copy.initial, desk.page.row(&key).unwrap().initial);
    }
}

fn two_scouts_and_a_guard() -> (Desk, [String; 3]) {
    let mut desk = Desk::arena();
    let first = desk.keys()[0].clone();
    desk.page.duplicate_row(&first);
    let twin = desk.keys()[1].clone();
    desk.page.set_starting(&first, "hp", Some(&Ok(6)));
    desk.page.set_starting(&twin, "hp", Some(&Ok(8)));
    let guard = desk.keys()[2].clone();
    (desk, [first, twin, guard])
}

#[test]
fn repeated_rows_name_both_positions_of_each_move() {
    let (mut desk, [first, twin, guard]) = two_scouts_and_a_guard();
    let before = desk.draft().rows.clone();
    desk.page.move_row(&twin, &RowMove::Down);
    desk.page.move_row(&first, &RowMove::Onto(guard.clone()));
    assert_eq!(desk.keys(), [guard.clone(), first.clone(), twin.clone()]);
    for (from, to) in [(2, 3), (1, 2)] {
        let name = format!("Scout (row {from} of 3) · Campaign · Enemies");
        let label = format!("Undo move {name} to row {to}");
        assert!(
            desk.page.row_results().any(|act| {
                act.words == format!("Moved “{name}” to row {to}.")
                    && act.undo.as_ref() == Some(&label)
            }),
            "{label}"
        );
    }
    assert_eq!(desk.back(), None);
    assert_eq!(desk.back(), None);
    assert_eq!(desk.page.rows(Table::Roster), before);
}

#[test]
fn repeated_rows_name_the_source_of_each_removal() {
    let (mut desk, [first, twin, guard]) = two_scouts_and_a_guard();
    desk.page.set_count(&first, &Ok(4));
    desk.page.set_side(&first, "party");
    desk.page.remove_row(&first);
    desk.page.remove_row(&twin);
    let allies = "Scout (row 1 of 3) · Campaign · Party";
    let enemy = "Scout (row 1 of 2) · Campaign · Enemies";
    for (count, name) in [("4 × ", allies), ("", enemy)] {
        let label = format!("Undo remove {count}{name}");
        assert!(
            desk.page.row_results().any(|act| {
                act.words == format!("Removed {count}“{name}”.")
                    && act.undo.as_ref() == Some(&label)
            }),
            "{label}"
        );
    }
    desk.page.set_count(&guard, &Ok(3));
    assert_eq!(desk.undo(&format!("Undo remove 4 × {allies}")), None);
    assert_eq!(desk.page.row(&first).unwrap().initial["hp"], 6);
    assert!(desk.page.row(&twin).is_none());
    assert_eq!(desk.page.row(&guard).unwrap().number(), 3);
    assert_eq!(desk.undo(&format!("Undo remove {enemy}")), None);
    assert_eq!(desk.page.row(&twin).unwrap().initial["hp"], 8);
}

#[test]
fn undo_puts_back_only_what_its_act_left() {
    let names = |desk: &Desk| desk.page.roster_names().unwrap();
    let mut desk = Desk::arena();
    let [scout, guard] = [0, 1].map(|at| desk.keys()[at].clone());
    let start = desk.draft().rows.clone();

    // A reader adds to the draft. Its own row can leave after other rows were edited
    // and the DM set the draft aside. An unfinished value on that row stops Undo.
    let id = desk.draft().id;
    let saved = desk.text(ARENA);
    desk.page.add_to_encounter(Some(id), desk.scout, 3).unwrap();
    let added = desk.keys()[2].clone();
    assert_eq!(desk.page.row(&added).unwrap().number(), 3);
    desk.page.set_count(&guard, &Ok(7));
    desk.page.back();
    assert_eq!(desk.undo("Undo add Scout · Campaign"), None);
    assert!(desk.page.resume_draft(id));
    assert_eq!(desk.keys(), [scout.clone(), guard.clone()]);
    assert_eq!(desk.page.row(&guard).unwrap().number(), 7);
    assert_eq!(desk.text(ARENA), saved);
    desk.page.set_count(&guard, &Ok(1));
    desk.page.add_to_encounter(Some(id), desk.scout, 2).unwrap();
    let added = desk.keys()[2].clone();
    desk.page.set_count(&added, &Err("3d".into()));
    assert!(desk.undo("Undo add Scout · Campaign").is_some());
    assert_eq!(desk.page.typed(&added, "count"), Some("3d"));
    desk.page.set_count(&added, &Ok(2));
    assert_eq!(desk.undo("Undo add Scout · Campaign"), None);
    assert_eq!(desk.draft().rows, start);

    // Two rows: each Undo stands alone.
    desk.page.remove_row(&guard);
    desk.page.remove_row(&scout);
    assert_eq!(
        desk.undo("Undo remove Guard (row 2 of 2) · Campaign · Enemies"),
        None
    );
    assert_eq!(desk.undo("Undo remove Scout · Campaign · Enemies"), None);
    assert_eq!(names(&desk), ["Scout", "Guard"]);
    // One result for one object: a second act on the row takes the place of the first.
    desk.page.move_row(&scout, &RowMove::Down);
    desk.page.move_row(&scout, &RowMove::Up);
    assert_eq!(desk.page.open.row_acts.newest_first().count(), 1);
    assert_eq!(
        desk.undo("Undo move Scout (row 2 of 2) · Campaign · Enemies to row 1"),
        None
    );
    assert_eq!(names(&desk), ["Guard", "Scout"]);
    desk.page.move_row(&scout, &RowMove::Up);
    desk.page.set_count(&scout, &Ok(4));
    assert!(
        desk.page.open.row_acts.is_empty(),
        "an edit ends the result"
    );
    desk.page.set_count(&scout, &Err("-".into()));
    assert_eq!(desk.page.change_one(&scout), None);
    let before = desk.keys();
    desk.page.duplicate_row(&scout);
    assert_eq!(
        desk.keys(),
        before,
        "Duplicate cannot use the previous count"
    );
    assert_eq!(desk.page.typed(&scout, "count"), Some("-"));
    desk.page.set_count(&scout, &Ok(4));
    let made = desk.page.change_one(&scout).expect("one of four");
    assert_eq!(desk.keys(), [scout.clone(), made, guard.clone()]);
    desk.page.set_initiative_group(&guard, "A");
    assert_eq!(
        desk.undo("Undo split Scout (row 1 of 2) · Campaign · Enemies from 4"),
        None
    );
    assert_eq!(desk.page.row(&scout).unwrap().number(), 4);
    assert_eq!(
        desk.page.row(&guard).unwrap().extra["initiative_group"],
        "A"
    );
    desk.page.set_initiative_group(&guard, "");
    desk.page.duplicate_row(&guard);
    let last = desk.keys()[2].clone();
    desk.page.change_one(&scout).unwrap();
    desk.page.move_row(&guard, &RowMove::Down);
    assert_eq!(
        desk.undo("Undo split Scout (row 1 of 3) · Campaign · Enemies from 4"),
        None
    );
    assert_eq!(desk.keys(), [scout.clone(), last.clone(), guard.clone()]);
    assert_eq!(desk.page.row(&scout).unwrap().number(), 4);
    assert_eq!(
        desk.undo("Undo move Guard (row 3 of 4) · Campaign · Enemies to row 4"),
        None
    );
    desk.page.duplicate_row(&scout);
    let copy = desk.keys()[1].clone();
    let duplicate = desk.page.open.row_acts.next(false).unwrap().id;
    desk.page.change_one(&copy).unwrap();
    assert_eq!(
        desk.undo("Undo split Scout (row 2 of 4) · Campaign · Enemies from 4"),
        None
    );
    assert_eq!(desk.page.open.row_acts.next(false).unwrap().id, duplicate);
    assert_eq!(
        desk.undo("Undo add 4 × Scout (row 1 of 3) · Campaign · Enemies"),
        None
    );
    assert_eq!(desk.keys(), [scout.clone(), guard.clone(), last]);
    assert_eq!(
        desk.undo("Undo add Guard (row 2 of 2) · Campaign · Enemies"),
        None
    );
    desk.page.set_count(&scout, &Ok(1));
    assert_eq!(desk.draft().rows, start);

    // Ctrl+Z takes back each act on a new row, then the row. The act before them stays.
    desk.page.set_count(&scout, &Ok(4));
    desk.page.duplicate_row(&guard);
    desk.draft().add_to = None;
    let before = desk.draft().rows.clone();
    for made_by in ["split", "duplicate", "add", "three adds"] {
        let (mut steps, mut at) = (2, 1);
        match made_by {
            "split" => drop(desk.page.change_one(&scout).unwrap()),
            "duplicate" => desk.page.duplicate_row(&scout),
            _ => {
                let adds = if made_by == "add" { 1 } else { 3 };
                for add in 0..adds {
                    let id = desk.scout;
                    desk.page.add_creature(Roster::Encounter, id, add == 0);
                }
                (steps, at) = (adds + 1, 3);
            }
        }
        let made = desk.keys()[at].clone();
        let to = if at == 1 { RowMove::Down } else { RowMove::Up };
        desk.page.move_row(&made, &to);
        assert_eq!(desk.keys()[2], made);
        let after = desk.draft().rows.clone();
        for _ in 0..steps {
            assert_eq!(desk.back(), None, "{made_by}");
        }
        assert_eq!(desk.draft().rows, before, "{made_by}");
        assert_eq!(desk.page.open.row_acts.newest_first().count(), 1);
        for _ in 0..steps {
            desk.redo_row();
        }
        assert_eq!(desk.draft().rows, after, "Redo {made_by} and move");
        // The earlier counts are still in keyboard order. Only the last has a button.
        assert_eq!(
            desk.page.open.row_acts.newest_first().count(),
            3,
            "{made_by}"
        );
        for _ in 0..steps {
            assert_eq!(desk.back(), None, "Undo after Redo {made_by}");
        }
        assert_eq!(desk.draft().rows, before);
    }
    let groups = desk.draft().groups.len();
    desk.page.start_owned_group(None);
    assert_eq!(desk.back(), None);
    assert_eq!(desk.draft().rows, before, "only the new group goes");
    assert_eq!(
        (desk.draft().groups.len(), desk.draft().add_to),
        (groups, None)
    );
    let made = desk.page.change_one(&scout).unwrap();
    desk.page.move_row(&made, &RowMove::Down);
    desk.page.set_count(&made, &Ok(2));
    let left = desk.page.open.row_acts.newest_first();
    let left: Vec<_> = left.map(|act| act.words.as_str()).collect();
    assert_eq!(
        left,
        ["Added “Guard (row 2 of 2) · Campaign · Enemies”."],
        "an edit ends both results"
    );
    desk.page.remove_row(&made);
    desk.page.set_count(&scout, &Ok(1));
    assert_eq!(
        desk.undo("Undo add Guard (row 2 of 2) · Campaign · Enemies"),
        None
    );
    assert_eq!(desk.draft().rows, start);

    // An act over several rows refuses as a whole when one of them changed.
    let spare = desk.guard;
    desk.page.duplicate_row(&scout);
    let copy = desk.keys()[1].clone();
    desk.remove("Scout.md");
    desk.read();
    let offer = desk.page.replacement_for(Table::Roster, &scout).unwrap();
    // The same row key can now hold a party slot. The earlier choice cannot touch either row.
    let old = desk.draft().rows[1].clone();
    desk.draft().rows[1].creature = None;
    desk.draft().rows[1].party_slot = Some("scout".into());
    let changed = desk.draft().rows.clone();
    assert!(desk.page.replacement_for(Table::Roster, &copy).is_none());
    assert!(!desk.page.replace_creature(&offer, spare, true));
    assert_eq!(desk.draft().rows, changed);
    desk.draft().rows[1] = old;
    desk.page.replace_creature(&offer, spare, true);
    let replaced = desk.draft().rows.clone();
    desk.page.set_count(&copy, &Ok(2));
    let why = desk
        .undo("Undo replace Scout with Guard · Campaign")
        .unwrap();
    assert_eq!(why, "This changed since. Nothing was undone.");
    assert_eq!(desk.draft().rows[0], replaced[0]);
    desk.page.set_count(&copy, &Ok(1));
    assert_eq!(desk.undo("Undo replace Scout with Guard · Campaign"), None);
    assert_eq!(
        names(&desk),
        ["Scout", "Scout", "Guard"],
        "the known name stays"
    );
    // Two links to one lost note with other labels are two creatures.
    let rows = desk.draft().rows.clone();
    let labels = ["[[Goblin|Snaggle]]", "[[Goblin|Grub]]"];
    for (row, link) in desk.draft().rows.iter_mut().zip(labels) {
        let link = Some(link.to_owned());
        let (id, key) = (None, None);
        row.creature = Some(EntryRef { id, key, link });
    }
    let offer = desk.page.replacement_for(Table::Roster, &scout).unwrap();
    assert_eq!(offer.all_rows(), None);
    desk.draft().rows = rows;
    // Names and starting values cross a replacement.
    desk.page.set_starting(&scout, "hp", Some(&Ok(7)));
    let offer = desk.page.replacement_for(Table::Roster, &scout).unwrap();
    desk.page.replace_creature(&offer, spare, false);
    let row = desk.page.row(&scout).unwrap().clone();
    assert_eq!(row.creature, Some(EntryRef::id(spare)));
    assert_eq!(row.overrides["name"], "Scout");
    assert_eq!(row.initial["hp"], 7);

    // Half-typed words of a row go and come back with it.
    desk.page.set_count(&guard, &Err("2d".into()));
    desk.page.remove_row(&guard);
    assert_eq!(desk.page.typed(&guard, "count"), None);
    assert_eq!(
        desk.undo("Undo remove Guard (row 3 of 3) · Campaign · Enemies"),
        None
    );
    assert_eq!(desk.page.typed(&guard, "count"), Some("2d"));
    // One more of the same creature leaves the unfinished row alone.
    desk.page.add_creature(Roster::Encounter, spare, false);
    assert_eq!(desk.keys().len(), 4);
    assert_eq!(desk.undo("Undo add Guard · Campaign"), None);
    assert_eq!(desk.page.typed(&guard, "count"), Some("2d"));
    desk.page.set_count(&guard, &Ok(1));
    desk.page.duplicate_row(&guard);
    let copy = desk.keys()[3].clone();
    desk.page.set_count(&copy, &Err("3d".into()));
    assert!(
        desk.undo("Undo add Guard (row 3 of 3) · Campaign · Enemies")
            .is_some()
    );
    assert_eq!(desk.page.typed(&copy, "count"), Some("3d"));

    // A slot can contain the separator between a row key and its field.
    let mut desk = Desk::arena();
    desk.draft().rows[0].key = "guard".into();
    desk.draft().rows[1].key = "guard:captain".into();
    desk.page
        .type_in("guard:captain", "effect", Some("A silver mark".into()));
    desk.page.remove_row("guard");
    assert_eq!(
        desk.page.typed("guard:captain", "effect"),
        Some("A silver mark")
    );
    assert_eq!(
        desk.undo("Undo remove Scout (row 1 of 2) · Campaign · Enemies"),
        None
    );
    assert_eq!(
        desk.page.typed("guard:captain", "effect"),
        Some("A silver mark")
    );

    // Undo of a discard brings back a removal. A roll made in between stays off the other row.
    let mut desk = Desk::arena();
    let [scout, guard] = [0, 1].map(|at| desk.keys()[at].clone());
    desk.page.remove_row(&scout);
    desk.page.discard();
    desk.page.type_in(&scout, ROLL, Some("coins".into()));
    assert_eq!(desk.undo("Undo discard of Arena"), None);
    assert_eq!(
        (desk.keys(), desk.page.typed(&guard, ROLL)),
        (vec![guard.clone()], None)
    );

    // A move changes the place and not the row: the result of the split keeps its Undo.
    let mut desk = Desk::arena();
    let (scout, before) = (desk.keys()[0].clone(), desk.keys());
    desk.page.set_count(&scout, &Ok(4));
    let made = desk.page.change_one(&scout).unwrap();
    desk.page.move_row(&made, &RowMove::Down);
    assert_eq!(
        desk.undo("Undo split Scout (row 1 of 2) · Campaign · Enemies from 4"),
        None
    );
    assert_eq!(
        (desk.keys(), desk.page.row(&scout).unwrap().number()),
        (before, 4)
    );
    assert!(
        desk.page.open.row_acts.is_empty(),
        "the move went with its row"
    );

    // Each reward is a step for Ctrl+Z, and so is the act before them.
    desk.page.duplicate_row(&scout);
    for reward in ["A bell", "A key"] {
        let words = format!("Added “{reward}” to loot.");
        let undo = "Undo add loot";
        assert!(
            desk.page
                .change_loot(&scout, None, vec![reward.into()], words, undo)
        );
    }
    for (left, rows) in [(1, 3), (0, 3), (0, 2)] {
        assert_eq!(desk.back(), None);
        assert_eq!(
            (desk.page.loot(&scout).len(), desk.keys().len()),
            (left, rows)
        );
    }

    // The named button can take A back after B. Redo must use A's exact item and list.
    let mut desk = Desk::arena();
    let [scout, guard] = [0, 1].map(|at| desk.keys()[at].clone());
    let link = "[[Silver/Key|2× Key]]";
    for (key, reward, label) in [(&scout, link, "Undo keys"), (&guard, "A bell", "Undo bell")] {
        assert!(
            desk.page
                .change_loot(key, None, vec![reward.into()], reward.into(), label)
        );
    }
    assert_eq!(desk.undo("Undo keys"), None);
    assert!(desk.page.loot(&scout).is_empty());
    let redo = desk.page.open.row_acts.next(true).expect("Redo the keys");
    assert_eq!(
        acts::undo(&mut desk.page, |p| &mut p.open.row_acts, redo.id),
        None
    );
    assert_eq!(desk.page.loot(&scout), [link]);
    assert_eq!(desk.page.loot(&guard), ["A bell"]);
    assert_eq!(desk.undo("Undo keys"), None);
    let redo = desk.page.open.row_acts.next(true).unwrap();
    desk.page.set_loot(&scout, vec!["New words".into()]);
    assert!(acts::undo(&mut desk.page, |p| &mut p.open.row_acts, redo.id).is_some());
    assert_eq!(desk.page.loot(&scout), ["New words"]);

    // Undo of a move looks at the place alone. The row has another count since.
    let mut desk = Desk::arena();
    let id = desk.scout;
    desk.draft().add_to = None;
    desk.page.add_creature(Roster::Encounter, id, true);
    desk.page.add_creature(Roster::Encounter, id, false);
    let (rows, added) = (desk.keys(), desk.keys()[2].clone());
    desk.page.move_row(&added, &RowMove::Up);
    assert_eq!(desk.undo("Undo add Scout · Campaign"), None);
    assert_eq!((desk.back(), desk.keys()), (None, rows));
    assert_eq!(desk.page.row(&added).unwrap().number(), 1);
    // A reader counts the row up: the editor's button for it could only refuse.
    let arena = desk.draft().id;
    desk.page.add_creature(Roster::Encounter, id, false);
    desk.page.add_to_encounter(Some(arena), id, 1).unwrap();
    assert_eq!(desk.page.row(&added).unwrap().number(), 3);
    assert_eq!(desk.page.open.row_acts.newest_first().count(), 0);

    // One more counts up a plain row, as the search of the editor does. A changed row stays.
    let mut desk = Desk::arena();
    let id = desk.draft().id;
    for (more, number) in [(3, 3), (2, 5)] {
        desk.page
            .add_to_encounter(Some(id), desk.scout, more)
            .unwrap();
        assert_eq!(desk.keys().len(), 3);
        assert_eq!(desk.page.row(&desk.keys()[2]).unwrap().number(), number);
    }
    let added = desk.keys()[2].clone();
    assert_eq!(desk.undo("Undo add Scout · Campaign"), None);
    assert_eq!(desk.page.row(&added).unwrap().number(), 3);
    desk.page.toggle_condition(&added, "Prone");
    desk.page.add_to_encounter(Some(id), desk.scout, 1).unwrap();
    assert_eq!(desk.keys().len(), 4, "a changed row takes no more");
}

#[test]
fn undo_remove_checks_the_person_across_party_and_finder_adds() {
    let mut desk = Desk::new();
    let (path, sheet) = splat_party::members::new_note(&splat_party::members::Form {
        name: "Mira".into(),
        level: "2".into(),
        armor_class: "14".into(),
        max_hp: "12".into(),
        ..Default::default()
    })
    .unwrap();
    write_note_fixture(desk.dir.path(), &path, None, &sheet).unwrap();
    desk.read();
    let id = note_id(&sheet).unwrap();
    desk.page.new_encounter();
    let original = desk.keys()[0].clone();
    desk.page.duplicate_row(&original);
    assert_eq!(desk.keys().len(), 1);
    let other = desk.page.row(&original).unwrap().copy();
    desk.draft().rows.push(other);
    let existing = desk.draft().rows.clone();
    desk.page.remove_row(&original);
    assert_eq!(desk.back(), None);
    assert_eq!(
        desk.draft().rows,
        existing,
        "the duplicate was there before Remove"
    );
    let twin = desk.keys()[1].clone();
    desk.page.rename_row(&twin, "Watch captain");
    desk.page.remove_row(&original);
    desk.page.remove_row(&twin);
    desk.page.add_party();
    let fresh = desk.keys();
    assert!(desk.undo("Undo remove Mira (row 1 of 2) · Party").is_some());
    assert_eq!(
        desk.keys(),
        fresh,
        "a new slot cannot stand in for the old duplicate"
    );
    for party in [false, true] {
        desk.page.new_encounter();
        let original = desk.keys()[0].clone();
        desk.page.remove_row(&original);
        if party {
            desk.page.add_party();
        } else {
            assert_eq!(desk.page.add_creature(Roster::Encounter, id, false), None);
        }
        let new = desk.keys()[0].clone();
        assert_ne!(new, original);
        assert_eq!(desk.back(), None);
        assert!(desk.keys().is_empty());
        desk.redo_row();
        assert_eq!(desk.keys(), std::slice::from_ref(&new));
        desk.page.set_initiative_group(&new, "Lantern");
        let before = desk.draft().rows.clone();
        assert!(desk.undo("Undo remove Mira · Party").is_some());
        assert_eq!(desk.draft().rows, before, "the new slot keeps its edits");
        desk.page.set_count(&new, &Ok(3));
        assert_eq!(desk.page.row(&new).unwrap().number(), 1);
    }
}

#[test]
fn undo_of_a_group_act_keeps_the_other_edits() {
    let mut desk = Desk::arena();
    let (arena, group) = (desk.draft().id, desk.group().id);
    let moved = |act: &acts::Act<_>| act.undo.as_deref() == Some("Undo move Rivals");
    desk.page.set_owner(group, None);
    assert!(desk.page.row_results().any(moved));
    desk.write(RIVALS, &desk.text(RIVALS).replace("splat_schema:", TAGGED));
    desk.refuses();
    desk.page.disk_choice(group, false);
    assert!(desk.group().belongs_to(arena));
    assert!(!desk.page.row_results().any(moved));
    assert_eq!(desk.undo("Undo discard of Rivals"), None);
    assert!(desk.group().for_any());
    assert!(desk.page.row_results().any(moved));
    assert_eq!(desk.undo("Undo move Rivals"), None);
    assert!(desk.group().belongs_to(arena));
    desk.group().notes.loaded("Remain at the gate.");
    assert_eq!(desk.redo_card(), None);
    assert!(desk.group().for_any());
    assert_eq!(desk.group().notes.as_str(), "Remain at the gate.");
    assert_eq!(desk.undo("Undo move Rivals"), None);
    assert!(desk.group().belongs_to(arena));

    let mut desk = Desk::arena();
    let id = desk.group().id;
    // The group brought a side; a later choice about that side is the DM’s.
    desk.page.start_owned_group(None);
    let second = desk.draft().groups[1].id;
    desk.page
        .edit_group(second, |group| group.name = "Second".into());
    desk.page.set_owner(second, None);
    desk.page
        .edit_group(second, |group| group.notes.loaded("Later words."));
    let results = desk
        .page
        .row_results()
        .map(|act| (act.words.as_str(), act.undo.as_deref()));
    assert_eq!(
        results.collect::<Vec<_>>(),
        [(
            "Second moves to any encounter when you save.",
            Some("Undo move Second")
        )],
        "the edit ended creation but left the move"
    );
    assert_eq!(desk.undo("Undo move Second"), None);
    assert_eq!(desk.page.row_results().count(), 0);
    assert_eq!(desk.draft().groups[1].notes.as_str(), "Later words.");
    desk.page.set_owner(second, None);
    desk.page.delete_owned(second);
    desk.page
        .edit_group(id, |group| group.name = "Changed".into());
    assert_eq!(desk.undo("Undo delete group Second"), None);
    assert_eq!(desk.group_names(), ["Changed", "Second"]);
    assert_eq!(desk.draft().groups[1].notes.as_str(), "Later words.");
    desk.page.delete_owned(id);
    assert_eq!(desk.undo("Undo delete group Changed"), None);
    assert_eq!(desk.group_names(), ["Changed", "Second"], "its old place");
    assert_eq!(desk.redo_card(), None);
    assert_eq!(desk.group_names(), ["Second"]);
    assert_eq!(desk.undo("Undo delete group Changed"), None);
    assert_eq!(desk.group_names(), ["Changed", "Second"]);
    assert_eq!(desk.draft().groups[1].notes.as_str(), "Later words.");

    let mut desk = Desk::patrol();
    let source = desk.page.find_groups("Patrol").get(0).unwrap().clone();
    desk.page.new_encounter();
    for copy in [None, Some(&*source)] {
        desk.page.start_owned_group(copy);
        let made = desk.group().clone();
        assert_eq!(desk.back(), None);
        assert!(desk.draft().groups.is_empty());
        assert_eq!(desk.redo_card(), None);
        assert_eq!(desk.group().key, made.key);
        assert_eq!(desk.group().rows, made.rows);
        assert_eq!(desk.back(), None);
        assert!(desk.draft().groups.is_empty());
    }

    // The copy can still return while the saved encounter is closed.
    let mut desk = Desk::patrol();
    let source = desk.page.find_groups("Patrol").get(0).unwrap().clone();
    desk.page.new_encounter();
    desk.page.rename("Watch");
    desk.page.add_creature(Roster::Encounter, desk.guard, true);
    desk.saves();
    desk.read();
    desk.page.start_owned_group(Some(&source));
    assert_eq!(desk.back(), None);
    let needed = desk
        .page
        .draft_uses_creature(desk.scout)
        .expect("the copy needs Scout");
    assert!(needed.contains("Redo copy Patrol"), "{needed}");
    desk.page.back();
    let step = desk.page.row_step(true, false).expect("Redo the copy").id;
    assert_eq!(
        desk.page.draft_uses_creature(desk.scout),
        Some(needed),
        "Back keeps the roster for Redo"
    );
    let (owner, applied) = desk.page.parked_row_owner(step).unwrap();
    assert!(!applied);
    assert_eq!(desk.page.take_parked_row(owner, step), None);
    assert!(desk.page.resume_draft(owner));
    assert_eq!(desk.group_names(), ["Patrol"]);
    let restored = desk.group().rows[0].creature.as_ref().unwrap().id;
    assert_eq!(restored, Some(desk.scout));

    // A saved group joins the roster with its side.
    let mut desk = Desk::patrol();
    let guard = desk.guard;
    desk.page.add_creature(Roster::Group, guard, true);
    let team = &mut desk.alone().more;
    team.side = "rivals".into();
    team.sides.set("rivals", false);
    assert!(desk.page.save());
    desk.read();
    desk.page.new_encounter();
    let scout = desk.scout;
    desk.page.add_creature(Roster::Encounter, scout, true);
    let group = desk.page.find_groups("Patrol").get(0).unwrap().clone();
    let sides = desk.draft().more.sides.clone();
    for changed in [false, true] {
        desk.page.add_saved_group(&group);
        assert_eq!(desk.page.hostility(Table::Roster, "rivals"), Some(false));
        if changed {
            desk.page.set_hostility(Table::Roster, "rivals", true);
        }
        assert_eq!(desk.undo("Undo add Patrol to the roster"), None);
        assert_eq!(desk.draft().more.sides == sides, !changed);
        if !changed {
            desk.redo_row();
            assert_eq!(desk.page.hostility(Table::Roster, "rivals"), Some(false));
            assert_eq!(desk.back(), None);
            assert_eq!(desk.draft().more.sides, sides);
        }
        desk.draft().more.sides.clone_from(&sides);
    }
    // A side that another row uses since stays.
    desk.page.add_saved_group(&group);
    let own = desk.keys()[0].clone();
    desk.page.set_side(&own, "rivals");
    assert_eq!(desk.undo("Undo add Patrol to the roster"), None);
    assert_eq!(desk.page.hostility(Table::Roster, "rivals"), Some(false));
    // The rows of a group go with the results that they got since.
    desk.page.add_saved_group(&group);
    let last = desk.keys()[2].clone();
    desk.page.move_row(&last, &RowMove::Up);
    assert_eq!(desk.undo("Undo add Patrol to the roster"), None);
    assert_eq!(desk.keys(), [own]);
    assert!(desk.page.open.row_acts.is_empty(), "nothing moved is left");

    // A hostile group brings the party declaration with it to a roster with no sides.
    // A later rule can need that declaration even with no party member in the roster.
    desk.page.new_encounter();
    desk.draft().more.sides.clear();
    let mut hostile = (*group).clone();
    hostile.sides.set("rivals", true);
    desk.page.add_saved_group(&hostile);
    assert!(desk.draft().more.sides.contains_key("party"));
    assert_eq!(desk.back(), None);
    assert!(desk.draft().more.sides.is_empty());
    desk.redo_row();
    desk.page.set_hostility(Table::Roster, "pirates", true);
    assert_eq!(desk.undo("Undo add Patrol to the roster"), None);
    let sides = &desk.draft().more.sides;
    assert!(sides.contains_key("party") && sides.contains_key("pirates"));
    assert!(!sides.contains_key("rivals"));

    // A group that was read again is found by its identity, not by its place.
    let mut desk = Desk::arena();
    let scout = desk.scout;
    let add = |desk: &mut Desk, name: &str| {
        desk.page.start_owned_group(None);
        desk.page.add_creature(Roster::Encounter, scout, true);
        let group = desk.draft().groups.last_mut().unwrap();
        group.name = name.into();
        group.id
    };
    let later = add(&mut desk, "Later");
    desk.saves();
    let first = desk.group().id;
    desk.page
        .edit_group(later, |group| group.notes.loaded("My words"));
    desk.page.disk_choice(later, false);
    desk.page.delete_owned(first);
    add(&mut desk, "Third");
    assert_eq!(desk.undo("Undo discard of Later"), None);
    assert_eq!(desk.group_names(), ["Later", "Third"]);
    assert_eq!(desk.group().notes.as_str(), "My words");
}

#[test]
fn a_discarded_draft_comes_back_beside_another_edit() {
    let (mut desk, owl) = Desk::arena_with_owl();
    desk.page.discard();
    assert!(desk.page.row(&owl.key).is_none());
    desk.owl_stays_for_undo();
    assert_eq!(desk.undo("Undo discard of Arena"), None);
    assert_eq!(desk.page.row(&owl.key), Some(&owl));
    desk.page.end_discards();
    assert_eq!(desk.redo_ledger(), None);
    assert!(desk.page.row(&owl.key).is_none());
    desk.owl_stays_for_undo();
    assert_eq!(desk.undo("Undo discard of Arena"), None);
    assert_eq!(desk.page.row(&owl.key), Some(&owl));
    desk.page.discard();
    desk.page.rename("Newer");
    desk.page.end_discards();
    assert_eq!(desk.undo("Undo make creature Owl"), None);
    assert_eq!(desk.draft().name, "Newer");

    let (mut desk, owl) = Desk::arena_with_owl();
    desk.page.remove_row(&owl.key);
    desk.saves();
    desk.page.rename("Earlier");
    desk.page.discard();
    assert_eq!(desk.undo("Undo make creature Owl"), None);
    assert!(!desk.holds("Creatures/Owl.md"));
    assert_eq!(desk.undo("Undo discard of Earlier"), None);
    assert_eq!(desk.draft().name, "Earlier");

    for editor in EDITORS {
        let (mut desk, path) = editor.open();
        editor.edit(&mut desk, "My words");
        let name = desk.page.draft_name().unwrap();
        let label = format!("Undo discard of {name}");
        let row = editor.rows(&mut desk).remove(0);
        desk.page.type_in(&row, "effect", Some("Half typed".into()));
        desk.page.remove_row(&row);
        desk.page.new_creature();
        desk.page.creature_mut().unwrap().fields.name = "Owl".into();
        desk.page.discard();
        desk.page.read_owned_groups();
        assert_eq!(editor.words(&mut desk), "", "the saved note is open again");
        // The creature form belongs to the note that was open.
        assert_eq!(desk.undo("Undo discard of Owl"), None, "{editor:?}");
        assert!(desk.undo(&label).is_some(), "{editor:?}");
        desk.page.close_creature();
        if matches!(editor, Editor::Encounter) {
            let child = desk.group().id;
            assert!(desk.page.return_to(Some(child)));
        } else {
            desk.page.new_group();
        }
        desk.alone().name = "Other changes".into();
        let other = desk.alone().id;
        desk.read();
        assert_eq!(desk.undo(&label), None);
        desk.page.read_owned_groups();
        assert!(desk.page.group(other).is_none());
        assert_eq!(
            desk.page.waiting[&other].title().unwrap().1,
            "Other changes"
        );
        assert_eq!(editor.words(&mut desk), "My words");
        assert!(!desk.text(path).contains("My words"));
        desk.page.end_discards();
        assert_eq!(desk.redo_ledger(), None, "{editor:?}");
        desk.page.read_owned_groups();
        assert_eq!(editor.words(&mut desk), "");
        assert_eq!(
            desk.page.waiting[&other].title().unwrap().1,
            "Other changes"
        );
        assert_eq!(desk.undo(&label), None);
        desk.page.read_owned_groups();
        assert_eq!(editor.words(&mut desk), "My words");
        // The removed row still has its Undo, with what was typed in it.
        assert_eq!(desk.undo(editor.undo_scout()), None, "{editor:?}");
        assert_eq!(desk.page.typed(&row, "effect"), Some("Half typed"));
        // The next change of the note ends it, also after that change was saved.
        desk.page.discard();
        desk.page.read_owned_groups();
        let left = |desk: &mut Desk| {
            desk.page.end_discards();
            let mut acts = desk.page.acts.newest_first();
            acts.any(|act| act.undo.as_ref() == Some(&label))
        };
        assert!(left(&mut desk), "{editor:?}");
        editor.edit(&mut desk, "Newer");
        assert!(!left(&mut desk), "{editor:?}");
    }
}

#[test]
fn a_waiting_group_keeps_only_its_edits_and_follows_its_file() {
    let mut desk = Desk::arena();
    let mut drafts = Drafts::new(Some(desk.active.id));
    let id = desk.draft().id;
    let group = desk.group().id;
    desk.page.back();
    assert!(desk.page.return_to(Some(group)));
    assert_eq!(desk.alone().id, group);
    desk.page.back();
    let session = Some(Uuid::new_v4());
    desk.page.edit_from_plan(group, session).unwrap();
    desk.alone().name = "Waiting".into();
    assert!(desk.page.return_to(Some(group)));
    assert_eq!(desk.alone().name, "Waiting");
    desk.page.back();
    let original = desk.text(RIVALS);
    let new = Uuid::new_v4();
    desk.write(
        RIVALS,
        &original.replace(&group.to_string(), &new.to_string()),
    );
    desk.read();
    desk.page
        .list_act(ListAction::OpenGroup(RIVALS.into()), &desk.active);
    assert_eq!(desk.alone().id, new, "the other file has its own editor");
    desk.write(RIVALS, &original);
    desk.read();
    assert!(desk.page.return_to(Some(group)));
    assert_eq!(desk.alone().name, "Waiting");
    desk.page.discard();
    desk.page.back();
    desk.open(ARENA);
    desk.group().notes.loaded("Arrive later");
    desk.page.back();
    assert!(desk.page.return_to(Some(group)));
    assert_eq!(desk.draft().id, id, "history follows the group's editor");
    assert_eq!(desk.group().notes.as_str(), "Arrive later");
    desk.page.back();
    desk.page.recover(&mut drafts);
    let bytes = String::from_utf8(drafts.writer()().0.unwrap()).unwrap();
    assert!(!bytes.contains("## Roster"), "a clean parent stays on disk");
    let outside = desk.text(ARENA).replace("Arena", "Outside");
    desk.remove(ARENA);
    desk.restart(&mut drafts);
    desk.page.resume_draft(id);
    assert!(!desk.page.editor_open() && desk.page.disk_views().is_empty());
    assert!(desk.page.take_refusal().unwrap().contains(ARENA));
    assert!(!desk.holds(ARENA));
    desk.write(ARENA, &outside);
    desk.rename(RIVALS, "Moved.md");
    desk.restart(&mut drafts);
    assert!(desk.page.resume_draft(id));
    assert_eq!(desk.draft().name, "Outside");
    assert_eq!(desk.group().path, "Moved.md");
    assert_eq!(desk.group().notes.as_str(), "Arrive later");
    desk.write(ARENA, &outside.replace("Outside", "During quit"));
    desk.restart(&mut drafts);
    assert_eq!(desk.draft().name, "During quit");
    assert_eq!(desk.group().notes.as_str(), "Arrive later");
    desk.page.back();
    desk.write("Moved.md", &(desk.text("Moved.md") + "\nMore words.\n"));
    desk.read();
    assert!(
        desk.page.waiting[&id]
            .groups()
            .next()
            .unwrap()
            .disk
            .change
            .is_some()
    );
    desk.remove("Moved.md");
    desk.read();
    desk.page.edit_from_plan(group, None).unwrap();
    assert_eq!(desk.draft().id, id);
    assert!(desk.group().disk.file_gone());
    assert_eq!(desk.group().notes.as_str(), "Arrive later");
}

#[test]
fn drafts_come_back_after_a_restart_with_their_wrong_values() {
    for parked in [false, true] {
        let mut desk = Desk::arena();
        let mut drafts = Drafts::new(Some(desk.active.id));
        let (parent, id) = (desk.draft().id, desk.group().id);
        let member = desk.group().rows[0].key.clone();
        desk.page.set_count(&member, &Err("2d".into()));
        desk.group().notes.loaded("The reserve hides here.");
        desk.draft().notes.loaded("The party arrives.");
        desk.page.start_owned_group(None);
        let new = desk.draft().target().unwrap().id;
        desk.page.delete_owned(new);
        desk.page.delete_owned(id);
        if parked {
            desk.page.new_group();
            desk.alone().name = "Scouts".into();
        }
        desk.restart(&mut drafts);
        if parked {
            assert_eq!(desk.alone().name, "Scouts");
            assert!(desk.page.resume_draft(parent));
        }
        assert_eq!(
            desk.group_names(),
            ["Rivals"],
            "recovery cancels the deletion"
        );
        assert_eq!(desk.group().notes.as_str(), "The reserve hides here.");
        assert_eq!(desk.page.typed(&member, "count"), Some("2d"));
        assert_eq!(desk.draft().notes.as_str(), "The party arrives.");
        desk.page.set_count(&member, &Ok(2));
        desk.saves();
        assert!(desk.text(RIVALS).contains("The reserve hides here."));
        assert!(desk.text(ARENA).contains("The party arrives."));
    }

    let mut desk = Desk::arena();
    let text = desk.text(ARENA).replace("Guard]]", "The spy]]");
    let scout = text.lines().find(|line| line.contains("[[Scout")).unwrap();
    desk.write(ARENA, &text);
    desk.read();
    desk.open(ARENA);
    desk.page.remove_row(&desk.keys()[0]);
    let mut drafts = Drafts::new(Some(desk.active.id));
    desk.restart(&mut drafts);
    desk.saves();
    assert_eq!(desk.text(ARENA), text.replace(&format!("{scout}\n"), ""));

    let mut desk = Desk::patrol();
    let path = "Encounter Groups/Patrol.md";
    let text = desk.text(path);
    let scout = text.lines().find(|line| line.contains("[[Scout")).unwrap();
    let named = "| 1 | [The doorman](splat:dnd2024:creatures/goblin_warrior) |  |  |  |";
    desk.write(path, &text.replace(scout, &format!("{scout}\n{named}")));
    desk.read();
    desk.page
        .list_act(ListAction::OpenGroup(path.into()), &desk.active);
    let key = desk.alone().rows[0].key.clone();
    desk.page.remove_row(&key);
    let mut drafts = Drafts::new(Some(desk.active.id));
    desk.restart(&mut drafts);
    desk.saves();
    assert_eq!(desk.text(path), text.replace(scout, named));

    let mut desk = Desk::arena();
    let saved = desk.text(ARENA);
    let mut drafts = Drafts::new(Some(desk.active.id));
    let [scout, guard] = [0, 1].map(|at| desk.keys()[at].clone());
    let (own, group) = (desk.draft().key, desk.group().key);
    desk.page.edit_notes(own, body("Open with the owl"));
    desk.page.edit_notes(group, body("Arrive on turn two"));
    desk.draft().rows[0].side = "missing".into();
    desk.page.set_count(&guard, &Err("2d".into()));
    desk.page.new_creature();
    desk.page.creature_mut().unwrap().fields.hp = "2d".into();
    // The encounter’s file changes while Splat is closed.
    let outside = saved.replace("splat_schema:", TAGGED);
    desk.write(ARENA, &outside);
    desk.restart(&mut drafts);
    assert_eq!(desk.page.creature_form().unwrap().fields.hp, "2d");
    assert_eq!(desk.group().notes.as_str(), "Arrive on turn two");
    assert_eq!(desk.draft().notes.as_str(), "Open with the owl");
    assert_eq!(desk.draft().rows[0].side, "missing");
    assert_eq!(desk.page.typed(&guard, "count"), Some("2d"));
    desk.page.close_creature();
    desk.page.set_side(&scout, "enemies");
    desk.page.set_count(&guard, &Ok(2));
    desk.refuses();
    assert_eq!(
        desk.text(ARENA),
        outside,
        "the old baseline still guards it"
    );
    let id = desk.draft().id;
    desk.page.disk_choice(id, true);
    assert!(desk.text(ARENA).contains(TAGGED) && desk.text(ARENA).contains("the owl"));
    desk.page.recover(&mut drafts);
    assert!(drafts.is_empty(), "a saved draft is not kept");

    // A roll holds nothing. It stays with its list through a save, a close and a restart.
    let member = desk.group().rows[0].key.clone();
    let own = desk.draft().key.to_string();
    for (key, roll) in [(&own, "gems"), (&guard, "coins"), (&member, "rings")] {
        desk.page.type_in(key, ROLL, Some(roll.into()));
    }
    let rolls = |desk: &mut Desk| {
        let rows = (
            desk.draft().rows[1].key.clone(),
            desk.group().rows[0].key.clone(),
        );
        [desk.draft().key.to_string(), rows.0, rows.1]
            .map(|key| desk.page.typed(&key, ROLL).unwrap_or_default().to_owned())
    };
    assert!(!desk.page.unsaved());
    desk.page.rename("Pit");
    desk.saves();
    assert_eq!(rolls(&mut desk), ["gems", "coins", "rings"]);
    desk.restart(&mut drafts);
    desk.page.read_owned_groups();
    assert_eq!(rolls(&mut desk), ["gems", "coins", "rings"], "still open");
    desk.page.rename("Gate");
    desk.page.discard();
    assert_eq!(desk.undo("Undo discard of Gate"), None);
    desk.page.read_owned_groups();
    assert_eq!(
        rolls(&mut desk),
        ["gems", "coins", "rings"],
        "a clean group keeps its roll"
    );
    desk.page.rename("Pit");
    desk.page.back();
    desk.page.new_encounter();
    assert_eq!(desk.page.all_typed().map(BTreeMap::len).sum::<usize>(), 0);
    desk.page.discard();
    let text = desk.text(ARENA);
    desk.restart(&mut drafts);
    desk.write(ARENA, &text.replace("the owl", "the elk"));
    desk.read();
    desk.open(ARENA);
    let warned = desk
        .page
        .row_results()
        .any(|act| act.words.contains("cleared its pending loot rolls"));
    assert!(
        warned && rolls(&mut desk) == ["", "", "rings"],
        "only the changed file loses its rolls, with notice"
    );
    assert!(desk.draft().notes.as_str().contains("the elk") && !desk.page.unsaved());
    let member = desk.group().rows[0].key.clone();
    desk.page.type_in(&member, ROLL, None);
    desk.page.recover(&mut drafts);
    assert!(drafts.is_empty(), "no roll waits");

    // Each saved roll has the same words. Keep the middle one as the target
    // when an earlier line goes, and through both directions of the history.
    let gems = "Roll gems";
    desk.page.set_loot(&guard, vec![gems.to_owned(); 3]);
    let pending = crate::loot_editor::Roll {
        table: "gems".into(),
        times: 1,
        results: vec![(2, "A ruby".into())],
        replace: Some((1, gems.into())),
        ..Default::default()
    };
    desk.page
        .set_typed(&guard, ROLL, Some(serde_json::to_string(&pending).unwrap()));
    let target = |desk: &Desk| {
        let json = desk.page.typed(&guard, ROLL).unwrap();
        let roll = serde_json::from_str::<crate::loot_editor::Roll>(json).unwrap();
        assert_eq!(roll.results, pending.results);
        roll.replace.unwrap().0
    };
    let remove = |desk: &mut Desk| {
        assert!(desk.page.change_loot(
            &guard,
            Some(0),
            vec![],
            "Removed roll".into(),
            "Undo remove loot"
        ));
    };
    remove(&mut desk);
    assert_eq!(target(&desk), 0, "the chosen roll moved to the first line");
    remove(&mut desk);
    assert!(desk.page.loot(&guard).get(target(&desk)).is_none());
    assert_eq!(desk.undo("Undo remove loot"), None);
    assert_eq!(target(&desk), 0);
    let redo = desk.page.open.row_acts.next(true).unwrap();
    assert_eq!(
        acts::undo(&mut desk.page, |p| &mut p.open.row_acts, redo.id),
        None
    );
    desk.restart(&mut drafts);
    desk.page.read_owned_groups();
    assert_eq!(desk.page.loot(&guard), [gems]);
    assert!(desk.page.loot(&guard).get(target(&desk)).is_none());
    desk.page.set_typed(&guard, ROLL, None);

    desk.page.set_loot(&guard, vec!["Key".into(), "Map".into()]);
    desk.page.type_in(&guard, "loot line 0", Some(" ".into()));
    desk.page
        .type_in(&guard, "loot line 1", Some("Map; ink".into()));
    desk.page.change_loot(
        &guard,
        Some(0),
        vec![],
        "Removed key".into(),
        "Undo remove loot",
    );
    let moved = desk.page.typed(&guard, "loot line 0") == Some("Map; ink");
    desk.undo("Undo remove loot");
    assert!(
        moved
            && desk.page.typed(&guard, "loot line 1") == Some("Map; ink")
            && desk.page.typed(&guard, "loot line 0").is_none(),
        "unfinished words follow the loot line through removal and Undo"
    );
    desk.page.type_in(&guard, "loot line 1", None);
    desk.saves();

    // A pending roll follows a member when the group leaves its encounter.
    let (group, member) = (desk.group().id, desk.group().rows[0].key.clone());
    desk.page.type_in(&member, ROLL, Some("rings".into()));
    desk.page.set_owner(group, None);
    desk.saves();
    assert!(desk.draft().groups.is_empty());
    desk.page.back();
    desk.read();
    assert!(desk.page.return_to(Some(group)));
    let member = desk.alone().rows[0].key.clone();
    assert_eq!(desk.page.typed(&member, ROLL), Some("rings"));

    // A group for a session plan goes there with its first save, also after another page and a
    // restart.
    desk.page.new_group_from_plan("", Some(Uuid::new_v4()));
    desk.page.end_session_route();
    let id = desk.scout;
    desk.page.add_creature(Roster::Group, id, true);
    assert!(!desk.alone().rows.is_empty());
    let key = desk.alone().rows[0].key.clone();
    desk.alone().name = "Ash Pack".into();
    desk.restart(&mut drafts);
    assert_eq!(desk.page.back_to().0, "Session");
    assert_eq!(desk.alone().rows[0].key, key);
    assert!(desk.page.save());
    let link = desk.plan_asks().0.unwrap();
    assert_eq!(link, "[[Encounter Groups/Ash Pack|Ash Pack]]");
    desk.alone().name = "Ash Hounds".into();
    assert!(desk.page.save());
    assert_eq!(desk.plan_asks().0, None, "one link for one group");
    desk.page.end_session_route();
    assert_eq!(desk.page.back_to().0, "Encounters");
}

#[test]
fn the_plan_reserves_fight_and_group_names_before_the_next_read() {
    let mut desk = Desk::new();
    desk.page.make_named("Toll House").unwrap();
    let scout = desk.scout;
    for expected in ["toll house 2", "toll house 3"] {
        desk.page.new_group_from_plan("toll house", None);
        assert_eq!(desk.page.draft_name().unwrap(), expected);
        desk.page.add_creature(Roster::Group, scout, true);
        desk.saves();
    }
    // Sync left two copies with one id. The old path is free, but the name is still taken.
    let original = "Encounters/Toll House.md";
    let words = desk.text(original);
    desk.rename(original, "North.md");
    desk.write("South.md", &words);
    desk.read();
    assert_eq!(desk.page.plan_fights().len(), 2);
    let made = desk.page.make_named("Toll House");
    assert_eq!(
        made.unwrap_err(),
        "An encounter or a group is named Toll House. Type another name."
    );
    desk.read();
    assert_eq!(desk.page.plan_fights().len(), 2);
    assert_eq!(desk.page.next_group_name("toll house"), "toll house 4");
    assert!(!desk.holds(original));
    assert_eq!(desk.text("North.md"), words);
    assert_eq!(desk.text("South.md"), words);
    let mut desk = Desk::arena();
    let rivals = desk.group().id;
    desk.page.set_owner(rivals, None);
    desk.saves();
    desk.page.new_group_from_plan("Rivals", None);
    assert_eq!(desk.page.draft_name().as_deref(), Some("Rivals 2"));
}

#[test]
fn group_creation_checks_the_plan_and_exchanges_only_its_own_file() {
    use splat_session_records::encounters::PlanForm;
    let mut desk = Desk::patrol();
    let path = "Encounter Groups/Patrol.md";
    let original = desk.text(path);
    let mut plans = PlannedIn::default();
    plans.put(
        Uuid::new_v4(),
        1,
        Path::new("Plan.md"),
        vec![PlanForm::Links(vec![path.into()])].into(),
    );
    desk.page.plans_read(&Revised::new(plans));
    let undo = "Undo create group Patrol";
    assert!(
        desk.page
            .acts
            .newest_first()
            .any(|step| step.undo.as_deref() == Some(undo)),
        "Save group must leave its own Undo"
    );
    assert!(desk.undo(undo).is_some_and(|why| why.contains("plan")));
    assert_eq!(desk.text(path), original);
    desk.page.plans_read(&Revised::new(PlannedIn::default()));
    let scout = desk.alone().rows[0].key.clone();
    desk.page.set_typed(&scout, ROLL, Some("gems".into()));
    assert_eq!(desk.undo(undo), None);
    assert!(!desk.holds(path));
    assert!(!desk.page.editor_open());
    assert_eq!(desk.redo_ledger(), None);
    assert_eq!(desk.text(path), original);
    desk.page
        .list_act(ListAction::OpenGroup(path.into()), &desk.active);
    let scout = desk.alone().rows[0].key.clone();
    assert_eq!(desk.page.typed(&scout, ROLL), Some("gems"));
    assert_eq!(desk.undo(undo), None);
    desk.write("Sync.md", &original);
    assert!(
        desk.redo_ledger()
            .is_some_and(|why| why.contains("Sync.md"))
    );
    assert_eq!(desk.text("Sync.md"), original);
    assert!(!desk.holds(path));

    let mut desk = Desk::arena();
    desk.draft().notes.loaded("Save this with the group.");
    desk.page.start_owned_group(None);
    desk.page.add_creature(Roster::Encounter, desk.guard, true);
    let card = desk.draft().groups.last_mut().unwrap();
    card.name = "Relief".into();
    card.notes.loaded("Keep these words.");
    let key = card.key;
    desk.saves();
    let path = "Encounter Groups/Relief.md";
    let words = desk.text(path);
    let saved = desk.text(ARENA);
    // Only the removal history holds the words of this extra row.
    let first = desk.draft().groups[1].rows[0].key.clone();
    desk.page.duplicate_row(&first);
    let extra = desk.draft().groups[1].rows[1].key.clone();
    desk.page.change(&extra, |values| {
        values.note = Some("Wait for the second bell.".into())
    });
    let removed = desk.page.row(&extra).unwrap().clone();
    desk.page.remove_row(&extra);
    let step = desk.page.open.row_acts.next(false).unwrap().id;
    assert!(!desk.page.open.kept());
    desk.group().notes.loaded("Keep the first card.");
    assert_eq!(desk.undo("Undo create group Relief"), None);
    assert_eq!(desk.group_names(), ["Rivals"]);
    assert_eq!(desk.text(ARENA), saved);
    assert!(!desk.holds(path));
    assert_eq!(desk.redo_ledger(), None);
    assert_eq!(desk.group_names(), ["Rivals", "Relief"]);
    assert_eq!(desk.draft().groups[1].key, key);
    assert_eq!(desk.draft().groups[1].notes.as_str(), "Keep these words.");
    assert_eq!(desk.group().notes.as_str(), "Keep the first card.");
    assert_eq!(desk.text(path), words);
    assert_eq!(desk.text(ARENA), saved);
    assert_eq!(
        desk.page.open.row_acts.next(false).map(|act| act.id),
        Some(step),
        "Redo must restore the row history of Relief"
    );
    assert_eq!(desk.back(), None);
    assert_eq!(desk.draft().groups[1].rows[1], removed);
    assert_eq!(desk.group().notes.as_str(), "Keep the first card.");
}

#[test]
fn a_group_from_a_session_plan_is_saved_discarded_and_renamed() {
    let mut desk = Desk::patrol();
    let path = "Encounter Groups/Patrol.md";
    // A group that cannot be saved stays open, and says it once.
    desk.page
        .new_group_from_plan("Ash Pack", Some(Uuid::new_v4()));
    assert_eq!(desk.page.draft_name().unwrap(), "Ash Pack");
    assert_eq!(desk.page.open.focus, Some(EditorFocus::Search));
    assert!(!desk.page.save() && desk.page.save_error().is_none());
    assert_eq!(desk.plan_asks(), (None, None));
    desk.page.discard();
    assert!(!desk.page.editor_open());
    assert_eq!(desk.undo("Undo discard of Ash Pack"), None);
    assert_eq!(desk.page.draft_name().unwrap(), "Ash Pack");
    let scout = desk.scout;
    desk.page.add_creature(Roster::Group, scout, true);
    assert!(desk.page.save());
    assert!(desk.plan_asks().0.is_some(), "also after Undo of a discard");
    let own = note_id(&desk.text(path)).unwrap();
    desk.read();

    desk.page.edit_from_plan(own, None).unwrap();
    desk.alone().name = "Scouts".into();
    assert!(desk.page.save());
    let renamed = Some(("Patrol".into(), "Scouts".into()));
    assert_eq!(desk.plan_asks(), (None, renamed), "it is linked already");
    let name = desk.page.draft_name().unwrap();
    assert_eq!(name, "Scouts", "as the file is now");
    // Saved on its own page, a group makes no link, and its new name goes to the plans.
    desk.alone().name = "Watch".into();
    assert!(desk.page.save());
    let renamed = Some(("Scouts".into(), "Watch".into()));
    assert_eq!(desk.plan_asks(), (None, renamed));
    // The old name also means something else now: the links stay as they are.
    let twin = desk.text(path);
    let id = note_id(&twin).unwrap().to_string();
    let twin = twin.replace(&id, &Uuid::new_v4().to_string());
    desk.write("Twin.md", &twin);
    desk.read();
    desk.page.edit_from_plan(own, None).unwrap();
    desk.alone().name = "Rangers".into();
    assert!(desk.page.save());
    assert_eq!(desk.plan_asks(), (None, None));

    // A group leaves its encounter with the save; the plan does not link one that has an owner.
    let mut desk = Desk::arena();
    let (arena, own, scout) = (desk.draft().id, desk.group().id, desk.scout);
    desk.page.set_owner(own, None);
    assert_eq!(desk.draft().groups.len(), 1);
    desk.saves();
    assert!(desk.draft().groups.is_empty() && !desk.text(RIVALS).contains("splat_encounter:"));
    desk.page.new_group_from_plan("", Some(Uuid::new_v4()));
    desk.page.add_creature(Roster::Group, scout, true);
    let id = desk.alone().id;
    desk.page.set_owner(id, Some(arena));
    assert!(desk.page.save());
    assert_eq!(desk.plan_asks(), (None, None));
}

fn rook(id: Uuid) -> String {
    format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\nsplat_stat_block: '[[Scout]]'\n---\n\nKeeps watch.\n"
    )
}

#[test]
fn npc_repair_help_follows_the_roster_without_replacing_its_stats() {
    let mut desk = Desk::arena();
    let id = Uuid::new_v4();
    desk.write("Rook.md", &rook(id));
    let rule = format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: rule\nsplat_name: Watch\nsplat_rule: {{}}\n---\n"
    );
    desk.write("Rule.md", &rule);
    let ctx = StateContext::new();
    let mut index = crate::lookup::ContentIndex::load(&[], Some(&desk.active)).unwrap();
    desk.page.search = "Rook".into();
    for present in [false, true, false] {
        let row = &mut desk.draft().rows[0];
        if present {
            row.set_npc_id(id);
        } else {
            row.extra.remove("npc_id");
        }
        desk.saves();
        index = index.followed(&[ARENA.to_owned()].into()).unwrap();
        ctx.set(crate::requests::LINK_INDEX, Arc::new(index.clone()));
        let rows = desk.page.duplicate_repairs(&ctx);
        let help = rows[0].files[0].2.as_deref().unwrap();
        assert_eq!(help.contains("Arena"), present, "{help}");
        assert!(
            help.contains("Rule.md") && !help.contains("Replace"),
            "{help}"
        );
    }

    // The linked NPC and its stats have distinct IDs. Undo of the repair must
    // keep the NPC while either a row or its Undo still needs that ID.
    let rows = desk.page.duplicate_repairs(&ctx);
    let copy = &rows[0].files[0].0;
    assert_eq!(copy.path(), "Rook.md");
    desk.page.separate_copy(copy, &[]);
    let separated = desk.text("Rook.md");
    let npc = note_id(&separated).unwrap();
    assert_ne!(npc, id);
    desk.page.choose_destination(None);
    desk.page.add_from_reader(npc, 1).unwrap();
    let added = desk.draft().rows.last().unwrap().clone();
    assert_eq!(added.npc_id(), Some(npc));
    assert_eq!(added.creature.as_ref().unwrap().id, Some(desk.scout));
    let undo = "Undo separate Rook.md";
    assert!(
        desk.undo(undo)
            .expect("the current row needs the NPC")
            .contains("roster")
    );
    assert_eq!(desk.text("Rook.md"), separated);
    let drafts = desk.page.draft_uses();
    let arena = drafts.iter().find(|draft| draft.path == ARENA).unwrap();
    assert!(arena.words.contains(&npc.to_string()));

    desk.page.remove_row(&added.key);
    assert!(desk.page.row(&added.key).is_none());
    assert!(!desk.page.open.uses(npc, None));
    let why = desk
        .undo(undo)
        .expect("the removed row can still come back");
    assert!(why.contains("removed row"), "{why}");
    assert_eq!(desk.text("Rook.md"), separated);
    assert_eq!(desk.back(), None);
    assert_eq!(desk.page.row(&added.key), Some(&added));
    desk.saves();
    desk.read();
    let saved = desk.page.snapshot.as_ref().unwrap();
    assert!(saved.file_uses(npc));
    assert!(saved.file_uses(desk.scout));
    assert_eq!(desk.text("Rule.md"), rule);
}

#[test]
fn a_named_scout_is_not_either_of_two_world_notes_with_the_same_name() {
    let mut desk = Desk::new();
    let [first, second] = [Uuid::new_v4(), Uuid::new_v4()];
    for (path, id) in [("Rook.md", first), ("Other.md", second)] {
        desk.write(path, &rook(id));
    }
    desk.read();
    desk.page.new_encounter();
    desk.draft().name = "Arena".into();
    desk.page.add_creature(Roster::Encounter, desk.scout, true);
    desk.draft().rows[0].change(|values| values.name = Some("Rook".into()));
    desk.saves();
    desk.read();
    desk.open(ARENA);
    desk.page.search = "Rook".into();
    let find = |desk: &mut Desk, id| {
        let found = desk.page.results(Roster::Encounter, &Filter::default());
        found.rows.iter().find(|row| row.id == id).unwrap()
    };
    assert!(!find(&mut desk, first).in_roster);
    let rows = desk.page.roster_lines(&StateContext::new(), None);
    assert!(
        rows[0]
            .facts
            .iter()
            .any(|(words, ..)| words.replace('\u{a0}', " ") == "No World link")
    );
    let original = desk.draft().rows[0].clone();
    desk.page.link_person(Table::Roster, &original.key, second);
    assert_eq!(desk.draft().rows[0].npc_id(), Some(second));
    assert_eq!(desk.back(), None);
    assert_eq!(desk.draft().rows[0], original);
    desk.redo_row();
    assert_eq!(desk.draft().rows[0].npc_id(), Some(second));
    assert_eq!(desk.back(), None);
    assert_eq!(desk.page.replacement_rows("Rook", 0, 10).2, 0);
    let (stats, _, _) = desk.page.replacement_rows("Scout", 0, 10);
    assert!(stats.iter().any(|row| row.id == desk.scout));
    desk.page.add_from_reader(first, 1).unwrap();
    assert!(find(&mut desk, first).in_roster);
    let other = find(&mut desk, second);
    assert!(!other.in_roster);
    assert_eq!(desk.page.copies(Roster::Encounter, &other).0, 0);
    desk.saves();
    desk.read();
    let read = desk.page.snapshot.as_ref().unwrap();
    let entry = |id| &read.catalogue.entries[&id].entry;
    let encounter = entry(desk.page.open_encounter().unwrap());
    assert!(crate::library::encounter_uses_entry(
        encounter,
        entry(first)
    ));
    assert!(!crate::library::encounter_uses_entry(
        encounter,
        entry(second)
    ));
    desk.page.add_from_reader(second, 1).unwrap();
    desk.saves();
    desk.read();
    desk.page.run_path(ARENA, &desk.active).unwrap();
    desk.page.run_reads(Default::default());
    let run = desk.page.run_mut().unwrap();
    assert_eq!(run.rows().len(), 3);
    assert!(run.one_more(0).is_ok());
    for (row, id) in [(1, first), (2, second)] {
        assert_eq!(run.arrivals_in_run()[&id].0, row);
        assert!(run.one_more(row).is_err());
        run.show_arrivals();
        run.pick_creature(id);
        assert_eq!(run.page.selected, row);
        assert!(!run.ad_hoc.has_input());
    }
}

#[test]
fn a_saved_direct_join_recovers_the_note_id_but_a_group_keeps_its_own_id() {
    let mut desk = Desk::arena();
    let id = Uuid::new_v4();
    desk.write("Rook.md", &rook(id));
    desk.read();
    let group_id = desk.group().id;
    let snapshot = desk.page.snapshot.as_ref().unwrap();
    let scout = snapshot.catalogue.entries[&desk.scout].entry.clone();
    let rook = snapshot.catalogue.entries[&id].entry.clone();
    let group = snapshot.groups.by_id(group_id).unwrap().clone();
    desk.page.run_path(ARENA, &desk.active).unwrap();
    let run = desk.page.run_mut().unwrap();
    run.add_group(group.clone(), Some(8)).unwrap();
    run.add_entry_to_fight(Arc::new(scout), Some(&rook), None)
        .unwrap();
    // Older files marked named stat blocks, but only a direct join had the note's ID.
    for row in &mut run.fixture_state().participants[2..] {
        let fields = &mut Arc::make_mut(&mut row.definition).fields;
        fields.remove("splat_run_npc_id");
        fields.insert("splat_run_npc_name".into(), "Rook".into());
    }
    run.changed();
    run.save().unwrap();
    let path = run.path().unwrap().to_path_buf();
    let bytes = fs::read(&path).unwrap();
    desk.page = Encounters::default();
    desk.read();
    desk.page.open_saved_run(&path, &desk.active);
    desk.page.run_reads(Default::default());
    let run = desk.page.run_mut().unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        bytes,
        "reading alone writes nothing"
    );
    assert_eq!(run.arrivals_in_run()[&group.id].0, 2);
    assert!(run.one_more(2).is_ok());
    assert!(run.one_more(3).is_err());
    run.apply(Command::Remove(2)).unwrap();
    run.undo();
    let reopened = crate::encounter_run::Run::open(&path, desk.active.id).unwrap();
    let fields = |at: usize| &reopened.rows()[at].definition.fields;
    assert_eq!(fields(3)["splat_run_npc_id"], id.to_string());
    assert!(!fields(2).contains_key("splat_run_npc_id"));

    // Sync restores the World note after the DM has edited this older Setup.
    desk.page = Encounters::default();
    fs::write(&path, bytes).unwrap();
    let note = desk.text("Rook.md");
    desk.remove("Rook.md");
    desk.read();
    desk.page.open_saved_run(&path, &desk.active);
    desk.page.run_reads(Default::default());
    let run = desk.page.run_mut().unwrap();
    let total = run.rows()[3].initiative;
    run.apply(Command::Initiative(3, Some(42))).unwrap();
    desk.write("Rook.md", &note);
    desk.read();
    desk.page.run_reads(Default::default());
    let run = desk.page.run_mut().unwrap();
    assert!(
        run.one_more(3).is_err(),
        "the note is back in the catalogue"
    );
    run.undo();
    assert_eq!(run.rows()[3].initiative, total);
    run.add_one_more(3);
    assert_eq!(run.rows().len(), 4, "Undo must keep the link");
    let reopened = crate::encounter_run::Run::open(&path, desk.active.id).unwrap();
    assert_eq!(
        crate::world::run_npc_id(&reopened.rows()[3].definition),
        Some(id)
    );
}

#[test]
fn a_group_member_keeps_the_world_note_even_after_a_rename() {
    let mut desk = Desk::patrol();
    let id = Uuid::new_v4();
    let npc = rook(id);
    desk.write("Rook.md", &npc);
    desk.read();
    assert_eq!(desk.page.add_creature(Roster::Group, id, true), None);
    let member = desk.alone().rows[1].key.clone();
    desk.page.duplicate_row(&member);
    assert_eq!(
        desk.alone().rows.len(),
        2,
        "Duplicate uses the member, not its Scout"
    );
    desk.page.set_count(&member, &Ok(3));
    assert_eq!(desk.alone().rows[1].number(), 1);
    assert!(desk.page.add_creature(Roster::Group, id, true).is_some());
    desk.alone().rows[1].change(|values| values.note = Some("Keep the gate".into()));
    desk.saves();
    desk.write(
        "Rook.md",
        &npc.replace("splat_name: Rook", "splat_name: Rook Ambry"),
    );
    desk.read();
    let group = desk.page.find_groups("Patrol").get(0).unwrap().clone();
    desk.page.new_encounter();
    desk.draft().name = "Arena".into();
    desk.page.add_saved_group(&group);
    let keys = desk.keys();
    assert_eq!(
        desk.page.saved_group_blocked(&group).as_deref(),
        Some("Rook is already in this roster.")
    );
    desk.page.add_saved_group(&group);
    assert_eq!(
        desk.keys(),
        keys,
        "the second Add must also leave the ordinary Scout out"
    );
    let key = &keys[1];
    desk.page.duplicate_row(key);
    desk.page.set_count(key, &Ok(2));
    assert_eq!(desk.keys(), keys);
    assert_eq!(desk.draft().rows[1].number(), 1);
    desk.page.remove_row(key);
    desk.page.rename_row(&keys[0], "Watchman");
    assert_eq!(desk.undo("Undo remove Rook (row 2 of 2) · Enemies"), None);
    assert_eq!(desk.keys(), keys);
    assert_eq!(desk.draft().rows[0].overrides["name"], "Watchman");
    assert_eq!(desk.draft().rows[1].overrides["note"], "Keep the gate");
    assert!(desk.page.add_from_reader(id, 1).is_err());
    desk.saves();
    desk.read();
    desk.page.run_path(ARENA, &desk.active).unwrap();
    let run = desk.page.run_mut().unwrap();
    let here = run.arrivals_in_run();
    assert_eq!(here.get(&id).map(|at| at.0), Some(1));
    assert_eq!(run.rows()[1].name, "Rook");
    assert_eq!(
        run.add_group(group, Some(12)).err().as_deref(),
        Some("Rook is already in this fight.")
    );
    assert_eq!(run.rows().len(), 2, "the other Scout did not join alone");
}

#[test]
fn an_npc_count_or_copy_in_markdown_can_be_repaired_before_the_fight() {
    let mut desk = Desk::patrol();
    let id = Uuid::new_v4();
    desk.write("Rook.md", &rook(id));
    desk.read();
    desk.page.add_from_reader(id, 1).unwrap();
    desk.saves();
    let path = desk.alone().path.clone();
    let saved = desk.text(&path);
    let row = saved.lines().find(|line| line.contains("npc=")).unwrap();
    desk.write(&path, &saved.replace(row, &format!("{row}\n{row}")));
    desk.page = Encounters::default();
    desk.read();
    let group = desk.page.find_groups("Patrol").get(0).unwrap().clone();
    let why = "Rook is already in this group.";
    assert_eq!(group.problem.as_deref(), Some(why));
    desk.page
        .list_act(ListAction::OpenGroup(path.clone()), &desk.active);
    assert_eq!(desk.page.fault().unwrap().words, why);
    let lines = desk.page.member_lines(&StateContext::new(), group.id);
    assert_eq!(lines[2].fault.as_deref(), Some(why));
    let bad = row.replace("| 1 |", "| 3 |");
    desk.write(&path, &saved.replace(row, &bad));
    desk.page = Encounters::default();
    desk.read();
    let group = desk.page.find_groups("Patrol").get(0).unwrap().clone();
    assert!(group.problem.as_deref().unwrap().contains("Rook"));
    desk.page
        .list_act(ListAction::OpenGroup(path.clone()), &desk.active);
    let key = desk.alone().rows[1].key.clone();
    assert_eq!(desk.page.fault().unwrap().at, At::Row(key.clone()));
    assert!(desk.page.change_one(&key).is_none());
    desk.page.set_count(&key, &Ok(1));
    desk.saves();
    assert_eq!(desk.text(&path), saved);
    desk.read();
    let group = desk.page.find_groups("Patrol").get(0).unwrap().clone();
    desk.page.new_encounter();
    desk.draft().name = "Arena".into();
    desk.page.add_saved_group(&group);
    desk.saves();
    let saved = desk.text(ARENA);
    let row = saved
        .lines()
        .find(|line| line.contains("| Rook |"))
        .unwrap();
    for edit in [row.replace("| 1 |", "| 2 |"), format!("{row}\n{row}")] {
        let bad = saved.replace(row, &edit);
        desk.write(ARENA, &bad);
        desk.page = Encounters::default();
        desk.read();
        let why = desk.page.run_path(ARENA, &desk.active).unwrap_err();
        assert!(why.contains("Rook"), "{why}");
        assert_eq!(desk.text(ARENA), bad);
        desk.open(ARENA);
        let keys = desk.keys();
        if keys.len() == 3 {
            let lines = desk.page.roster_lines(&StateContext::new(), None);
            assert_eq!(
                lines[2].fault.as_deref(),
                Some("Rook is already in this roster.")
            );
            desk.page.remove_row(&keys[2]);
            assert_eq!(desk.back(), None);
            assert_eq!(desk.keys(), keys);
            assert!(desk.page.fault().is_some());
            desk.page.remove_row(&keys[2]);
        } else {
            assert_eq!(desk.draft().rows[1].number(), 2);
            desk.page.set_count(&keys[1], &Ok(1));
        }
        desk.saves();
        assert_eq!(desk.text(ARENA), saved);
    }
    let key = desk.keys()[1].clone();
    desk.page.remove_row(&key);
    desk.page.add_from_reader(id, 1).unwrap();
    assert!(
        desk.undo("Undo remove Rook (row 2 of 2) · Enemies")
            .is_some()
    );
    assert_eq!(desk.keys().len(), 2);
}

#[test]
fn mixed_group_cost_follows_the_encounter_without_losing_allies() {
    let mut desk = Desk::patrol();
    let (id, scout) = (desk.alone().id, desk.alone().rows[0].key.clone());
    desk.page.set_side(&scout, "Watch");
    desk.page.set_count(&scout, &Ok(2));
    desk.page.add_creature(Roster::Group, desk.guard, true);
    let guard = desk.alone().rows[1].key.clone();
    desk.page.set_side(&guard, "party");
    assert!(desk.page.save());
    let text = desk.text("Guard.md");
    let missing = text.replace("1/4 (XP 50; PB +2)", "");
    assert_ne!(text, missing);
    desk.write("Guard.md", &missing);
    desk.read();
    let group = desk.page.find_groups("Patrol").get(0).unwrap().clone();
    assert_eq!(group.joinable_count(), 3);
    assert!(group.summary().contains("XP 100 ·"), "{}", group.summary());
    assert_eq!(desk.page.members_heading(id), "XP 100");
    desk.page.new_encounter();
    desk.page.set_hostility(Table::Roster, "Watch", false);
    let after = desk.page.group_after(&group);
    assert!(after.contains("3 members · XP 0 ·"), "{after}");
    assert!(after.contains("After Add: XP 0"), "{after}");
    desk.page.start_owned_group(Some(&group));
    let copy = desk.group().id;
    assert_eq!(desk.page.members_heading(copy), "XP 0");
    desk.page.add_saved_group(&group);
    let difficulty = desk.page.difficulty().unwrap();
    assert_eq!((difficulty.xp, difficulty.unknown), (0, 0));
    desk.draft().name = "Watchtower".into();
    desk.group().name = "Tower patrol".into();
    desk.saves();
    desk.read();
    let ledger = desk.ledger();
    let owned = ledger.note(copy).expect("the saved group");
    assert!(matches!(&owned.kind, RowKind::Group { xp: Some(xp), .. } if xp == "0"));
    assert!(owned.detail().contains("XP 0"), "{}", owned.detail());
    desk.page.set_hostility(Table::Roster, "Watch", true);
    assert_eq!(desk.page.members_heading(copy), "XP 100");
    assert_eq!(desk.page.difficulty().unwrap().xp, 100);

    // A clean group has its own editor while its encounter waits for Save.
    let owner = desk.draft().id;
    let check = |desk: &mut Desk, name: &str, hostile: bool| {
        let ledger = desk.ledger();
        let group = ledger.note(copy).unwrap();
        assert_eq!(group.under, format!("For {name}"));
        let expected = if hostile { "100" } else { "0" };
        assert!(matches!(&group.kind, RowKind::Group { xp: Some(xp), .. } if xp == expected));
        assert!(
            group.detail().contains(&format!("XP {expected}")),
            "{}",
            group.detail()
        );
        assert!(desk.page.return_to(Some(copy)));
        assert_eq!(
            desk.page.owner_hostility(Table::Group(copy), "Watch"),
            Some((name.into(), hostile))
        );
        assert_eq!(desk.page.members_heading(copy), format!("XP {expected}"));
    };
    desk.page.rename("The last vigil");
    desk.page.leave_for_list();
    check(&mut desk, "The last vigil (draft)", true);
    desk.page.rename("Gate patrol");
    desk.page.leave_for_list();
    let parked = desk.ledger();
    let row = parked.note(copy).unwrap();
    assert!(matches!(&row.kind, RowKind::Draft { summary, .. } if summary.contains("XP 100")));
    assert!(desk.page.resume_draft(copy));
    desk.page.discard();
    assert!(desk.page.resume_draft(owner));
    desk.page.discard();
    desk.page.leave_for_list();
    check(&mut desk, "Watchtower", false);
    assert_eq!(desk.undo("Undo discard of The last vigil"), None);
    desk.page.read_owned_groups();
    desk.saves();
    desk.read();
    desk.page.leave_for_list();
    check(&mut desk, "The last vigil", true);
    assert!(desk.page.return_to(Some(owner)));
    desk.page.read_owned_groups();
    let guard = desk.group().rows[1].key.clone();
    desk.page.set_side(&guard, "enemies");
    assert_eq!(desk.page.members_heading(copy), "XP 100 + unknown");
}

#[test]
fn a_group_with_unread_members_says_so_and_keeps_the_others() {
    let mut desk = Desk::new();
    let text = format!(
        "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Broken row\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 7 | [[Scout]] | Lookout | HP lots | Keep this row |\n| 2 | [[Scout]] | | | |\n| 1 | [[Lost scout]] | Picket | | |\n",
        Uuid::new_v4()
    );
    desk.write("Broken row.md", &text);
    desk.read();
    let group = desk.page.find_groups("Broken row").get(0).unwrap().clone();
    assert!(group.problem.is_none() && group.summary().contains("2 of 10 can join"));
    let warnings: Vec<_> = group.warnings.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(
        warnings[0],
        "Picket (as Lost scout) · line\u{a0}15: Not in this campaign’s packages."
    );
    let line = "Lookout (as Scout) · line\u{a0}13: ";
    assert!(warnings[1].starts_with(line), "{warnings:?}");
    // The save waits for the DM to repair the row in the file.
    let active = desk.active.clone();
    desk.page
        .list_act(ListAction::OpenGroup("Broken row.md".into()), &active);
    let id = desk.alone().id;
    let picket = desk.page.rows(Table::Group(id)).last().unwrap().key.clone();
    desk.page.remove_row(&picket);
    assert!(!desk.page.save());
    let why = "Broken row.md: Repair flagged table rows before saving this list.";
    assert_eq!(desk.page.save_error(), Some(why));
    assert_eq!(desk.text("Broken row.md"), text);
    assert!(desk.alone().dirty());
}

/// A reader has the numbers, the sides and the lines of the roster that a fight starts with.
#[test]
fn a_reader_shows_the_roster_that_a_fight_starts_with() {
    let mut desk = Desk::new();
    let scout = desk.scout;
    // Start with two unique names. The SRD also has a Guard and a Scout.
    desk.write(
        "Scout.md",
        &desk.text("Scout.md").replace("Scout", "Vale Scout"),
    );
    let file = desk.text("Guard.md").replace("Guard", "Fen Guard");
    let keyed = file.replacen(
        "splat_kind:",
        "splat_key: table:creatures/guard\nsplat_kind:",
        1,
    );
    assert_ne!(keyed, file);
    desk.write("Guard.md", &keyed);
    let note = |kind: &str, fields: &str| {
        let id = Uuid::new_v4();
        let head =
            format!("splat_schema: 2\nsplat_id: {id}\nsplat_kind: {kind}\nsplat_name: Bridge");
        let text = format!("---\n{head}\n---\n\nThe ice is thin.\n");
        let mut entry = Entry::parse("Bridge.md", &text).unwrap();
        entry.fields.extend(map(fields));
        (entry, Revised::new(()).revision())
    };
    let slot = |key: &str, creature: &str, side: &str, more: &str| {
        format!(
            "  - {{key: {key}, creature: {creature}, side: {side}, controller: {{kind: manual, role: gm}}{more}}}\n"
        )
    };
    let (by_id, by_key) = (format!("{{id: {scout}}}"), "{key: 'table:creatures/guard'}");
    let encounter = |rounds: u32| {
        let roster = [
            slot("a", by_key, "party", ", count: 2"),
            slot("b", &by_id, "enemies", ", count: 3"),
            // A zero that the DM left there makes no second line.
            slot("c", &by_id, "enemies", ", initial: {temporary_hp: 0}"),
            slot("d", &by_id, "enemies", ", initial: {hp: 3}"),
            slot(
                "e",
                by_key,
                "enemies",
                ", overrides: {name: Fang, max_hp: {add: 10}}",
            ),
            slot(
                "f",
                &by_id,
                "enemies",
                ", overrides: {name: Old, max_hp: {set: 10}}",
            ),
        ];
        let rest = format!("  sides: {{}}\n  limits: {{rounds: {rounds}}}\n");
        note(
            "encounter",
            &format!("splat_encounter:\n  roster:\n{}{rest}", roster.concat()),
        )
    };
    desk.read();
    let mut words = |(entry, revision): &(Entry, Revision)| {
        let words = desk.page.roster_words(entry, *revision);
        words.expect("a roster that Splat can read").0.to_string()
    };
    let table = "| Enemies | AC | HP |\n| --- | --- | --- |\n\
         | [[Fen Guard\\|Fang]] | 15 | 20 |\n\
         | [[Vale Scout\\|Old]] | 15 | 10 |\n\
         | [[Vale Scout]] | 15 | 3/10 |\n\
         | 4 × [[Vale Scout]] | 15 | 10 |\n\n\
         **Party:** 2 × [[Fen Guard]]\n\n";
    assert_eq!(words(&encounter(20)), format!("{table}The ice is thin."));
    let limit = "**Round limit:** 12\n\n";
    assert_eq!(
        words(&encounter(12)),
        format!("{table}{limit}The ice is thin.")
    );

    let members = format!(
        "  side: enemies\n  members:\n  - {{creature: {by_id}, count: 2}}\n\
         \x20 - {{creature: {by_id}, overrides: {{side: watch}}}}\n"
    );
    let group = note(
        "encounter_group",
        &format!("splat_encounter_group:\n{members}"),
    );
    assert_eq!(
        words(&group),
        "| Enemies | AC | HP |\n| --- | --- | --- |\n| 2 × [[Vale Scout]] | 15 | 10 |\n\n\
         | Watch | AC | HP |\n| --- | --- | --- |\n| [[Vale Scout]] | 15 | 10 |\n\n\
         The ice is thin."
    );

    // A creature that its own note starts hurt says so, unless its row says another number or
    // maximum.
    let hurt = content::formats::patch_model(
        &desk.text("Scout.md"),
        &[("splat_initial", Some(map("{hp: 4}").into()))],
    );
    desk.write("Scout.md", &hurt.unwrap());
    desk.read();
    let (entry, revision) = encounter(20);
    let words = desk.page.roster_words(&entry, revision).unwrap().0;
    assert!(
        words.contains("4 × [[Vale Scout]] | 15 | 4/10")
            && words.contains("[[Vale Scout]] | 15 | 3/10"),
        "{words}"
    );
    assert!(words.contains("Old]] | 15 | 10 |"), "{words}");

    // A namesake makes a link by name unsafe, even for a row with a display name.
    let other = desk
        .text("Scout.md")
        .replace(&scout.to_string(), &Uuid::new_v4().to_string());
    desk.write("Other Scout.md", &other);
    desk.read();
    for ((entry, revision), name) in [(encounter(20), "Old"), (group, "Vale Scout")] {
        let words = desk.page.roster_words(&entry, revision).unwrap().0;
        assert!(
            words.contains(&format!(r"[[{scout}\|{name}]] · Scout.md")),
            "{words}"
        );
    }
}

#[test]
fn keep_in_ready_exchanges_only_the_listed_file() {
    let mut desk = Desk::arena();
    let id = desk.draft().id;
    desk.page.back();
    let original = desk.text(ARENA);
    desk.page.list_act(ListAction::KeepReady(id), &desk.active);
    let kept = desk.text(ARENA);
    assert_ne!(kept, original);
    let undo = "Undo change to Ready status for Arena";
    assert_eq!(desk.undo(undo), None);
    assert_eq!(desk.text(ARENA), original);
    assert_eq!(desk.redo_ledger(), None);
    assert_eq!(desk.text(ARENA), kept);
    assert_eq!(desk.undo(undo), None);
    let outside = format!("{original}Another note.");
    desk.write(ARENA, &outside);
    assert!(desk.redo_ledger().is_some());
    assert_eq!(desk.text(ARENA), outside);
}

#[test]
fn a_removed_note_comes_back_and_never_over_another() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    let home = tempfile::tempdir().unwrap();
    set_test_trash(TestTrash {
        data: Some(home.path().into()),
        top: None,
    });
    // Sync brings a saved fight back between Undo and Redo, before the next poll.
    let mut desk = Desk::arena();
    let (fight, _) = desk.paused();
    let saved = fs::read(&fight).unwrap();
    fs::remove_file(&fight).unwrap();
    desk.page.read_runs_again(&desk.active);
    desk.page.back();
    desk.read();
    let before = desk.text(ARENA);
    let ledger = desk.ledger();
    let at = ledger.row_of(&format!("encounter:{ARENA}")).unwrap();
    let RowKind::Ready { note, .. } = &ledger.rows[at].kind else {
        panic!("the saved encounter");
    };
    fs::write(&fight, &saved).unwrap();
    desk.page
        .list_act(ListAction::Remove(note.clone()), &desk.active);
    assert!(
        desk.page
            .take_refusal()
            .is_some_and(|why| why.contains("saved fights")),
        "Delete must recheck saved fights before removing Arena"
    );
    assert_eq!(desk.text(ARENA), before);
    assert_eq!(fs::read(&fight).unwrap(), saved);
    fs::remove_file(&fight).unwrap();
    desk.page
        .list_act(ListAction::Remove(note.clone()), &desk.active);
    assert!(!desk.holds(ARENA));
    assert_eq!(desk.undo("Undo delete encounter Arena"), None);
    fs::write(&fight, &saved).unwrap();
    assert!(
        desk.redo_ledger()
            .is_some_and(|why| why.contains("saved fights")),
        "Redo must recheck saved fights before removing Arena"
    );
    assert_eq!(desk.text(ARENA), before);
    assert_eq!(fs::read(&fight).unwrap(), saved);

    let (mut desk, _) = Desk::arena_with_owl();
    desk.saves();
    let original = desk.text(ARENA);
    desk.page.back();
    desk.read();
    let ledger = desk.ledger();
    let at = ledger.row_of(&format!("encounter:{ARENA}")).unwrap();
    let RowKind::Ready { note, .. } = &ledger.rows[at].kind else {
        panic!("the saved encounter");
    };
    desk.page
        .list_act(ListAction::Remove(note.clone()), &desk.active);
    assert!(!desk.holds(ARENA));
    desk.owl_stays_for_undo();
    assert_eq!(desk.undo("Undo delete encounter Arena"), None);
    assert_eq!(desk.text(ARENA), original);

    let name = "The captain’s wager";
    desk.page.rename_note(note, name, &desk.active).unwrap();
    assert!(desk.text(ARENA).contains(name));
    assert_eq!(desk.undo(&format!("Undo rename {name}")), None);
    assert_eq!(desk.text(ARENA), original);
    let synced = original.replace("Arena", "From sync");
    assert_ne!(synced, original);
    desk.write(ARENA, &synced);
    let redo = desk.page.acts.next(true).unwrap();
    assert!(acts::undo(&mut desk.page, |page| &mut page.acts, redo.id).is_some());
    assert_eq!(desk.text(ARENA), synced);
    desk.page.acts.take_refusal().unwrap();
    let (id, _, copy, _) = desk.page.acts.copies().next().expect("the saved title");
    assert_eq!((id, &**copy), (redo.id, name));

    let mut desk = Desk::patrol();
    let path = "Encounter Groups/Patrol.md";
    let text = desk.text(path);
    let active = desk.active.clone();
    let shown = |desk: &mut Desk| {
        let ledger = desk.ledger();
        let at = ledger.row_of(&format!("group:{path}")).unwrap();
        match &ledger.rows[at].kind {
            RowKind::Group { note, .. } => note.clone(),
            _ => panic!("a group row"),
        }
    };
    let old = shown(&mut desk);
    let other = "Encounter Groups/Game.md";
    let game = splat_content_ui::library::note_text("Old", "campaign", Some("old"));
    desk.write(other, &game);
    for action in [
        ListAction::Remove(old.clone()),
        ListAction::Duplicate(old.clone()),
    ] {
        desk.page.list_act(action, &active);
        assert!(
            desk.holds(path),
            "the displayed row belongs to a different campaign now"
        );
        assert_eq!(desk.text(path), text);
        assert!(!desk.holds("Encounter Groups/Patrol copy.md"));
        assert!(
            desk.page
                .take_refusal()
                .is_some_and(|why| why.contains(path))
        );
    }
    desk.remove(other);
    // The file changed after the list was drawn.
    let synced = text.clone() + "\nFrom a sync.\n";
    desk.write(path, &synced);
    desk.page.list_act(ListAction::Remove(old.clone()), &active);
    assert_eq!(desk.text(path), synced);
    assert!(desk.page.take_refusal().is_some());
    desk.page.list_act(ListAction::Duplicate(old), &active);
    assert_eq!(
        desk.page.take_refusal().as_deref(),
        Some("The note changed on disk. Nothing was copied.")
    );
    desk.read();
    let now = shown(&mut desk);
    desk.page.list_act(ListAction::Remove(now), &active);
    assert!(!desk.holds(path));
    let trashed = home.path().join("Trash/files/Patrol.md");
    assert_eq!(fs::read_to_string(&trashed).unwrap(), synced);
    // Another note at the path, or the same group somewhere else, stays.
    for other in [path, "Synced.md"] {
        let words = if other == path { "A new note" } else { &synced };
        desk.write(other, words);
        assert!(desk.undo("Undo delete group Patrol").is_some(), "{other}");
        assert_eq!(desk.text(other), words);
        desk.remove(other);
    }
    desk.write(other, &game);
    let why = desk.undo("Undo delete group Patrol").unwrap();
    assert!(why.contains(path) && !desk.holds(path), "{why}");
    desk.remove(other);
    assert_eq!(desk.undo("Undo delete group Patrol"), None);
    assert_eq!(desk.text(path), synced);
    assert!(!trashed.exists());
    assert_eq!(desk.redo_ledger(), None);
    assert!(!desk.holds(path));
    assert_eq!(fs::read_to_string(&trashed).unwrap(), synced);
    assert_eq!(desk.undo("Undo delete group Patrol"), None);
    assert_eq!(desk.text(path), synced);
    let outside = format!("{synced}New words.");
    desk.write(path, &outside);
    assert!(desk.redo_ledger().is_some());
    assert_eq!(desk.text(path), outside);

    // Splat makes another note at the path and takes it back before the Undo.
    for (mut desk, noun, source, copy) in [
        (
            Desk::patrol(),
            "group",
            "Encounter Groups/Patrol.md",
            "Encounter Groups/Patrol copy.md",
        ),
        (
            Desk::arena(),
            "group",
            RIVALS,
            "Encounter Groups/Rivals copy.md",
        ),
        (
            Desk::arena(),
            "encounter",
            ARENA,
            "Encounters/Arena copy.md",
        ),
    ] {
        let active = desk.active.clone();
        let shown = |desk: &mut Desk, path: &str| {
            let ledger = desk.ledger();
            let at = ledger.row_of(&format!("{noun}:{path}")).unwrap();
            match &ledger.rows[at].kind {
                RowKind::Group { note, .. } | RowKind::Ready { note, .. } => note.clone(),
                _ => panic!("a note"),
            }
        };
        let duplicate = |desk: &mut Desk| {
            let note = shown(desk, source);
            desk.page.list_act(ListAction::Duplicate(note), &active);
            assert!(desk.holds(copy));
            desk.page.back();
            desk.read();
        };
        desk.page.back();
        duplicate(&mut desk);
        let words = desk.text(copy) + "\nThe captain limps.\n";
        desk.write(copy, &words);
        desk.read();
        let first = shown(&mut desk, copy);
        desk.page.list_act(ListAction::Remove(first), &active);
        assert!(!desk.holds(copy));
        desk.read();
        duplicate(&mut desk);
        let name = Path::new(copy).file_stem().unwrap().to_str().unwrap();
        let copied = desk.text(copy);
        let label = format!("Undo copy {noun} {name}");
        assert_eq!(desk.undo(&label), None);
        assert!(!desk.holds(copy));
        if source == RIVALS {
            desk.open(ARENA);
            assert_eq!(desk.group_names(), ["Rivals"]);
        }
        assert_eq!(desk.redo_ledger(), None);
        assert_eq!(desk.text(copy), copied);
        if source == RIVALS {
            desk.read();
            assert_eq!(desk.group_names(), ["Rivals", "Rivals copy"]);
        }
        assert_eq!(desk.undo(&label), None);
        assert!(!desk.holds(copy));
        assert_eq!(desk.undo(&format!("Undo delete {noun} {name}")), None);
        assert_eq!(desk.text(copy), words);
    }

    // A confirmation belongs only to the deletion the DM saw.
    set_test_trash(Default::default());
    desk.read();
    let note = shown(&mut desk);
    let plan = note.deletion(&active).unwrap();
    assert!(plan.needs_confirmation());
    desk.page.remove_note(note, &plan.confirmed()).unwrap();
    assert!(!desk.holds(path));
    assert_eq!(desk.undo("Undo delete group Patrol"), None);
    assert_eq!(desk.text(path), outside);
    assert!(
        desk.redo_ledger()
            .is_some_and(|why| why.contains("no Trash"))
    );
    assert_eq!(desk.text(path), outside);
}

impl Desk {
    #[track_caller]
    fn owl_stays_for_undo(&mut self) {
        let why = self
            .undo("Undo make creature Owl")
            .expect("Undo still needs Owl");
        assert!(
            (why.contains("Undo") || why.contains("Redo")) && self.holds("Creatures/Owl.md"),
            "{why}"
        );
    }

    fn save_owl(&mut self) {
        let form = self.page.creature_mut().unwrap();
        form.fields.name = "Owl".into();
        form.fields.hp = "5".into();
        form.fields.armor_class = "12".into();
        self.page.save_creature();
    }

    fn arena_with_owl() -> (Self, Row) {
        let mut desk = Self::arena();
        desk.draft().add_to = None;
        desk.page.new_creature();
        desk.save_owl();
        assert!(desk.page.creature_form().is_none());
        let owl = desk.draft().rows[2].clone();
        (desk, owl)
    }
}

#[test]
fn undo_make_creature_keeps_a_reused_slot_after_reload() {
    let (mut desk, owl) = Desk::arena_with_owl();
    let id = owl.creature.as_ref().unwrap().id.unwrap();
    desk.saves();
    desk.page.leave();
    // Edit the Creature cell in Markdown. The slot in the Note cell stays.
    let original = format!(r"[[Creatures/Owl\|Owl]] %% splat id={id} %%");
    let replacement = format!(r"[[Guard\|Guard]] %% splat id={} %%", desk.guard);
    let outside = desk.text(ARENA).replace(&original, &replacement);
    desk.write(ARENA, &outside);
    desk.read();
    desk.open(ARENA);
    let key = &owl.key;
    let row = desk.page.row(key).unwrap();
    assert_eq!(row.creature.as_ref().unwrap().id, Some(desk.guard));
    desk.page
        .change(key, |own| own.note = Some("At the west gate".into()));
    let before = desk.draft().rows.clone();
    assert_eq!(desk.undo("Undo make creature Owl"), None);
    assert!(!desk.holds("Creatures/Owl.md"));
    assert_eq!(
        desk.draft().rows,
        before,
        "keep the replacement and its new Note"
    );
    desk.saves();
    assert!(desk.text(ARENA).contains("At the west gate"));
}

#[test]
fn undo_make_creature_keeps_the_file_while_undo_can_restore_its_row() {
    let mut desk = Desk::arena();
    let group = desk.group().id;
    desk.page.new_creature();
    desk.save_owl();
    let owl = desk.group().rows[1].clone();
    desk.page.disk_choice(group, false);
    assert!(desk.page.row(&owl.key).is_none());
    desk.owl_stays_for_undo();
    assert_eq!(desk.undo("Undo discard of Rivals"), None);
    assert_eq!(desk.page.row(&owl.key), Some(&owl));
    assert_eq!(desk.undo("Undo make creature Owl"), None);

    for edited in [false, true] {
        let (mut desk, owl) = Desk::arena_with_owl();
        if edited {
            desk.page
                .change(&owl.key, |own| own.note = Some("Wait by the gate.".into()));
            desk.page.set_count(&owl.key, &Err("2d".into()));
        }
        let removed = desk.page.row(&owl.key).unwrap().clone();
        desk.page.remove_row(&owl.key);
        let undo = desk
            .page
            .row_results()
            .next()
            .unwrap()
            .undo
            .clone()
            .unwrap();
        assert!(undo.starts_with("Undo remove Owl"));
        desk.draft().notes.loaded("An unrelated edit.");
        let why = desk
            .undo("Undo make creature Owl")
            .expect("the row can still come back");
        assert!(why.contains("removed row"), "{why}");
        assert!(desk.holds("Creatures/Owl.md"));
        assert_eq!(desk.undo(&undo), None);
        assert_eq!(desk.page.row(&owl.key), Some(&removed));
        assert_eq!(desk.page.typed(&owl.key, "count"), edited.then_some("2d"));
        assert_eq!(desk.draft().notes.as_str(), "An unrelated edit.");
        if edited {
            desk.page.remove_row(&owl.key);
            desk.saves();
        }
        assert_eq!(desk.undo("Undo make creature Owl"), None);
        assert!(!desk.holds("Creatures/Owl.md"));
        assert!(desk.page.row(&owl.key).is_none());
    }
}

#[test]
fn undo_make_creature_checks_the_owner_of_an_identical_row() {
    let (mut desk, owl) = Desk::arena_with_owl();
    desk.page.remove_row(&owl.key);
    desk.page.new_encounter();
    // A roster copied to another encounter can have the very same row and slot.
    desk.draft().rows.push(owl.clone());
    let why = desk.undo("Undo make creature Owl");
    assert!(why.is_some_and(|why| why.starts_with("Owl stays.")));
    assert!(desk.holds("Creatures/Owl.md"));
    assert_eq!(desk.page.row(&owl.key), Some(&owl));
}

#[test]
fn undo_make_creature_keeps_unfinished_input_in_a_reused_slot() {
    let (mut desk, owl) = Desk::arena_with_owl();
    let key = &owl.key;
    let guard = desk.guard;
    desk.page
        .edit_row(key, |row| row.creature = Some(EntryRef::id(guard)));
    desk.page.set_count(key, &Err("2d".into()));
    let before = desk.draft().rows.clone();
    assert_eq!(desk.undo("Undo make creature Owl"), None);
    assert!(!desk.holds("Creatures/Owl.md"));
    assert_eq!(
        desk.draft().rows,
        before,
        "the unfinished count still has its row"
    );
    assert_eq!(desk.page.typed(key, "count"), Some("2d"));
}

#[test]
fn two_unwritten_copies_keep_their_rows_and_ids_in_either_save_order() {
    for first in [0, 1] {
        let mut desk = Desk::new();
        let mut drafts = Drafts::new(Some(desk.active.id));
        let catalogue = &desk.page.snapshot.as_ref().unwrap().catalogue;
        let source = catalogue
            .entries
            .values()
            .find(|e| e.entry.name == "Aboleth" && e.entry.kind == "creature")
            .unwrap()
            .entry
            .id;
        let copies = ["East", "West"].map(|name| {
            desk.page.new_encounter();
            desk.draft().name = name.into();
            let owner = desk.draft().id;
            assert_eq!(
                desk.page.add_creature(Roster::Encounter, source, true),
                None
            );
            let key = desk.keys().pop().unwrap();
            desk.page.make_it_yours(&key, CreatureField::Name);
            let form = desk.page.creature_mut().unwrap();
            form.fields.name = name.into();
            form.fields.body.push_str(&format!("\n\nThe {name} gate."));
            (owner, key, form.id().unwrap(), form.text().unwrap())
        });
        let save = |desk: &mut Desk, at: usize, path: &str| {
            let (_, key, id, text) = &copies[at];
            assert_eq!(desk.page.copy_target(), Some(CopyTo::Row(key.clone())));
            desk.page.save_creature();
            assert!(desk.page.creature_form().is_none());
            assert_eq!(desk.text(path), *text);
            assert_eq!(
                desk.page.row(key).unwrap().creature,
                Some(EntryRef::id(*id))
            );
        };
        assert!(desk.page.resume_draft(copies[first].0));
        save(&mut desk, first, "Aboleth copy.md");
        let second = 1 - first;
        assert!(desk.page.resume_draft(copies[second].0));
        desk.page.save_creature();
        let form = desk.page.creature_form().unwrap();
        assert_eq!(form.path, "Aboleth copy 2.md");
        assert!(form.error.as_ref().unwrap().contains(&form.path));
        assert!(!desk.holds(&form.path));
        assert!(desk.page.creature_disk().is_none());
        desk.restart(&mut drafts);
        assert_eq!(desk.page.creature_form().unwrap().path, "Aboleth copy 2.md");
        desk.write("Aboleth copy 2.md", "Words from a sync.");
        desk.page.save_creature();
        assert_eq!(desk.page.creature_form().unwrap().path, "Aboleth copy 3.md");
        save(&mut desk, second, "Aboleth copy 3.md");
        assert_eq!(desk.text("Aboleth copy 2.md"), "Words from a sync.");
        assert_eq!(desk.text("Aboleth copy.md"), copies[first].3);
    }
}

#[test]
fn a_creature_form_keeps_the_note_and_meets_its_file() {
    let mut desk = Desk::arena();
    let text = desk
        .text("Scout.md")
        .replace("---\n\n", "---\n\n%% My comment %%\n\n");
    desk.write("Scout.md", &text.replace('\n', "\r\n"));
    desk.read();
    let key = desk.keys()[0].clone();
    desk.page.make_it_yours(&key, CreatureField::Hp);
    desk.page.creature_mut().unwrap().fields.hp = "17".into();
    desk.page.new_encounter();
    desk.page.add_creature(Roster::Encounter, desk.scout, true);
    let other = desk.draft().id;
    let second = desk.keys()[0].clone();
    desk.page.make_it_yours(&second, CreatureField::Hp);
    assert_eq!(desk.page.creature_form().unwrap().fields.hp, "17");
    assert_eq!(desk.draft().name, "Arena");
    assert_eq!(
        desk.page.editors().filter(|e| e.creature.is_some()).count(),
        1
    );
    assert!(desk.page.waiting.contains_key(&other));
    desk.page.close_creature();
    let edit = |desk: &mut Desk, hp: &str| {
        desk.page.make_it_yours(&key, CreatureField::Hp);
        desk.page.creature_mut().unwrap().fields.hp = hp.into();
        desk.page.save_creature();
        desk.page.creature_form().is_none()
    };
    assert!(edit(&mut desk, "19"));
    let saved = desk.text("Scout.md");
    assert_eq!(
        saved,
        text.replace("| Hit Points | 10 |", "| Hit Points | 19 |"),
        "only the HP changed"
    );
    // A new rating brings its own XP and bonus. The DM's words between them stay.
    let hint = "XP 50, double after dusk; PB +2";
    let rated = |cell: &str| saved.replace("1/4 (XP 50; PB +2)", cell);
    let plain = "6 (XP 2300; PB +3)";
    for (cell, cr, after) in [
        ("1/4 (XP 50; PB +2)", "6", plain),
        ("1/4 (XP 50; PB +2)", "", ""),
        (
            &format!("1/4 ({hint}) [[Patrol]]"),
            "6",
            "6 (XP 2300, double after dusk; PB +3) [[Patrol]]",
        ),
        (&format!("1/4 ({hint})"), "", &format!("({hint})")),
        (
            "1/4 (XP 50; PB +2) [[Patrol]]",
            "",
            "(XP 50; PB +2) [[Patrol]]",
        ),
        (
            "1/4 (50 XP; PB +2) [[XP 2024 Rules]]",
            "6",
            "6 (2300 XP; PB +3) [[XP 2024 Rules]]",
        ),
        ("TBD", "6", "6 TBD (XP 2300; PB +3)"),
        // Not saved, with a reason in the form: more than a rating, and a number of the DM.
        ("TBD", "6 [[Patrol]]", "TBD"),
        ("1/4 (XP 50; PB +2)", "6 (2,500 XP)", "1/4 (XP 50; PB +2)"),
        (
            "1/4 (XP 25 more at night)",
            "6",
            "1/4 (XP 25 more at night)",
        ),
    ] {
        desk.write("Scout.md", &rated(cell));
        desk.read();
        desk.page.make_it_yours(&key, CreatureField::Cr);
        desk.page.creature_mut().unwrap().fields.cr = cr.into();
        desk.page.save_creature();
        assert_eq!(desk.text("Scout.md"), rated(after), "{cell} to {cr}");
        if let Some(form) = desk.page.creature_mut() {
            assert_eq!((after, form.fields.cr.as_str()), (cell, cr));
            let number = Rating::new(cr).is_some();
            let why = if number {
                "Scout.md: Splat cannot tell"
            } else {
                "CR takes only"
            };
            let error = form.error.as_deref();
            assert!(
                error.is_some_and(|error| error.starts_with(why)),
                "{error:?}"
            );
            desk.page.close_creature();
        }
    }
    desk.write("Scout.md", &saved);
    desk.read();
    desk.page.make_it_yours(&key, CreatureField::Hp);
    let fields = &mut desk.page.creature_mut().unwrap().fields;
    fields.hp.clear();
    fields.body = "**The scout** waits.  \n\nA second line.\n".into();
    let mine = fields.clone();
    let outside = format!("{saved}\nA warning.\n");
    desk.write("Scout.md", &outside);
    desk.page.save_creature();
    let copy = desk.page.creature_disk().unwrap().draft;
    assert!(
        copy.contains("Hit points: \n") && copy.ends_with(&mine.body),
        "copy the unfinished form: {copy:?}"
    );
    desk.page.edit_conflict(None);
    desk.page.creature_mut().unwrap().fields.hp = "21".into();
    desk.page.save_creature();
    let view = desk.page.creature_disk().unwrap();
    assert!(view.differences.is_ok() && view.draft.contains(&mine.body));
    let draft = Entry::parse("Scout.md", &view.draft).unwrap();
    assert_eq!(draft.stat("max_hp"), Some(21), "the new body had no table");
    assert_eq!(desk.text("Scout.md"), outside);
    desk.page.close_creature();
    desk.write("Scout.md", &saved);
    desk.read();
    // Changed, moved and gone under the form.
    desk.page.make_it_yours(&key, CreatureField::Hp);
    // An act on another file of the campaign asks for the files with an open edit.
    let open = |desk: &Desk| {
        let mut uses = desk.page.draft_uses().into_iter();
        uses.any(|edit| edit.path == "Scout.md" && !edit.words.is_empty())
    };
    assert!(!open(&desk), "a form with no change is no edit");
    desk.page.creature_mut().unwrap().fields.hp = "20".into();
    assert!(open(&desk));
    desk.rename("Scout.md", "Moved.md");
    let outside = saved.clone() + "\nThe DM's words\n";
    desk.write("Moved.md", &outside);
    desk.page.save_creature();
    assert_eq!(desk.text("Moved.md"), outside);
    let view = desk.page.creature_disk().unwrap();
    assert_eq!(view.disk.unwrap().0, "Moved.md");
    assert_eq!(
        view.draft,
        outside.replace("| Hit Points | 19 |", "| Hit Points | 20 |")
    );
    assert!(
        view.facts
            .iter()
            .any(|line| line.contains("Hit points in Moved.md"))
    );
    let fields = desk.page.creature_mut().unwrap().fields.clone();
    desk.page.creature_mut().unwrap().fields.hp = "3d".into();
    desk.page.creature_mut().unwrap().fields.body = "Wait for the signal.".into();
    let copy = desk.page.creature_disk().unwrap().copy_text();
    assert!(copy.contains("Hit points: 3d") && copy.ends_with("Wait for the signal."));
    assert!(Entry::parse("Moved.md", &copy).is_err(), "{copy}");
    desk.page.creature_mut().unwrap().fields = fields;
    let later = format!("{outside}A second change.\n");
    desk.write("Moved.md", &later);
    desk.page.keep_creature();
    let view = desk
        .page
        .creature_disk()
        .expect("check before accepting a version");
    assert_eq!(view.disk.unwrap().1, later);
    assert_eq!(desk.text("Moved.md"), later);
    desk.page.keep_creature();
    assert_eq!(desk.text("Moved.md"), view.draft);
    assert!(desk.page.creature_form().is_none());
    desk.page.make_it_yours(&key, CreatureField::Hp);
    desk.page.creature_mut().unwrap().fields.armor_class = "18".into();
    desk.remove("Moved.md");
    desk.page.save_creature();
    assert!(desk.page.creature_disk().unwrap().disk.is_none());
    desk.page.keep_creature();
    assert!(desk.page.creature_form().is_none());
    let restored = Entry::parse("Moved.md", &desk.text("Moved.md")).unwrap();
    assert_eq!(restored.stat("armor_class"), Some(18));
    assert_eq!(restored.stat("max_hp"), Some(20));
    desk.page.save_creature();
    assert!(desk.page.creature_form().is_none());
    let saved = desk.text("Moved.md");
    assert!(saved.contains("20") && saved.contains("The DM's words"));
    assert!(saved.contains("A second change."));

    // A closed form comes back only when no other form has changes.
    desk.page.new_creature();
    desk.page.creature_mut().unwrap().fields.name = "Owl".into();
    desk.page.close_creature();
    desk.page.new_creature();
    desk.page.creature_mut().unwrap().fields.name = "Elk".into();
    assert!(desk.undo("Undo discard of Owl").is_some());
    let form = desk.page.creature_mut().unwrap();
    assert_eq!(form.fields.name, "Elk");
    form.fields.name.clear();
    assert_eq!(desk.undo("Undo discard of Owl"), None);
    desk.page.end_discards();
    assert_eq!(desk.redo_ledger(), None);
    assert!(desk.page.creature_form().is_none());
    assert_eq!(desk.undo("Undo discard of Owl"), None);
    assert_eq!(desk.page.creature_form().unwrap().fields.name, "Owl");
    let make = |desk: &mut Desk| {
        desk.save_owl();
        let left = desk.page.creature_form().map(|form| form.error.clone());
        assert_eq!(left, None);
        assert_eq!(desk.group().rows.len(), 2);
        desk.group().rows[1].key.clone()
    };
    let elsewhere = desk.active.path.join("Creatures");
    fs::create_dir_all(&elsewhere).unwrap();
    let other = elsewhere.join("Game.md");
    fs::write(
        &other,
        splat_content_ui::library::note_text("Old", "campaign", Some("old")),
    )
    .unwrap();
    desk.save_owl();
    assert!(
        !desk.holds("Creatures/Owl.md"),
        "Owl would go into another campaign"
    );
    let why = desk.page.creature_form().unwrap().error.as_deref().unwrap();
    assert!(why.contains("Creatures/Owl.md"), "{why}");
    fs::remove_file(other).unwrap();

    // Undo of a new creature takes its row too, here in a group.
    make(&mut desk);
    let scout = desk.group().rows[0].key.clone();
    desk.page
        .change(&scout, |own| own.note = Some("On watch".into()));
    let before = desk.group().rows[0].clone();
    assert_eq!(before.overrides["note"], "On watch");
    assert_eq!(desk.undo("Undo make creature Owl"), None);
    assert!(desk.group().rows.len() == 1 && !desk.holds("Creatures/Owl.md"));
    assert_eq!(desk.group().rows[0], before);
    // Not when the row has words of the DM, or a saved note holds it.
    desk.page.new_creature();
    let owl = make(&mut desk);
    let stays = |desk: &mut Desk| {
        let why = desk.undo("Undo make creature Owl").unwrap();
        assert!(why.starts_with("Owl stays."), "{why}");
        assert!(desk.holds("Creatures/Owl.md") && desk.page.row(&owl).is_some());
    };
    desk.page.type_in(&owl, "effect", Some("Half typed".into()));
    stays(&mut desk);
    assert_eq!(desk.page.typed(&owl, "effect"), Some("Half typed"));
    desk.page.type_in(&owl, "effect", None);
    desk.page.change(&owl, |own| own.note = Some("Mine".into()));
    stays(&mut desk);
    desk.saves();
    stays(&mut desk);
    desk.page.remove_row(&owl);
    desk.saves();
    assert_eq!(desk.undo("Undo make creature Owl"), None);
    assert!(!desk.holds("Creatures/Owl.md"));
}

#[test]
fn a_comparison_names_what_differs_in_the_dms_words() {
    let id = "1fd24d90-202f-80d7-94e3-2efade3bde0b";
    let draft = format!(
        "---\nsplat_schema: 2\nsplat_name: Bridge Ambush\n---\n\nWolves hold the bank. Ash on the water.\n\n## Roster\n\n| Side | Creature | Note |\n| --- | --- | --- |\n| party | [[Characters/Bran\\|Bran]] %% splat id={id} %% | |\n"
    );
    let disk = "---\nsplat_schema: 2\nsplat_name: Ford Ambush\n---\n\nWolves hold the bank.\n\n## Roster\n\n| Side | Creature | Note |\n| --- | --- | --- |\n| party | [[Owl]] | |\n\nWritten outside Splat.\n";
    let lines = disk::differences(&draft, disk).into_iter();
    let lines: Vec<_> = lines.map(|(of, words)| format!("{of}: {words}")).collect();
    let expected = [
        "Name: your draft says “Bridge Ambush”; the file says “Ford Ambush”.",
        "Notes: your draft adds “Ash on the water.”; the file adds “Written outside Splat.”",
        "Roster: 1 row differs.",
    ];
    assert_eq!(lines, expected);
    assert!(disk::differences(&draft, &draft).is_empty());
    // The closing fence can end the file.
    let short = "---\nsplat_schema: 2\nsplat_name: Bridge Ambush\n---";
    let lines = disk::differences(short, disk).into_iter();
    let lines: Vec<_> = lines.map(|(of, _)| of).collect();
    assert_eq!(lines, ["Name", "Notes", "Roster"]);
    // Another target under the same identity, and a value in another cell, are changes.
    let other = draft.replace("Characters/Bran", "Characters/Ada");
    assert_eq!(DiskView::compare([&draft, &other]).changed, 1);
    let link = format!("[[Characters/Bran\\|Bran]] %% splat id={id} %%");
    let lost = draft.replace(&link, &format!("[[{id}]]"));
    assert_ne!(lost, draft);
    assert_eq!(DiskView::compare([&draft, &lost]).changed, 0);
    let table = "## Hazards\n| Trigger | Effect |\n| --- | --- |\n| Poison ||";
    let moved = table.replace("| Poison ||", "|| Poison |");
    assert_eq!(DiskView::compare([table, &moved]).changed, 1);
}

/// The page as the app polls it, with a read that can be held.
struct Polled {
    desk: Desk,
    campaigns: Campaigns,
    ctx: StateContext,
    _settings: tempfile::TempDir,
}

impl Polled {
    fn new(mut desk: Desk) -> Self {
        let settings = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
        campaigns.open_for_test(&desk.active);
        desk.page = Encounters::default();
        let mut polled = Self {
            desk,
            campaigns,
            ctx: StateContext::new(),
            _settings: settings,
        };
        polled.settle();
        polled
    }

    fn poll(&mut self) {
        self.desk.page.poll(&self.ctx, &self.campaigns);
    }

    fn settle(&mut self) {
        for _ in 0..5 {
            self.poll();
            if !self.desk.page.busy() {
                return;
            }
            self.desk.page.wait_for_load();
        }
        panic!("the reads did not end");
    }

    /// A read that has its answer and has not landed.
    fn hold(&mut self) {
        self.desk.page.reload();
        self.poll();
        assert!(self.desk.page.busy(), "a read is on its way");
        self.desk.page.wait_for_load();
    }

    fn standing(&self, run: Uuid) -> Option<Standing> {
        let runs = self.desk.page.saved_runs();
        let mut runs = runs.iter().filter(|row| row.id == Some(run));
        runs.next().map(|row| row.standing)
    }
}

impl Desk {
    /// A fight of `Arena` in its first round, let go again.
    fn paused(&mut self) -> (PathBuf, Uuid) {
        self.open(ARENA);
        let active = self.active.clone();
        self.page.start(false, &active);
        let run = self.page.run_mut().expect("a fight");
        for index in 0..run.state().participants.len() {
            run.apply(Command::Initiative(index, Some(10))).unwrap();
        }
        run.apply(Command::Begin).unwrap();
        run.save().unwrap();
        let made = (run.path().unwrap().to_owned(), run.id());
        self.page.close_shown_run(&active, false);
        made
    }
}

#[test]
fn an_older_read_never_lands_after_a_newer_state() {
    let mut desk = Desk::arena();
    let (path, id) = desk.paused();
    let mut held = Polled::new(desk);
    let active = held.desk.active.clone();
    // A file saved in the background has a fingerprint, but no bytes left for the list.
    let add = |name: &str, bytes: &[u8]| {
        let file = splat_campaign::file_batch::Creation::prepare(&active.path.join(name), bytes);
        file.unwrap().publish().unwrap();
    };
    add("Map.png", b"\x89PNG\r\n\x1a\n");
    held.poll();
    assert!(!held.desk.page.busy(), "an image needs no encounter read");
    add("New.md", b"# A new note");
    held.poll();
    assert!(held.desk.page.busy(), "a note can affect the list");
    held.settle();
    // A restored campaign ends only its own warning, even if the roster is unchanged.
    let campaign = held.desk.text("Campaign.md");
    let missing = |held: &Polled| {
        held.desk
            .page
            .acts
            .newest_first()
            .any(|act| act.words.contains("Campaign.md is missing"))
    };
    for direct in [false, true] {
        held.desk.write("Campaign.md", "Under repair.");
        held.desk.page.reload();
        held.settle();
        assert!(missing(&held));
        held.desk.write("Campaign.md", &campaign);
        if direct {
            held.desk.page.acts.refuse("Choose a creature first.");
            assert!(missing(&held));
            held.desk.page.read_now().unwrap();
            assert_eq!(
                held.desk.page.take_refusal().as_deref(),
                Some("Choose a creature first.")
            );
        } else {
            held.desk.page.reload();
            held.settle();
        }
        assert!(!missing(&held), "the restored campaign, direct={direct}");
    }
    // A save.
    let mut lookup = crate::lookup::Lookup::default();
    let poll =
        |lookup: &mut crate::lookup::Lookup, held: &Polled| lookup.poll(&held.ctx, &held.campaigns);
    poll(&mut lookup, &held);
    assert!(lookup.wait_for_load());
    poll(&mut lookup, &held);
    held.desk.open(ARENA);
    held.desk.draft().name = "Pit".into();
    held.hold();
    held.desk.saves();
    held.poll();
    assert_eq!(held.desk.page.saved_names(), ["Pit"]);
    held.settle();
    assert_eq!(held.desk.page.saved_names(), ["Pit"]);

    // Lookup reads Pit, but the reply arrives after saving Gate.
    lookup.refresh();
    poll(&mut lookup, &held);
    assert!(lookup.wait_for_load());
    let roll = held.desk.draft().key.to_string();
    held.desk.page.type_in(&roll, ROLL, Some("coins".into()));
    held.desk.draft().name = "Gate".into();
    held.desk.draft().notes.loaded("Ring the bell.");
    held.desk.saves();
    let written = held.desk.text(ARENA);
    assert!(written.contains("Gate") && written.contains("Ring the bell."));
    let crate::lookup::ReaderCheck::Catalogue(earlier) = poll(&mut lookup, &held) else {
        panic!("Lookup must report the first rename");
    };
    assert!(!lookup.files_changed);
    held.desk
        .page
        .refresh_content(&held.campaigns, Some(&earlier));
    let saved = |desk: &mut Desk| {
        assert_eq!(desk.draft().name, "Gate");
        assert_eq!(desk.draft().notes.as_str(), "Ring the bell.");
        assert_eq!(desk.page.typed(&roll, ROLL), Some("coins"));
        assert!(!desk.page.encounter_dirty());
        assert_eq!(desk.text(ARENA), written);
    };
    saved(&mut held.desk);
    held.settle();
    saved(&mut held.desk);

    // A read made at a click ends the one on its way.
    held.hold();
    creature(held.desk.dir.path(), "Mist Rider");
    held.desk.read();
    held.poll();
    assert!(held.desk.page.searchable_creature("Mist Rider"));
    // The end of a fight.
    held.desk.page.open_saved_run(&path, &active);
    held.hold();
    let run = held.desk.page.run_mut().unwrap();
    run.apply(Command::End("Won".into())).unwrap();
    run.autosave();
    held.desk.page.close_shown_run(&active, false);
    held.poll();
    assert_ne!(held.standing(id), Some(Standing::Unfinished));
    held.settle();
    assert_eq!(held.standing(id), Some(Standing::Ended));
}

#[test]
fn a_start_needs_the_saved_encounter_as_it_is_on_disk() {
    let mut desk = Desk::arena();
    let active = desk.active.clone();
    let saved = desk.text(ARENA);
    let refused = |desk: &mut Desk, words: &str| {
        let error = desk.page.run_path(ARENA, &active).unwrap_err();
        assert!(error.contains(words), "{error} / {words}");
        assert!(!desk.page.has_run() && !desk.holds("Encounter Runs"));
    };
    // A row that Splat cannot read, named although its link is an identity.
    let guard = desk.guard;
    let link = saved.lines().find(|line| line.contains("Guard")).unwrap();
    let broken = format!("| enemies | 1 | [[{guard}]] | | HP lots | |");
    let flagged = saved.replace(link, &broken);
    desk.write(ARENA, &flagged);
    desk.read();
    refused(&mut desk, "Guard · line");
    desk.open(ARENA);
    assert_eq!(desk.page.unread_rows(Table::Roster)[0].before, 1);
    let start = desk.page.start_button().unwrap();
    assert!(start.blocked().unwrap().contains("Guard"));
    desk.refuses_start(&active);
    assert_eq!(desk.text(ARENA), flagged);
    // A row with missing cells, and one whose creature has no known name.
    desk.write(ARENA, &saved.replace(link, "| enemies |"));
    desk.read();
    refused(&mut desk, "line");
    let unknown = Uuid::new_v4();
    let lost = format!("| enemies | 1 | [[{unknown}]] | | | |");
    desk.write(ARENA, &saved.replace(link, &lost));
    desk.read();
    refused(&mut desk, "Choose a replacement");
    let words = desk.page.run_path(ARENA, &active).unwrap_err();
    assert!(!words.contains(&unknown.to_string()), "{words}");
    // Changed after it was opened.
    desk.write(ARENA, &saved);
    desk.read();
    desk.open(ARENA);
    desk.write(ARENA, &(saved.clone() + "\nLater.\n"));
    desk.refuses_start(&active);
    // A moved sheet leaves the Party list but still joins a fight only once.
    let (path, sheet) = splat_party::members::new_note(&splat_party::members::Form {
        name: "Mira".into(),
        level: "2".into(),
        armor_class: "14".into(),
        max_hp: "12".into(),
        ..Default::default()
    })
    .unwrap();
    fs::create_dir_all(desk.dir.path().join("Characters/Guests")).unwrap();
    desk.write(&path, &sheet);
    desk.rename(&path, "Characters/Guests/Mira.md");
    let id = note_id(&sheet).unwrap();
    desk.write(
        ARENA,
        &saved.replace(link, &format!("| party | 2 | [[{id}]] | | | |")),
    );
    desk.read();
    assert!(
        matches!(desk.page.run_path(ARENA, &active), Err(why) if why.contains("same character more than once")),
        "a moved sheet cannot join twice"
    );
    // A creature that is gone keeps its known name.
    let marked = "| enemies | 1 | [[Gone/Red\\|\\'Red' Jon]] | | | |";
    desk.write(ARENA, &saved.replace(link, marked));
    desk.read();
    refused(&mut desk, "Choose a replacement for the 'Red' Jon row");
    desk.write(ARENA, &saved);
    desk.remove("Guard.md");
    desk.read();
    refused(&mut desk, "Choose a replacement for the Guard row");
    // Start from the list saves this encounter first.
    creature(desk.dir.path(), "Guard");
    desk.read();
    desk.open(ARENA);
    let known = desk.guard;
    let text = desk.text("Guard.md");
    let made = note_id(&text).unwrap().to_string();
    desk.write("Guard.md", &text.replace(&made, &known.to_string()));
    desk.read();
    desk.draft().name = "Pit".into();
    desk.page.back();
    desk.page.run_path(ARENA, &active).unwrap();
    assert!(desk.text(ARENA).contains("Pit"));
    assert_eq!(desk.page.run().unwrap().state().participants.len(), 2);
}

impl Desk {
    fn refuses_start(&mut self, active: &Campaign) {
        self.page.start(false, active);
        assert!(!self.page.has_run());
        assert!(self.page.take_refusal().is_some() || self.page.fault().is_some());
    }
}

#[test]
fn a_saved_fight_opens_beside_the_draft_and_history_writes_nothing() {
    let mut desk = Desk::arena();
    let active = desk.active.clone();
    let (path, id) = desk.paused();
    // Only the age changed. Keep the ledger and its search index.
    if desk.page.busy() {
        desk.read();
    }
    let book = crate::timeline::Book::default();
    let story = Story {
        next: &[],
        events: &book,
        sessions: &Vec::new,
        planned: &Default::default(),
        revision: Some((book.revision(), 0, book.revision())),
    };
    let runs = desk.page.saved_runs();
    let run = runs.at(&path).unwrap();
    let saved = run.saved_at.unwrap();
    let fight = run_row_id(&run.target());
    let shown = |page: &mut Encounters, now| {
        crate::hermetic::with_now(now, || {
            let Body::Ledger(ledger) = page.list_body(&story) else {
                panic!("the saved fight is missing");
            };
            let row = &ledger.rows[ledger.row_of(&fight).expect("the saved fight")];
            let detail = row.detail().into_owned();
            (ledger, detail)
        })
    };
    let (first, just) = shown(&mut desk.page, saved + 59);
    let (next, later) = shown(&mut desk.page, saved + 60);
    assert!(just.contains("Saved just now"), "{just}");
    assert_eq!(later, just.replace("just now", "1 min ago"));
    assert!(Arc::ptr_eq(&first, &next), "one age rebuilt the ledger");
    let (earlier, back) = shown(&mut desk.page, saved);
    assert_eq!(back, just);
    assert!(Arc::ptr_eq(&first, &earlier));
    desk.open(ARENA);
    desk.draft().notes.loaded("Keep this draft");
    assert_eq!(desk.page.start_button().unwrap().word, "Save and resume");
    desk.page.open_saved_run(&path, &active);
    assert_eq!(desk.page.go_to_run.take(), Some(RunEntry::Open));
    assert_eq!(desk.draft().notes.as_str(), "Keep this draft");
    // An open fight that cannot close stays, and the other one does not open.
    let (copy, bytes) = (path.with_file_name("copy.json"), fs::read(&path).unwrap());
    fs::write(&copy, &bytes).unwrap();
    desk.page.open_saved_run(&copy, &active);
    assert_eq!(desk.page.take_refusal().as_deref(), Some(BLOCKED_BY_RUN));
    assert_eq!(desk.page.run().unwrap().id(), id);
    // Two files hold one fight: the open one stands over its own file, and the copy is named.
    desk.page.read_runs_again(&active);
    let runs = desk.runs();
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert!(runs[1].contains("Two files have this fight:"), "{runs:?}");
    for (row, file) in runs.iter().zip([&path, &copy]) {
        let short = file.strip_prefix(&active.path).unwrap().display();
        assert!(
            row.contains(&format!("Two files have this fight: {short} · ")),
            "{row}"
        );
        assert_eq!(row.matches(".json").count(), 1, "{row}");
    }
    let run = desk.page.run_mut().unwrap();
    run.apply(Command::End("Won".into())).unwrap();
    // The end is not on disk yet: another fight does not take its place.
    fs::write(&path, b"outside").unwrap();
    let other = String::from_utf8(bytes).unwrap();
    let other = other.replace(&id.to_string(), &Uuid::new_v4().to_string());
    fs::write(&copy, other).unwrap();
    desk.page.open_saved_run(&copy, &active);
    let why = desk.page.take_refusal().unwrap();
    assert!(why.contains("changed on disk"), "{why}");
    assert_eq!(fs::read(&path).unwrap(), b"outside");
    let run = desk.page.run_mut().unwrap();
    assert!(run.ended() && run.id() == id);
    run.keep_this_run().unwrap();
    fs::remove_file(&copy).unwrap();
    desk.page.close_shown_run(&active, false);
    let ended = fs::read(&path).unwrap();
    if desk.page.busy() {
        desk.read();
    }
    let (past, when) = shown(&mut desk.page, saved);
    assert!(when.contains(" · just now"), "{when}");
    let (later, words) = shown(&mut desk.page, saved + 3600);
    assert_eq!(words, when.replace("just now", "1 h ago"));
    assert!(Arc::ptr_eq(&past, &later));
    desk.page.open_saved_run(&path, &active);
    assert!(!desk.page.has_run() && desk.page.go_to_run.is_none());
    assert!(matches!(&desk.page.reveal, Some(Reveal::Run(p, _)) if *p == path));
    assert_eq!(fs::read(&path).unwrap(), ended);
    restored_fight_folder(desk, &path, &ended);
}

/// Restore this result before the first read, then choose another run folder on disk.
fn restored_fight_folder(mut desk: Desk, path: &Path, ended: &[u8]) {
    use splat_combat::encounter_run::body_reads;
    use splat_session_records::encounter_run::KEEP_ONE_SAVE;
    use std::time::{Duration, SystemTime};

    let active = desk.active.clone();
    let settings = tempfile::tempdir().unwrap();
    let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
    campaigns.open_for_test(&active);
    desk.page = Encounters::default();
    desk.page.restore_run(path, &active);
    let check = |page: &mut Encounters| {
        let before = body_reads();
        let problem = page.open_continue_refusal(&campaigns);
        (problem, body_reads() - before)
    };
    let duplicate = |reads| (Some(KEEP_ONE_SAVE.to_owned()), reads);
    let folder = path.parent().unwrap();
    let twin = folder.join("Twin.json");
    fs::write(&twin, ended).unwrap();
    assert_eq!(check(&mut desk.page), duplicate(2), "both files once");

    // As in the index tests, let the real file stamps settle without sleeping.
    let settle = |index: &crate::encounter_run::RunIndex, folder: &Path| {
        let later = SystemTime::now() + Duration::from_secs(60);
        index.files().refresh(folder, active.id, later).unwrap();
    };
    settle(&desk.page.run().unwrap().run_index, folder);
    assert_eq!(check(&mut desk.page), duplicate(0), "unchanged retry");
    fs::write(&twin, b"{").unwrap();
    assert_eq!(check(&mut desk.page), (None, 1), "the copy changed");
    fs::remove_file(&twin).unwrap();
    let late = folder.join("Late.json");
    fs::write(&late, ended).unwrap();
    assert_eq!(check(&mut desk.page), duplicate(1), "a new copy");
    assert_eq!(fs::read(&late).unwrap(), ended);
    fs::remove_file(&late).unwrap();
    assert_eq!(check(&mut desk.page), (None, 0), "the copy is gone");

    // The campaign list has a pending change of its own. A check in the open
    // fight's folder must neither consume that change nor displace the list.
    let selected = active.path.join("Other");
    fs::create_dir(&selected).unwrap();
    fs::write(selected.join("One.json"), ended).unwrap();
    let original = desk.text("Campaign.md");
    let manifest = original.replace(
        "splat_schema: 2",
        "splat_schema: 2\nsplat_run_folder: Other",
    );
    desk.write("Campaign.md", &manifest);
    desk.read();
    assert_eq!(desk.page.run_directory(&active).as_ref(), Some(&selected));
    assert_eq!(desk.page.saved_files().len(), 1);
    fs::write(selected.join("Two.json"), ended).unwrap();
    settle(&desk.page.snapshot.as_ref().unwrap().runs.index, &selected);
    assert_eq!(check(&mut desk.page), (None, 0), "the list arrived second");
    let before = body_reads();
    desk.page.read_runs_again(&active);
    assert_eq!(body_reads(), before, "the list kept its observations");
    assert_eq!(desk.page.saved_files().len(), 2);

    // The same two folders, with the list installed before the fight.
    desk.page.close_shown_run(&active, false);
    desk.page.restore_run(path, &active);
    assert_eq!(check(&mut desk.page), (None, 1), "the fight arrived second");
    let before = body_reads();
    desk.page.read_runs_again(&active);
    assert_eq!(body_reads(), before, "the list still owns its folder");

    // Once both point to the same folder, the list gets the fight's new observation.
    desk.write("Campaign.md", &original);
    desk.read();
    fs::write(&late, ended).unwrap();
    settle(&desk.page.run().unwrap().run_index, folder);
    assert_eq!(check(&mut desk.page), duplicate(0), "one shared index");
    assert_eq!(desk.page.open_duplicate_reason(), Some(KEEP_ONE_SAVE));

    #[cfg(unix)]
    {
        let link = active.path.join("Link");
        std::os::unix::fs::symlink(folder, &link).unwrap();
        desk.write(
            "Campaign.md",
            &manifest.replace("run_folder: Other", "run_folder: Link"),
        );
        desk.read();
        assert_eq!(desk.page.open_duplicate_reason(), Some(KEEP_ONE_SAVE));
        assert_eq!(check(&mut desk.page).0, Some(KEEP_ONE_SAVE.to_owned()));
        fs::remove_file(&late).unwrap();
        assert_eq!(
            check(&mut desk.page).0,
            None,
            "the alias still names the original"
        );
        assert_eq!(desk.page.run().unwrap().path(), Some(path));
    }

    let (_other, campaign) = temp_campaign(arena);
    campaigns.open_for_test(&campaign);
    let before = body_reads();
    assert_eq!(
        desk.page.open_continue_refusal(&campaigns).as_deref(),
        Some("Open the campaign that holds this fight.")
    );
    assert_eq!(body_reads(), before, "the wrong campaign reads no saves");
    assert_eq!(fs::read(path).unwrap(), ended);
}

#[test]
fn a_run_folder_that_goes_away_is_a_fault_and_not_an_empty_list() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    let mut desk = Desk::arena();
    let active = desk.active.clone();
    let folder = desk.paused().0.parent().unwrap().to_owned();
    let count = |desk: &mut Desk| {
        desk.page.read_runs_again(&active);
        desk.page.read_runs_again(&active);
        desk.page.saved_runs().paused().count()
    };
    desk.page.set_folder(CombatFolder::Runs, "Unsaved folder");
    assert_eq!(count(&mut desk), 1, "an unsaved folder is not read");
    desk.page.discard_folder(CombatFolder::Runs);
    let aside = desk.dir.path().join("Aside");
    fs::rename(&folder, &aside).unwrap();
    assert_eq!(count(&mut desk), 0);
    let unread = |desk: &Desk| desk.page.snapshot.as_ref().unwrap().runs.unread.clone();
    assert!(matches!(unread(&desk), Some(RunFolderFault::Missing(_))));
    fs::rename(&aside, &folder).unwrap();
    assert_eq!(count(&mut desk), 1);
    assert!(unread(&desk).is_none());
    // A deleted run goes to the Trash and comes back.
    let data = tempfile::tempdir().unwrap();
    let trash = || TestTrash {
        data: Some(data.path().to_owned()),
        top: None,
    };
    set_test_trash(trash());
    let run = desk.page.paused_run().unwrap().clone();
    let trashed = data.path().join("Trash/files");
    let trashed = trashed.join(run.path.file_name().unwrap());
    let kept = fs::read(&run.path).unwrap();
    desk.page
        .list_act(ListAction::Delete(run.target()), &active);
    assert_eq!(
        (run.path.exists(), desk.page.saved_runs().paused().count()),
        (false, 0)
    );
    assert_eq!(fs::read(&trashed).ok().as_ref(), Some(&kept));
    let undo = format!("Undo delete fight “{}”", run.encounter);
    assert_eq!(desk.undo(&undo), None);
    assert_eq!(fs::read(&run.path).unwrap(), kept);
    assert!(!trashed.exists());
    assert_eq!(desk.page.saved_runs().paused().count(), 1);
    assert_eq!(desk.redo_ledger(), None);
    assert!(!run.path.exists());
    assert_eq!(fs::read(&trashed).ok().as_ref(), Some(&kept), "Redo");
    assert_eq!(desk.page.saved_runs().paused().count(), 0);
    assert_eq!(desk.undo(&undo), None);
    assert_eq!(fs::read(&run.path).unwrap(), kept);
    assert!(!trashed.exists());
    // Redo cannot ask, so a disk without Trash keeps the fight.
    set_test_trash(TestTrash::default());
    assert!(
        desk.redo_ledger()
            .is_some_and(|why| why.contains("no Trash"))
    );
    assert_eq!(fs::read(&run.path).unwrap(), kept);
    set_test_trash(trash());
    desk.page
        .list_act(ListAction::Delete(run.target()), &active);
    assert_eq!(desk.undo(&undo), None);
    let copy = run.path.with_file_name("sync copy.json");
    fs::write(&copy, &kept).unwrap();
    assert!(desk.redo_ledger().is_some());
    for path in [copy, run.path] {
        assert_eq!(fs::read(path).unwrap(), kept);
    }
}

#[test]
fn settings_are_the_edited_fields_over_the_file() {
    let mut desk = Desk::arena();
    let active = desk.active.clone();
    let manifest = |desk: &Desk| desk.text("Campaign.md");
    let rule = "splat_schema: 2\n";
    let set = |desk: &mut Desk, fields: &str| {
        let text = manifest(desk);
        let (before, after) = text.split_once(rule).unwrap();
        let after: Vec<_> = after
            .lines()
            .skip_while(|line| line.starts_with("splat_run") || line.starts_with("splat_gr"))
            .collect();
        let text = format!("{before}{rule}{fields}{}\n", after.join("\n"));
        desk.write("Campaign.md", &text);
        desk.read();
    };
    let can_save = |desk: &mut Desk, kind| desk.page.folder_save(kind, &active).unwrap().can_save();
    // A comment beside a folder stays with a new folder, also after a tab.
    set(&mut desk, "splat_run_folder:\tRuns # my own folder\n");
    desk.page.set_folder(CombatFolder::Runs, "Elsewhere");
    let path = active.path.join("Campaign.md");
    let before = manifest(&desk);
    let writable = protect(&path);
    desk.page.save_folder(CombatFolder::Runs, &active);
    assert_eq!(manifest(&desk), before);
    assert_eq!(desk.page.folder(CombatFolder::Runs), Some("Elsewhere"));
    assert!(desk.page.folder_unsaved(CombatFolder::Runs));
    assert!(
        desk.page
            .folder_notes(CombatFolder::Runs, &active)
            .iter()
            .any(|note| note.words.contains("Campaign.md is read only"))
    );
    fs::set_permissions(path, writable).unwrap();
    desk.page.save_folder(CombatFolder::Runs, &active);
    assert!(!desk.page.folder_unsaved(CombatFolder::Runs));
    let text = manifest(&desk);
    assert!(text.contains(":\tElsewhere # my own folder\n"), "{text}");
    // A bad folder in the file stops only itself, and can be repaired.
    set(&mut desk, "splat_run_folder: ../Runs\n");
    assert_eq!(desk.page.folder(CombatFolder::Runs), Some("../Runs"));
    assert_eq!(
        desk.page.folder(CombatFolder::Groups),
        Some("Encounter Groups")
    );
    desk.page.set_folder(CombatFolder::Runs, "../Elsewhere");
    assert!(!can_save(&mut desk, CombatFolder::Runs));
    desk.page.set_folder(CombatFolder::Runs, "Fights");
    // Two forms with changes: the save of one leaves the other as it was.
    let ties = desk.page.run_form().unwrap().roster_ties;
    desk.page.set_roster_ties(!ties);
    desk.page.save_folder(CombatFolder::Runs, &active);
    assert!(manifest(&desk).contains("splat_run_folder: Fights"));
    assert!(!desk.page.folder_unsaved(CombatFolder::Runs) && desk.page.settings_unsaved());
    assert_eq!(desk.page.run_form().unwrap().roster_ties, !ties);
    // The rules draft comes back after a restart. A folder name does not.
    let mut drafts = Drafts::new(Some(active.id));
    desk.page.set_grouping(Grouping::BySide);
    desk.page.set_folder(CombatFolder::Groups, "Mine");
    desk.page.recover_settings(&mut drafts);
    drafts.restart();
    desk.page = Encounters::default();
    desk.read();
    desk.page.recover_settings(&mut drafts);
    let form = desk.page.run_form().unwrap();
    assert_eq!((form.roster_ties, form.grouping), (!ties, Grouping::BySide));
    assert_eq!(
        desk.page.folder(CombatFolder::Groups),
        Some("Encounter Groups")
    );
    desk.page.save_run_settings(&active);
    assert!(!desk.page.settings_unsaved());
    // A save of one field keeps the others that the file holds.
    desk.page.set_grouping(Grouping::Individual);
    desk.page.save_run_settings(&active);
    let form = desk.page.run_form().unwrap();
    let now = (form.roster_ties, form.grouping);
    assert_eq!(now, (!ties, Grouping::Individual));
    // A party edit leaves the initiative file alone, even before a reload.
    let rule = "Rules/Encounter Initiative.md";
    let saved = desk.text(rule);
    let synced = saved.replace("tie: roster", "tie: core_rule");
    assert_ne!(synced, saved);
    desk.page.set_weigh_for(Some((4, 3)));
    desk.write(rule, &synced);
    desk.page.save_run_settings(&active);
    assert_eq!(desk.text(rule), synced);
    assert!(!desk.page.settings_unsaved());
    let form = desk.page.run_form().unwrap();
    assert_eq!((form.roster_ties, form.weigh_for), (false, Some((4, 3))));
    // The within-group order is independent of ties. Keep it after a read too.
    desk.read();
    desk.page.set_weigh_for(Some((4, 4)));
    desk.page.save_run_settings(&active);
    assert_eq!(desk.text(rule), synced);
    assert_eq!(desk.page.run_form().unwrap().weigh_for, Some((4, 4)));
    // A broken initiative note cannot be repaired on Save. It must not stop a party edit.
    let damaged = synced.replace("splat_name: Campaign initiative", "splat_name: [");
    assert_ne!(damaged, synced);
    desk.write(rule, &damaged);
    desk.read();
    let before = manifest(&desk);
    desk.page.set_weigh_for(Some((4, 6)));
    desk.page.save_run_settings(&active);
    let saved = manifest(&desk);
    assert_eq!(
        saved,
        before.replace("splat_weigh_for_level: 4", "splat_weigh_for_level: 6")
    );
    assert_eq!(desk.text(rule), damaged);
    assert!(!desk.page.settings_unsaved());
    desk.read();
    assert_eq!(desk.page.run_form().unwrap().weigh_for, Some((4, 6)));
    let save = desk.page.run_save(&active).unwrap();
    assert!(save.repair.is_none() && !save.can_save());
    let warnings = desk.page.rule_warnings(&active);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].words.contains(rule) && !warnings[0].words.contains("Save replaces"));
    // An independent inspiration choice can still be repaired.
    let lost = format!(
        "| splat:inspiration | Lost %% splat rule=splat:inspiration id={} %% |\n",
        Uuid::new_v4()
    );
    let row = saved
        .lines()
        .find(|line| line.contains("| Campaign initiative %%"))
        .unwrap();
    desk.write("Campaign.md", &saved.replace(row, &format!("{lost}{row}")));
    desk.read();
    let save = desk.page.run_save(&active).unwrap();
    assert!(save.repair.is_some() && save.can_save());
    let warnings = desk.page.rule_warnings(&active);
    assert_eq!(warnings.len(), 2);
    assert!(
        warnings
            .iter()
            .any(|note| note.words.contains("Lost") && note.words.contains("Save replaces"))
    );
    desk.page.save_run_settings(&active);
    assert_eq!(manifest(&desk), saved);
    // An initiative edit holds the whole draft until the note is repaired.
    desk.page.set_roster_ties(true);
    desk.page.set_weigh_for(Some((4, 7)));
    assert!(!desk.page.run_save(&active).unwrap().can_save());
    desk.page.save_run_settings(&active);
    assert_eq!(desk.text(rule), damaged);
    assert_eq!(manifest(&desk), saved);
    let form = desk.page.run_form().unwrap();
    assert!(form.roster_ties && form.weigh_for == Some((4, 7)));
    desk.write(rule, &synced);
    desk.read();
    assert!(desk.page.run_save(&active).unwrap().can_save());
    desk.page.save_run_settings(&active);
    assert_eq!(
        desk.text(rule),
        synced.replace("tie: core_rule", "tie: roster")
    );
    assert_eq!(desk.page.run_form().unwrap().weigh_for, Some((4, 7)));
    assert!(!desk.page.settings_unsaved());
    // A fallback that happens to match a pending edit is not proof that it saved.
    desk.page.set_roster_ties(false);
    desk.write(rule, &damaged);
    desk.read();
    assert!(desk.page.settings_unsaved());
    assert!(!desk.page.run_save(&active).unwrap().can_save());
    desk.write(rule, &synced);
    desk.read();
    assert!(!desk.page.settings_unsaved());
    // The default cannot contradict an edit either. Only the party conflict can be kept.
    desk.page.set_grouping(Grouping::BySide);
    desk.page.set_weigh_for(Some((4, 8)));
    desk.write(rule, &damaged);
    desk.read();
    assert!(desk.page.run_settings_notes().is_empty());
    let other = manifest(&desk).replace("splat_weigh_for_level: 7", "splat_weigh_for_level: 9");
    desk.write("Campaign.md", &other);
    desk.read();
    assert_eq!(desk.page.run_settings_notes().len(), 1);
    desk.rename("Campaign.md", "Winter.md");
    desk.read();
    let clash = desk.page.run_settings_notes();
    assert_eq!(clash.len(), 1);
    assert!(clash[0].words.contains("Winter.md"), "{}", clash[0].words);
    assert!(!clash[0].words.contains(rule), "{}", clash[0].words);
    desk.rename("Winter.md", "Campaign.md");
    desk.read();
    desk.page.note_act(NoteAct::KeepMine(None));
    assert!(desk.page.run_settings_notes().is_empty());
    assert!(!desk.page.run_save(&active).unwrap().can_save());
    // The repaired rule really did change to the default. Ask before replacing it.
    let repaired = synced.replace("grouping: individual", "grouping: identical");
    desk.write(rule, &repaired);
    desk.read();
    assert_eq!(desk.page.run_form().unwrap().grouping, Grouping::BySide);
    assert_eq!(desk.page.run_settings_notes().len(), 1);
    let conflict = |desk: &Desk| {
        let notes = desk.page.run_settings_notes();
        assert_eq!(notes.len(), 1);
        notes[0].words.clone()
    };
    let words = conflict(&desk);
    assert!(
        words.contains(rule) && !words.contains("Campaign.md"),
        "{words}"
    );
    desk.page.save_run_settings(&active);
    assert_eq!(desk.text(rule), repaired);
    assert_eq!(manifest(&desk), other);
    // A change of choice can give the same conflict without changing either rule.
    let slot = "dnd2024:rules/combat_initiative";
    let package = content::definitions::entries()
        .unwrap()
        .iter()
        .find(|entry| entry.key.as_deref() == Some(slot))
        .unwrap();
    let row = other
        .lines()
        .find(|line| line.contains("| Campaign initiative %%"))
        .unwrap();
    let pick = format!(
        "| Combat initiative | Initiative %% splat rule={slot} id={} %% |",
        package.id
    );
    desk.write("Campaign.md", &other.replace(row, &pick));
    desk.read();
    let words = conflict(&desk);
    assert!(
        words.contains("D&D 2024") && words.contains(&package.path) && !words.contains(rule),
        "{words}"
    );
    desk.write("Campaign.md", &other.replace(row, ""));
    desk.read();
    let words = conflict(&desk);
    assert!(
        words.contains("initiative") && !words.contains(".md"),
        "{words}"
    );
    desk.write("Campaign.md", &other);
    desk.read();
    desk.page.note_act(NoteAct::KeepMine(None));
    assert!(desk.page.run_save(&active).unwrap().can_save());
    desk.page.discard_run_settings();
    // A choice that Splat cannot read is no edit of the DM. Save replaces it.
    let text = manifest(&desk);
    let (before, after) = text.split_once("| Campaign initiative %%").unwrap();
    let after = after.split_once('\n').unwrap().1;
    // An unread choice can only be repaired with a rule the form can write and read.
    let unread = format!("{before}| Nobody |\n{after}");
    let owned = desk.text(rule);
    let world = crate::library::note_text("Guests", "world", None);
    for note in [
        world,
        owned.replace("splat_run_settings: true\n", ""),
        owned.replace("parameters:", "notes:"),
        owned.replace("tie: core_rule", "tie: [Ask Lia]"),
        owned.replace("within_group: roster", "within_group: later"),
    ] {
        assert_ne!(note, owned);
        Entry::parse(rule, &note).unwrap();
        desk.write("Campaign.md", &unread);
        desk.write(rule, &note);
        desk.read();
        let save = desk.page.run_save(&active).unwrap();
        assert!(save.repair.is_none() && !save.can_save(), "{note}");
        let warnings = desk.page.rule_warnings(&active);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].words.contains(rule) && !warnings[0].words.contains("Save replaces"));
        desk.page.set_weigh_for(Some((4, 5)));
        desk.page.save_run_settings(&active);
        assert!(!desk.page.settings_unsaved());
        let saved = unread.replace("splat_weigh_for_level: 9", "splat_weigh_for_level: 5");
        assert_eq!(manifest(&desk), saved);
        assert_eq!(desk.text(rule), note);
        desk.read();
        assert_eq!(desk.page.run_form().unwrap().weigh_for, Some((4, 5)));
        desk.page.set_grouping(Grouping::BySide);
        assert!(!desk.page.run_save(&active).unwrap().can_save());
        desk.page.save_run_settings(&active);
        assert!(desk.page.settings_unsaved());
        assert_eq!(manifest(&desk), saved);
        assert_eq!(desk.text(rule), note);
        desk.page.discard_run_settings();
    }
    desk.write(rule, &owned);
    desk.write("Campaign.md", &format!("{before}| Nobody |\n{after}"));
    desk.write("Rules/Unrelated.md", &damaged);
    desk.read();
    let save = desk.page.run_save(&active).unwrap();
    assert_eq!(save.status().word, "Save replaces the unread choice");
    assert!(save.can_save() && !save.changed);
    desk.page.save_run_settings(&active);
    let save = desk.page.run_save(&active).unwrap();
    assert_eq!((save.status().word, save.can_save()), ("Saved", false));
    desk.remove("Rules/Unrelated.md");
    // The chosen rule now lives in a note the DM maintains.
    let moved = "Rules/House order.md";
    desk.rename(rule, moved);
    let hand = desk.text(moved).replace("splat_run_settings: true\n", "");
    assert_ne!(hand, desk.text(moved));
    desk.write(moved, &hand);
    desk.read();
    desk.page.set_weigh_for(Some((4, 5)));
    desk.page.save_run_settings(&active);
    assert_eq!(desk.text(moved), hand);
    assert!(!desk.holds(rule));
    assert_eq!(desk.page.run_form().unwrap().weigh_for, Some((4, 5)));
    assert!(!desk.page.settings_unsaved());
    // One hand edit cannot settle a pending change to the default or start a new fight.
    let personal = hand.replace("grouping: identical", "grouping: individual");
    assert_ne!(personal, hand);
    desk.write(moved, &personal);
    desk.read();
    // One decision covers both the DM's own rule and the renamed campaign file.
    desk.page.set_grouping(Grouping::BySide);
    desk.page.set_weigh_for(Some((4, 6)));
    let saved = manifest(&desk);
    let outside = saved.replace("splat_weigh_for_level: 5", "splat_weigh_for_level: 7");
    assert_ne!(outside, saved);
    desk.rename("Campaign.md", "Winter.md");
    desk.write("Winter.md", &outside);
    desk.write(moved, &hand);
    desk.read();
    let words = conflict(&desk);
    assert!(
        words.contains("Winter.md") && words.contains(moved) && !words.contains(rule),
        "{words}"
    );
    desk.page.save_run_settings(&active);
    assert_eq!(desk.text("Winter.md"), outside);
    assert_eq!(desk.text(moved), hand);
    desk.page.discard_run_settings();
    desk.rename("Winter.md", "Campaign.md");
    desk.write("Campaign.md", &saved);
    desk.write(moved, &personal);
    desk.read();
    desk.page.set_grouping(Grouping::Identical);
    let before = manifest(&desk);
    let bad = personal.replace("grouping: individual", "grouping: later");
    desk.write(moved, &bad);
    let why = desk.page.run_path(ARENA, &active).unwrap_err();
    assert!(
        why.contains(moved) && why.contains("grouping") && why.contains("later"),
        "{why}"
    );
    assert!(!desk.page.has_run() && !desk.holds("Fights"));
    assert!(desk.page.settings_unsaved());
    assert!(!desk.page.run_save(&active).unwrap().can_save());
    assert!(desk.page.run_settings_notes().is_empty());
    desk.page.save_run_settings(&active);
    assert_eq!(manifest(&desk), before);
    assert_eq!(desk.text(moved), bad);
    assert!(!desk.holds(rule));
    desk.write(moved, &personal);
    desk.read();
    assert!(desk.page.run_save(&active).unwrap().can_save());
    desk.page.discard_run_settings();
    // A paused fight keeps its own initiative. Only another fight needs the current rule.
    let (_, id) = desk.paused();
    desk.write(moved, &bad);
    desk.read();
    let start = desk.page.start_button().unwrap();
    assert!(start.blocked().is_none());
    assert_eq!(start.another(), Some(Some(why.as_str())));
    desk.page.start(false, &active);
    let run = desk.page.run().unwrap();
    assert_eq!(run.id(), id);
    assert_eq!(run.initiative().grouping, Grouping::Individual);
    desk.page.close_shown_run(&active, false);
    // When both notes are gone, Save can repair the choice by creating a new one.
    desk.remove(moved);
    // An absent note is not a free path if its folder belongs to another campaign.
    let game = "Rules/Game.md";
    let other = before.replacen(&active.id.to_string(), &Uuid::new_v4().to_string(), 1);
    assert_ne!(other, before);
    desk.write(game, &other);
    desk.read();
    let save = desk.page.run_save(&active).unwrap();
    assert!(save.repair.is_none() && !save.can_save());
    desk.page.save_run_settings(&active);
    assert!(!desk.holds(rule));
    assert_eq!(desk.text(game), other);
    assert_eq!(manifest(&desk), before);
    desk.remove(game);
    desk.read();
    let save = desk.page.run_save(&active).unwrap();
    assert!(save.repair.is_some() && save.can_save());
    desk.page.save_run_settings(&active);
    assert!(desk.holds(rule));
    assert!(desk.page.rule_warnings(&active).is_empty());
    // A value that both sides changed waits for the DM, also when the file’s is not valid.
    for theirs in ["Theirs", "12", "13"] {
        desk.page.set_folder(CombatFolder::Groups, "Mine");
        set(&mut desk, &format!("splat_group_folder: {theirs}\n"));
        assert_eq!(desk.page.folder(CombatFolder::Groups), Some("Mine"));
        assert!(!can_save(&mut desk, CombatFolder::Groups), "{theirs}");
        let before = manifest(&desk);
        desk.page.save_folder(CombatFolder::Groups, &active);
        assert_eq!(manifest(&desk), before);
        desk.page
            .note_act(NoteAct::KeepMine(Some(CombatFolder::Groups)));
        assert!(can_save(&mut desk, CombatFolder::Groups), "{theirs}");
        desk.page.discard_folder(CombatFolder::Groups);
        assert_ne!(desk.page.folder(CombatFolder::Groups), Some("Mine"));
        assert_eq!(desk.undo("Undo discard of group folder"), None);
        assert_eq!(desk.page.folder(CombatFolder::Groups), Some("Mine"));
        desk.page.discard_folder(CombatFolder::Groups);
    }
    // The unread list is no evidence that the switch was saved on another machine.
    desk.page.make_house_rule_note(&active).unwrap();
    desk.read();
    let id = desk.page.run_form().unwrap().house_rules[0].0;
    let saved = manifest(&desk);
    let row = format!("- id: {id}");
    let wrong = saved.replacen(&row, "- id: Renown", 1);
    assert_ne!(wrong, saved);
    desk.page.set_in_play(id, false);
    desk.page.set_weigh_for(Some((4, 11)));
    desk.write("Campaign.md", &wrong);
    desk.read();
    assert!(!desk.page.run_save(&active).unwrap().can_save());
    desk.page.set_in_play(id, true);
    desk.page.save_run_settings(&active);
    assert_eq!(manifest(&desk), wrong);
    let mut drafts = Drafts::new(Some(active.id));
    desk.page.recover_settings(&mut drafts);
    drafts.restart();
    desk.page = Encounters::default();
    desk.read();
    desk.page.recover_settings(&mut drafts);
    assert!(
        desk.page
            .pending_house_rules()
            .unwrap()
            .contains("switched off")
    );
    assert!(!desk.page.run_save(&active).unwrap().can_save());
    desk.write("Campaign.md", &saved);
    desk.read();
    assert!(desk.page.run_save(&active).unwrap().can_save());
    desk.page.save_run_settings(&active);
    assert!(!desk.page.settings_unsaved());
    assert!(!manifest(&desk).contains(&row));
    assert_eq!(desk.page.run_form().unwrap().weigh_for, Some((4, 11)));
}

#[test]
fn a_move_of_the_runs_takes_only_the_files_the_dm_reviewed() {
    let mut desk = Desk::arena();
    let (path, _) = desk.paused();
    let active = desk.active.clone();
    let source = path.parent().unwrap().to_owned();
    let bytes = fs::read(&path).unwrap();
    let mut run = splat_combat::encounter_run::read_saved(&path, active.id).unwrap();
    run.campaign = Uuid::new_v4();
    let foreign = serde_json::to_vec(&run).unwrap();
    fs::write(source.join("other.json"), &foreign).unwrap();
    fs::write(source.join("settings.json"), b"{}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("other.json", source.join("alias.json")).unwrap();
    desk.read();
    desk.page.read_runs_again(&active);
    desk.page.set_folder(CombatFolder::Runs, "Moved");
    let words = |desk: &mut Desk| {
        let notes = desk.page.folder_notes(CombatFolder::Runs, &active);
        notes.into_iter().map(|note| note.words).collect::<String>()
    };
    assert!(words(&mut desk).contains("Other campaigns own 1 file"));
    #[cfg(unix)]
    assert!(words(&mut desk).contains("1 symbolic link here, including alias.json"));
    // A file that came or changed after the review stops the move.
    let twin = source.join("late.json");
    fs::write(&twin, &bytes).unwrap();
    desk.page.note_act(NoteAct::MoveRuns);
    assert!(desk.page.folder_unsaved(CombatFolder::Runs) && path.exists());
    assert!(words(&mut desk).contains("Resolve duplicate fight IDs"));
    desk.page.read_runs_again(&active);
    assert!(desk.runs()[0].contains("Two files have this fight:"));
    fs::remove_file(&twin).unwrap();
    desk.page.read_runs_again(&active);
    assert!(!desk.runs()[0].contains("Two files have this fight:"));
    run.campaign = active.id;
    run.name = "Changed".into();
    let changed = serde_json::to_vec(&run).unwrap();
    fs::write(&path, &changed).unwrap();
    desk.page.note_act(NoteAct::MoveRuns);
    assert!(desk.page.folder_unsaved(CombatFolder::Runs));
    assert_eq!(fs::read(&path).unwrap(), changed);
    // Reviewed again: only this campaign’s runs move, and only at a press.
    desk.page.set_folder(CombatFolder::Runs, "Elsewhere");
    desk.page.set_folder(CombatFolder::Runs, "Moved");
    desk.page.save_folder(CombatFolder::Runs, &active);
    assert!(desk.page.folder_unsaved(CombatFolder::Runs) && path.exists());
    let moved = desk
        .dir
        .path()
        .join("Moved")
        .join(path.file_name().unwrap());
    let original = desk.text("Campaign.md");
    let writable = protect(&path);
    desk.page.note_act(NoteAct::MoveRuns);
    assert_eq!(
        desk.text("Campaign.md"),
        original,
        "a protected fight stops the move"
    );
    assert_eq!(fs::read(&path).unwrap(), changed);
    assert!(!moved.exists() && desk.page.folder_unsaved(CombatFolder::Runs));
    let why = words(&mut desk);
    assert!(
        why.contains("read only") && why.contains(path.file_name().unwrap().to_str().unwrap()),
        "{why}"
    );
    fs::set_permissions(&path, writable).unwrap();
    desk.page.note_act(NoteAct::MoveRuns);
    assert!(!desk.page.folder_unsaved(CombatFolder::Runs));
    assert_eq!(fs::read(moved).unwrap(), changed);
    assert!(!path.exists());
    assert_eq!(fs::read(source.join("other.json")).unwrap(), foreign);
    assert_eq!(fs::read(source.join("settings.json")).unwrap(), b"{}");
    #[cfg(unix)]
    {
        assert_eq!(
            fs::read_link(source.join("alias.json")).unwrap(),
            Path::new("other.json")
        );
        assert_eq!(
            fs::symlink_metadata(desk.dir.path().join("Moved/alias.json"))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
    }
}

#[cfg(unix)]
#[test]
fn leaving_a_run_folder_checks_links_without_following_them() {
    use std::os::unix::fs::symlink;
    let mut desk = Desk::arena();
    let (path, _) = desk.paused();
    let active = desk.active.clone();
    let original = active.path.join("Original.json");
    fs::rename(&path, &original).unwrap();
    let bytes = fs::read(&original).unwrap();
    let link = path.with_file_name("Alias.json");
    symlink(&original, &link).unwrap();
    desk.page.read_runs_again(&active);
    desk.page.set_folder(CombatFolder::Runs, "Elsewhere");
    let review = |desk: &mut Desk| {
        desk.page
            .folder_notes(CombatFolder::Runs, &active)
            .remove(0)
    };
    let note = review(&mut desk);
    assert!(note.words.contains("no readable fights for this campaign"));
    assert!(
        note.words
            .contains("1 symbolic link here, including Alias.json")
    );
    assert!(matches!(
        note.choices.as_slice(),
        [("Save without moving", NoteAct::LeaveRuns)]
    ));

    // The same path now holds a real fight. The old choice no longer covers it.
    fs::remove_file(&link).unwrap();
    fs::write(&link, &bytes).unwrap();
    desk.page.note_act(NoteAct::LeaveRuns);
    assert!(desk.page.folder_unsaved(CombatFolder::Runs));
    assert_eq!(fs::read(&link).unwrap(), bytes);
    assert!(matches!(
        review(&mut desk).choices.first(),
        Some((_, NoteAct::MoveRuns))
    ));

    // A real fight and a link can both stay behind.
    symlink(&original, &path).unwrap();
    desk.page.read_runs_again(&active);
    assert!(review(&mut desk).words.contains("1 symbolic link"));
    desk.page.note_act(NoteAct::LeaveRuns);
    assert!(!desk.page.folder_unsaved(CombatFolder::Runs));
    assert!(
        desk.text("Campaign.md")
            .contains("splat_run_folder: Elsewhere")
    );
    assert_eq!(fs::read_link(path).unwrap(), original);
    assert_eq!(fs::read(original).unwrap(), bytes);
    assert_eq!(fs::read(link).unwrap(), bytes);
}

impl Desk {
    fn ledger(&mut self) -> Arc<Ledger> {
        if self.page.busy() {
            self.read();
        }
        let (book, planned) = (crate::timeline::Book::default(), Default::default());
        let body = self.page.list_body(&Story {
            next: &[],
            events: &book,
            sessions: &Vec::new,
            planned: &planned,
            revision: None,
        });
        match body {
            Body::Ledger(ledger) => ledger,
            _ => panic!("no list"),
        }
    }

    /// The fights in progress, as the list says them.
    fn runs(&mut self) -> Vec<String> {
        let ledger = self.ledger();
        let runs = ledger.rows.iter();
        let runs = runs.filter(|row| matches!(row.kind, RowKind::Run { .. }));
        runs.map(|row| format!("{} {}", row.name, row.detail()))
            .collect()
    }
}

#[test]
fn what_belonged_to_a_deleted_encounter_stays_usable_and_never_takes_another() {
    let mut desk = Desk::arena();
    let active = desk.active.clone();
    desk.draft().more.repeatable = true;
    desk.saves();
    desk.paused();
    // While the encounter is there, its fight keeps it, also when it is ready to play again.
    let ledger = desk.ledger();
    let at = ledger.row_of(&format!("encounter:{ARENA}")).unwrap();
    let mut items = ledger.rows[at].items.iter();
    assert!(items.any(|item| item.removes && item.blocked.is_some()));
    let id = note_id(&desk.text(ARENA)).unwrap().to_string();
    let twin = desk.text(ARENA).replace(&id, &Uuid::new_v4().to_string());
    desk.write(ARENA, &twin);
    desk.read();
    // The fight does not borrow the encounter that has its name now.
    let ledger = desk.ledger();
    let of = |row: &ListRow| match &row.kind {
        RowKind::Run { encounter, .. } => Some(encounter.clone()),
        _ => None,
    };
    assert_eq!(ledger.rows.iter().find_map(of), Some(None));
    assert!(ledger.row_of(&format!("encounter:{ARENA}")).is_some());
    // The group says what is wrong, opens, and saves with another owner.
    assert!(ledger.issues.iter().any(|issue| issue.contains("Rivals")));
    let before = desk.text(RIVALS);
    desk.page
        .list_act(ListAction::OpenGroup(RIVALS.into()), &active);
    desk.alone().name = "Renamed".into();
    assert!(!desk.page.save() && desk.page.save_error().is_none());
    assert_eq!(desk.text(RIVALS), before);
    let id = desk.alone().id;
    desk.page.set_owner(id, None);
    assert!(desk.page.save(), "{:?}", desk.page.fault());
}

#[test]
fn a_group_search_reads_only_the_requested_places() {
    use splat_content::matching::{NAMES_TESTED, POSTINGS_READ};

    let mut desk = Desk::new();
    let reads = [2_500, 10_000].map(|size| {
        let groups = (0..size).map(|at| {
            let name = format!("Night Watch {at}");
            let mut group = RunGroup::empty(Uuid::new_v4(), format!("{name}.md"), name);
            if at == 1 {
                group.encounter = Some(Uuid::new_v4());
            }
            Arc::new(group)
        });
        let snapshot = desk.page.snapshot.as_mut().unwrap();
        snapshot.groups = GroupList::new(groups.collect(), &snapshot.catalogue);
        snapshot.revision = Revised::new(()).revision();
        assert_eq!(desk.page.find_groups("").len(), size - 1);
        ["w", "wa", "Watch"].map(|words| {
            NAMES_TESTED.set(0);
            POSTINGS_READ.set(0);
            let found = desk.page.find_groups(words);
            assert_eq!(found.len(), size - 1);
            assert_eq!(found.get(1).unwrap().name, "Night Watch 2");
            let last = found.get(size - 2).unwrap();
            assert_eq!(last.name, format!("Night Watch {}", size - 1));
            assert_eq!(found.position(last.id), Some(size - 2));
            (POSTINGS_READ.get(), NAMES_TESTED.get())
        })
    });
    assert!(
        reads
            .iter()
            .flatten()
            .all(|&(places, names)| (2..=8).contains(&places) && names == 0),
        "places and names for two group rows at both sizes: {reads:?}"
    );
}

#[test]
fn the_words_of_a_dm_find_what_the_dm_means() {
    use splat_content_ui::test_support::searches;
    let mut desk = Desk::arena();
    searches::check('F', |words| {
        desk.page.search = words.to_owned();
        let found = desk.page.results(Roster::Encounter, &Filter::default());
        found.rows.iter().map(|row| row.name.clone()).collect()
    });
    // A search and a change of destination keep the catalogue counts for each destination.
    let group = desk.group().id;
    let choices = |desk: &mut Desk, destination| {
        desk.page.choose_destination(destination);
        desk.page.filter_choices(Roster::Encounter)
    };
    let counts = choices(&mut desk, Some(group));
    let challenge = content::creature_filter::Facet::Challenge;
    let quarters = |counts: &content::creature_filter::Choices| {
        counts[&challenge]
            .iter()
            .find(|(cr, _)| cr == "1/4")
            .unwrap()
            .1
    };
    let original = quarters(&counts);
    assert!(original >= 2, "the local scout and guard plus the books");
    let roster = choices(&mut desk, None);
    assert!(Arc::ptr_eq(&counts, &choices(&mut desk, Some(group))));
    assert!(Arc::ptr_eq(&roster, &choices(&mut desk, None)));
    // A number before a name is a count, but a name can start with one.
    creature(desk.dir.path(), "3 Blind Mice");
    desk.read();
    assert_eq!(quarters(&choices(&mut desk, Some(group))), original + 1);
    for (words, name, count) in [
        ("6 scout", "Scout", 6),
        ("2x guard", "Guard", 2),
        ("3 blind", "3 Blind Mice", 1),
        ("3 mice", "3 Blind Mice", 1),
        ("2 3 blind mice", "3 Blind Mice", 2),
        ("scout", "Scout", 1),
    ] {
        desk.page.search = words.to_owned();
        let found = desk.page.results(Roster::Encounter, &Filter::default());
        let row = &found.rows.get(0).unwrap();
        assert_eq!(
            (row.name.as_str(), found.adds(row)),
            (name, count),
            "{words}"
        );
    }
    // One more of a creature that can join again changes no row of the search.
    let (all, scout) = (Filter::default(), desk.scout);
    let before = desk.page.results(Roster::Encounter, &all);
    let table = desk.page.add_table(Roster::Encounter).unwrap();
    let last = |desk: &Desk| desk.page.rows(table).last().unwrap().number();
    let number = last(&desk);
    desk.page.add_creatures(Roster::Encounter, scout, 1, false);
    assert_eq!(last(&desk), number + 1);
    assert!(Arc::ptr_eq(
        &before,
        &desk.page.results(Roster::Encounter, &all)
    ));
    // `Fits the party` hides only what is too strong: a creature with no rating stays.
    for (name, rating) in [
        ("Zorvath King", "20 (XP 25000; PB +6)"),
        ("Zorvath Shade", ""),
        ("Zorvath Whelp", "1/2 (XP 100; PB +2)"),
    ] {
        creature(desk.dir.path(), name);
        let file = format!("{name}.md");
        let text = desk.text(&file).replace("1/4 (XP 50; PB +2)", rating);
        desk.write(&file, &text);
    }
    desk.read();
    let mut found = |words: &str, challenge| {
        desk.page.search = words.to_owned();
        let filter = Filter {
            challenge,
            ..Filter::default()
        };
        let found = desk.page.results(Roster::Encounter, &filter);
        let names = found.rows.iter().map(|row| row.name.clone());
        names.collect::<Vec<_>>()
    };
    // Of names that match equally well, the lower rating comes first. A better match still wins.
    let all = ["Zorvath Whelp", "Zorvath King", "Zorvath Shade"];
    assert_eq!(found("3 zorvath", (None, None)), all);
    assert_eq!(found("zorvath king", (None, None))[0], "Zorvath King");
    assert_eq!(
        found("zorvath", (None, Some(1.))),
        ["Zorvath Whelp", "Zorvath Shade"]
    );
    assert_eq!(found("zorvath", (Some(20.), Some(20.))), ["Zorvath King"]);
    desk.page.sort = ResultSort::Recent;
    let previous = desk.page.results(Roster::Encounter, &Filter::default());
    desk.page.recent = vec![
        previous.rows.get(2).unwrap().id,
        previous.rows.get(0).unwrap().id,
    ];
    let names = |desk: &mut Desk| {
        let found = desk.page.results(Roster::Encounter, &Filter::default());
        found
            .rows
            .iter()
            .map(|row| row.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&mut desk),
        ["Zorvath Shade", "Zorvath Whelp", "Zorvath King"]
    );
    desk.page.sort = ResultSort::Cr;
    assert_eq!(names(&mut desk), all);
    desk.page.sort = ResultSort::Name;

    // The roster asks for repairs with each new index, even when no note has a copy.
    let ctx = StateContext::new();
    let repairs = |desk: &mut Desk| {
        let index = crate::lookup::ContentIndex::load(&[], Some(&desk.active)).unwrap();
        let copies = index.duplicate_world.len();
        ctx.set(crate::requests::LINK_INDEX, Arc::new(index));
        desk.page.search = "scout".into();
        search::REPAIR_VISITS.set(0);
        let rows = desk.page.duplicate_repairs(&ctx);
        assert_eq!(
            search::REPAIR_VISITS.get(),
            copies,
            "check only duplicate files"
        );
        rows
    };
    assert!(repairs(&mut desk).is_empty());
    desk.write("Twin.md", &desk.text("Scout.md"));
    let offered = repairs(&mut desk);
    assert_eq!(offered.len(), 1);
    let files = offered[0].files.iter().map(|(copy, ..)| copy.path());
    assert_eq!(
        files.collect::<BTreeSet<_>>(),
        ["Scout.md", "Twin.md"].into()
    );

    let (twin, ..) = offered[0]
        .files
        .iter()
        .find(|(copy, ..)| copy.path() == "Twin.md")
        .unwrap();
    let scout = desk.text("Scout.md");
    desk.remove("Scout.md");
    desk.page.separate_copy(twin, &[]);
    assert_eq!(
        desk.text("Twin.md"),
        scout,
        "the only file left must keep its ID"
    );
    assert!(desk.page.take_refusal().unwrap().contains("Scout.md"));
    desk.write("Scout.md", &scout);
    let changed = scout.replace("splat_name: Scout", "splat_name: Corin");
    assert_ne!(changed, scout);
    desk.write("Twin.md", &changed);
    desk.page.separate_copy(twin, &[]);
    assert_eq!(desk.text("Twin.md"), changed);
    assert!(desk.page.take_refusal().unwrap().contains("Twin.md"));

    // A campaign rule holds the ID but is no creature to offer in the finder.
    let id = Entry::parse("Scout.md", &scout).unwrap().id;
    let rule = format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: rule\nsplat_name: Watch\nsplat_rule: {{}}\n---\n"
    );
    desk.write("Twin.md", &rule);
    desk.write("North.md", &scout);
    let three = repairs(&mut desk);
    assert_eq!(three.len(), 1);
    assert_eq!(three[0].warning, "3 files share this ID.");
    assert_eq!(three[0].files.len(), 2);
    for (copy, _, help) in &three[0].files {
        assert_ne!(copy.path(), "Twin.md");
        assert_eq!(help.as_deref(), Some("2 files will still share the ID."));
    }
    desk.remove("North.md");
    // Check both a bare ID and the link Splat saves. Its short path also
    // matches the built-in Scout, but the roster still holds the campaign ID.
    let saved = desk.text(ARENA);
    let path = format!(r"[[Scout\|Scout]] %% splat id={id} %%");
    assert!(saved.contains(&path), "{saved}");
    let check = |desk: &mut Desk| {
        let offered = repairs(desk);
        assert_eq!(offered.len(), 1);
        assert_eq!(offered[0].files.len(), 1);
        let (copy, _, help) = &offered[0].files[0];
        assert_eq!(copy.path(), "Scout.md");
        let help = help.as_deref().unwrap();
        assert!(
            help.contains("Twin.md") && help.contains("Arena") && help.contains("Replace"),
            "{help}"
        );
        copy.clone()
    };
    desk.write(ARENA, &saved.replace(&path, &format!("[[{id}]]")));
    check(&mut desk);
    // A hand-written row has no saved ID. It cannot hide the Scout's ID.
    let row = saved.lines().find(|line| line.contains(&path)).unwrap();
    let link = "| enemies | 1 | [[Goblin Warrior]] | | | |";
    for rows in [format!("{link}\n{row}"), format!("{row}\n{link}")] {
        desk.write(ARENA, &saved.replace(row, &rows));
        check(&mut desk);
    }
    desk.write(ARENA, &saved);
    let copy = check(&mut desk);
    desk.page.separate_copy(&copy, &[]);
    assert_ne!(
        Entry::parse("Scout.md", &desk.text("Scout.md")).unwrap().id,
        id
    );
    let separated = desk.text("Scout.md");
    let guard_words = desk.text("Guard.md") + "A later patrol.\n";
    desk.write("Guard.md", &guard_words);
    assert_eq!(desk.undo("Undo separate Scout.md"), None);
    assert_eq!(desk.text("Scout.md"), scout);
    assert_eq!(desk.text("Twin.md"), rule);
    let redo = desk
        .page
        .acts
        .next(true)
        .expect("Redo the finder separation");
    assert_eq!(
        acts::undo(&mut desk.page, |page| &mut page.acts, redo.id),
        None
    );
    assert_eq!(desk.text("Scout.md"), separated, "Redo reuses the new ID");
    assert_eq!(desk.text("Guard.md"), guard_words);

    // The old link never held the new ID. A row saved with it blocks Undo.
    let assigned = note_id(&separated).unwrap();
    let updated = saved.replace(&path, &format!("[[{assigned}]]"));
    desk.write(ARENA, &updated);
    let why = desk.undo("Undo separate Scout.md").unwrap();
    assert!(why.contains(ARENA), "{why}");
    assert_eq!(desk.text("Scout.md"), separated);
    assert_eq!(desk.text(ARENA), updated);
    desk.write(ARENA, &saved);
    assert_eq!(desk.undo("Undo separate Scout.md"), None);
    let redo = desk.page.acts.next(true).unwrap();
    desk.write("Arrival.md", &separated);
    let why = acts::undo(&mut desk.page, |page| &mut page.acts, redo.id).unwrap();
    assert!(why.contains("Arrival.md"), "{why}");
    assert_eq!(desk.text("Scout.md"), scout);
    assert_eq!(desk.text("Arrival.md"), separated);
    desk.remove("Arrival.md");
    desk.page.separate_copy(&copy, &[]);
    let separated = desk.text("Scout.md");
    let fresh = note_id(&separated).unwrap();
    assert_ne!(fresh, id);
    desk.read();
    desk.open(ARENA);
    let key = desk.draft().rows[0].key.clone();
    let offer = desk.page.replacement_for(Table::Roster, &key).unwrap();
    let guard = desk.guard;
    assert!(desk.page.replace_creature(&offer, guard, false));
    assert_eq!(
        desk.draft().rows[0].creature.as_ref().unwrap().id,
        Some(guard)
    );
    assert_eq!(desk.text("Twin.md"), rule);

    // Back parks the row with its editor. Undo cannot retire its new ID.
    let arena = desk.draft().id;
    assert_eq!(desk.page.add_creature(Roster::Encounter, fresh, true), None);
    desk.page.leave();
    assert!(desk.page.waiting[&arena].uses(fresh, None));
    assert!(
        desk.undo("Undo separate Scout.md")
            .unwrap()
            .contains("roster")
    );
    assert_eq!(desk.text("Scout.md"), separated);
    assert_eq!(desk.text("Guard.md"), guard_words);
}

#[test]
fn a_finder_choice_replays_only_its_package_row() {
    let mut desk = Desk::new();
    let settings = tempfile::tempdir().unwrap();
    let mut campaigns = Campaigns::at(settings.path().join("settings.json"));
    campaigns.open_for_test(&desk.active);
    let shelf = tempfile::tempdir().unwrap();
    let manifest = crate::library::note_text("Marsh", "package", Some("marsh"));
    fs::write(shelf.path().join("Package.md"), &manifest).unwrap();
    let ids = ["East", "West"].map(|side| {
        let folder = shelf.path().join(side);
        fs::create_dir(&folder).unwrap();
        creature(&folder, "Fenling")
    });
    campaigns
        .register_module(Module {
            id: note_id(&manifest).unwrap(),
            name: "Marsh".into(),
            path: shelf.path().into(),
        })
        .unwrap();
    desk.page.refresh_now(&desk.active, campaigns.modules());
    let index = crate::lookup::ContentIndex::load(campaigns.modules(), Some(&desk.active)).unwrap();
    let ctx = StateContext::new();
    ctx.set(crate::requests::LINK_INDEX, Arc::new(index));
    desk.page.new_encounter();
    desk.page.search = "fenling".into();
    desk.page.results(Roster::Encounter, &Filter::default());
    let offered = desk.page.unused_creatures(&ctx);
    assert_eq!(offered.len(), 2);
    let choice = &offered[0];
    let file = "Campaign.md";
    let before = desk.text(file);
    let extra = shelf.path().join("Package copy.md");
    fs::write(&extra, &manifest).unwrap();
    desk.page.choose_entry(&campaigns, choice);
    let why = desk.page.take_refusal().expect("two manifests at Choose");
    assert!(why.contains("one package file"), "{why}");
    assert_eq!(desk.text(file), before);
    fs::remove_file(&extra).unwrap();
    desk.page.choose_entry(&campaigns, choice);
    let chosen = desk.text(file);
    assert_ne!(chosen, before);
    let selected =
        |desk: &Desk| ids.map(|id| desk.page.snapshot.as_ref().unwrap().creature(id).is_some());
    let used = selected(&desk);
    assert_ne!(used[0], used[1]);
    let outside = |text: &str| text.replacen("---\n", "---\n# A later edit.\n", 1);
    let later = outside(&chosen);
    assert_ne!(later, chosen);
    desk.write(file, &later);
    desk.page.rename("Still preparing");
    let undo = format!("Undo choose {}", choice.name);
    fs::write(&extra, &manifest).unwrap();
    let why = desk.undo(&undo).expect("two manifests at Undo");
    assert!(why.contains("one package file"), "{why}");
    assert_eq!(desk.text(file), later);
    fs::remove_file(&extra).unwrap();
    assert_eq!(desk.undo(&undo), None);
    assert_eq!(desk.text(file), outside(&before));
    assert_eq!(selected(&desk), [false, false]);
    let redo = desk
        .page
        .acts
        .next(true)
        .expect("Redo the finder package choice");
    assert_eq!(
        acts::undo(&mut desk.page, |page| &mut page.acts, redo.id),
        None
    );
    assert_eq!(desk.text(file), later);
    assert_eq!(selected(&desk), used);
    assert_eq!(desk.draft().name, "Still preparing");
    let side = if used[0] { "East" } else { "West" };
    assert_eq!(choice.name, format!("Fenling · {side}/"));
    assert_ne!(choice.name, offered[1].name);

    assert_eq!(desk.undo(&undo), None);
    fs::write(&extra, &manifest).unwrap();
    let why = desk.redo_ledger().expect("two manifests at Redo");
    assert!(why.contains("one package file"), "{why}");
    assert_eq!(desk.text(file), outside(&before));
    fs::remove_file(&extra).unwrap();

    // A sync copy now claims the selected ID. It cannot become the Redo target.
    desk.page.choose_entry(&campaigns, choice);
    assert_eq!(selected(&desk), used);
    assert_eq!(desk.undo(&undo), None);
    let redo = desk.page.acts.next(true).unwrap();
    let chosen_file = shelf.path().join(side).join("Fenling.md");
    fs::copy(chosen_file, shelf.path().join("Arrival.md")).unwrap();
    let why = acts::undo(&mut desk.page, |page| &mut page.acts, redo.id).unwrap();
    assert!(why.contains("Fenling.md"), "{why}");
    assert_eq!(desk.text(file), outside(&before));
    assert_eq!(desk.draft().name, "Still preparing");

    // A draft that now uses this choice keeps it in the campaign.
    fs::remove_file(shelf.path().join("Arrival.md")).unwrap();
    desk.page.choose_entry(&campaigns, choice);
    assert_eq!(selected(&desk), used);
    let chosen = desk.text(file);
    let id = if used[0] { ids[0] } else { ids[1] };
    assert_eq!(desk.page.add_creature(Roster::Encounter, id, true), None);
    assert!(desk.page.open.uses(id, None));
    let why = desk.undo(&undo).expect("the draft needs the choice");
    assert!(why.contains("roster"), "{why}");
    assert_eq!(desk.text(file), chosen);
    assert!(desk.page.open.uses(id, None));
}

impl Snapshot {
    /// Numbered variants keep the range of names and facts in the books.
    fn more_book_creatures(&mut self, extra: usize) -> usize {
        let mut creatures = self.creatures.to_vec();
        let books: Vec<_> = self
            .creatures
            .iter()
            .filter(|c| c.origin == crate::lookup::Origin::Book)
            .collect();
        for n in 0..extra {
            let mut creature = (**books[n % books.len()]).clone();
            creature.name = format!("{} {}", creature.name, n / books.len() + 1);
            creature.lower = creature.name.to_lowercase();
            creature.id = Uuid::from_u128(n as u128 + 1);
            creatures.push(Arc::new(creature));
        }
        creatures.sort_by(|a, b| {
            a.lower
                .cmp(&b.lower)
                .then(a.origin.cmp(&b.origin))
                .then(a.id.cmp(&b.id))
        });
        self.creatures = search::CreatureIndex::new(creatures);
        self.creatures.len()
    }
}

#[test]
fn the_creature_finder_reads_only_the_rows_on_screen() {
    use crate::content::work::{EntryWork, entry_work_done};
    use crate::matching::POSTINGS_READ;
    let costs = [2_500, 20_000].map(|extra| {
        let mut desk = Desk::new();
        let page = &mut desk.page;
        page.new_encounter();
        let total = page.snapshot.as_mut().unwrap().more_book_creatures(extra);
        let filter = Filter::default();
        page.search = "dragon".into();
        assert!(!page.results(Roster::Encounter, &filter).rows.is_empty());
        let mut costs = Vec::new();
        for mode in ["name", "CR", "Recent", "group", "replacement"] {
            let roster = if mode == "group" {
                page.new_group();
                Roster::Group
            } else {
                Roster::Encounter
            };
            page.sort = match mode {
                "CR" => ResultSort::Cr,
                "Recent" => ResultSort::Recent,
                _ => ResultSort::Name,
            };
            for words in ["g", "go", "c", "cr", "type:dragon"] {
                page.search = words.into();
                POSTINGS_READ.set(0);
                let before = entry_work_done();
                let started = std::time::Instant::now();
                let count = if mode == "replacement" {
                    let (rows, start, count) = page.replacement_rows(words, 0, 8);
                    assert_eq!((start, rows.len()), (0, 8));
                    let (tail, start, full) = page.replacement_rows(words, count - 8, 8);
                    assert_eq!((start, tail.len(), full), (count - 8, 8, count));
                    assert_ne!(rows[0].id, tail[0].id);
                    count
                } else {
                    let found = page.results(roster, &filter);
                    let count = found.rows.len();
                    for row in (0..8).chain(count - 8..count) {
                        let creature = found.rows.get(row).unwrap();
                        assert!(!creature.name.is_empty());
                    }
                    count
                };
                assert!(count > 32, "{mode} {words} should give a long list");
                if words == "cr" {
                    assert_eq!(count, total);
                }
                let elapsed = started.elapsed();
                let work =
                    |kind: EntryWork| entry_work_done()[kind as usize] - before[kind as usize];
                let cost = (
                    work(EntryWork::Rank),
                    work(EntryWork::SearchRow),
                    POSTINGS_READ.get(),
                );
                eprintln!(
                    "Finder {total} {mode} {words}: {count} matches, {cost:?} in {elapsed:?}"
                );
                costs.push(cost);
            }
        }
        costs
    });
    assert!(
        costs
            .iter()
            .flatten()
            .all(|&(ranks, rows, visits)| ranks <= 32 && (1..=32).contains(&rows) && visits <= 64),
        "creature ranks, rows and visits with 2,500 and 20,000 extra book creatures: {costs:?}"
    );
}

/// The first search after a read, an outside edit or a save finds the new words, and only the
/// changed note goes into the index.
#[test]
fn the_search_of_the_list_takes_in_only_the_changed_note() {
    let indexed = || splat_content::matching::NAMES_INDEXED.with(|indexed| indexed.replace(0));
    let finds = |desk: &mut Desk, words: &str| -> Vec<String> {
        let ledger = desk.ledger();
        let found = desk.page.find_rows(&ledger, words);
        let names = found.keys().map(|at| ledger.rows[*at].name.clone());
        let names: BTreeSet<_> = names.collect();
        names.into_iter().collect()
    };
    let mut desk = Desk::arena();
    let text = desk.text(ARENA);
    let id = note_id(&text).unwrap().to_string();
    for n in 0..40 {
        let own = text.replace(&id, &Uuid::new_v4().to_string());
        let own = own.replace("splat_name: Arena", &format!("splat_name: Post {n}"));
        let own = format!("{}\n\nThe bell of tower {n}x rings.\n", own.trim_end());
        desk.write(&format!("Encounters/Post {n}.md"), &own);
    }
    desk.read();
    desk.ledger();
    indexed();
    desk.read();
    desk.ledger();
    let read = indexed();
    assert_eq!(
        finds(&mut desk, "scout tower bell 7x"),
        ["Post 17", "Post 27", "Post 37", "Post 7"]
    );
    assert_eq!(indexed(), 0, "the first search reads no note");
    let path = "Encounters/Post 7.md";
    let edited = desk.text(path).replace("bell of tower 7x", "drawbridge");
    desk.write(path, &edited);
    desk.read();
    assert_eq!(finds(&mut desk, "scout drawbridge"), ["Post 7"]);
    assert_eq!(finds(&mut desk, "tower 7x").len(), 3);
    assert_eq!(indexed(), read + 1, "one edited note");
    // A read of other campaigns does not make the save read this one again.
    for _ in 0..3 {
        let (_dir, other) = temp_campaign(arena);
        Catalogue::load(&[], Some(&other)).unwrap();
    }
    indexed();
    desk.open("Encounters/Post 8.md");
    let key = desk.draft().key;
    desk.page.edit_notes(key, body("A portcullis falls."));
    desk.saves();
    assert_eq!(indexed(), 1, "one saved note");
    desk.read();
    desk.page.leave();
    assert_eq!(finds(&mut desk, "portcullis"), ["Post 8"]);
    assert_eq!(indexed(), read, "the read after the save has the same note");
    desk.remove("Encounters/Post 8.md");
    desk.read();
    assert!(finds(&mut desk, "portcullis").is_empty());

    // The draft replaces just this file. Its old words return on discard.
    desk.open(path);
    let (id, key) = (desk.draft().id, desk.draft().key);
    let guard = desk.keys()[1].clone();
    desk.page.remove_row(&guard);
    desk.page.edit_notes(key, body("The causeway is flooded."));
    indexed();
    desk.page.back();
    assert_eq!(finds(&mut desk, "scout causeway"), ["Post 7"]);
    assert!(finds(&mut desk, "guard causeway").is_empty());
    assert!(finds(&mut desk, "drawbridge").is_empty());
    assert!(indexed() <= 4, "only the changed row and its note");
    let ledger = desk.ledger();
    let edited = ledger.note(id).unwrap();
    assert_eq!(
        desk.page.row_notes(edited),
        Some("The causeway is flooded.")
    );
    assert!(desk.page.resume_draft(id));
    desk.page.discard();
    desk.page.back();
    assert_eq!(finds(&mut desk, "guard drawbridge"), ["Post 7"]);
    assert!(finds(&mut desk, "causeway").is_empty());

    // Neither one has a file yet.
    desk.page.new_encounter();
    desk.draft().name = "North gate".into();
    desk.page.add_creature(Roster::Encounter, desk.guard, true);
    desk.draft().notes.loaded("At dusk.");
    desk.page.new_group();
    desk.alone().name = "Lookouts".into();
    desk.page.add_creature(Roster::Group, desk.scout, true);
    desk.alone().notes.loaded("At dawn.");
    desk.page.back();
    assert_eq!(finds(&mut desk, "guard dusk"), ["North gate"]);
    assert_eq!(finds(&mut desk, "scout dawn"), ["Lookouts"]);
    indexed();
    assert!(finds(&mut desk, "guard dawn").is_empty());
    assert_eq!(indexed(), 0, "search reuses both drafts");

    desk.page.new_group();
    desk.alone().name = "Lookouts".into();
    let second = desk.alone().id;
    desk.page.add_creature(Roster::Group, desk.guard, true);
    desk.page.back();
    assert_eq!(finds(&mut desk, "Draft 2 guard"), ["Lookouts · Draft 2"]);
    indexed();
    assert_eq!(finds(&mut desk, "Draft 1 dawn"), ["Lookouts · Draft 1"]);
    assert_eq!(indexed(), 0, "search reuses the numbered titles");

    // A new group has claimed the slot. Undo keeps that group's number.
    assert!(desk.page.resume_draft(second));
    desk.page.discard();
    desk.page.new_group();
    desk.alone().name = "Lookouts".into();
    let replacement = desk.alone().id;
    desk.page.add_creature(Roster::Group, desk.scout, true);
    desk.page.back();
    assert_eq!(
        desk.ledger().note(replacement).unwrap().name,
        "Lookouts · Draft 2"
    );
    assert_eq!(desk.undo("Undo discard of Lookouts · Draft 2"), None);
    assert_eq!(desk.alone().id, second);
    desk.page.back();
    assert_eq!(
        desk.ledger().note(replacement).unwrap().name,
        "Lookouts · Draft 2"
    );
    assert_eq!(finds(&mut desk, "Draft 3 guard"), ["Lookouts · Draft 3"]);
}
