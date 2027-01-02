//! What a World write keeps: the words of others, the exact bytes behind an Undo, and the
//! DM's own words when nothing can be written.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;
use crate::lookup::{NoteFile, RelativeLink};
use crate::world::files::{Files, Note, Rename, Went};
use crate::world::texts::{DraftUse, Place, Texts};
use splat::content::uses;
use splat_campaign::file_batch::outside;
use splat_content::recovery::{Drafts, Kind};

const HOB: &str = "NPCs/Hob.md";

/// A campaign folder with a reader and the file acts on it, as the app joins them.
struct Desk {
    dir: tempfile::TempDir,
    reader: Reader,
    files: Files,
    index: Arc<ContentIndex>,
}

fn typed(id: u128, name: &str, fields: &str, body: &str) -> String {
    let id = Uuid::from_u128(id);
    format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\n{fields}\n---\n\n# {name}\n\n{body}"
    )
}

fn hob() -> String {
    typed(
        1,
        "Hob",
        "splat_type: npc\nsplat_status: alive # Checked.\nsplat_mood: calm",
        "Keeps the gate. Knows Rook.\n\n| d4 | Gift |\n|---|---|\n| 1-2 | Rope |\n| 3-4 | Salt |\n\n## Log\n",
    )
}

impl Desk {
    fn new(notes: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in notes {
            let path = dir.path().join(path);
            outside::create(path, text).unwrap();
        }
        let texts = Texts::default();
        let mut desk = Self {
            index: Arc::default(),
            reader: texts.reader(),
            files: Files::new(texts.clone()),
            dir,
        };
        desk.load();
        desk
    }

    fn hob(more: &[(&str, &str)]) -> Self {
        let hob = hob();
        let mut desk = Self::new(&[&[(HOB, hob.as_str())], more].concat());
        desk.show(HOB);
        desk
    }

    fn campaign(&self) -> Campaign {
        Campaign::local(Uuid::from_u128(77), "Sample", self.dir.path())
    }

    /// Reads the folder again, as after a sync or a write.
    fn load(&mut self) {
        self.load_with_modules(&[]);
    }

    fn load_with_modules(&mut self, modules: &[crate::persistence::Module]) {
        let campaign = self.campaign();
        self.index = Arc::new(ContentIndex::load(modules, Some(&campaign)).unwrap());
        (self.reader).follow_index(Some(&campaign), Some(&self.index), true);
        (self.files).follow(Some(&campaign), Some(&self.index), true);
        self.hold();
    }

    /// Tells the texts which drafts name a note.
    fn hold(&mut self) {
        let texts = self.reader.texts().clone();
        texts.set_drafts(self.reader.draft_uses());
    }

    fn lookup(&self) -> Reader {
        let mut lookup = Reader::new(self.reader.texts().clone());
        lookup.compact = true;
        lookup.follow_index(Some(&self.campaign()), Some(&self.index), true);
        lookup.open_item(self.item(HOB));
        lookup
    }

    fn item(&self, path: &str) -> &Item {
        &self.index.items[self.index.at_path(path).unwrap()]
    }

    fn show(&mut self, path: &str) {
        let index = self.index.clone();
        self.reader
            .open_item(&index.items[index.at_path(path).unwrap()]);
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.dir.path().join(path)).unwrap()
    }

    fn put(&self, path: &str, words: &str) {
        let path = self.dir.path().join(path);
        outside::create(path, words).unwrap();
    }

    fn exists(&self, path: &str) -> bool {
        self.dir.path().join(path).exists()
    }

    /// Types in the text of a note; the timer has not saved it.
    fn type_text(&self, path: &str, words: &str) {
        let (texts, item) = (self.reader.texts(), self.item(path));
        let campaign = self.campaign();
        texts.view(&campaign, item, Place::World).unwrap();
        texts.edited(campaign.id, item.entry.id, Place::World, words);
    }

    fn field(&mut self, field: InlineField, words: &str) {
        self.reader.press_change(field.key());
        self.reader.set_field_text(field, words);
    }

    /// Presses the newest Undo of the reader.
    fn undo(&mut self) -> Result<(), String> {
        let act = self
            .reader
            .acts
            .newest_first()
            .find(|act| act.undo.is_some());
        let id = act.ok_or("No Undo.")?.id;
        let why = design::acts::undo(&mut self.reader, |reader| &mut reader.acts, id);
        why.map_or(Ok(()), Err)
    }

    fn key(&mut self, redo: bool) -> Option<String> {
        let id = self.reader.acts.next(redo).unwrap().id;
        design::acts::undo(&mut self.reader, |reader| &mut reader.acts, id)
    }

    /// Presses `Delete and keep the names as text` on the question.
    fn keep_names(&mut self) {
        let act = self.files.acts.newest_first().next().unwrap();
        let (_, press) = act.removal.clone().unwrap();
        press(&mut self.files);
    }

    fn undo_file(&mut self) -> Result<(), String> {
        self.undo_file_act("Undo")
    }

    /// Presses the newest Undo of a file act whose label starts with these words.
    fn undo_file_act(&mut self, label: &str) -> Result<(), String> {
        let act = self.files.acts.newest_first().find(|act| {
            let undo = act.undo.as_ref();
            undo.is_some_and(|words| words.starts_with(label))
        });
        let id = act.ok_or("No Undo.")?.id;
        self.undo_act(id)
    }

    /// Presses the key of the newest file act that can go this way. The answer is a refusal.
    fn key_file(&mut self, redo: bool) -> Option<String> {
        let id = self.files.acts.next(redo).unwrap().id;
        design::acts::undo(&mut self.files, |files| &mut files.acts, id)
    }

    fn undo_act(&mut self, id: design::ResultOrder) -> Result<(), String> {
        let why = design::acts::undo(&mut self.files, |files| &mut files.acts, id);
        why.map_or(Ok(()), Err)
    }

    /// The files that the newest file act names because something in them stays.
    fn kept_files(&mut self) -> Vec<String> {
        let act = self.files.acts.newest_first().next().unwrap();
        if act.words.starts_with("Kept ") {
            assert!(matches!(act.attention, Some(design::Tone::Warning)));
        }
        let first = act.words.starts_with("Kept ").then(|| act.words.clone());
        let list = act
            .offers
            .iter()
            .find(|(label, _)| label == "Copy file list");
        let Some(copy) = list.map(|(_, copy)| copy.clone()) else {
            return first.into_iter().collect();
        };
        copy(&mut self.files);
        let list = self.files.copy.take().unwrap();
        list.lines().map(str::to_owned).collect()
    }

    fn file_error(&self) -> String {
        let refusal = self.files.acts.newest_first().next().unwrap();
        assert!(Acts::is_refusal(refusal), "{}", refusal.words);
        refusal.words.clone()
    }

    fn note(&self, path: &str) -> Note {
        Note::of(&self.index, self.item(path).entry.id).unwrap()
    }

    fn rename(&mut self, path: &str, words: &str, keep_alias: bool) -> Result<(), String> {
        self.files.rename = Some(Rename {
            note: self.note(path),
            words: words.into(),
            unlinked: 0,
        });
        self.files.submit_rename(keep_alias);
        self.files.error.take().map_or(Ok(()), Err)
    }

    /// The reader after a crash, with what the last checkpoint kept.
    fn crash(&mut self) {
        let campaign = self.campaign();
        let mut drafts = Drafts::new(Some(campaign.id));
        for _ in 0..2 {
            self.reader
                .recover(&mut drafts, Kind::WORLD_READER, campaign.id);
            self.reader.texts().recover(&mut drafts, &campaign);
            drafts.finish();
        }
        drafts.restart();
        let notes = Texts::default();
        self.reader = notes.reader();
        self.files = Files::new(notes.clone());
        self.reader
            .recover(&mut drafts, Kind::WORLD_READER, campaign.id);
        self.reader.texts().recover(&mut drafts, &campaign);
        self.load();
    }
}

type Write = fn(&mut Desk);

/// Each way to change one note from its page.
const WRITES: [(&str, Write); 8] = [
    ("status", |desk| {
        desk.field(InlineField::Status, "missing");
        desk.reader.save_field(InlineField::Status);
    }),
    ("place", |desk| {
        desk.reader.press_change("in");
        let gate = desk.index.at_path("Locations/Gate.md").unwrap();
        desk.reader.pick(PickAct::Match(gate));
    }),
    ("group", |desk| {
        desk.reader.press_change("part_of");
        let guild = desk.index.at_path("Factions/Guild.md").unwrap();
        desk.reader.pick(PickAct::Match(guild));
    }),
    ("log line", |desk| {
        desk.reader.add_to_log();
        desk.reader.set_log_words("Rode north.");
        desk.reader.save_log();
    }),
    ("name", |desk| desk.reader.rename_note("Hobb")),
    ("type", |desk| {
        desk.reader.make_type(&WorldType::from_words("guard"))
    }),
    ("mention", |desk| {
        let index = desk.index.clone();
        let item = &index.items[index.at_path(HOB).unwrap()];
        desk.reader.link_mention(item, "Rook", |body| {
            Ok(body.replacen("Knows Rook", "Knows [[Rook]]", 1))
        });
    }),
    ("roll table", |desk| {
        let item = desk.item(HOB);
        let typed = desk.reader.texts().words(desk.campaign().id, item.entry.id);
        let words = typed.unwrap_or_else(|| edit::editor_body(&item.entry.body, "Hob").to_owned());
        let marker = crate::roll_table::Marker {
            key: "gifts".into(),
            dice: "1d4".into(),
            per: Default::default(),
        };
        let start = words.find("| d4").unwrap();
        let table = crate::roll_table::mark_choice(&words, start, marker);
        desk.reader.press_table(TableAct::Mark(table));
    }),
];

const NEAR: [(&str, &str); 2] = [
    (
        "Locations/Gate.md",
        "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000002\nsplat_kind: world\nsplat_name: Gate\nsplat_type: location\n---\n\n# Gate\n",
    ),
    (
        "Factions/Guild.md",
        "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000003\nsplat_kind: world\nsplat_name: Guild\nsplat_type: faction\n---\n\n# Guild\n",
    ),
];

#[test]
fn every_write_keeps_the_words_of_others_and_undo_gives_back_the_exact_bytes() {
    for (name, write) in WRITES {
        let mut desk = Desk::hob(&NEAR);
        desk.put("NPCs/Game.md", &other_campaign());
        write(&mut desk);
        assert_eq!(
            desk.read(HOB),
            hob(),
            "{name} would change the other campaign"
        );
        // An outside edit since the last read stays, and so do the DM's unsaved words.
        let mut desk = Desk::hob(&NEAR);
        let outside = hob().replace("calm", "calm # From a sync.");
        desk.put(HOB, &outside);
        write(&mut desk);
        assert_eq!(desk.reader.acts.refusal(), None, "{name}");
        let written = desk.read(HOB);
        assert!(
            written.contains("calm # From a sync.\n"),
            "{name}: {written}"
        );
        assert_ne!(written, outside, "{name}");
        desk.load();
        desk.undo().unwrap();
        assert_eq!(desk.read(HOB), outside, "{name}: the exact bytes");
        assert!(desk.reader.acts.is_empty(), "{name}: the result ends");

        let mut desk = Desk::hob(&NEAR);
        let body = desk.item(HOB).entry.body.clone();
        let words = edit::editor_body(&body, "Hob").to_owned() + "Typed now.\n";
        desk.type_text(HOB, &words);
        write(&mut desk);
        let written = desk.read(HOB);
        assert!(written.contains("Typed now.\n"), "{name}: {written}");
        desk.undo().unwrap();
        let back = desk.read(HOB);
        assert_eq!(back.replace("Typed now.\n", ""), hob(), "{name}");
        assert!(
            back.contains("Typed now.\n"),
            "{name}: only the change goes"
        );

        // A later paragraph stays through both directions of the change.
        write(&mut desk);
        let added = "\nFrom another machine.\n";
        let later = desk.read(HOB) + added;
        desk.put(HOB, &later);
        for (redo, expected) in [(false, back + added), (true, later)] {
            assert_eq!(desk.key(redo), None, "{name}");
            assert_eq!(desk.read(HOB), expected, "{name}");
        }

        // A file that cannot be read, or is gone, is not written and not made again.
        for broken in [Some("---\nsplat_schema: 2\nsplat_id: [\n---\n"), None] {
            let mut desk = Desk::hob(&NEAR);
            match broken {
                Some(words) => desk.put(HOB, words),
                None => fs::remove_file(desk.dir.path().join(HOB)).unwrap(),
            }
            write(&mut desk);
            let failed = matches!(
                desk.reader
                    .field(InlineField::Status)
                    .map(|draft| &draft.state),
                Some(FieldState::Failed(_))
            );
            assert!(
                failed || desk.reader.acts.refusal().is_some(),
                "{name}: it says so"
            );
            assert_eq!(
                desk.exists(HOB).then(|| desk.read(HOB)).as_deref(),
                broken,
                "{name}"
            );
        }
    }
}

#[test]
fn a_change_belongs_to_its_campaign_and_the_last_one_has_the_undo_button() {
    // A field's result goes to Recent actions only when that field has other words.
    let mut desk = Desk::hob(&NEAR);
    let status = InlineField::Status;
    let recent = |desk: &Desk| desk.reader.acts.newest_first().next().unwrap().dismissed;
    desk.reader.choose_words(status, "missing");
    let changed = desk.read(HOB).replace("calm", "watchful");
    desk.put(HOB, &changed);
    desk.load();
    desk.field(InlineField::Occupation, "Captain");
    desk.show("Locations/Gate.md");
    desk.field(status, "Guarded");
    assert!(!recent(&desk), "other fields and notes keep the result");
    desk.show(HOB);
    desk.field(status, "away");
    assert!(recent(&desk), "a draft supersedes the result");
    desk.undo().unwrap();
    assert_eq!(desk.read(HOB), hob().replace("calm", "watchful"));
    assert_eq!(desk.reader.field_words(status), Some("away"));
    assert_eq!(
        desk.reader.field_words(InlineField::Occupation),
        Some("Captain")
    );
    desk.show("Locations/Gate.md");
    assert_eq!(desk.reader.field_words(status), Some("Guarded"));

    let mut desk = Desk::hob(&NEAR);
    desk.reader.choose_words(status, "missing");
    let synced = desk.read(HOB).replace("missing", "wounded");
    desk.put(HOB, &synced);
    desk.load();
    assert!(recent(&desk), "a sync supersedes the result");
    assert!(desk.undo().unwrap_err().contains(HOB));
    assert_eq!(desk.read(HOB), synced);

    let mut desk = Desk::hob(&NEAR);
    WRITES[0].1(&mut desk);
    let first = desk.read(HOB);
    desk.load();
    WRITES[1].1(&mut desk);
    desk.load();
    desk.undo().unwrap();
    assert_eq!(desk.read(HOB), first, "Undo takes back the last act only");
    assert_eq!(desk.undo().unwrap_err(), "No Undo.");

    // A sync changes the same property that an older step would replace.
    let changed = first.replace("missing", "wounded");
    desk.put(HOB, &changed);
    assert!(desk.key(false).unwrap().contains(HOB));
    assert_eq!(desk.read(HOB), changed);

    desk.load();
    WRITES[1].1(&mut desk);
    let written = desk.read(HOB);
    let copy = Desk::new(&[(HOB, &written)]);
    let other = Campaign::local(Uuid::from_u128(78), "Copy", copy.dir.path());
    let index = Arc::new(ContentIndex::load(&[], Some(&other)).unwrap());
    (desk.reader).follow_index(Some(&other), Some(&index), false);
    assert_eq!(desk.undo().unwrap_err(), "No Undo.");
    assert_eq!((copy.read(HOB), desk.read(HOB)), (written.clone(), written));
}

fn place(id: u128, name: &str, within: &str) -> String {
    let fields = format!("splat_type: location\nsplat_in: '{within}'");
    typed(id, name, &fields, "")
}

/// A drag and the choices of the place have one rule: the new place replaces only the place that the
/// DM saw, and no place goes into one that it holds.
#[test]
fn a_new_place_replaces_the_one_that_the_dm_saw_and_makes_no_loop() {
    let (keep, hall) = ("Locations/Keep.md", "Locations/Hall.md");
    let gate = "Locations/Gate.md";
    let within =
        |link: &str| hob().replace("splat_mood", &format!("splat_in: '{link}'\nsplat_mood"));
    for name in ["drag", "choices"] {
        let act = |desk: &mut Desk, note: &str, to: &str| {
            if name == "drag" {
                let [note, to] = [note, to].map(|path| desk.item(path).entry.id);
                return desk.reader.put_in(note, to).err();
            }
            desk.show(note);
            desk.reader.press_change("in");
            let to = desk.index.at_path(to).unwrap();
            desk.reader.pick(PickAct::Match(to));
            desk.reader.acts.refusal().map(str::to_owned)
        };
        let mut desk = Desk::new(&[
            (HOB, &within("[[Keep]]")),
            (keep, &place(2, "Keep", "")),
            (hall, &place(3, "Hall", "[[Keep]]")),
            (gate, &place(4, "Gate", "")),
        ]);
        let ford = within("[[Ford]]");
        desk.put(HOB, &ford);
        let why = act(&mut desk, HOB, hall);
        assert_eq!(desk.read(HOB), ford, "{name}: the place from outside stays");
        assert!(why.is_some_and(|why| why.contains(HOB)), "{name}");
        desk.load();
        act(&mut desk, HOB, hall);
        assert_eq!(desk.read(HOB), within("[[Locations/Hall|Hall]]"), "{name}");
        let again = act(&mut desk, HOB, keep);
        assert_eq!(again, None, "{name}: the index has no write of Splat yet");
        assert_eq!(desk.read(HOB), within("[[Locations/Keep|Keep]]"), "{name}");
        // The same for an Undo that the index has not read.
        desk.load();
        desk.undo().unwrap();
        assert_eq!(desk.read(HOB), within("[[Locations/Hall|Hall]]"), "{name}");
        assert_eq!(act(&mut desk, HOB, gate), None, "{name}: after the Undo");
        assert_eq!(desk.read(HOB), within("[[Locations/Gate|Gate]]"), "{name}");
        // The same for the Undo of a change that also made a note.
        desk.load();
        desk.show(HOB);
        desk.reader.press_change("in");
        let ford = FieldCreation::of("in", "Ford", None).unwrap();
        desk.reader.pick(PickAct::Create(ford));
        assert!(desk.exists("Locations/Ford.md"), "{name}");
        desk.load();
        desk.undo().unwrap();
        assert!(!desk.exists("Locations/Ford.md"), "{name}");
        assert_eq!(act(&mut desk, HOB, hall), None, "{name}: after the Undo");
        desk.load();
        let before = desk.read(keep);
        assert!(act(&mut desk, keep, hall).is_some(), "{name}");
        assert_eq!(desk.read(keep), before, "{name}: Hall is in Keep");

        // Hall leaves Keep, and Keep goes into Hall. The Undo for Hall would close the loop.
        desk.load();
        assert_eq!(act(&mut desk, hall, gate), None, "{name}");
        desk.load();
        assert_eq!(act(&mut desk, keep, hall), None, "{name}");
        desk.load();
        let moved = desk.read(hall);
        let undos = desk.reader.acts.newest_first();
        let undos: Vec<_> = undos.filter(|act| act.undo.is_some()).collect();
        let id = undos[1].id;
        let why = design::acts::undo(&mut desk.reader, |reader| &mut reader.acts, id);
        assert_eq!(desk.read(hall), moved, "{name}: Hall stays in Gate");
        let why = why.unwrap();
        assert!(why.contains("Move “Keep” first."), "{name}: {why}");
        // The Undo of the later move makes the room.
        desk.undo().unwrap();
        desk.load();
        let why = design::acts::undo(&mut desk.reader, |reader| &mut reader.acts, id);
        assert_eq!(why, None, "{name}");
        assert!(desk.read(hall).contains("[[Keep]]"), "{name}");
    }
}

/// The walk over the places ends in the loop of North and South.
#[test]
fn a_note_goes_to_a_place_whose_places_are_in_a_loop() {
    let gate = "Locations/Gate.md";
    let mut desk = Desk::hob(&[
        ("Locations/North.md", &place(2, "North", "[[South]]")),
        ("Locations/South.md", &place(3, "South", "[[North]]")),
        (gate, &place(4, "Gate", "[[North]]")),
    ]);
    let [note, to] = [HOB, gate].map(|path| desk.item(path).entry.id);
    desk.reader.put_in(note, to).unwrap();
    let link = "splat_in: '[[Locations/Gate|Gate]]'\n";
    assert!(desk.read(HOB).contains(link));
}

#[test]
fn the_text_stays_in_the_draft_if_its_folder_changes_campaign() {
    // The first successful autosave needs no further read of unrelated notes.
    {
        use splat::content::work::{EntryWork, entry_work_done, folders_walked};
        let desk = Desk::hob(&[("NPCs/Rook.md", "On the hill.")]);
        let work = || {
            (
                folders_walked(),
                entry_work_done()[EntryWork::FolderNote as usize],
            )
        };
        let before = work();
        desk.type_text(HOB, "Ready.");
        desk.reader.texts().save_pending();
        assert!(desk.read(HOB).ends_with("Ready."));
        assert_eq!(work(), before, "the first save reread unchanged notes");
    }
    let desk = Desk::hob(&[]);
    let texts = desk.reader.texts();
    let (owner, id) = (desk.campaign().id, desk.item(HOB).entry.id);
    let loaded = splat::content::work::folders_walked();
    desk.type_text(HOB, "My draft.");
    desk.put("NPCs/Campaign.md", &other_campaign());
    texts.save_pending();
    assert_eq!(
        desk.read(HOB),
        hob(),
        "autosave would change another campaign’s note"
    );
    assert_eq!(texts.words(owner, id).as_deref(), Some("My draft."));
    let state = texts
        .view(&desk.campaign(), desk.item(HOB), Place::World)
        .unwrap()
        .state;
    assert!(matches!(state, texts::TextState::Failed(why) if why.contains(HOB)));
    fs::remove_file(desk.dir.path().join("NPCs/Campaign.md")).unwrap();
    texts.save_now(owner, id);
    assert!(desk.read(HOB).ends_with("My draft."));
    assert_eq!(
        splat::content::work::folders_walked(),
        loaded,
        "the first World edit must not walk the campaign"
    );
    // Saving by rename changes the parent directory too. Repeated edits must
    // not walk the campaign on each save.
    let before = splat::content::work::folders_walked();
    for words in ["One.", "Two."] {
        desk.type_text(HOB, words);
        texts.save_pending();
        assert!(desk.read(HOB).ends_with(words));
    }
    assert_eq!(splat::content::work::folders_walked(), before);
}

#[test]
fn later_words_meet_a_note_step_in_either_direction() {
    use InlineField::{Occupation, Status};
    const OTHER: &str = "NPCs/Old Hob.md";
    for redo in [false, true] {
        let change = || {
            let mut desk = Desk::hob(&[]);
            WRITES[0].1(&mut desk);
            let written = desk.read(HOB);
            assert!(written.contains("missing"));
            if redo {
                assert_eq!(desk.key(false), None);
            }
            desk.load();
            (desk, if redo { written } else { hob() })
        };
        let (mut desk, back) = change();
        let before = desk.read(HOB);
        desk.put("NPCs/Campaign.md", &other_campaign());
        let why = desk.key(redo);
        assert_eq!(
            desk.read(HOB),
            before,
            "the field now belongs to another campaign"
        );
        assert!(why.is_some_and(|why| why.contains(HOB)));
        if !redo {
            fs::remove_file(desk.dir.path().join("NPCs/Campaign.md")).unwrap();
            desk.undo().unwrap();
            assert_eq!(desk.read(HOB), back);
        }

        let (mut desk, back) = change();
        let body = edit::editor_body(&desk.item(HOB).entry.body, "Hob");
        desk.type_text(HOB, &format!("{body}At the gate.\n"));
        assert_eq!(desk.key(redo), None);
        assert_eq!(desk.read(HOB), back.clone() + "At the gate.\n");

        for field in [Occupation, Status] {
            let (mut desk, _) = change();
            let now = desk.read(HOB) + "Later words.\n";
            desk.put(HOB, &now);
            desk.load();
            let mut lookup = desk.lookup();
            lookup.press_change(field.key());
            lookup.set_field_text(field, "wounded");
            desk.reader.texts().set_drafts(lookup.draft_uses());
            let why = desk.key(redo);
            if field == Status {
                let why = why.unwrap();
                assert!(why.contains(HOB) && why.contains("Status"));
                assert_eq!(desk.read(HOB), now);
            } else {
                assert_eq!(why, None);
                assert_eq!(desk.read(HOB), back.clone() + "Later words.\n");
            }
            assert_eq!(lookup.field_words(field), Some("wounded"));
            lookup.save_field(field);
            assert!(desk.read(HOB).contains("wounded"));
        }

        let (mut desk, _) = change();
        let now = desk.read(HOB);
        desk.put(HOB, &now.replace("calm", "angry"));
        assert_eq!(desk.key(redo), None);
        assert_eq!(desk.read(HOB), back.replace("calm", "angry"));

        let id = |n| Uuid::from_u128(n).to_string();
        let overlap = now.replace(if redo { "alive" } else { "missing" }, "wounded");
        let replaced = now.replace(&id(1), &id(2));
        for (file, copy) in [
            (Some(&overlap), false),
            (Some(&replaced), false),
            (None, true),
            (Some(&now), true),
            (None, false),
        ] {
            let (mut desk, _) = change();
            let path = desk.dir.path().join(HOB);
            if copy {
                desk.put(OTHER, &now);
            }
            match file {
                Some(words) => desk.put(HOB, words),
                None => fs::remove_file(&path).unwrap(),
            }
            desk.load();
            assert!(desk.key(redo).unwrap().contains(HOB));
            assert_eq!(fs::read_to_string(path).ok().as_ref(), file);
            if copy {
                assert_eq!(desk.read(OTHER), now);
            }
        }
    }
}

#[test]
fn a_field_and_a_file_that_disagree_wait_for_the_dm() {
    let status = InlineField::Status;
    let with = |words: &str| hob().replace("alive # Checked.", words);
    let shown = |desk: &Desk| match &desk.reader.field(status).unwrap().state {
        FieldState::Conflict(theirs) => Some(theirs.clone()),
        _ => None,
    };
    for timer in [false, true] {
        let mut desk = Desk::hob(&[]);
        let save = |desk: &mut Desk| match desk.reader.next_field_save().filter(|_| timer) {
            Some(due) => desk.reader.save_fields_due(due),
            None => desk.reader.save_field(status),
        };
        desk.field(status, "missing");
        desk.put(HOB, &with("wounded"));
        save(&mut desk);
        assert_eq!(shown(&desk).as_deref(), Some("wounded"));
        assert_eq!(desk.read(HOB), with("wounded"), "nothing is written");
        // The draft and the file keep their own words over a new read and a crash.
        desk.load();
        desk.crash();
        desk.show(HOB);
        assert_eq!(desk.reader.field_words(status), Some("missing"));
        desk.reader.save_field(status);
        assert_eq!(desk.read(HOB), with("wounded"));
        // A copy can still have the same field and note ID in another campaign.
        desk.put("NPCs/Campaign.md", &other_campaign());
        desk.reader.close_field(status);
        assert_eq!(desk.reader.field_words(status), Some("missing"));
        assert_eq!(shown(&desk).as_deref(), Some("wounded"));
        fs::remove_file(desk.dir.path().join("NPCs/Campaign.md")).unwrap();
        desk.put(HOB, &with("hiding"));
        desk.reader.close_field(status);
        assert_eq!(
            desk.reader.field_words(status),
            Some("missing"),
            "the file changed before discard"
        );
        assert_eq!(shown(&desk).as_deref(), Some("hiding"));
        assert_eq!(desk.read(HOB), with("hiding"));
        let other = with("hiding").replace(
            &Uuid::from_u128(1).to_string(),
            &Uuid::from_u128(2).to_string(),
        );
        desk.put(HOB, &other);
        desk.reader.close_field(status);
        assert_eq!(
            desk.reader.field_words(status),
            Some("missing"),
            "another owner"
        );
        assert_eq!(desk.read(HOB), other);
        // The file changed again after the DM saw it: the new words need a new choice.
        desk.put(HOB, &with("asleep"));
        desk.reader.overwrite_field(status);
        assert_eq!(shown(&desk).as_deref(), Some("asleep"));
        desk.reader.overwrite_field(status);
        assert_eq!(desk.read(HOB), with("missing"));
        desk.hold();
        desk.undo().unwrap();
        assert_eq!(desk.read(HOB), with("asleep"));
    }

    // An open field with no words of the DM takes the value of the file, also after an Undo.
    let mut desk = Desk::hob(&[]);
    WRITES[0].1(&mut desk);
    desk.load();
    desk.reader.press_change("status");
    assert_eq!(desk.reader.field_words(status), Some("missing"));
    desk.undo().unwrap();
    desk.load();
    assert_eq!(desk.reader.field_words(status), Some("alive"));

    // The open field goes back with its save, before Splat reads the file again.
    let mut desk = Desk::hob(&[]);
    desk.field(status, "missing");
    let due = desk.reader.next_field_save().unwrap();
    desk.reader.save_fields_due(due);
    desk.undo().unwrap();
    assert_eq!(desk.reader.field_words(status), Some("alive"));
    desk.reader.set_field_text(status, "wounded");
    desk.reader.save_field(status);
    let open = desk.reader.field(status).is_some();
    assert!(!open, "Splat's own Undo is no other version");
    // Letters from after the save stay, and go over the value that came back.
    desk.load();
    desk.field(status, "hiding");
    let due = desk.reader.next_field_save().unwrap();
    desk.reader.save_fields_due(due);
    let hidden = "hiding in the mill";
    desk.reader.set_field_text(status, hidden);
    desk.undo().unwrap();
    assert_eq!(desk.reader.field_words(status), Some(hidden));
    desk.reader.save_field(status);
    assert!(desk.reader.field(status).is_none(), "the letters are saved");
    assert_eq!(desk.read(HOB), with("hiding in the mill # Checked."));

    // A value that Splat cannot read stays in the file, and the DM's words stay in the field.
    let mut desk = Desk::hob(&[]);
    let unread = with("[alive, asleep] # Mine.");
    desk.field(status, "missing");
    desk.put(HOB, &unread);
    desk.load();
    desk.reader.save_field(status);
    let state = &desk.reader.field(status).unwrap().state;
    assert!(matches!(state, FieldState::Failed(why) if why.contains("Correct it in Obsidian")));
    assert_eq!(desk.reader.field_words(status), Some("missing"));
    assert_eq!(desk.read(HOB), unread);

    // Until an index has a saved value, the field shows what was saved and not the older index.
    let mut desk = Desk::hob(&[]);
    let old = desk.index.clone();
    desk.reader.press_change("status");
    for words in ["wounded", "missing"] {
        desk.reader.set_field_text(status, words);
        let due = desk.reader.next_field_save().unwrap();
        desk.reader.save_fields_due(due);
        let campaign = desk.campaign();
        desk.reader.follow_index(Some(&campaign), Some(&old), true);
        assert_eq!(desk.reader.field_words(status), Some(words));
    }
    // Words that come back after their save time wait for the next key or Save.
    desk.reader.set_field_text(status, "gone");
    let due = desk.reader.next_field_save().unwrap();
    desk.reader.close_field(status);
    desk.undo().unwrap();
    desk.reader.save_fields_due(due);
    assert_eq!(desk.reader.field_words(status), Some("gone"));
    assert_eq!(desk.read(HOB), with("missing # Checked."));
}

#[test]
fn a_discarded_field_comes_back_only_to_its_own_place() {
    let status = InlineField::Status;
    let mut desk = Desk::hob(&NEAR);
    desk.field(status, "missing");
    desk.reader.close_field(status);
    assert_eq!(desk.reader.field_words(status), None);
    desk.field(status, "wounded");
    assert!(desk.undo().unwrap_err().contains("New unsaved words"));
    assert_eq!(desk.reader.field_words(status), Some("wounded"));
    desk.reader.save_field(status);
    desk.load();

    // A copied campaign has the same note ids. The words stay with the first campaign.
    desk.field(status, "gone");
    desk.reader.add_to_log();
    desk.reader.set_log_words("Left at dawn.");
    let copy = Desk::new(&[(HOB, &desk.read(HOB))]);
    let other = Campaign::local(Uuid::from_u128(78), "Copy", copy.dir.path());
    let index = Arc::new(ContentIndex::load(&[], Some(&other)).unwrap());
    (desk.reader).follow_index(Some(&other), Some(&index), false);
    desk.reader.clear();
    (desk.reader).open_item(&index.items[index.at_path(HOB).unwrap()]);
    assert_eq!(desk.reader.field_words(status), None);
    let item = &index.items[index.at_path(HOB).unwrap()];
    assert!(desk.reader.log_view(item, &index).is_none());
    desk.reader.save_field(status);
    desk.reader.save_log();
    assert_eq!(copy.read(HOB), desk.read(HOB));
    desk.load();
    desk.show(HOB);
    assert_eq!(desk.reader.field_words(status), Some("gone"));
    let log = desk.reader.log_view(desk.item(HOB), &desk.index);
    assert_eq!(log.unwrap().words, "Left at dawn.");
    desk.reader.discard_log();

    // The note goes away: its words wait, by name and also after a crash. A discard takes only
    // its own line, and has an Undo. Two lines with the same words are two lines.
    desk.field(InlineField::Occupation, "guard");
    let (campaign, note) = (desk.campaign().id, desk.item(HOB).entry.id);
    for (day, words) in [(1, "Arrived."), (2, "Arrived."), (2, "Left.")] {
        desk.reader.day = Some(day);
        (desk.reader).open_log((campaign, note), "Hob", words, None);
    }
    fs::remove_file(desk.dir.path().join(HOB)).unwrap();
    desk.crash();
    let shown = |desk: &Desk| {
        let waiting = desk.reader.waiting().into_iter();
        waiting.map(|line| line.words).collect::<Vec<_>>()
    };
    let all = ["gone", "guard", "Left.", "Arrived.", "Arrived."];
    assert_eq!(shown(&desk), all);
    for (at, line) in desk.reader.waiting().into_iter().enumerate() {
        assert!(line.message.contains("“Hob” was deleted"));
        desk.reader.discard_waiting(line.note, line.part);
        let left = desk.reader.waiting();
        assert_eq!(left.len(), 4, "{at}");
        assert!(left.iter().all(|other| other.part != line.part), "{at}");
        desk.undo().unwrap();
    }
    assert_eq!(shown(&desk).len(), 5);

    // The note came back with other words before the Undo: both versions stay.
    let mut desk = Desk::hob(&[]);
    desk.type_text(HOB, "My words.\n");
    fs::remove_file(desk.dir.path().join(HOB)).unwrap();
    desk.load();
    desk.reader.discard_waiting(note, Part::Text);
    let other = hob() + "From a sync.\n";
    desk.put(HOB, &other);
    desk.load();
    desk.undo().unwrap();
    let texts = desk.reader.texts();
    texts.save_pending();
    let words = texts.words(desk.campaign().id, note);
    assert_eq!(words.as_deref(), Some("My words.\n"));
    assert_eq!(desk.read(HOB), other);
}

#[test]
fn a_group_change_writes_only_its_own_group() {
    let zarel = "- '[[Zarel|the Archdevil]]'\n";
    let sync = "- '[[Outside Guild]]'\n";
    let header = "splat_part_of:\n";
    let note = |field: &str| {
        let status = "splat_status: alive # Checked.\n";
        hob().replace(status, &format!("{field}{status}"))
    };
    let add = |desk: &mut Desk| WRITES[2].1(desk);
    let remove = |desk: &mut Desk| {
        let link = link_values(&desk.item(HOB).entry, "part_of")[0].clone();
        desk.reader.remove_link("part_of", &link);
    };
    type Case<'a> = (&'a str, String, String, &'a dyn Fn(&mut Desk));
    let cases: [Case; 9] = [
        (
            "add",
            format!("{header}{zarel}"),
            format!("{header}{zarel}- '[[Guild]]'\n"),
            &add,
        ),
        (
            "add beside a sync",
            format!("{header}{zarel}{sync}"),
            format!("{header}{zarel}{sync}- '[[Guild]]'\n"),
            &add,
        ),
        (
            "remove from a list that a sync changed",
            format!("{header}{zarel}{sync}"),
            format!("{header}{zarel}{sync}"),
            &remove,
        ),
        (
            "remove a respelled group",
            format!("{header}- \"[[Zarel]]\"\n"),
            format!("{header}- \"[[Zarel]]\"\n"),
            &remove,
        ),
        (
            "already added",
            format!("{header}{zarel}- \"[[Factions/Guild|G]]\"\n"),
            format!("{header}{zarel}- \"[[Factions/Guild|G]]\"\n"),
            &add,
        ),
        (
            "a flow list",
            "splat_part_of: ['[[Zarel]]']\n".into(),
            format!("{header}- '[[Zarel]]'\n- '[[Guild]]'\n"),
            &add,
        ),
        (
            "a comment of the DM",
            format!("{header}  - '[[Zarel]]' # Mine.\n"),
            format!("{header}  - '[[Zarel]]' # Mine.\n  - '[[Guild]]'\n"),
            &add,
        ),
        (
            "an unread group",
            format!("{header}{zarel}- {{link: '[[Lost]]'}}\n"),
            format!("{header}{zarel}- {{link: '[[Lost]]'}}\n"),
            &add,
        ),
        (
            "not a list",
            "splat_part_of: 17\n".into(),
            "splat_part_of: 17\n".into(),
            &add,
        ),
    ];
    for (name, disk, expected, act) in cases {
        let guild = "Factions/Guild.md";
        let mut desk = Desk::new(&[
            (HOB, &note(&format!("{header}{zarel}"))),
            ("NPCs/Zarel.md", &typed(4, "Zarel", "splat_type: npc", "")),
            (
                "Factions/Outside Guild.md",
                &typed(5, "Outside Guild", "splat_type: faction", ""),
            ),
            (guild, NEAR[1].1),
        ]);
        desk.show(HOB);
        desk.put(HOB, &note(&disk));
        act(&mut desk);
        assert_eq!(desk.read(HOB), note(&expected), "{name}");
        if disk != expected {
            desk.undo().unwrap();
            assert_eq!(desk.read(HOB), note(&disk), "{name}: Undo");
        } else if name.starts_with("remove") {
            assert_eq!(desk.reader.acts.refusal(), Some(NOT_SHOWN), "{name}");
        }
        // Of two links to one note, only the pressed one goes.
        desk.put(
            HOB,
            &note(&format!("{header}{zarel}- '[[NPCs/Zarel|the rival]]'\n")),
        );
        desk.load();
        remove(&mut desk);
        let left = note(&format!("{header}- '[[NPCs/Zarel|the rival]]'\n"));
        assert_eq!(desk.read(HOB), left, "{name}");
    }
    // Another field keeps an unread list, byte for byte.
    let unread = "splat_part_of: 17\naliases: [Hob, 17]\nsplat_in: '   '\nsplat_home: null\n";
    let mut desk = Desk::new(&[(HOB, &note(unread))]);
    desk.show(HOB);
    WRITES[0].1(&mut desk);
    let expected = note(unread).replace("alive # Checked.", "missing # Checked.");
    assert_eq!(desk.read(HOB), expected);
}

/// Each row is what a value holds. Its three words are for the typed names `Night Ferry`,
/// `night ferry` and `Night Ferry #2`. Each letter in a word is for one folder of the new note:
/// `Homes`, the campaign's own folder and `District #2`.
/// `k`: the held link finds the new note, so the DM's words stay. `w`: Splat writes a new link.
/// `r`: Splat refuses, because that link needs the folder and cannot name it.
const CREATE: &[(&[&str], [&str; 3])] = &[
    (&[], ["www", "www", "wwr"]),
    (&["[[Night Ferry]]"], ["kkk", "kkk", "wwr"]),
    (&["[[night ferry]]"], ["kkk", "kkk", "wwr"]),
    (&["[[Night Ferry|Ferry]]"], ["kkk", "kkk", "wwr"]),
    (&["[[Night Ferry#Deck]]"], ["kkk", "kkk", "wwr"]),
    (&["night ferry"], ["kkk", "kkk", "wwr"]),
    (&["[[Homes/Night Ferry]]"], ["kww", "kww", "wwr"]),
    (&["[[Night Ferry 2]]"], ["www", "www", "kkk"]),
    (&["[[Old Quay]]"], ["www", "www", "wwr"]),
    (&["[[Palm]]"], ["www", "www", "wwr"]),
    // A list keeps its other links and their order.
    (
        &["[[Old Quay]]", "[[Night Ferry|Ferry]]", "[[Gilded Hand]]"],
        ["kkk", "kkk", "wwr"],
    ),
];

#[test]
fn create_has_one_plan_for_each_held_value_name_and_folder() {
    const REFUSED: &str =
        "A link cannot name District #2/Night Ferry 2.md, because its path has #, |, [, ] or ^.";
    let folders = ["Homes/", "", "District #2/"];
    let keys = [("part_of", "organization"), ("in", "location")];
    let cases = keys
        .iter()
        .flat_map(|key| CREATE.iter().map(move |row| (*key, row)));
    let cases = cases.flat_map(|case| (0..folders.len()).map(move |at| (case, at)));
    for ((((key, kind), (held, expected)), at), folder) in cases.map(|case| (case, folders[case.1]))
    {
        let list = key == "part_of";
        if !list && held.len() > 1 {
            continue;
        }
        let note = |held: &[&str]| {
            // YAML needs quotes only for the brackets.
            let quoted = |link: &str| match link.starts_with('[') {
                true => format!("'{link}'"),
                false => link.to_owned(),
            };
            let field = match held {
                [] => String::new(),
                [one] if !list => format!("splat_{key}: {}\n", quoted(one)),
                held => {
                    let links: String = held
                        .iter()
                        .map(|link| format!("- {}\n", quoted(link)))
                        .collect();
                    format!("splat_{key}:\n{links}")
                }
            };
            hob().replace("splat_mood: calm\n", &format!("splat_mood: calm\n{field}"))
        };
        let original = note(held);
        // The folder of the note that is there is the folder of the next one.
        let hand = format!("{folder}Gilded Hand.md");
        let fields = format!("splat_type: {kind}\naliases: [Palm]");
        let mut desk = Desk::new(&[
            (HOB, &original),
            (&hand, &typed(5, "Gilded Hand", &fields, "")),
        ]);
        desk.show(HOB);
        let hob = desk.item(HOB).entry.id;
        let create = |desk: &mut Desk, name: &str| {
            let new = FieldCreation::of(key, name, None).unwrap();
            let plan = Creation::of(&desk.index, hob, key, &new);
            desk.reader
                .press_change(if list { "part_of" } else { "in" });
            desk.reader.pick(PickAct::Create(new));
            plan
        };
        let names = ["Night Ferry", "night ferry", "Night Ferry #2"];
        for (name, expected) in names.iter().zip(expected) {
            let row = format!("{key} {held:?}, {name} in {folder:?}");
            let path = format!("{folder}{}.md", name.replace('#', ""));
            let link = match name.contains('#') {
                true => format!("[[{}|{name}]]", path.trim_end_matches(".md")),
                false => format!("[[{name}]]"),
            };
            let written = match list {
                true => note(&[held, &[link.as_str()][..]].concat()),
                false => note(&[&link]),
            };
            let plan = create(&mut desk, name);
            let (link, after) = match &expected[at..=at] {
                "r" => {
                    assert_eq!(plan, Creation::Refused(REFUSED.into()), "{row}");
                    assert_eq!(desk.reader.acts.refusal(), Some(REFUSED), "{row}");
                    assert_eq!(
                        (desk.read(HOB), desk.exists(&path)),
                        (original.clone(), false)
                    );
                    continue;
                }
                "w" => (Some(link), written),
                _ => (None, original.clone()),
            };
            let made = path.clone();
            assert_eq!(plan, Creation::Makes { path: made, link }, "{row}");
            assert_eq!(desk.reader.acts.refusal(), None, "{row}");
            assert_eq!((desk.read(HOB), desk.exists(&path)), (after, true), "{row}");
            desk.load();
            let new = desk.index.at_path(&path);
            let links = world_field(&desk.item(HOB).entry, key).unwrap().clone();
            let links = links.as_sequence().cloned().unwrap_or(vec![links]);
            let leads = links.iter().map(|link| desk.index.world_value_target(link));
            assert_eq!(leads.filter(|to| *to == new).count(), 1, "{row}: one link");
            desk.undo().unwrap();
            assert_eq!(
                (desk.read(HOB), desk.exists(&path)),
                (original.clone(), false),
                "{row}"
            );
            if &expected[at..=at] == "w" {
                let draft = desk
                    .reader
                    .link_draft(hob)
                    .expect("Undo returned the typed name");
                assert_eq!(
                    (draft.key, draft.creation.name.as_str()),
                    (key, *name),
                    "{row}"
                );
            }
            desk.reader.discard_waiting(hob, Part::Link);
            desk.load();
        }
        // The name and the alias of a note are taken, also with a folder before them.
        for name in ["Gilded Hand", "palm", "Elsewhere/Palm"] {
            let why =
                format!("{hand} has this name already. Choose “Gilded Hand”, or change the name.");
            assert_eq!(
                create(&mut desk, name),
                Creation::Taken(why.clone()),
                "{key} {held:?}"
            );
            assert_eq!(desk.reader.acts.refusal(), Some(why.as_str()));
            assert_eq!(desk.read(HOB), original);
        }
        // Gate waits for the ferry, so a pier in Gate cannot hold it.
        let place = |link: &str| format!("splat_type: location\nsplat_in: '[[{link}]]'");
        let gate = typed(6, "Gate", &place("Night Ferry|the ferry"), "");
        desk.put("Locations/Gate.md", &gate);
        desk.put("Locations/Pier.md", &typed(7, "Pier", &place("Gate"), ""));
        desk.load();
        let pier = desk.item("Locations/Pier.md").entry.id;
        for (name, loops) in [("Night Ferry", true), ("Old Quay", false)] {
            let new = FieldCreation::of(key, name, Some(pier)).unwrap();
            let plan = Creation::of(&desk.index, hob, key, &new);
            let why = "This would create a place loop. Choose another place.";
            match loops {
                true => assert_eq!(plan, Creation::Refused(why.into()), "{key} {held:?}"),
                false => assert!(matches!(plan, Creation::Makes { .. }), "{key}: {plan:?}"),
            }
        }
    }
}

#[test]
fn a_note_made_for_a_link_goes_only_while_nothing_else_uses_it() {
    let make = |desk: &mut Desk| {
        desk.reader.press_change("in");
        let new = FieldCreation::of("in", "Old Ford", None).unwrap();
        desk.reader.pick(PickAct::Create(new));
        desk.load();
    };
    let ford = "Locations/Old Ford.md";
    let mut desk = Desk::hob(&NEAR);
    make(&mut desk);
    let (made, linked) = (desk.read(ford), desk.read(HOB));
    assert!(linked.contains("splat_in: '[[Old Ford]]'\n"), "{linked}");
    // The item made for the link is still ours. Its host no longer is.
    desk.put("NPCs/Game.md", &other_campaign());
    let refused = desk.undo();
    assert!(
        desk.exists(ford),
        "Undo must keep the note when its host changes campaign"
    );
    assert_eq!(desk.read(HOB), linked);
    assert!(refused.is_err_and(|why| why.contains(HOB)));
    fs::remove_file(desk.dir.path().join("NPCs/Game.md")).unwrap();
    for (path, words) in [
        ("Other.md", "Meet at [[Old Ford]].\n"),
        (
            "Canvases/Map.canvas",
            r#"{"nodes":[{"type":"file","id":"a","x":0,"y":0,"width":240,"height":180,"file":"Locations/Old Ford.md"}],"edges":[]}"#,
        ),
    ] {
        desk.put(path, words);
        assert!(desk.undo().is_err(), "{path}");
        assert_eq!(
            (desk.read(ford), desk.read(HOB)),
            (made.clone(), linked.clone())
        );
        fs::remove_file(desk.dir.path().join(path)).unwrap();
    }
    desk.reader.add_to_log();
    desk.reader.set_log_words("Went to [[Old Ford]].");
    desk.show("Locations/Gate.md");
    desk.hold();
    assert!(desk.undo().is_err(), "an unsaved line names the note");
    desk.show(HOB);
    desk.reader.discard_log();
    desk.hold();
    // An editor saved the same words with other line endings.
    let endings = |words: &str| words.replace('\n', "\r\n");
    desk.put(HOB, &endings(&linked));
    desk.put(ford, &endings(&made));
    let object = object(desk.campaign().id, desk.item(HOB).entry.id, "");
    let id = desk.reader.acts.of(&object).unwrap().id;
    let file = desk.dir.path().join(ford);
    let writable = fs::metadata(&file).unwrap().permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    fs::set_permissions(&file, locked).unwrap();
    let undo =
        |desk: &mut Desk| design::acts::undo(&mut desk.reader, |reader| &mut reader.acts, id);
    let why = undo(&mut desk).unwrap();
    assert!(
        why.contains("Old Ford.md") && why.contains("read only"),
        "{why}"
    );
    assert_eq!(desk.read(ford), endings(&made));
    assert_eq!(desk.read(HOB), endings(&linked));
    desk.load();
    fs::set_permissions(&file, writable).unwrap();
    let source = desk.item(HOB).entry.id;
    let mut other = desk.lookup();
    let start = |reader: &mut Reader, note, name| {
        reader.press_change("in");
        assert!(reader.start_link(note, "in", FieldCreation::of("in", name, None).unwrap()));
    };
    start(&mut other, source, "Upper crossing");
    let refused = undo(&mut desk);
    assert!(
        refused.is_some(),
        "the other reader has a new draft for Hob"
    );
    assert_eq!(desk.read(HOB), endings(&linked));
    assert_eq!(desk.read(ford), endings(&made));
    assert_eq!(
        other.link_draft(source).unwrap().creation.name,
        "Upper crossing"
    );
    other.discard_waiting(source, Part::Link);
    let gate = desk.item("Locations/Gate.md");
    other.open_item(gate);
    let gate = gate.entry.id;
    start(&mut other, gate, "Gatehouse");
    assert_eq!(undo(&mut desk), None);
    assert_eq!((desk.exists(ford), desk.read(HOB)), (false, hob()));
    assert_eq!(other.link_draft(source).unwrap().creation.name, "Old Ford");
    assert_eq!(other.link_draft(gate).unwrap().creation.name, "Gatehouse");
    other.discard_waiting(source, Part::Link);

    // The file already holds another place: no note is made for a link that is not there. The link
    // that Splat read finds no note, or there is none.
    let place =
        |link: &str| hob().replace("splat_mood", &format!("splat_in: '{link}'\nsplat_mood"));
    let (lost, moved) = (place("[[Old Ford|the ford]]"), place("[[Gate]]"));
    for before in [hob(), lost.clone()] {
        desk.put(HOB, &before);
        desk.load();
        desk.put(HOB, &moved);
        make(&mut desk);
        assert_eq!((desk.exists(ford), desk.read(HOB)), (false, moved.clone()));
        // A sync put a file at the path of the new note.
        desk.put(HOB, &before);
        desk.put(ford, "From a sync.\n");
        make(&mut desk);
        let now = (desk.read(ford), desk.read(HOB));
        assert_eq!(now, ("From a sync.\n".into(), before));
        fs::remove_file(desk.dir.path().join(ford)).unwrap();
    }
    // The link finds the new note as it stands. Later words in its note end the Undo, as they do
    // when Splat wrote the link: they can use the new note too.
    desk.put(HOB, &lost);
    desk.load();
    make(&mut desk);
    assert_eq!((desk.exists(ford), desk.read(HOB)), (true, lost.clone()));
    let later = lost + "Meet at [[Old Ford]].\n";
    desk.put(HOB, &later);
    assert!(desk.undo().is_err(), "before Splat reads the later words");
    assert!(desk.reader.acts.of(&object).is_some());
    desk.load();
    assert!(desk.reader.acts.of(&object).is_none(), "the Undo is gone");
    assert_eq!((desk.exists(ford), desk.read(HOB)), (true, later));
    // World and Lookup each made a note for a link of Hob. No Undo writes Hob, so both work.
    fs::remove_file(desk.dir.path().join(ford)).unwrap();
    let both = place("[[Old Ford]]'\nsplat_part_of: '[[Night Ferry]]");
    desk.put(HOB, &both);
    desk.load();
    make(&mut desk);
    let mut lookup = desk.lookup();
    lookup.press_change("part_of");
    let new = FieldCreation::of("part_of", "Night Ferry", None).unwrap();
    lookup.pick(PickAct::Create(new));
    let ferry = "Organizations/Night Ferry.md";
    assert!(desk.exists(ford) && desk.exists(ferry));
    let undo = |reader: &mut Reader| {
        let id = reader.acts.of(&object).unwrap().id;
        design::acts::undo(reader, |reader| &mut reader.acts, id);
        assert!(reader.acts.of(&object).is_none(), "nothing refuses it");
    };
    undo(&mut lookup);
    assert_eq!((desk.exists(ford), desk.exists(ferry)), (true, false));
    desk.put(ford, &endings(&desk.read(ford)));
    undo(&mut desk.reader);
    assert_eq!((desk.exists(ford), desk.read(HOB)), (false, both));
    // The template gives the new note the alias that the link has.
    let alias = "---\naliases: ['The {{title}}']\n---\n";
    desk.put("Sessions/Templates/Location.md", alias);
    let by_alias = place("[[The Old Ford]]");
    desk.put(HOB, &by_alias);
    desk.load();
    make(&mut desk);
    let now = (desk.exists(ford), desk.read(HOB));
    assert_eq!(now, (true, by_alias), "the link leads there by the alias");
}

#[test]
fn redo_of_a_log_line_waits_for_its_note_and_keeps_unrelated_edits() {
    let story = "Stories/Fire.md";
    let before = typed(6, "Fire", "splat_type: storyline", "## Log\n");
    let mut desk = Desk::hob(&[(story, &before)]);
    let words =
        "The bell rang three times. The watch took the old road home and never reached the gate.";
    desk.reader.add_to_log();
    desk.reader.set_log_words(words);
    desk.reader.save_log();
    let first = desk.read(HOB);
    assert!(first.contains(words));
    let step = desk.reader.acts.next(false).unwrap().id;
    desk.undo().unwrap();
    let original = desk.read(HOB);
    let file = desk.dir.path().join(HOB);
    fs::remove_file(&file).unwrap();
    assert!(desk.key(true).is_some());
    assert!(!file.exists());
    assert_eq!(desk.reader.acts.applied(step), Some(false));
    desk.load();
    desk.show(story);
    let retry =
        |desk: &mut Desk| design::acts::undo(&mut desk.reader, |reader| &mut reader.acts, step);
    // A different note at the same path cannot receive these words.
    desk.put(HOB, &before);
    desk.load();
    assert!(retry(&mut desk).is_some());
    assert_eq!(desk.read(HOB), before);
    let edited = original.replace("Knows Rook.", "Knows Rook and Ira.");
    assert_ne!(edited, original);
    desk.put(HOB, &edited);
    desk.load();
    let writable = fs::metadata(&file).unwrap().permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    fs::set_permissions(&file, locked).unwrap();
    assert!(retry(&mut desk).is_some());
    assert_eq!(desk.read(HOB), edited);
    fs::set_permissions(&file, writable).unwrap();
    // An unclassified I/O error adds system detail after the repair instruction.
    let error = std::io::Error::from_raw_os_error(5);
    let fault = splat_content::file_fault::FileFault::write(HOB, &error);
    crate::note_draft::FAILING_WRITES.set(error.raw_os_error());
    let refused = retry(&mut desk);
    crate::note_draft::FAILING_WRITES.set(None);
    let repair = fault
        .message()
        .replace("then try again.", "then try Redo again.");
    assert!(repair.contains("(The system said: "));
    assert_eq!(
        refused.unwrap(),
        format!("{repair} You can also copy the text from Recent actions.")
    );
    assert_eq!(desk.read(HOB), edited);
    let (id, _, copy, ..) = desk.reader.acts.copies().next().unwrap();
    assert_eq!((id, copy.as_ref()), (step, words));
    assert_eq!(retry(&mut desk), None);
    assert_eq!(
        desk.read(HOB),
        first.replace("Knows Rook.", "Knows Rook and Ira.")
    );
    assert_eq!(desk.read(story), before);
    assert_eq!(desk.key(false), None);
    assert_eq!(desk.read(HOB), edited);

    // A new action ends Redo, even for a caller that kept the original ticket.
    fs::remove_file(&file).unwrap();
    assert!(retry(&mut desk).is_some());
    desk.put(HOB, &edited);
    design::ResultOrder::step(design::HasUndo::No("a roll"));
    assert!(retry(&mut desk).is_some());
    assert_eq!(desk.read(HOB), edited);
    assert!(desk.reader.acts.next(true).is_none());
    assert_eq!(desk.reader.acts.applied(step), None);
}

#[test]
fn log_lines_keep_their_session_their_order_and_their_words() {
    let story = "Stories/Fire.md";
    let cue = "- [[Hob]]: Ask about the fire. ^fire\n";
    let fire = typed(
        6,
        "Fire",
        "splat_type: storyline",
        &format!("## Reminders\n\n{cue}\n## Log\n"),
    );
    let mut desk = Desk::hob(&[(story, &fire)]);
    let scene = |n: u128| SceneSession {
        id: Uuid::from_u128(100 + n),
        link: format!("[[Session {n}]]"),
    };
    desk.reader.played = Some("[[Session 1]]".into());
    desk.reader.played_id = Some(scene(1).id);
    desk.reader.day = Some(2);
    desk.reader.add_to_log();
    desk.reader.set_log_words("Told who burned the ropes.");
    let index = desk.index.clone();
    let item = &index.items[index.at_path(story).unwrap()];
    (desk.reader).open_reminder(item, item.reminders[0].clone(), None);
    desk.reader.set_log_words("Hob saw smoke.");
    // The play goes on to another session, and a scene line comes in front of the reminder.
    desk.reader.played = Some("[[Session 2]]".into());
    desk.reader.played_id = Some(scene(2).id);
    let owner = (desk.campaign().id, item.entry.id);
    (desk.reader).open_log(owner, "Fire", "Met the mayor.", Some(scene(3)));
    desk.crash();
    // The session of the scene got another name. The folder does not show the others now.
    let named = |id, old: &str| {
        let scene = id == scene(3).id;
        Some(if scene { "[[The Mayor]]" } else { old }.to_owned())
    };
    desk.show(story);
    // The line is away at that moment. Its Undo brings it back with the new name.
    desk.reader.discard_log();
    (desk.reader).relink_log_sessions(desk.campaign().id, 1, named);
    desk.undo().unwrap();
    (desk.reader).relink_log_sessions(desk.campaign().id, 1, named);
    let view = desk.reader.log_view(item, &index).unwrap();
    assert!(view.more && view.reminder.is_none());
    desk.reader.save_log();
    let scene_line = "- [[The Mayor]]: Met the mayor.\n";
    assert_eq!(
        desk.read(story),
        format!("{fire}\n{scene_line}"),
        "the cue stays"
    );
    let view = desk.reader.log_view(item, &index).unwrap();
    assert_eq!(view.reminder.as_deref(), Some("Hob · Ask about the fire."));
    assert_eq!(view.words, "Hob saw smoke.");
    // The cue changed outside: the outcome is not written, and its words stay.
    let changed = desk.read(story).replace("Ask about", "Never mind");
    let before = desk.read(story);
    desk.put(story, &changed);
    desk.reader.save_log();
    assert!(desk.reader.acts.refusal().is_some());
    assert_eq!(desk.read(story), changed);
    assert_eq!(
        desk.reader.log_view(item, &index).unwrap().words,
        "Hob saw smoke."
    );
    desk.put(story, &before);
    desk.reader.save_log();
    let saved = desk.read(story);
    assert!(
        !saved.contains(cue) && saved.contains(scene_line),
        "{saved}"
    );
    assert!(
        saved.contains("[[Session 1]], Day 2: Hob saw smoke."),
        "{saved}"
    );
    desk.undo().unwrap();
    assert_eq!(desk.read(story), before);

    // A reminder and its outcome still move together after a refusal.
    let step = desk.reader.acts.next(true).unwrap().id;
    let retry =
        |desk: &mut Desk| design::acts::undo(&mut desk.reader, |reader| &mut reader.acts, step);
    desk.put(story, &changed);
    assert!(retry(&mut desk).is_some());
    assert_eq!(desk.read(story), changed);
    assert_eq!(desk.reader.acts.applied(step), Some(false));
    desk.put(story, &before);
    assert_eq!(retry(&mut desk), None);
    assert_eq!(desk.read(story), saved);
    desk.undo().unwrap();
    assert_eq!(desk.read(story), before);

    // In play no timer saves a status. It saves when the keyboard leaves its field, with its own
    // line, and one Undo takes both back. The field closes when the pointer is up.
    desk.show(HOB);
    desk.reader.played = Some("[[Session 2]]".into());
    let status = InlineField::Status;
    desk.field(status, "missing");
    desk.reader.types_in(status);
    desk.reader.end_draw(false);
    assert_eq!(desk.reader.next_field_save(), None);
    desk.reader.end_draw(true);
    assert_eq!(desk.reader.field_words(status), Some("missing"));
    let played = desk.read(HOB);
    desk.reader.end_draw(false);
    assert_eq!(desk.reader.field_words(status), None);
    assert!(played.contains("splat_status: missing # Checked.\n"));
    let line = "- [[Session 2]]: Status alive → missing.\n";
    assert_eq!(played.matches(line).count(), 1, "{played}");
    let edited = played.replace("Status alive", "Corrected status");
    desk.put(HOB, &edited);
    assert!(desk.undo().unwrap_err().contains("Log"));
    assert_eq!(
        desk.read(HOB),
        edited,
        "the status must stay with its Log entry"
    );
    desk.put(HOB, &played);
    desk.undo().unwrap();
    assert_eq!(desk.read(HOB), hob());

    // The other note's line kept its words and its session.
    desk.show(HOB);
    desk.put(HOB, &hob().replace("\n## Log\n", ""));
    desk.reader.save_log();
    let line = "\n## Log\n\n- [[Session 1]], Day 2: Told who burned the ropes.\n";
    let first = hob().replace("\n## Log\n", line);
    assert_eq!(desk.read(HOB), first);
    desk.load();
    let mut lookup = desk.lookup();
    lookup.add_to_log();
    lookup.set_log_words("Second entry.");
    lookup.save_log();
    assert!(
        desk.undo().is_err(),
        "the second entry still needs its heading"
    );
    assert_eq!(desk.read(HOB), format!("{first}- Second entry.\n"));
    desk.put(HOB, &first);
    desk.crash();
    desk.show(HOB);
    assert!(desk.reader.log_view(desk.item(HOB), &desk.index).is_none());

    // The Log ends without a line break. Lookup writes another entry after World.
    let mut book = Desk::hob(&[]);
    let one = hob() + "\n- One.";
    book.put(HOB, &one);
    book.load();
    WRITES[3].1(&mut book);
    let mut next = book.lookup();
    next.add_to_log();
    next.set_log_words("Three.");
    next.save_log();
    book.undo().unwrap();
    assert_eq!(book.read(HOB), format!("{one}\n- Three.\n"));
    assert_eq!(book.key(true), None);
    let debt = format!("{one}\n- Paid 10 gp.\n\n## Debts\n\n- Rode north.\n");
    book.put(HOB, &debt);
    assert!(book.key(false).unwrap().contains("Log"));
    assert_eq!(book.read(HOB), debt);

    // A line that is only the id of a note says its name.
    let only = format!("{}\n- [[{}]]\n", hob(), Uuid::from_u128(1));
    let mut by_id = Desk::new(&[(HOB, &only)]);
    by_id.show(HOB);
    by_id.reader.add_to_log();
    let view = by_id.reader.log_view(by_id.item(HOB), &by_id.index);
    assert_eq!(view.unwrap().last, ["Hob"]);

    // A press on the stamp takes the session and day of now, and one more press removes both.
    desk.reader.played = Some("[[Session 2]]".into());
    desk.reader.day = Some(3);
    desk.reader.add_to_log();
    desk.reader.set_log_words("Slept.");
    desk.reader.day = Some(4);
    for shown in ["Session 2, Day 3:", "Session 2, Day 4:", "No session"] {
        let view = desk.reader.log_view(desk.item(HOB), &desk.index).unwrap();
        assert_eq!(view.stamp.unwrap().0, shown);
        if shown != "No session" {
            desk.reader.press_stamp();
        }
    }
    desk.reader.save_log();
    let line = format!("{line}- Slept.\n");
    assert_eq!(desk.read(HOB), hob().replace("\n## Log\n", &line));
}

#[test]
fn a_file_goes_only_as_the_dm_saw_it_and_comes_back_whole() {
    let raw = format!("\u{feff}{}", hob()).replace('\n', "\r\n");
    let mut desk = Desk::new(&[(HOB, &raw), ("Other.md", "Alone.\n")]);
    let note = desk.note(HOB);
    let refused = |desk: &mut Desk, words: &str| {
        desk.files.delete(&note, false);
        let why = desk.file_error();
        assert!(why.contains(words), "{why} does not name {words}");
        assert!(desk.exists(HOB));
        for (open, shown) in [(note.id, 1), (Uuid::from_u128(77), 0)] {
            let on_page = |owner: &str| desk.files.shows_act(owner, Some(open), true);
            assert_eq!(
                desk.files.acts.shown(on_page).count(),
                shown,
                "its own note"
            );
        }
    };
    // Each file is read at the click, not at the last load.
    let board = r#"{"nodes":[{"type":"file","id":"a","x":0,"y":0,"width":240,"height":180,"file":"NPCs/Hob.md"}],"edges":[]}"#;
    let timeline = "---\ntimeline_version: 3\n---\n- Travel: **Road** ^road\n  - Check at 24h: \"16 · [[Hob]]\"\n";
    for (path, words) in [
        ("Other.md", "Meet [[Hob]].\n"),
        ("Other.md", "---\nsource: '[[Hob]]'\n---\nAlone.\n"),
        (
            "Broken.md",
            "---\nsplat_schema: 2\nsplat_id: [\n---\n[[Hob]]\n",
        ),
        ("Canvases/Map.canvas", board),
        ("Sessions/Timeline.md", timeline),
    ] {
        desk.put(path, words);
        refused(&mut desk, path);
        fs::remove_file(desk.dir.path().join(path)).unwrap();
    }
    desk.put("A.md", "[[Hob]] and [[Hob#Log]]");
    desk.put("B.md", "---\nseen:\n- with: '[[Hob|him]]'\n---\nAlone.\n");
    desk.load();
    refused(&mut desk, "2 files");
    let named = desk.index.mentions_of(note.id).into_iter();
    let named = named.map(|at| desk.index.items[at].entry.path.as_str());
    assert_eq!(
        named.collect::<Vec<_>>(),
        ["A.md", "B.md"],
        "as the reader lists them"
    );
    let offers = &desk.files.acts.newest_first().next().unwrap().offers;
    assert_eq!(offers.len(), 3, "both files and the list");
    desk.files.follow(None, None, false);
    desk.load();
    assert_eq!(desk.files.acts.refusal(), None, "it ends with its campaign");
    for path in ["A.md", "B.md"] {
        fs::remove_file(desk.dir.path().join(path)).unwrap();
    }
    let sync = raw.clone() + "New.";
    desk.put(HOB, &sync);
    refused(&mut desk, "changed");
    desk.load();
    refused(&mut desk, "changed");
    assert_eq!(desk.read(HOB), sync);
    desk.put(HOB, &raw);
    desk.show(HOB);
    desk.reader.add_to_log();
    desk.reader.set_log_words("Unsent");
    desk.hold();
    refused(&mut desk, "unsaved");
    desk.reader.discard_log();
    desk.hold();
    let path = desk.dir.path().join(HOB);
    let plan = desk.files.deletion(&note).unwrap().confirmed();
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    fs::set_permissions(&path, locked).unwrap();
    assert!(
        desk.files.deletion(&note).is_none(),
        "no confirmation for a read-only note"
    );
    assert!(desk.file_error().contains("read only"));
    desk.files.delete_with(&note, &plan, false);
    assert!(desk.file_error().contains("read only"));
    assert_eq!(
        desk.read(HOB),
        raw,
        "the file was locked after confirmation"
    );
    refused(&mut desk, "read only");
    fs::set_permissions(&path, writable).unwrap();

    desk.files.delete(&note, false);
    assert!(!desk.exists(HOB));
    assert!(matches!(desk.files.went[..], [Went::Gone(..)]));
    desk.load();
    desk.put("NPCs/Game.md", &other_campaign());
    let refused = desk.undo_file();
    assert!(
        !desk.exists(HOB),
        "Undo would restore the note in another campaign"
    );
    assert!(refused.is_err_and(|why| why.contains(HOB)));
    fs::remove_file(desk.dir.path().join("NPCs/Game.md")).unwrap();
    // Another file with this id, or at this path, stops the Undo and keeps its words.
    for path in ["Copy.md", HOB] {
        desk.put(path, &hob());
        assert!(desk.undo_file().is_err(), "{path}");
        assert_eq!(desk.read(path), hob());
        fs::remove_file(desk.dir.path().join(path)).unwrap();
    }
    desk.undo_file().unwrap();
    assert_eq!(desk.read(HOB), raw);
}

/// The file, its words, and its words when the note Hob is gone. `None`: the file stays as it is.
fn links_to_hob() -> Vec<(&'static str, String, Option<String>)> {
    let id = Uuid::from_u128(1);
    let row = |path, before: &str, after: &str| (path, before.to_owned(), Some(after.to_owned()));
    let facts = |part: &str, tie: &str, patron: &str| {
        let fields = format!(
            "splat_type: npc\nsplat_part_of: '{part}'\nsplat_relationships: ['Mentor of {tie}']\npatron: '{patron}'\nmet:\n- '{part}'"
        );
        typed(2, "Ash", &fields, "Alone.\n")
    };
    let book = |place: &str, guide: &str, him: &str| {
        let notes = him.replace("[him][h]", "[[Hob|him]]");
        format!(
            "---\ntimeline_version: 3\n---\nBy {guide}.\n\n[h]: NPCs/Hob.md\n\n- Travel: {guide} ^road\n  - Place: {place}\n  - Check at 24h: \"16 · {guide}\"\n  - Check at 36h: \"9 · See {him}\"\n  - Notes: Ask {notes}.\n"
        )
    };
    let card = |kind: &str| {
        format!(
            r#"{{"nodes":[{{"id":"a",{kind},"x":1,"y":0,"width":9,"height":9}}],"edges":[{{"id":"e","fromNode":"a","toNode":"a"}}]}}"#
        )
    };
    vec![
        row(
            "Text.md",
            &format!(
                "[[Hob]], [[hob#Log]], ![[Hob]], [[Hob|the smith]], [[NPCs/Hob]], [[{id}]]. `[[Hob]]`\r\n\r\n| Who |\r\n|---|\r\n| [[Hob\\|him]] |\r\n"
            ),
            "Hob, hob, Hob, the smith, Hob, Hob. `[[Hob]]`\n\n| Who |\n|---|\n| him |\n",
        ),
        row(
            "Routes/Road.md",
            "[the *smith*](../NPCs/Hob.md#Log), [him][h], [h] and [[../NPCs/Hob]].\n\n[h]: ../NPCs/Hob.md\n",
            "the *smith*, him, h and Hob.\n\n[h]: ../NPCs/Hob.md\n",
        ),
        row(
            "NPCs/Ash.md",
            &facts("[[Hob]]", "[[Hob|the smith]]", "[[NPCs/Hob]]"),
            &facts("Hob", "the smith", "Hob"),
        ),
        ("Name.md", "---\nguide: Hob\n---\nRain.\n".into(), None),
        row(
            "Sessions/Timeline.md",
            &book("Hob", "[[Hob]]", "[him][h]"),
            &book("Hob", "Hob", "him"),
        ),
        row("Sessions/12.md", "Met [[Hob]].\n", "Met Hob.\n"),
        row(
            "Sessions/13.md",
            "Met [the smith](<splat-note:Hob>).\n",
            "Met the smith.\n",
        ),
        row(
            "Canvases/Card.canvas",
            &card(r#""type":"file","file":"NPCs/Hob.md","color":"4""#),
            r#"{"nodes":[{"color":"4","height":9,"id":"a","text":"Hob","type":"text","width":9,"x":1,"y":0}],"edges":[{"id":"e","fromNode":"a","toNode":"a"}]}"#,
        ),
        row(
            "Canvases/Text.canvas",
            &card(r#""type":"text","text":"By [[Hob]]""#),
            &card(r#""type":"text","text":"By Hob""#),
        ),
    ]
}

/// The first press asks, the second one makes each link the words that it shows, and Undo gives
/// back the exact files.
#[test]
fn a_delete_keeps_the_names_as_text_and_undo_brings_the_links_back() {
    let rows = links_to_hob();
    let files: Vec<_> = rows
        .iter()
        .map(|(path, words, _)| (*path, &**words))
        .collect();
    let mut desk = Desk::hob(&files);
    let note = desk.note(HOB);
    desk.files.delete(&note, false);
    assert_eq!(desk.file_error(), "9 files link to Hob.");
    for (path, before) in &files {
        assert_eq!(desk.read(path), *before, "the first press writes nothing");
    }
    desk.keep_names();
    let words = &desk.files.acts.newest_first().next().unwrap().words;
    assert_eq!(
        words,
        "Deleted “Hob”. Splat removed NPCs/Hob.md. 9 files keep the name as text."
    );
    assert!(!desk.exists(HOB));
    for (path, before, after) in &rows {
        assert_eq!(desk.read(path), *after.as_ref().unwrap_or(before), "{path}");
    }
    // Another note at the path comes and goes before the Undo.
    desk.put(HOB, &typed(99, "Hob", "splat_type: npc", ""));
    desk.load();
    assert!(desk.key_file(false).unwrap().contains("Hob.md"));
    fs::remove_file(desk.dir.path().join(HOB)).unwrap();
    desk.load();

    // The deleted file is still ours. An entry that linked it is not.
    let road = desk.read("Routes/Road.md");
    desk.put("Routes/Game.md", &other_campaign());
    let refused = desk.undo_file();
    assert_eq!(
        desk.read("Routes/Road.md"),
        road,
        "Undo would change links in another campaign"
    );
    assert!(!desk.exists(HOB));
    assert!(refused.is_err_and(|why| why.contains("Routes/Road.md")));
    fs::remove_file(desk.dir.path().join("Routes/Game.md")).unwrap();
    desk.undo_file().unwrap();
    assert_eq!(desk.read(HOB), hob());
    for (path, before) in &files {
        assert_eq!(desk.read(path), *before, "{path} after Undo");
    }
}

/// The notes of a deleted place keep its name as text, and no note says that it needs a repair.
#[test]
fn a_place_that_is_only_text_is_no_fault() {
    let keep = "Locations/Keep.md";
    let hob = hob().replace("splat_mood", "splat_in: '[[Keep]]'\nsplat_mood");
    let mut desk = Desk::new(&[(HOB, &hob), (keep, &place(2, "Keep", ""))]);
    let shown = |desk: &Desk| {
        let (item, index) = (desk.item(HOB), &desk.index);
        (linked_value(item, index, "in"), broken_links(item, index))
    };
    let note = desk.note(keep);
    desk.files.delete(&note, false);
    desk.keep_names();
    desk.load();
    assert_eq!(desk.read(HOB), hob.replace("[[Keep]]", "Keep"));
    assert_eq!(shown(&desk), (ValueShown::Words("Keep".into()), None));
    // A link, a key or a path that leads to no place is one.
    let fault = Some("Place not found".to_owned());
    for lost in ["test:places/keep", "../Locations/Keep"] {
        desk.put(HOB, &hob.replace("'[[Keep]]'", lost));
        desk.load();
        assert_eq!(shown(&desk).1, fault);
    }
    desk.put(HOB, &hob);
    desk.load();
    assert_eq!(
        shown(&desk),
        (ValueShown::Missing("Keep".into()), fault.clone())
    );
    // The Undo of the delete brings the place back, and the link leads there.
    desk.undo_file().unwrap();
    desk.load();
    assert_eq!(shown(&desk).1, None);
    // Text that says a note but leads to none, or to one of two, is a fault.
    let named = place(2, "Keep", "").replace("splat_type", "aliases: [The Hold]\nsplat_type");
    desk.put(keep, &named);
    let says = |desk: &mut Desk, words: &str| {
        desk.put(HOB, &hob.replace("'[[Keep]]'", words));
        desk.load();
        shown(desk)
    };
    assert_eq!(says(&mut desk, "Keep").1, None, "one place has the name");
    for words in ["Locations/Keep", "The Hold"] {
        assert_eq!(says(&mut desk, words).1, fault, "{words}");
    }
    desk.put("Old/Keep.md", &place(3, "Keep", ""));
    let two = says(&mut desk, "Keep");
    assert_eq!(two, (ValueShown::Missing("Keep".into()), fault.clone()));
    // For links the reader offers a choice, and the list tells the DM why.
    for (field, label) in [
        ("home", "Home base"),
        ("in", "Place"),
        ("part_of", "Group"),
        ("allies", "Allies"),
        ("relationships", "Relationship"),
    ] {
        let link = if field == "relationships" {
            "Guards [[Keep]]"
        } else {
            "[[Keep]]"
        };
        let note = hob.replace("splat_in: '[[Keep]]'", &format!("splat_{field}: '{link}'"));
        desk.put(HOB, &note);
        desk.load();
        let fault = broken_links(desk.item(HOB), &desk.index);
        assert_eq!(fault, Some(format!("2 matches · {label}")), "{field}");
    }
}

/// The question is `Files::delete` with the words as they are now, and so is the answer.
#[test]
fn a_delete_leaves_a_link_with_two_answers_and_reads_each_file_again() {
    // Another note has the name too: a link that says only the name stays a link.
    let mut desk = Desk::hob(&[
        ("Old/Hob.md", "Another.\n"),
        ("Text.md", "[[Hob]] and [[NPCs/Hob]].\n"),
    ]);
    let note = desk.note(HOB);
    desk.files.delete(&note, false);
    assert_eq!(desk.file_error(), "Text.md links to Hob.");
    // The file changed, and one more file has a link, before the second press.
    desk.put("Text.md", "Rain. [[Hob]] and [[NPCs/Hob]].\n");
    desk.put("Late.md", "[in](NPCs/Hob.md)\n");
    desk.keep_names();
    assert_eq!(desk.read("Text.md"), "Rain. [[Hob]] and Hob.\n");
    assert_eq!(desk.read("Late.md"), "in\n");
    desk.load();
    // Undo keeps the later words, and names each file that it leaves.
    desk.put("Text.md", "Rain. [[Hob]] and Hob.\n\nWind.\n");
    desk.put("Late.md", "out\n");
    desk.undo_file().unwrap();
    assert_eq!(desk.read(HOB), hob());
    assert_eq!(
        desk.read("Text.md"),
        "Rain. [[Hob]] and [[NPCs/Hob]].\n\nWind.\n"
    );
    assert_eq!(desk.read("Late.md"), "out\n");
    let said = &desk.files.acts.newest_first().next().unwrap().words;
    assert!(
        said.starts_with("Kept Late.md: ") && !said.ends_with(" more."),
        "{said}"
    );
}

/// A World field and the place of an event find a note by its plain name. The words of the link
/// would name the other Haven there.
#[test]
fn a_delete_stays_while_the_words_of_a_link_would_name_another_note() {
    let haven = |id| typed(id, "Haven", "splat_type: location", "");
    let ash = typed(
        2,
        "Ash",
        "splat_type: npc\nsplat_in: '[[North/Haven|Haven]]'",
        "",
    );
    let book =
        "---\ntimeline_version: 3\n---\n- Travel: Road ^road\n  - Place: [[North/Haven|Haven]]\n";
    let (north, south) = ("North/Haven.md", "South/Haven.md");
    for (path, words) in [("NPCs/Ash.md", &*ash), ("Sessions/Timeline.md", book)] {
        let mut desk = Desk::new(&[(north, &haven(3)), (south, &haven(4)), (path, words)]);
        let place = |desk: &Desk| match path {
            "NPCs/Ash.md" => {
                let at = desk.index.place_of(desk.item(path).entry.id)?;
                Some(desk.index.items[at].entry.path.clone())
            }
            _ => {
                let events = splat_campaign::timeline::parse(&desk.read(path)).unwrap();
                let place = desk.index.place_named(&events[0].place.to_lowercase())?;
                Some(place.path.clone())
            }
        };
        let was = place(&desk);
        desk.files.delete(&desk.note(north), true);
        let why = desk.file_error();
        assert!(why.contains(path) && why.contains(south), "{why}");
        assert_eq!((desk.exists(north), &*desk.read(path)), (true, words));
        desk.load();
        assert_eq!(place(&desk), was);
        // With no other Haven the words are only words.
        desk.files.delete(&desk.note(south), false);
        desk.load();
        desk.files.delete(&desk.note(north), true);
        assert!(!desk.exists(north));
        assert_eq!(
            desk.read(path),
            words.replace("[[North/Haven|Haven]]", "Haven")
        );
        desk.load();
        assert_eq!(place(&desk), None);
    }
}

/// Nothing goes while one file with a link cannot be written, and the reason names that file.
#[test]
fn a_delete_waits_for_each_file_that_it_must_write() {
    let map = r#"{"nodes":[{"type":"text","id":"a","text":"[[Hob]]"}"#;
    let text = ("Text.md", "[[Hob]]\n");
    for (path, words) in [
        ("Broken.md", "---\nguide: ['[[Hob]]'\n---\n"),
        ("Canvases/Map.canvas", map),
    ] {
        let mut desk = Desk::hob(&[text, (path, words)]);
        let note = desk.note(HOB);
        desk.files.delete(&note, true);
        let why = desk.file_error();
        assert!(why.contains(path), "{why}");
        assert!(
            desk.files
                .acts
                .newest_first()
                .next()
                .unwrap()
                .removal
                .is_none()
        );
        assert_eq!((desk.exists(HOB), &*desk.read(text.0)), (true, text.1));
    }
    let mut desk = Desk::hob(&[text]);
    let texts = desk.reader.texts().clone();
    let note = desk.note(HOB);
    let draft = || {
        vec![DraftUse {
            path: text.0.into(),
            ..DraftUse::of(None, None, "Not saved")
        }]
    };
    let waits = "Text.md has unsaved words. Save or discard them first.";
    texts.set_drafts(draft());
    desk.files.delete(&note, true);
    assert_eq!(desk.file_error(), waits);
    texts.set_drafts(Vec::new());
    desk.files.delete(&note, true);
    assert_eq!((desk.exists(HOB), &*desk.read(text.0)), (false, "Hob\n"));
    texts.set_drafts(draft());
    assert_eq!(desk.undo_file().unwrap_err(), waits);
    texts.set_drafts(Vec::new());
    desk.undo_file().unwrap();
    assert_eq!((desk.exists(HOB), &*desk.read(text.0)), (true, text.1));
}

#[test]
fn a_rename_takes_its_links_along_and_undo_takes_them_back() {
    let raw = format!("\u{feff}{}See [[hob#Log|me]].\n", hob()).replace('\n', "\r\n");
    let link = "---\r\nsplat_schema: 2\r\nsplat_id: 00000000-0000-0000-0000-000000000005\r\nsplat_kind: world\r\nsplat_name: Paths\r\nsplat_type: storyline\r\nsplat_relationships: ['Threatens [[Hob]]']\r\n---\r\nMeet [[Hob#Log|the scout]] at `[[Hob]]` or [here](NPCs/Hob.md#Log).\r\n";
    let moved = link
        .replace("\r\n", "\n")
        .replace("Threatens [[Hob", "Threatens [[Rook")
        .replace("[[Hob#", "[[Rook#")
        .replace("NPCs/Hob.md", "NPCs/Rook.md");
    let board = |file: &str| {
        let name = files::path_and_stem(file).1;
        format!(
            r#"{{"nodes":[{{"type":"file","id":"a","x":0,"y":0,"width":240,"height":180,"file":"{file}"}},{{"type":"file","id":"b","x":9,"y":0,"width":240,"height":180,"file":"NPCs/Hob.md","splatNoteId":"{}"}},{{"type":"text","id":"c","x":0,"y":9,"width":240,"height":180,"text":"---\nAsk [[{name}|him]].\n---\nThen go."}}],"edges":[],"extra":1.00}}"#,
            Uuid::from_u128(99)
        )
    };
    let (map, quay) = ("Canvases/Map.canvas", "Canvases/Quay.canvas");
    let broken = "---\nsplat_schema: 2\nsplat_id: [\nsplat_in: '[[Hob]]'\n---\nMeet [[Hob]].\n";
    let faulty = "---\nfriend: '[[Hob]]\n---\nAlone.\n";
    let new = "NPCs/Rook.md";
    let mut desk = Desk::new(&[
        (HOB, &raw),
        ("Paths.md", link),
        (map, &board(HOB)),
        (quay, &board(HOB)),
        ("Other.md", "Alone.\n"),
        ("Broken.md", broken),
        ("Faulty.md", faulty),
    ]);
    fs::write(desk.dir.path().join("Scan.md"), b"\xff Hob").unwrap();
    desk.load();
    for name in [
        "",
        "Hob",
        "../Outside",
        "A/B",
        "Who?",
        ".hidden",
        "[[Rook]]",
    ] {
        assert!(desk.rename(HOB, name, true).is_err(), "{name}");
    }
    // What came since the last read stops the rename: a file at the new name, other words, and
    // unsaved words in a file that the rename changes.
    desk.put(new, "From sync");
    assert!(
        desk.rename(HOB, "Rook", true)
            .unwrap_err()
            .contains("exists")
    );
    assert_eq!(desk.read(new), "From sync");
    fs::remove_file(desk.dir.path().join(new)).unwrap();
    let sync = raw.clone() + "New.";
    let (note, words) = (desk.note(HOB), "Rook".into());
    desk.put(HOB, &sync);
    let changed = desk.rename(HOB, "Rook", true).unwrap_err();
    assert!(changed.contains("changed"), "{changed}");
    desk.load();
    desk.files.rename = Some(Rename {
        note,
        words,
        unlinked: 0,
    });
    // The campaign gets another name: the form and the index stay.
    let other = Campaign::local(desk.campaign().id, "Renamed", desk.dir.path());
    (desk.files).follow(Some(&other), Some(&desk.index), false);
    (desk.reader).follow_index(Some(&other), Some(&desk.index), false);
    assert!(desk.files.index.is_some() && desk.reader.index.is_some());
    desk.files.submit_rename(true);
    let changed = desk.files.error.take().unwrap();
    assert!(changed.contains("changed"), "{changed}");
    desk.put(HOB, &raw);
    desk.load();
    assert_eq!(
        (desk.read("Paths.md"), desk.read(map)),
        (link.into(), board(HOB))
    );

    desk.rename(HOB, "Rook", true).unwrap();
    desk.load();
    let after = desk.read(new);
    assert!(!desk.exists(HOB) && after.contains("# Rook\n"), "{after}");
    assert!(after.contains("[[Rook#Log|me]]"), "{after}");
    assert_eq!(desk.read("Paths.md"), moved);
    assert_eq!((desk.read(map), desk.read(quay)), (board(new), board(new)));
    // Properties that Splat cannot read stay as they are. The result names their file, and a file
    // that Splat cannot read at all.
    let result = &desk.files.acts.newest_first().next().unwrap().words;
    assert!(
        result.starts_with("Kept Broken.md: ") && result.ends_with(" 2 more."),
        "{result}"
    );
    let kept = desk.kept_files();
    assert_eq!(kept.len(), 3, "{kept:?}");
    for (line, file) in kept.iter().zip(["Broken.md", "Faulty.md", "Scan.md"]) {
        assert!(line.starts_with(&format!("Kept {file}: ")), "{line}");
    }
    assert_eq!(desk.read("Faulty.md"), faulty);
    let text = broken.replace("Meet [[Hob]]", "Meet [[Rook]]");
    assert_eq!(desk.read("Broken.md"), text);
    let entry = &desk.item(new).entry;
    assert_eq!((entry.name.as_str(), aliases(entry)), ("Rook", vec!["Hob"]));
    // Unsaved words in a linked note stop the Undo; in another note they stay.
    desk.type_text("Other.md", "Unsent");
    desk.type_text("Paths.md", "Unsent too");
    let refused = desk.undo_file().unwrap_err();
    assert!(refused.starts_with("Paths.md has unsaved"), "{refused}");
    assert!(desk.exists(new) && !desk.exists(HOB));
    let campaign = desk.campaign().id;
    let texts = desk.reader.texts().clone();
    texts
        .discard(campaign, desk.item("Paths.md").entry.id)
        .unwrap();
    desk.put(quay, r#"{"title":"From sync"}"#);
    // Other line endings are no other words, in the renamed note and in a note that links to it.
    for path in [new, "Paths.md"] {
        desk.put(path, &desk.read(path).replace('\n', "\r\n"));
    }
    desk.undo_file().unwrap();
    let kept = desk.files.acts.newest_first().next().unwrap();
    assert!(kept.words.contains("Quay.canvas"), "{}", kept.words);
    assert_eq!(desk.read(HOB), raw);
    assert_eq!(desk.read("Paths.md"), link);
    assert_eq!(desk.read("Broken.md"), broken);
    assert_eq!(desk.read(map), board(HOB));
    assert_eq!(desk.read(quay), r#"{"title":"From sync"}"#);
    let other = desk.item("Other.md").entry.id;
    assert_eq!(texts.words(campaign, other).as_deref(), Some("Unsent"));

    // Redo is a new rename. It keeps the words that came since the Undo, and their links follow.
    desk.put("Later.md", "After [[Hob]].\n");
    desk.put(HOB, &format!("{raw}New.\r\n"));
    desk.load();
    assert_eq!(desk.key_file(true), None);
    desk.load();
    assert!(!desk.exists(HOB) && desk.read(new).starts_with(after.trim_end()));
    assert!(desk.read(new).contains("New."), "{}", desk.read(new));
    assert_eq!(desk.read("Later.md"), "After [[Rook]].\n");
    assert_eq!(desk.read("Paths.md"), moved);
    assert_eq!(desk.key_file(false), None);
    assert_eq!(desk.read("Later.md"), "After [[Hob]].\n");
    assert!(desk.exists(HOB) && !desk.exists(new));

    // The destination is taken. Redo must leave both notes and the other draft alone.
    let before = desk.read(HOB);
    desk.put(new, "Another Rook from sync.\n");
    desk.load();
    let redo = desk.files.acts.next(true).unwrap();
    assert!(desk.key_file(true).is_some());
    assert_eq!(desk.read(HOB), before);
    assert_eq!(desk.read(new), "Another Rook from sync.\n");
    assert_eq!(texts.words(campaign, other).as_deref(), Some("Unsent"));
    desk.files.acts.take_refusal().unwrap();
    let (id, _, copy, _) = desk.files.acts.copies().next().expect("the saved name");
    assert_eq!((id, &**copy), (redo.id, "Rook"));
}

fn other_campaign() -> String {
    crate::library::note_text("Other", "campaign", Some("other"))
}

fn campaign_note(more: &str) -> String {
    let id = Uuid::from_u128(77);
    let fields = format!(
        "splat_id: {id}\nsplat_kind: campaign\nsplat_name: Sample\nsplat_namespace: sample\n{more}"
    );
    splat::content::formats::fixture("Campaign.md", &fields, "").unwrap()
}

/// A value of a World note leads to a note before an entry of the Library. The same link in a text
/// has two answers, so it stays.
#[test]
fn a_rename_takes_the_facts_that_lead_to_the_note_and_leaves_a_link_with_two_answers() {
    let ash = typed(
        2,
        "Ash",
        "splat_type: npc\nsplat_part_of: '[[Wolf]]'\nsplat_home: '[[Den|The den]]'\nsplat_relationships: ['Hunts [[Wolf]]']",
        "Rides a [[Wolf]].\n",
    );
    let elm = typed(
        6,
        "Elm",
        "splat_type: npc\nsplat_allies: ['[[Wolf]]', 'A friend of [[Wolf]]']",
        "",
    );
    let package = splat::content::builtin::source_file("Package.md").unwrap();
    let package = Entry::parse("Package.md", std::str::from_utf8(package).unwrap());
    let library = format!(
        "splat_packages:\n- package:\n    id: {}\n  selection:\n    mode: all\n",
        package.unwrap().id
    );
    let mut desk = Desk::new(&[
        ("Campaign.md", &campaign_note(&library)),
        (
            "Factions/Wolf.md",
            &typed(3, "Wolf", "splat_type: faction", ""),
        ),
        ("NPCs/Ash.md", &ash),
        ("NPCs/Elm.md", &elm),
        ("North/Den.md", &typed(4, "Den", "splat_type: location", "")),
        ("South/Den.md", &typed(5, "Den", "splat_type: location", "")),
    ]);
    let beast = desk.index.resolve_link("Wolf", None);
    assert!(matches!(beast, Go::Many(..)), "the Library has a Wolf");
    desk.rename("Factions/Wolf.md", "Gray Pack", false).unwrap();
    // Each property is asked for itself: a relationship reads the link as a text does.
    let after = ash.replace("part_of: '[[Wolf]]'", "part_of: '[[Gray Pack]]'");
    assert_eq!(desk.read("NPCs/Ash.md"), after);
    // Two readings in one property: Splat cannot tell which link is which.
    assert_eq!(desk.read("NPCs/Elm.md"), elm);
    let kept = desk.kept_files();
    assert!(
        kept.len() == 1 && kept[0].contains("NPCs/Elm.md: [[Wolf]]"),
        "{kept:?}"
    );
    desk.load();
    desk.rename("North/Den.md", "Hollow", false).unwrap();
    assert_eq!(desk.read("NPCs/Ash.md"), after);
}

/// YAML has two apostrophes for one in the value that Splat writes for such a name.
#[test]
fn a_rename_follows_the_fact_that_splat_wrote_for_a_name_with_an_apostrophe() {
    let night = "Sessions/12.md";
    let met = "---\nsession_id: x\nnpc: '[[Smith''s Rest]]'\nvisits:\n  - \"on\": Monday\n    \
               place: '[[Smith''s Rest]]'\n---\nRain.\n";
    let mut desk = Desk::hob(&[&NEAR[..], &[(night, met)]].concat());
    let session = desk.index.at_path(night).unwrap();
    assert_eq!(desk.index.items[session].note_role(), Some(Role::Session));
    desk.reader.press_change("in");
    let new = FieldCreation::of("in", "Smith's Rest", None).unwrap();
    desk.reader.pick(PickAct::Create(new));
    desk.load();
    let smith = desk.read(HOB);
    assert!(smith.contains("splat_in: '[[Smith''s Rest]]'\n"), "{smith}");
    let ford = smith.replace("Smith''s Rest", "Old Ford");
    for (from, to, after) in [
        ("Smith's Rest", "Old Ford", &ford),
        ("Old Ford", "Smith's Rest", &smith),
    ] {
        let before = [HOB, night].map(|path| desk.read(path));
        let from = format!("Locations/{from}.md");
        desk.rename(&from, to, false).unwrap();
        assert_eq!(desk.read(HOB), *after);
        let name = to.replace('\'', "''");
        assert_eq!(desk.read(night), met.replace("Smith''s Rest", &name));
        desk.load();
        desk.undo_file().unwrap();
        assert_eq!([HOB, night].map(|path| desk.read(path)), before);
        desk.load();
        desk.rename(&from, to, false).unwrap();
        desk.load();
    }
}

#[test]
fn a_file_rename_reads_escaped_and_relative_links_and_the_timeline() {
    for outside in [None, Some(tempfile::tempdir().unwrap())] {
        file_rename_follows_links(outside.as_ref().map(|folder| folder.path()));
    }
}

/// With the session notes in `outside`, or in the campaign.
fn file_rename_follows_links(outside: Option<&std::path::Path>) {
    let from = "Notes/Gate(East).md";
    let sessions = outside.map_or("Sessions".into(), |folder| folder.to_string_lossy());
    let in_sessions = |file: &str| format!("{sessions}/{file}");
    let (book, night) = (&*in_sessions("Timeline.md"), &*in_sessions("12.md"));
    let map = "[map](Notes/Gate%28East%29.md#Wall) [key](Notes%2FG%61te%28East%29%2Emd%23Lock) [ask](splat-note:Gate(East)#Wall)\n";
    // Only the reader of the link can tell that this names the file.
    let key = "The [key][e], [wall][W] and [w].\n\n[e]: Notes%2FG%61te(East).md\n[w]: <Notes/Gate\\(East\\).md#Wall> \"Wall\"\n";
    // Code is no definition, a path can stand in the next line, blanks in a key count as one, and a
    // quotation has definitions too. A name in a line of text and in a footnote is no path.
    let forms = "```\n[c]: Notes/Gate\\(East\\).md\n```\n\n[a][c], [b][big  key], [d][q] and [e][n].[^1]\n\n[c]: Notes/Gate\\(East\\).md#One\n[big key]:\n  Notes/Gate\\(East\\).md#Two\n\n> [q]: Notes/Gate\\(East\\).md#Three\n\n[n]: Gate\\(East\\)\n[Owner]: Gate(East)\n[^1]: Gate(East)\n";
    let wall = "The [wall](Notes/Gate\\(East\\).md#Wall).\n";
    let ferry = "See [[../Notes/Gate(East)#^ford|crossing]] and ![[../Notes/Gate(East).md#Wall]]. Leave [[./Gate(East)#Door]].\n";
    let timeline = "---\ntimeline_version: 3\n---\nAt [[Gate(East)#Wall]].\n\n[g]: Notes/Gate(East).md\n[k]: Notes/Gate%28East%29\n\n- Travel: **Road** ^road\n  - Session: [[Gate(East)]]\n  - Check at 12h: 3 · See [the gate][g] and [its key][k]\n  - Check at 24h: \"16 · [[Gate(East)#Wall|the door]]\" # Keep this secret\n  - Notes: Shut [[Gate(East)#Wall]]. Copy \\[[Gate(East)]].\n";
    let played = format!(
        "---\nsession_id: {}\n---\nMet at [[Gate(East)]].\n",
        Uuid::from_u128(12)
    );
    let played = played.as_str();
    // The link of this one stands only in the DM's own properties.
    let met = format!(
        "---\nsession_id: {}\nnpc: '[[Gate(East)]]'\nseen:\n- '[[Gate(East)#Wall|the wall]]'\n---\nRain.\n",
        Uuid::from_u128(14)
    );
    let (met, fourteen) = (met.as_str(), &*in_sessions("14.md"));
    let campaign = campaign_note(&format!("splat_session_folder: '{sessions}'\n"));
    let mut desk = Desk::new(&[
        ("Campaign.md", &campaign),
        (from, &typed(9, "East Gate", "splat_type: location", "")),
        ("Map.md", map),
        ("Ref.md", key),
        ("Forms.md", forms),
        ("Wall.md", wall),
        ("Routes/Ferry.md", ferry),
        ("Notes/Key.md", "[[./Gate(East).md#Lock|key]]"),
        (book, timeline),
        (night, played),
        (fourteen, met),
    ]);
    // A package beside the session notes is no session note, so a rename never writes there. A
    // session note that cannot be read is named.
    let guide = in_sessions("Bestiary/Guide.md");
    if outside.is_some() {
        desk.put(&guide, "By [[Gate(East)]].\n");
        fs::write(in_sessions("13.md"), b"\xff").unwrap();
    }
    // The words typed a moment ago are in the plan too.
    desk.type_text("Notes/Key.md", "[[./Gate(East).md#Lock|key]] typed");
    desk.files.rename_file(&desk.note(from));
    assert!(desk.exists("Notes/East Gate.md") && !desk.exists(from));
    let result = &desk.files.acts.newest_first().next().unwrap().words;
    let all = "The file is now East Gate.md. Links in 9 files now name it.";
    let unread = outside.map(|_| format!("Kept {}: ", in_sessions("13.md")));
    if let Some(file) = &unread {
        assert!(result.starts_with(file), "{result}");
    }
    let success = desk
        .files
        .acts
        .newest_first()
        .find(|act| act.undo.is_some())
        .unwrap();
    assert_eq!(success.words, all);
    let kept = desk.kept_files();
    assert_eq!(kept.len(), unread.iter().len(), "{kept:?}");
    assert!(
        kept.iter()
            .zip(&unread)
            .all(|(line, file)| line.starts_with(file))
    );
    if outside.is_some() {
        assert_eq!(desk.read(&guide), "By [[Gate(East)]].\n");
    }
    assert_eq!(
        desk.read("Notes/Key.md"),
        "[[./East Gate.md#Lock|key]] typed"
    );
    assert_eq!(
        desk.read("Map.md"),
        "[map](Notes/East%20Gate.md#Wall) [key](Notes%2FEast%20Gate%2Emd%23Lock) [ask](<splat-note:East Gate#Wall>)\n"
    );
    assert_eq!(
        desk.read("Ref.md"),
        "The [key][e], [wall][W] and [w].\n\n[e]: Notes%2FEast%20Gate.md\n[w]: <Notes/East Gate.md#Wall> \"Wall\"\n"
    );
    let (code, defined) = forms.split_at(forms.find("[a][c]").unwrap());
    let defined = defined.replace("Gate\\(East\\)", "East%20Gate");
    assert_eq!(desk.read("Forms.md"), format!("{code}{defined}"));
    assert_eq!(
        desk.read("Wall.md"),
        "The [wall](Notes/East%20Gate.md#Wall).\n"
    );
    assert_eq!(
        desk.read("Routes/Ferry.md"),
        ferry.replace("../Notes/Gate(East)", "../Notes/East Gate")
    );
    assert_eq!(
        desk.read(book),
        timeline
            .replace("[[Gate(East)#", "[[East Gate#")
            .replace("Notes/Gate(East)", "Notes/East%20Gate")
            .replace("Notes/Gate%28East%29", "Notes/East%20Gate"),
        "the session link stays"
    );
    for (path, before) in [(night, played), (fourteen, met)] {
        assert_eq!(desk.read(path), before.replace("Gate(East)", "East Gate"));
    }
    desk.undo_file().unwrap();
    assert_eq!(
        (
            desk.read("Map.md"),
            desk.read("Wall.md"),
            desk.read("Routes/Ferry.md"),
            desk.read(book),
            [desk.read(night), desk.read(fourteen)]
        ),
        (
            map.into(),
            wall.into(),
            ferry.into(),
            timeline.into(),
            [played.into(), met.into()]
        )
    );
    assert_eq!(desk.read("Forms.md"), forms);
}

/// A campaign can arrive after the list was read or after the board was renamed.
#[test]
fn an_external_session_follows_only_its_own_campaigns_canvas() {
    let outside = tempfile::tempdir().unwrap();
    let folder = outside.path().display();
    let setting = campaign_note(&format!("splat_session_folder: '{folder}'\n"));
    let [own, other, manifest, book] = [
        "One.md",
        "East/Sessions/Two.md",
        "East/Game.md",
        "Timeline.md",
    ]
    .map(|file| format!("{folder}/{file}"));
    let session = |number| {
        format!(
            "---\nsession_id: {}\n---\n[[Map.canvas]]\n",
            Uuid::from_u128(number)
        )
    };
    let timeline =
        "---\ntimeline_version: 3\n---\nAt [[Map.canvas]].\n\n- Travel: **Road** ^road\n";
    let [from, to] = ["Canvases/Map.canvas", "Canvases/Quay.canvas"];
    let mut desk = Desk::new(&[
        ("Campaign.md", &setting),
        (from, "{}"),
        (&own, &session(1)),
        (&other, &session(2)),
        (&book, timeline),
    ]);
    desk.put(&manifest, &other_campaign());
    let dir = desk.dir.path().to_owned();
    let rename = |from: &str, to: &str| {
        fs::rename(dir.join(from), dir.join(to)).map_err(|why| why.to_string())
    };
    let texts = desk.reader.texts().clone();
    let scene = || DraftUse {
        part: texts::DraftPart::Scene {
            id: Uuid::from_u128(1),
            label: "“Reach the quay” in Session 1".into(),
        },
        ..DraftUse::in_file(own.clone(), "Reach the quay".into())
    };
    texts.set_drafts(vec![scene()]);
    let why = desk
        .files
        .move_canvas([from, to], None, || rename(from, to))
        .err()
        .expect("the external session has an unfinished scene");
    assert!(
        why.contains(&format!(
            "unfinished scene “Reach the quay” in Session 1 ({own})"
        )) && why.ends_with("try Rename again."),
        "{why}"
    );
    assert!(desk.exists(from) && !desk.exists(to));
    assert_eq!(desk.read(&own), session(1));
    texts.set_drafts(Vec::new());
    let (_, _, undo) = desk
        .files
        .move_canvas([from, to], None, || rename(from, to))
        .unwrap();
    assert!(desk.exists(to) && !desk.exists(from));
    let moved = |s: &str| s.replace("Map.canvas", "Quay.canvas");
    assert_eq!(
        desk.read(&other),
        session(2),
        "A nested campaign's link changed"
    );
    assert_eq!(desk.read(&own), moved(&session(1)));
    assert_eq!(desk.read(&book), moved(timeline));
    let followed = desk.index.followed(&[other.clone()].into()).unwrap();
    assert!(followed.at_path(&other).is_none());
    desk.load();
    assert!(desk.index.at_path(&other).is_none());

    // The DM changes the setting. Undo must check the folder of the original links.
    let later = "Sessions/Three.md";
    desk.put(later, &moved(&session(3)));
    desk.put(
        "Campaign.md",
        &campaign_note("splat_session_folder: Sessions\n"),
    );
    desk.load();
    let root = format!("{folder}/Game.md");
    desk.put(&root, &other_campaign());
    let refused = desk
        .files
        .move_canvas([to, from], Some(&undo), || rename(to, from));
    assert!(
        desk.exists(to) && !desk.exists(from),
        "Undo moved the board before checking its links"
    );
    assert!(refused.is_err_and(|why| why.contains("Game.md")));
    assert_eq!(desk.read(&own), moved(&session(1)));
    assert_eq!(desk.read(&book), moved(timeline));
    fs::remove_file(root).unwrap();
    texts.set_drafts(vec![scene()]);
    let why = desk
        .files
        .move_canvas([to, from], Some(&undo), || rename(to, from))
        .err()
        .expect("Undo would write the external session");
    assert!(
        why.contains(&own) && why.ends_with("try Undo again."),
        "{why}"
    );
    assert!(desk.exists(to) && !desk.exists(from));
    assert_eq!(desk.read(&own), moved(&session(1)));
    texts.set_drafts(Vec::new());
    desk.files
        .move_canvas([to, from], Some(&undo), || rename(to, from))
        .unwrap();
    assert!(desk.exists(from) && !desk.exists(to));
    assert_eq!(desk.read(later), moved(&session(3)));
    assert_eq!(desk.read(&own), session(1));
    assert_eq!(desk.read(&book), timeline);
    assert_eq!(desk.read(&other), session(2));
}

/// The note of the next session is beside this one, and neither is in the campaign.
#[test]
fn a_path_from_a_session_note_outside_the_campaign_leads_to_its_neighbour() {
    let outside = tempfile::tempdir().unwrap();
    let folder = outside.path().to_string_lossy();
    let sessions = format!("splat_session_folder: '{folder}'\n");
    let mut desk = Desk::hob(&[("Campaign.md", &campaign_note(&sessions))]);
    let [before, night] = [11, 12].map(|number| format!("{folder}/{number}.md"));
    let id = Uuid::from_u128(11);
    desk.put(&before, &format!("---\nsession_id: {id}\n---\nRain.\n"));
    desk.load();
    let from = NoteFile::new(Uuid::from_u128(12), &night);
    let path = |at: usize| desk.index.items[at].entry.path.clone();
    let wiki = match desk.index.resolve_link("./11", Some(&from)) {
        Go::Item(at, _) => Some(path(at)),
        _ => None,
    };
    assert_eq!(wiki.as_ref(), Some(&before));
    let relative = |to: &str| desk.index.relative_link(to, Some(&from)).unwrap();
    assert!(matches!(relative("./11.md"), RelativeLink::Note(at, _) if path(at) == before));
    assert!(matches!(relative("./10.md"), RelativeLink::Missing(words, _) if words == "./10"));
}

/// Text after `[key]:`, the same text after the note has the name Old Hob, and whether Delete asks.
/// To the parser each of these lines is the definition of a link.
const DEFINITIONS: [(&str, &str, bool); 19] = [
    // A link in the text is a link, also when `[^1]` or `[Owner]` stands in the note.
    ("[Owner]: [[Hob]]", "[Owner]: [[Old Hob]]", true),
    (
        "Met.[^1]\n\n[^1]: [[Hob]]",
        "Met.[^1]\n\n[^1]: [[Old Hob]]",
        true,
    ),
    (
        "[^1]: [Hob](NPCs/Hob.md)",
        "[^1]: [Old Hob](NPCs/Old%20Hob.md)",
        true,
    ),
    (
        "Met.[^1]\n\n[^1]: [him](NPCs/Hob.md)",
        "Met.[^1]\n\n[^1]: [him](NPCs/Old%20Hob.md)",
        true,
    ),
    (
        "[Owner]: [him](NPCs/Hob.md#Log)",
        "[Owner]: [him](NPCs/Old%20Hob.md#Log)",
        true,
    ),
    (
        "[Owner] is out.\n\n[Owner]: **[him](Hob)**",
        "[Owner] is out.\n\n[Owner]: **[him](Old%20Hob)**",
        true,
    ),
    ("[^1]: `[[Hob]]`", "[^1]: `[[Hob]]`", false),
    (
        "[^1]: Rook \"by [him](NPCs/Hob.md)\"",
        "[^1]: Rook \"by [him](NPCs/Old%20Hob.md)\"",
        true,
    ),
    (
        "[^1]: Rook\n[^1]: [him](NPCs/Hob.md)",
        "[^1]: Rook\n[^1]: [him](NPCs/Old%20Hob.md)",
        true,
    ),
    // A name alone is text.
    ("[Owner]: Hob", "[Owner]: Hob", false),
    (
        "[Owner] is out.\n\n[Owner]: Hob",
        "[Owner] is out.\n\n[Owner]: Hob",
        false,
    ),
    ("Met.[^1]\n\n[^1]: Hob", "Met.[^1]\n\n[^1]: Hob", false),
    // A path, and a name that a link with its own words uses, are destinations.
    (
        "Ask [him][h].\n\n[h]: Hob",
        "Ask [him][h].\n\n[h]: Old%20Hob",
        true,
    ),
    (
        "Ask [him][Owner] or [Owner].\n\n[Owner]: Hob",
        "Ask [him][Owner] or [Owner].\n\n[Owner]: Old%20Hob",
        true,
    ),
    (
        "Ask [him].\n\n[him]: <Hob>",
        "Ask [him].\n\n[him]: <Old Hob>",
        true,
    ),
    (
        "Ask [him].\n\n[him]: NPCs/Hob",
        "Ask [him].\n\n[him]: NPCs/Old%20Hob",
        true,
    ),
    (
        "Ask [him].\n\n[him]: Hob.md",
        "Ask [him].\n\n[him]: Old%20Hob.md",
        true,
    ),
    (
        "Ask [him].\n\n[him]: <Hob.md#About [[Hob]]>",
        "Ask [him].\n\n[him]: <Old Hob.md#About [[Hob]]>",
        true,
    ),
    ("[h]: NPCs/Hob.md", "[h]: NPCs/Old%20Hob.md", false),
];

#[test]
fn a_definition_is_a_destination_or_text_with_links() {
    let found = DEFINITIONS.map(|(words, ..)| {
        let mut desk = Desk::hob(&[("Text.md", words)]);
        let missing = checks::run(&desk.index, None);
        assert!(missing.requests().is_empty(), "Hob is there: {words}");
        desk.rename(HOB, "Old Hob", false).unwrap();
        let after = desk.read("Text.md");
        desk.undo_file().unwrap();
        assert_eq!(desk.read("Text.md"), words, "the Undo");
        desk.load();
        desk.files.delete(&desk.note(HOB), false);
        let asks = desk.exists(HOB);
        if asks {
            assert_eq!(desk.file_error(), "Text.md links to Hob.");
        }
        // The Undo of a new note asks the same. With the names as text, nothing is left to ask.
        let used = |words: &str| {
            let used = uses::of_file(words, "", None);
            let named = ["hob", "npcs/hob"].map(|name| uses::UseTarget::Name(name.into()));
            used.iter().any(|used| named.contains(used))
        };
        assert_eq!(used(words), asks, "{words}");
        if asks {
            desk.keep_names();
        }
        assert!(!used(&desk.read("Text.md")), "{words}");
        (words, after, asks)
    });
    let wanted = DEFINITIONS.map(|(words, after, asks)| (words, after.to_owned(), asks));
    assert_eq!(found, wanted);
    // `[him]` alone needs more than a name, so it gets the signs `<>` and follows the next name too.
    // So does a definition that no link in the note uses.
    let old = "NPCs/Old Hob.md";
    for text in ["Ask [him].\n\n[him]: Old%20Hob", "Ask.\n\n[h]: Old%20Hob"] {
        let mut desk = Desk::new(&[(old, &typed(1, "Old Hob", "", "")), ("Text.md", text)]);
        let mut before = text.to_owned();
        for (from, to) in [(old, "Hob"), (HOB, "Zoë"), ("NPCs/Zoë.md", "Old Hob")] {
            desk.rename(from, to, false).unwrap();
            let after = text.replace("Old%20Hob", &format!("<{to}>"));
            assert_eq!(desk.read("Text.md"), after);
            desk.undo_file().unwrap();
            assert_eq!(desk.read("Text.md"), before, "the Undo");
            desk.load();
            desk.rename(from, to, false).unwrap();
            before = after;
            desk.load();
        }
    }
    // The name of the file of a canvas is a destination too.
    let map = "See [map] and [Owner].\n\n[map]: Map.canvas\n[Owner]: Map\n";
    let mut desk = Desk::hob(&[("Text.md", map), ("Canvases/Map.canvas", "{}")]);
    let names = ["Canvases/Map.canvas", "Canvases/Quay.canvas"];
    desk.files.move_canvas(names, None, || Ok(())).unwrap();
    assert_eq!(
        desk.read("Text.md"),
        map.replace("Map.canvas", "Quay.canvas")
    );
}

/// A name with a blank ends the definition that a footnote is, and the definition in the next line
/// would end with it.
#[test]
fn a_new_name_keeps_the_definitions_below_a_footnote() {
    let map = "Look at [the map][map].\n\n";
    let note = |lines: &str| format!("{map}{lines}");
    // The empty line comes only where a definition needs it.
    let notes = [
        (
            "[^1]: [[Hob]]\n[map]: Maps/Keep.md\n",
            "[^1]: [[Old Hob]]\n\n[map]: Maps/Keep.md\n",
        ),
        (
            "[^1]: [[Hob]]\n[h]: Hob.md\n[^2]: [Hob](Hob.md)\n[^4]: [[Hob]]\n[map]: Maps/Keep.md\n\n[^3]: [[Hob]]\nBy [him][h].\n",
            "[^1]: [[Old Hob]]\n\n[h]: Old%20Hob.md\n[^2]: [Old Hob](Old%20Hob.md)\n[^4]: [[Old Hob]]\n\n[map]: Maps/Keep.md\n\n[^3]: [[Old Hob]]\nBy [him][h].\n",
        ),
        (
            "[^1]: [[Hob]]\n[pic]: Maps/Keep.png\n\n![Keep][pic]\n\n[map]: Maps/Keep.md\n",
            "[^1]: [[Old Hob]]\n\n[pic]: Maps/Keep.png\n\n![Keep][pic]\n\n[map]: Maps/Keep.md\n",
        ),
        (
            "> - [^1]: [[Hob]]\n>   [map]: Maps/Keep.md\n",
            "> - [^1]: [[Old Hob]]\n>\n>   [map]: Maps/Keep.md\n",
        ),
        (
            "[map]: Maps/Keep.md\n[^1]: [[Hob]]\nEnd.\n",
            "[map]: Maps/Keep.md\n[^1]: [[Old Hob]]\nEnd.\n",
        ),
        // The link would live on without the empty line, and lead to the other file.
        (
            "[^1]: [[Hob]]\n[map]: Maps/Keep.md\n\n[map]: Maps/Other.md\n",
            "[^1]: [[Old Hob]]\n\n[map]: Maps/Keep.md\n\n[map]: Maps/Other.md\n",
        ),
    ];
    let card = |words: &str| {
        let words = serde_json::to_string(words).unwrap();
        format!(r#"{{"nodes":[{{"id":"c","type":"text","text":{words}}}]}}"#)
    };
    let board = "Canvases/Board.canvas";
    for (before, after) in notes {
        let [before, after] = [before, after].map(note);
        let mut desk = Desk::hob(&[("Text.md", &before), (board, &card(&before))]);
        desk.rename(HOB, "Old Hob", false).unwrap();
        assert_eq!(desk.read("Text.md"), after);
        assert_eq!(desk.read(board), card(&after));
        assert!(desk.kept_files().is_empty());
        desk.undo_file().unwrap();
        assert_eq!(desk.read("Text.md"), before, "the Undo");
        assert_eq!(desk.read(board), card(&before), "the Undo");
        // An Undo after a change outside takes only the links back.
        desk.load();
        desk.rename(HOB, "Old Hob", false).unwrap();
        desk.put("Text.md", &format!("{after}Rain.\n"));
        desk.load();
        desk.undo_file().unwrap();
        let back = after.replace("Old%20Hob", "Hob").replace("Old Hob", "Hob");
        assert_eq!(desk.read("Text.md"), format!("{back}Rain.\n"));
    }
    // Where no empty line helps, and in the Timeline, the result says which link ends.
    let split = note("[^1]:\n[[Hob]]\n[map]: Maps/Keep.md\n");
    let book = format!(
        "---\ntimeline_version: 3\n---\n{}\n- Travel: **Road** ^road\n",
        note("[^1]: [[Hob]]\n[map]: Maps/Keep.md\n")
    );
    let files = [("Text.md", &*split), ("Sessions/Timeline.md", &*book)];
    let mut desk = Desk::hob(&files);
    desk.rename(HOB, "Old Hob", false).unwrap();
    for (path, before) in files {
        assert_eq!(desk.read(path), before.replace("Hob", "Old Hob"));
    }
    let ends = "After this change, “[the map][map].” no longer works as a link. Check that line.";
    let kept = files.map(|(path, _)| format!("Kept {path}: {ends}"));
    let mut found = desk.kept_files();
    found.sort_unstable();
    assert_eq!(found, [&*kept[1], &*kept[0]]);
}

/// The path counts from the folder of the session note, which is not in the campaign.
#[test]
fn a_path_in_a_session_note_outside_the_campaign_is_a_use() {
    let outside = tempfile::tempdir().unwrap();
    let folder = outside.path().to_string_lossy();
    let sessions = format!("splat_session_folder: '{folder}'\n");
    let mut desk = Desk::hob(&[("Campaign.md", &campaign_note(&sessions))]);
    let up = "..".to_owned() + &"/..".repeat(outside.path().components().count() - 2);
    let root = desk.dir.path().to_string_lossy().into_owned();
    let played = |name: &str| {
        let id = Uuid::from_u128(12);
        format!("---\nsession_id: {id}\n---\nMet [him]({up}{root}/NPCs/{name}.md).\n")
    };
    let night = format!("{folder}/12.md");
    desk.put(&night, &played("Hob"));
    desk.load();
    let note = desk.note(HOB);
    desk.files.delete(&note, false);
    assert_eq!(desk.file_error(), format!("{night} links to Hob."));
    desk.rename(HOB, "Rook", false).unwrap();
    assert_eq!(desk.read(&night), played("Rook"));
    let marker = format!("{folder}/Game.md");
    desk.put(&marker, &other_campaign());
    assert!(
        desk.undo_file().is_err(),
        "Undo wrote an external Session in another campaign"
    );
    assert_eq!(desk.read(&night), played("Rook"));
    assert!(desk.exists("NPCs/Rook.md"));
    fs::remove_file(&marker).unwrap();
    desk.undo_file().unwrap();
    assert_eq!(desk.read(&night), played("Hob"));
    // The Undo of Create finds the path too, and the new note stays.
    let campaign = desk.campaign();
    let made = crate::world::create_made(&campaign, "Ash", &WorldType::NPC, "").unwrap();
    let ash = made.relative.clone();
    assert_eq!(ash, "NPCs/Ash.md");
    desk.files.record(&campaign, made, None);
    desk.put(&night, &played("Ash"));
    desk.load();
    let uses = format!("{night} links to this note. Remove the link first.");
    assert_eq!(desk.undo_file_act("Undo create").unwrap_err(), uses);
    assert!(desk.exists(&ash));
    desk.put(&night, &played("Nobody"));
    desk.load();
    // No draft or file mentions Ash now. Only Undo of a discarded roster needs the ID.
    let texts = desk.reader.texts().clone();
    let saved = desk.read(&ash);
    let id = desk.item(&ash).entry.id;
    let held = "“Undo discard of Patrol” can restore a removed row that uses this creature.";
    texts.set_rosters([(id, held.into())].into());
    assert_eq!(desk.undo_file_act("Undo create").unwrap_err(), held);
    assert_eq!(desk.read(&ash), saved);
    texts.set_rosters(Default::default());
    desk.undo_file_act("Undo create").unwrap();
    assert!(!desk.exists(&ash));
    // So does Delete when the path is only in unsaved words.
    texts.set_drafts(vec![DraftUse::in_file(night.clone(), played("Hob"))]);
    desk.files.delete(&note, false);
    let waits = format!("{night} has unsaved words. Save or discard them first.");
    assert_eq!(desk.file_error(), waits);
    assert!(desk.exists(HOB));
    texts.set_drafts(Vec::new());
    desk.files.delete(&note, false);
    assert!(!desk.exists(HOB));
    desk.undo_file().unwrap();
    desk.put(&night, &played("Hob"));
    desk.load();
    desk.files.delete(&note, true);
    assert!(!desk.exists(HOB));
    let deleted = desk.read(&night);
    assert_ne!(deleted, played("Hob"));
    desk.put(&marker, &other_campaign());
    assert!(
        desk.undo_file().is_err(),
        "Delete Undo wrote another campaign's Session"
    );
    assert_eq!(desk.read(&night), deleted);
    assert!(!desk.exists(HOB));
    fs::remove_file(&marker).unwrap();
    desk.undo_file().unwrap();
    assert_eq!(desk.read(&night), played("Hob"));
}

/// The new name can lead to another file from there, so the link says the path.
#[test]
fn each_changed_link_leads_to_the_note_after_a_rename() {
    let ferry = "[scout][h], [[Hob|him]], [[Hob|Agent `H`]], [[Hob|Hob]], [Hob](Hob.md#Log), [smith](<splat-note:Hob#Log>) and [[../NPCs/Hob]]. Copy \\[[Hob]], read [more](<Hob.md#About [[Hob]]>).\n\n[h]: Hob.md\n";
    let camp = "[in](Hob.md)\n";
    let mut desk = Desk::hob(&[
        ("Routes/Rook.md", "Another.\n"),
        ("Routes/Ferry.md", ferry),
        ("Camps/Rook.md", "Another.\n"),
        ("Camps/NPCs/Rook.md", "Another.\n"),
        ("Camps/Night.md", camp),
    ]);
    desk.rename(HOB, "Rook", false).unwrap();
    let new = "NPCs/Rook.md";
    assert_eq!(
        desk.read("Routes/Ferry.md"),
        "[scout][h], [[NPCs/Rook|him]], [[NPCs/Rook|Agent `H`]], [[NPCs/Rook|Rook]], [Rook](NPCs/Rook.md#Log), [smith](<splat-note:NPCs/Rook#Log>) and [[../NPCs/Rook]]. Copy \\[[Hob]], read [more](<NPCs/Rook.md#About [[Hob]]>).\n\n[h]: NPCs/Rook.md\n"
    );
    // From this folder each way to say it leads to another note.
    assert_eq!(desk.read("Camps/Night.md"), camp);
    let kept = desk.kept_files();
    assert!(
        kept.len() == 1 && kept[0].starts_with("Kept Camps/Night.md: "),
        "{kept:?}"
    );
    desk.load();
    let at = desk.index.at_path(new).unwrap();
    let from = NoteFile::new(Uuid::nil(), "Routes/Ferry.md");
    for link in ["NPCs/Rook", "../NPCs/Rook"] {
        let go = desk.index.resolve_link(link, Some(&from));
        assert!(matches!(go, Go::Item(to, _) if to == at), "{link}");
    }
    let go = desk.index.relative_link("NPCs/Rook.md#Log", Some(&from));
    assert_eq!(go, Some(RelativeLink::Note(at, "#Log".into())));
    // A link to another note leads to this one after the rename: the result names its file.
    let crew = "NPCs/Crew.md";
    let mut desk = Desk::hob(&[("Places/Rook.md", "Another.\n"), (crew, "[it](Rook.md)\n")]);
    desk.rename(HOB, "Rook", false).unwrap();
    assert_eq!(desk.read(crew), "[it](Rook.md)\n");
    assert_eq!(
        desk.kept_files(),
        [format!(
            "Kept {crew}: “Rook.md” led to Places/Rook.md, and now it leads to {new}."
        )]
    );
    desk.undo_file().unwrap();
    assert_eq!(desk.read(crew), "[it](Rook.md)\n", "the DM's link stays");
    // The same when only the title of the other note is the name.
    let captain = typed(9, "Rook", "splat_type: npc", "");
    let mut desk = Desk::hob(&[("Places/Captain.md", &captain), (crew, "[it](Rook.md)\n")]);
    desk.rename(HOB, "Rook", false).unwrap();
    let kept = desk.kept_files();
    let led =
        format!("Kept {crew}: “Rook.md” led to Places/Captain.md, and now it leads to {new}.");
    assert!(kept.contains(&led), "{kept:?}");
    // The space needs `<…>`, which the `>` of the folder would end.
    let map = "[x](splat-note:a>b/Hob)\n";
    let gate = typed(9, "Red Rook", "splat_type: location", "");
    let mut desk = Desk::new(&[("a>b/Hob.md", &gate), ("Map.md", map)]);
    desk.files.rename_file(&desk.note("a>b/Hob.md"));
    assert!(desk.exists("a>b/Red Rook.md"));
    assert_eq!(desk.read("Map.md"), map);
    let kept = desk.kept_files();
    assert!(
        kept.len() == 1 && kept[0].starts_with("Kept Map.md: "),
        "{kept:?}"
    );
}

#[test]
fn a_rename_and_its_undo_wait_for_unsaved_words_in_each_file_that_they_write() {
    let board = r#"{"nodes":[{"type":"text","id":"a","x":0,"y":0,"width":9,"height":9,"text":"[[Hob]]"}],"edges":[]}"#;
    let book = "---\ntimeline_version: 3\n---\n- Travel: [[Hob]] ^road\n";
    let files = [
        ("Sessions/12.md", "Met [[Hob]].\n"),
        ("Sessions/Timeline.md", book),
        ("Canvases/Map.canvas", board),
    ];
    let mut desk = Desk::hob(&files);
    let texts = desk.reader.texts().clone();
    let id = desk.item(HOB).entry.id;
    texts.set_drafts(vec![DraftUse::of(Some(&desk.index), Some(id), "")]);
    assert!(
        !texts.waits(desk.campaign().id, HOB),
        "a proposed link only needs the note’s identity"
    );
    let scene = |session, words: &str| DraftUse {
        part: texts::DraftPart::Scene {
            id: Uuid::from_u128(session),
            label: format!("“{words}” in Session {session}"),
        },
        ..DraftUse::in_file(format!("Sessions/{session}.md"), words.into())
    };
    desk.put("Sessions/13.md", "Nothing planned.\n");
    let waits = |desk: &mut Desk,
                 name: &str,
                 action: &str,
                 act: &dyn Fn(&mut Desk) -> Result<(), String>| {
        let edits = files.map(|(path, _)| DraftUse::in_file(path.into(), "Not saved".into()));
        for draft in edits.into_iter().chain([
            DraftUse::in_file("Sessions/12.md".into(), String::new()),
            scene(12, "Cross the bridge"),
            scene(13, &format!("[[{name}]]")),
            scene(13, &format!("Meet [the guard](../NPCs/{name}.md)")),
            scene(13, &format!("![[../NPCs/{name}#Log]]")),
        ]) {
            let before = files.map(|(path, _)| desk.read(path));
            let path = draft.path.clone();
            let target = format!("NPCs/{name}.md");
            let original = desk.read(&target);
            let expected = match &draft.part {
                texts::DraftPart::Scene { label, .. } if path == "Sessions/12.md" => format!(
                    "To change {target}, Splat must also change the session file for the unfinished scene {label} ({path}). Open Scene and add the scene to the plan or clear the field, then try {action} again."
                ),
                texts::DraftPart::Scene { label, .. } => format!(
                    "{target} stays because the unfinished scene {label} ({path}) links to it. Remove the link in Scene, then try {action} again."
                ),
                _ => format!("{path} has unsaved words. Save or discard them first."),
            };
            texts.set_drafts(vec![draft]);
            let refused = act(desk).expect_err("a rename must wait even for a cleared file");
            assert_eq!(refused, expected);
            assert_eq!(desk.read(&target), original);
            assert_eq!(desk.read("Sessions/13.md"), "Nothing planned.\n");
            assert!(texts.waits(desk.campaign().id, &path));
            assert_eq!(files.map(|(path, _)| desk.read(path)), before);
        }
        texts.set_drafts(vec![scene(13, name)]);
        act(desk).expect("a plain name in a scene is not a link");
    };
    waits(&mut desk, "Hob", "Rename", &|desk| {
        desk.rename(HOB, "Rook", false)
    });
    assert!(
        files
            .iter()
            .all(|(path, _)| desk.read(path).contains("[[Rook]]"))
    );
    desk.put("Canvases/Game.md", &other_campaign());
    let before = files.map(|(path, _)| desk.read(path));
    let refused = desk.undo_file();
    assert_eq!(
        files.map(|(path, _)| desk.read(path)),
        before,
        "the canvas now belongs to another campaign"
    );
    assert!(desk.exists("NPCs/Rook.md"));
    assert!(refused.is_err_and(|why| why.contains("Canvases/Map.canvas")));
    fs::remove_file(desk.dir.path().join("Canvases/Game.md")).unwrap();
    waits(&mut desk, "Rook", "Undo", &|desk| desk.undo_file());
    assert_eq!(
        files.map(|(path, _)| desk.read(path)),
        files.map(|(_, words)| words.to_owned())
    );
    desk.load();
    let note = desk.note(HOB);
    texts.set_drafts(vec![scene(13, "[[Hob]]")]);
    let redo = desk.files.acts.next(true).unwrap().id;
    let why = desk.key_file(true).expect("the link also blocks Redo");
    assert_eq!(
        why,
        "NPCs/Hob.md stays because the unfinished scene “[[Hob]]” in Session 13 (Sessions/13.md) links to it. Remove the link in Scene, then try Redo again. You can also copy the text from Recent actions."
    );
    assert_eq!(desk.files.acts.refused_redo().unwrap().id, redo);
    let (id, _, copy, _) = desk.files.acts.copies().next().unwrap();
    assert_eq!((id, copy.as_ref()), (redo, "Rook"));
    assert_eq!(
        files.map(|(path, _)| desk.read(path)),
        files.map(|(_, words)| words)
    );
    texts.set_drafts(Vec::new());
    desk.undo_act(redo).unwrap();
    desk.load();
    assert!(!desk.exists(HOB) && desk.exists("NPCs/Rook.md"));
    assert_eq!(desk.read("Sessions/12.md"), "Met [[Rook]].\n");
    desk.undo_file().unwrap();
    desk.load();
    assert_eq!(
        files.map(|(path, _)| desk.read(path)),
        files.map(|(_, words)| words)
    );
    texts.set_drafts(vec![scene(13, "[[Hob]]")]);
    desk.files.delete(&note, true);
    assert!(desk.exists(HOB), "the scene links to the note");
    assert_eq!(
        desk.file_error(),
        "NPCs/Hob.md stays because the unfinished scene “[[Hob]]” in Session 13 (Sessions/13.md) links to it. Remove the link in Scene, then try Delete again."
    );
    assert_eq!(desk.read("Sessions/13.md"), "Nothing planned.\n");
    texts.set_drafts(vec![scene(13, "Hob")]);
    desk.files.delete(&note, true);
    assert!(!desk.exists(HOB), "the scene only says the name");
    let kept = desk.read("Sessions/12.md");
    texts.set_drafts(vec![scene(12, "Meet at dusk")]);
    let why = desk
        .undo_file()
        .expect_err("Undo would touch the scene’s session file");
    assert!(
        why.contains("unfinished scene “Meet at dusk” in Session 12 (Sessions/12.md)")
            && why.ends_with("try Undo again."),
        "{why}"
    );
    assert!(!desk.exists(HOB));
    assert_eq!(desk.read("Sessions/12.md"), kept);
    texts.set_drafts(Vec::new());
    desk.undo_file().unwrap();
    assert_eq!(desk.read("Sessions/12.md"), files[0].1);
}

/// The quotes of a property and of a list end at the apostrophe of the new name, and its comma
/// makes two items of one.
#[test]
fn a_timeline_that_would_not_read_with_the_new_name_stays() {
    let book = "Sessions/Timeline.md";
    let file = |home: &str, field: &str| {
        format!(
            "---\ntimeline_version: 3\n{home}---\n- Travel: [[Hob]] ^road\n  - Guide: [[Hob]]\n{field}"
        )
    };
    for (home, field, name) in [
        // The two marks of code stand in two values, so they hide no link.
        ("say: a ` b\nhome: '[[Hob]]'\nby: c ` d\n", "", "Rook's"),
        ("", "  - NPCs: ['[[Hob]]', '[[Ada]]']\n", "Rook's"),
        (
            "",
            "  - Watches: [['[[Ada]]', '[[Hob]]'], ['[[Fern]]', '[[Lee]]']]\n",
            "Rook's",
        ),
        (
            "",
            "  - Escorts: {guide: [[Hob]], scout: [[Ada]]}\n",
            "Rook, the Red",
        ),
    ] {
        let words = &*file(home, field);
        let mut desk = Desk::hob(&[(book, words)]);
        desk.rename(HOB, name, false).unwrap();
        assert_eq!(desk.read(book), words);
        let kept = desk.kept_files();
        assert!(
            kept.len() == 1 && kept[0].starts_with(&format!("Kept {book}: ")),
            "{kept:?}"
        );
        desk.undo_file().unwrap();
        desk.load();
        desk.rename(HOB, "Rook", false).unwrap();
        assert_eq!(desk.read(book), words.replace("[[Hob]]", "[[Rook]]"));
    }
    // One link is a link, and not a list with another number of items. A check is text, and a key
    // can hold a link.
    let words = &*file(
        "",
        "  - Check at 6h: 3 · They meet: [[Hob]]\n  - Weather: By [[Hob]]: rain\n  - Scout: [[Hob]] # night watch\n",
    );
    let mut desk = Desk::hob(&[(book, words)]);
    desk.rename(HOB, "Rook, the Red", false).unwrap();
    assert_eq!(
        desk.read(book),
        words.replace("[[Hob]]", "[[Rook, the Red]]")
    );
    desk.undo_file().unwrap();
    assert_eq!(desk.read(book), words);
}

/// The path of a plain note is its id. The warning of its first rename does not stay beside the
/// second one.
#[test]
fn a_second_rename_of_a_plain_note_ends_the_first_warning() {
    // Splat cannot read these properties, so the rename leaves them and says so.
    let broken = "---\nsplat_id: [\nsplat_in: '[[Hob]]'\n---\nAlone.\n";
    let mut desk = Desk::new(&[(HOB, "Keeps the gate.\n"), ("Broken.md", broken)]);
    desk.rename(HOB, "Rook", false).unwrap();
    assert_eq!(desk.kept_files().len(), 1);
    desk.load();
    desk.rename("NPCs/Rook.md", "Vane", false).unwrap();
    let warnings = desk.files.acts.newest_first();
    let warnings = warnings.filter(|act| act.words.starts_with("Kept "));
    let words: Vec<_> = warnings.map(|act| act.words.clone()).collect();
    assert_eq!(words, Vec::<String>::new());
}

/// Another rename, an outside edit and a new link came since. The Undo takes back its own links.
#[test]
fn an_undo_of_a_rename_keeps_what_came_since_in_the_same_files() {
    let book = "---\ntimeline_version: 3\n---\n- Travel: [[Hob]] meets [[Ash]] ^road\n";
    let fields = "  - Check at 6h: 3 · They meet [[NPCs/Hob|Hob]]\n  - Check at 9h: '4 · By [[NPCs/Hob|Hob]]'\n  - Guide: [[NPCs/Hob|Hob]] # by night\n";
    let book = &*format!("{book}{fields}");
    let early = "[[Rook]] is a name for later.\n";
    let map = "Canvases/Map.canvas";
    let board = |file: &str, x: u8| {
        format!(
            r#"{{"nodes":[{{"id":"a","type":"file","file":"{file}","x":{x},"y":0,"width":9,"height":9}}],"edges":[]}}"#
        )
    };
    for note in [&*hob(), "Keeps the gate.\n"] {
        let mut desk = Desk::new(&[
            (HOB, note),
            ("NPCs/Ash.md", "Alone.\n"),
            ("Sessions/Timeline.md", book),
            ("Early.md", early),
            ("Quay.md", "Ask [[Hob|him]] or `[[Rook]]`.\n"),
            ("Same.md", "[[Hob]]\r\n"),
            (
                "Words.md",
                "[[Hob|Rook]] by [[Ash]], or [Rook](NPCs/Hob.md).\n\n[[Hob|Hob]] by [[Ash]], see [log](NPCs/Hob.md) and [Hob][h].\n\n[h]: NPCs/Hob.md\n",
            ),
            (
                "Swapped.md",
                "- [[Hob|Hob]], see [log](a.md)\n- [[Hob|Rook]], see [map](b.md)\n- [[Hob|Hob]], see [[Log]]\n- [[Hob|Rook]], see [[Map]]\n- [[Hob|Hob]], see [x](NPCs/Hob.md#1)\n- [[Hob|Rook]], see [x](NPCs/Hob.md#2)\n",
            ),
            (
                "New.md",
                "- [[Hob|Hob]], see [log](a.md)\n- [[Hob|Rook]], see [map](b.md)\n",
            ),
            (
                "More.md",
                "- [[Hob|Hob]], see [log](a.md)\n- [[Hob|Rook]], see [map](b.md)\n",
            ),
            ("Only.md", "[[Hob|Hob]], see [log](a.md)\n"),
            ("Ways.md", "- [[Hob|Hob]]\n- [[NPCs/Hob|Rook]]\n"),
            ("Cut.md", "Old [[Hob]].\n"),
            ("Gone.md", "Old [[Hob]].\n"),
            (map, &board(HOB, 1)),
        ]);
        let id = desk.note(HOB).id;
        desk.rename(HOB, "Rook", false).unwrap();
        desk.load();
        desk.rename("NPCs/Ash.md", "Elm", false).unwrap();
        desk.put(
            "Quay.md",
            "Rain. Ask [[Rook|him]] or `[[Rook]]`, by [here](NPCs/Rook.md).\n",
        );
        desk.put("Only.md", "[[Rook|Rook]], see [ledger](c.md)\n");
        // Lines that differ only in how they name the note.
        desk.put("Ways.md", "- [[NPCs/Rook|Rook]]\n- [[Rook|Rook]]\n");
        desk.put("Cut.md", "Old.\n");
        // The paragraphs changed places, and one came between them.
        desk.put(
            "Words.md",
            "[[Rook|Rook]] by [[Elm]], see [log](NPCs/Rook.md) and [Rook][h].\n\n[[Rook|Rook]] stays.\n\n[[Rook|Rook]] by [[Elm]], or [Rook](NPCs/Rook.md).\n\n[h]: NPCs/Rook.md\n",
        );
        // Lines that differ only in another link.
        desk.put(
            "Swapped.md",
            "- [[Rook|Rook]], see [map](b.md)\n- [[Rook|Rook]], see [log](a.md)\n- [[Rook|Rook]], see [[Map]]\n- [[Rook|Rook]], see [[Log]]\n- [[Rook|Rook]], see [x](NPCs/Rook.md#2)\n- [[Rook|Rook]], see [x](NPCs/Rook.md#1)\n",
        );
        desk.put(
            "New.md",
            "- [[Rook|Rook]], see [map](b.md)\n- [[Rook|Rook]], see [ledger](c.md)\n",
        );
        desk.put(
            "More.md",
            "- [[Rook|Rook]], see [log](a.md)\n- [[Rook|Rook]], see [map](b.md)\n- [[Rook|Rook]], see [ledger](c.md)\n",
        );
        desk.put(map, &board("NPCs/Rook.md", 5));
        fs::remove_file(desk.dir.path().join("Gone.md")).unwrap();
        desk.put("Plain.md", "---\nguide: Rook\n---\n");
        desk.load();
        desk.undo_file_act("Undo rename Rook").unwrap();
        assert_eq!(
            (desk.read(HOB), desk.exists("NPCs/Rook.md")),
            (note.into(), false)
        );
        assert_eq!(
            desk.read("Sessions/Timeline.md"),
            book.replace("[[Ash]]", "[[Elm]]")
        );
        assert_eq!(
            desk.read("Quay.md"),
            "Rain. Ask [[Hob|him]] or `[[Rook]]`, by [here](NPCs/Hob.md).\n"
        );
        assert_eq!(
            desk.read("Words.md"),
            "[[Hob|Rook]] by [[Elm]], see [log](NPCs/Hob.md) and [Rook][h].\n\n[[Hob|Rook]] stays.\n\n[[Hob|Rook]] by [[Elm]], or [Rook](NPCs/Hob.md).\n\n[h]: NPCs/Hob.md\n",
            "each line changed since, so its words stay"
        );
        assert_eq!(
            desk.read("Swapped.md"),
            "- [[Hob|Rook]], see [map](b.md)\n- [[Hob|Hob]], see [log](a.md)\n- [[Hob|Rook]], see [[Map]]\n- [[Hob|Hob]], see [[Log]]\n- [[Hob|Rook]], see [x](NPCs/Hob.md#2)\n- [[Hob|Hob]], see [x](NPCs/Hob.md#1)\n",
            "each line keeps its words in another place"
        );
        assert_eq!(
            desk.read("New.md"),
            "- [[Hob|Rook]], see [map](b.md)\n- [[Hob|Rook]], see [ledger](c.md)\n",
            "the DM wrote the new line"
        );
        assert_eq!(
            desk.read("More.md"),
            "- [[Hob|Hob]], see [log](a.md)\n- [[Hob|Rook]], see [map](b.md)\n- [[Hob|Rook]], see [ledger](c.md)\n",
            "a new line does not change the others"
        );
        assert_eq!(
            desk.read("Only.md"),
            "[[Hob|Rook]], see [ledger](c.md)\n",
            "the DM wrote the line that is there now"
        );
        assert_eq!(
            desk.read("Ways.md"),
            "- [[NPCs/Hob|Rook]]\n- [[Hob|Hob]]\n",
            "each line keeps its own words"
        );
        assert_eq!(desk.read(map), board(HOB, 5), "the card moved since");
        assert_eq!(desk.read("Same.md"), "[[Hob]]\r\n");
        assert_eq!(
            (desk.read("Early.md"), desk.read("Cut.md")),
            (early.into(), "Old.\n".into())
        );
        assert!(!desk.exists("Gone.md"));
        // The words about the files that stay are on the note that came back, also after a reload.
        desk.load();
        let act = desk.files.acts.newest_first().next().unwrap();
        assert!(
            desk.files.shows_act(&act.object, Some(id), false),
            "{}",
            act.words
        );
        let kept = desk.kept_files();
        assert_eq!(kept.len(), 6, "{kept:?}");
        for part in [
            "Kept Cut.md: ",
            "Kept Early.md: It still links to Rook.",
            "Kept Plain.md: ",
            "Kept New.md: A link there still shows the new name",
            "Kept Only.md: A link there still shows the new name",
            "Kept Words.md: A link there still shows the new name",
        ] {
            assert!(kept.iter().any(|line| line.starts_with(part)), "{kept:?}");
        }
        assert!(desk.undo_file_act("Undo rename Elm").is_ok());
        assert_eq!(desk.read("Sessions/Timeline.md"), book);
    }
    // In the Timeline too, the line of a check or of an own field decides for its link. `since`: the
    // words that the DM changes after the rename.
    let (path, more) = ("Sessions/Timeline.md", "- Long rest ^rest\n");
    let guide = "  - Guide: [[NPCs/Hob|Hob]]\n";
    let check = "  - Check at 6h: 3 · They meet [[NPCs/Hob|Hob]]\n";
    let quoted = "  - Guide: '[[NPCs/Hob|Hob]]'\n";
    let both = "  - Guide: [[NPCs/Rook|Rook]]\n  - Scout: [[NPCs/Rook|Rook]]\n";
    let again = "  - Guide: [[NPCs/Hob|Hob]]\n  - Scout: [[NPCs/Hob|Rook]]\n";
    for (line, name, since, back, stays) in [
        (
            guide,
            "Rook",
            ["- Guide:", "- Scout:"],
            "  - Scout: [[NPCs/Hob|Rook]]\n",
            true,
        ),
        (
            check,
            "Rook",
            ["6h", "8h"],
            "  - Check at 8h: 3 · They meet [[NPCs/Hob|Rook]]\n",
            true,
        ),
        (
            quoted,
            "Rook's",
            ["", ""],
            "  - Guide: \"[[NPCs/Hob|Hob]]\"\n",
            false,
        ),
        (
            guide,
            "Rook",
            ["  - Guide: [[NPCs/Rook|Rook]]\n", both],
            again,
            false,
        ),
    ] {
        // The first event has no id, so the rename writes one at the end of its line.
        let text = |line: &str, id: &str| {
            format!("---\ntimeline_version: 3\n---\n- Travel: By [[NPCs/Hob|Hob]]{id}\n{line}")
        };
        let mut desk = Desk::hob(&[(path, &text(line, ""))]);
        desk.rename(HOB, name, false).unwrap();
        let now = desk.read(path);
        let first = now.lines().nth(3).unwrap();
        let id = &first[first.find(" ^").expect("the id")..];
        desk.put(path, &(now.replace(since[0], since[1]) + more));
        desk.load();
        desk.undo_file_act(&format!("Undo rename {name}")).unwrap();
        assert_eq!(desk.read(path), text(back, id) + more);
        // Without a file that stays, the Undo leaves no act.
        let kept = if desk.files.acts.newest_first().next().is_some() {
            desk.kept_files()
        } else {
            Vec::new()
        };
        let says = kept
            .iter()
            .any(|line| line.contains("still shows the new name"));
        assert_eq!((says, kept.len()), (stays, usize::from(stays)), "{kept:?}");
    }
}

/// `Written::back` decides each row by what the file holds now and by where its links lead.
#[test]
fn an_undo_of_a_rename_gives_each_file_one_answer() {
    enum Since {
        Nothing,
        Words(&'static str),
        Gone,
        /// Another rename wrote the file, and its Undo took that back.
        Again,
        /// A place got the new name too, so the short link leads to two notes.
        Twice,
        /// A sync brought a note with the new name to the folder of the file.
        Synced(&'static str),
        /// That note was there before the rename.
        Beside(&'static str),
    }
    use Since::*;
    let earlier = Some("Before the rename, it had a link with the new name too.");
    let changed = Some("");
    let left = Some("It still links to Rook.");
    let (note, map) = ("Routes/Ferry.md", "Canvases/Map.canvas");
    let cards = |moved: u8, [a, b]: [&str; 2]| -> &'static str {
        let card = |id: &str, file: &str| {
            format!(
                r#"{{"id":"{id}","type":"file","file":"{file}","x":{moved},"y":0,"width":9,"height":9}}"#
            )
        };
        let nodes = [card("a", a), card("b", b)].join(",");
        format!(r#"{{"nodes":[{nodes}],"edges":[]}}"#).leak()
    };
    let rook = "NPCs/Rook.md";
    // The file, its words before the rename, what came since, whether another note has the old
    // name now, the words after the Undo, and why the result names the file.
    let rows = [
        (
            note,
            "[[hob]], [him](Hob.md).\n",
            Nothing,
            false,
            "[[hob]], [him](Hob.md).\n",
            None,
        ),
        (
            note,
            "[[hob]]. [[Rook]].\n",
            Nothing,
            false,
            "[[hob]]. [[Rook]].\n",
            None,
        ),
        // The exact words would lead to the other note.
        (
            note,
            "[him](Hob.md).\n",
            Nothing,
            true,
            "[him](NPCs/Hob.md).\n",
            None,
        ),
        (note, "[[hob]].\n", Nothing, true, "[[NPCs/Hob]].\n", None),
        (
            note,
            "[[NPCs/hob]].\n",
            Nothing,
            true,
            "[[NPCs/hob]].\n",
            None,
        ),
        (
            note,
            "---\nguide: '[[hob]]'\n---\n",
            Nothing,
            true,
            "---\nguide: '[[NPCs/Hob]]'\n---\n",
            None,
        ),
        (
            note,
            "[[hob]]. [[Rook]].\n",
            Nothing,
            true,
            "[[Rook]]. [[Rook]].\n",
            earlier,
        ),
        (
            note,
            "[[hob]].\n",
            Words("Rain. [[Rook]].\n"),
            false,
            "Rain. [[Hob]].\n",
            None,
        ),
        (
            note,
            "[[hob]].\n",
            Words("Rain. [[Rook]].\n"),
            true,
            "Rain. [[NPCs/Hob]].\n",
            None,
        ),
        (
            note,
            "[[hob]].\n",
            Words("Rain.\n"),
            false,
            "Rain.\n",
            changed,
        ),
        // Splat cannot tell the links of the rename from the others.
        (
            note,
            "[[Hob]] guards. [[Rook]] is a tavern.\n",
            Words("[[Rook]] guards. [[Rook]] is a tavern. Rain.\n"),
            false,
            "[[Rook]] guards. [[Rook]] is a tavern. Rain.\n",
            earlier,
        ),
        (
            note,
            "[[Hob]]. [later](../NPCs/Rook.md)\n",
            Words("[[Rook]]. [later](../NPCs/Rook.md) Rain.\n"),
            false,
            "[[Rook]]. [later](../NPCs/Rook.md) Rain.\n",
            earlier,
        ),
        (
            map,
            cards(1, [HOB, rook]),
            Words(cards(5, [rook, rook])),
            false,
            cards(5, [rook, rook]),
            earlier,
        ),
        (
            map,
            cards(1, [HOB, "a.png"]),
            Words(cards(5, [rook, "a.png"])),
            false,
            cards(5, [HOB, "a.png"]),
            None,
        ),
        // One link of the rename goes back, and the other leads to the place now.
        (
            note,
            "[[Hob]] guards [[Quay]]. See [[NPCs/Hob#Log|his log]].\n",
            Twice,
            false,
            "[[Rook]] guards [[Places/Rook]]. See [[NPCs/Hob#Log|his log]].\n",
            left,
        ),
        (
            note,
            "[[hob]] by [[Quay]].\n",
            Twice,
            true,
            "[[Rook]] by [[Places/Rook]].\n",
            left,
        ),
        // A link of the rename in other words is the same link.
        (
            note,
            "[guard](Hob.md) and [[NPCs/Hob#Log|his log]].\n",
            Synced("[guard](Rook.md#Log) and [[NPCs/Rook#Log|his log]].\n"),
            false,
            "[guard](Rook.md#Log) and [[NPCs/Hob#Log|his log]].\n",
            left,
        ),
        (
            note,
            "[guard](Hob.md) and [[NPCs/Hob#Log|his log]].\n",
            Synced("[guard](<Rook.md#Log>) and [[NPCs/Rook#Log|his log]].\n"),
            false,
            "[guard](<Rook.md#Log>) and [[NPCs/Hob#Log|his log]].\n",
            left,
        ),
        (
            note,
            "[[Hob]] and [[NPCs/Hob#Log|his log]].\n",
            Synced("[[rook#Log]] and [[NPCs/Rook#Log|his log]].\n"),
            false,
            "[[rook#Log]] and [[NPCs/Hob#Log|his log]].\n",
            left,
        ),
        // A dead link with the new name was there before the rename, and one more came since.
        (
            note,
            "[[NPCs/Hob#Log|his log]]. [later](Rook.md)\n",
            Synced("[[NPCs/Rook#Log|his log]]. [later](Rook.md) [guard](Rook.md#Log)\n"),
            false,
            "[[NPCs/Hob#Log|his log]]. [later](Rook.md) [guard](Rook.md#Log)\n",
            left,
        ),
        // The other note was there before the rename. The file has a link with the new name.
        (
            note,
            "[[Hob]]. [later](Rook.md)\n",
            Beside("[[NPCs/Rook]]. [later](Rook.md) Rain.\n"),
            false,
            "[[NPCs/Hob]]. [later](Rook.md) Rain.\n",
            left,
        ),
        // A card names the whole path of its file, so this one is of a note in the main folder.
        (
            map,
            cards(1, [HOB, "Rook.md"]),
            Words(cards(5, [rook, "Rook.md"])),
            false,
            cards(5, [HOB, "Rook.md"]),
            None,
        ),
        (note, "[[Hob]].\n", Gone, false, "", None),
        (
            note,
            "[[hob]] meets [[Ash]].\n",
            Again,
            false,
            "[[hob]] meets [[Ash]].\n",
            None,
        ),
        (
            note,
            "[[hob]] meets [[Ash]].\n",
            Again,
            true,
            "[[NPCs/Hob]] meets [[Ash]].\n",
            None,
        ),
    ];
    for (path, before, since, taken, after, why) in rows {
        let case = format!("{path}: {before}");
        let quay = "Places/Quay.md";
        let mut desk = Desk::hob(&[
            ("NPCs/Ash.md", "Alone.\n"),
            (quay, "Wet.\n"),
            (path, before),
        ]);
        let other = "Routes/Rook.md";
        if let Beside(_) = since {
            desk.put(other, "Another Rook.\n");
            desk.load();
        }
        desk.rename(HOB, "Rook", false).unwrap();
        assert_ne!(desk.read(path), before, "the rename wrote {case}");
        let rename = desk.files.acts.newest_first().next().unwrap().id;
        match since {
            Nothing => {}
            Words(words) | Beside(words) => desk.put(path, words),
            Synced(words) => {
                desk.put(path, words);
                desk.put(other, "Another Rook.\n");
            }
            Gone => fs::remove_file(desk.dir.path().join(path)).unwrap(),
            Again => {
                desk.load();
                let words = desk.read(path);
                desk.rename("NPCs/Ash.md", "Elm", false).unwrap();
                assert_eq!(
                    desk.read(path),
                    words.replace("[[Ash]]", "[[Elm]]"),
                    "{case}"
                );
                desk.load();
                desk.undo_file_act("Undo rename Elm").unwrap();
                assert_eq!(desk.read(path), words, "{case}");
            }
            Twice => {
                desk.load();
                desk.rename(quay, "Rook", false).unwrap();
            }
        }
        if taken {
            desk.put("Routes/Hob.md", "Another Hob.\n");
        }
        desk.load();
        desk.undo_act(rename).unwrap();
        assert_eq!(desk.read(HOB), hob(), "{case}");
        match after {
            "" => assert!(!desk.exists(path), "{case}"),
            after => assert_eq!(desk.read(path), after, "{case}"),
        }
        let acts = desk.files.acts.newest_first();
        let said = acts
            .map(|act| act.words.clone())
            .find(|words| words.starts_with("Kept "));
        match why {
            None => assert_eq!(said, None, "{case}"),
            Some(why) => {
                if why.starts_with("It still") {
                    desk.load();
                    let from = crate::lookup::NoteFile::new(Uuid::nil(), path);
                    let file = |at: usize| desk.index.items[at].entry.path.clone();
                    let leads = |link: &str| match desk.index.resolve_link(link, Some(&from)) {
                        Go::Item(at, _) => file(at),
                        _ => String::new(),
                    };
                    let other = match desk.exists(other) {
                        true => other,
                        false => "Places/Rook.md",
                    };
                    assert_eq!(leads("NPCs/Hob#Log"), HOB, "{case}");
                    let links = after.split("](").skip(1);
                    let links = links.map(|rest| rest.split(')').next().unwrap());
                    let markdown: Vec<_> = links.map(|to| to.trim_matches(['<', '>'])).collect();
                    for to in &markdown {
                        let lead = desk.index.relative_link(to, Some(&from));
                        let Some(crate::lookup::RelativeLink::Note(at, _)) = lead else {
                            panic!("{case} {to} leads to no note");
                        };
                        assert_eq!(file(at), other, "{case} {to}");
                    }
                    if markdown.is_empty() {
                        assert_eq!(leads("Rook"), other, "{case}");
                    }
                }
                let said = said.unwrap_or_default();
                assert!(
                    said.starts_with(&format!("Kept {path}: {why}")),
                    "{case} {said}"
                );
            }
        }
    }
}

#[test]
fn a_rename_names_a_session_folder_that_is_missing() {
    let gone = tempfile::tempdir().unwrap().path().join("Sessions");
    let gone = gone.to_string_lossy();
    let folder = format!("splat_session_folder: '{gone}'\n");
    let mut desk = Desk::hob(&[("Campaign.md", &campaign_note(&folder))]);
    desk.rename(HOB, "Rook", false).unwrap();
    let kept = desk.kept_files();
    assert!(
        kept.len() == 1 && kept[0].starts_with(&format!("Kept {gone}: ")),
        "{kept:?}"
    );
}

#[test]
fn a_plain_note_from_the_link_picker_skips_the_folder() {
    use splat::content::work::{EntryWork, entry_work_done, folders_walked};
    let work = [128, 1024].map(|count| {
        let mut desk = Desk::new(&[("Campaign.md", &campaign_note(""))]);
        for n in 0..count {
            desk.put(&format!("Notes/Town {n}.md"), "The town.\n");
        }
        desk.load();
        assert_eq!(desk.index.world_pages().len(), count);
        let campaign = desk.campaign();
        let index = Some(desk.index.as_ref());
        let kind = &WorldType::NONE;
        let notes = || entry_work_done()[EntryWork::FolderNote as usize];
        let start = (folders_walked(), notes());
        // The picker plans the link, inserts it in the editor, then makes the note.
        let path = planned_entry(&campaign, index, "Oren Vale", kind).unwrap();
        let made = create_placed(&campaign, index, None, "Oren Vale", kind, "").unwrap();
        assert_eq!(path, "Notes/Oren Vale.md");
        assert_eq!(made.relative, path);
        assert_eq!(desk.read(&path), "# Oren Vale\n");
        (folders_walked() - start.0, notes() - start.1)
    });
    assert_eq!(work, [(0, 0); 2], "folder walks and notes read");
}

#[test]
fn a_new_note_takes_a_free_path_that_was_promised() {
    let place = "Locations/Gate.md";
    let mut desk = Desk::new(&NEAR);
    let campaign = desk.campaign();
    let npc = WorldType::NPC;
    let made = create_made(&campaign, "Ashori: Deepcut", &npc, "").unwrap();
    assert_eq!(made.relative, "NPCs/Ashori Deepcut.md");
    let text = desk.read(&made.relative);
    let entry = Entry::parse(&made.relative, &text).unwrap();
    assert_eq!(
        (entry.id, entry.name.as_str(), status(&entry)),
        (made.id, "Ashori: Deepcut", "alive")
    );
    assert!(
        text.ends_with("## Secrets\n\n## Background\n\n## Log\n"),
        "{text}"
    );
    for name in ["Ashori: Deepcut", " :: "] {
        assert!(create_made(&campaign, name, &npc, "").is_err());
    }
    assert_eq!(desk.read(&made.relative), text);
    let plain = create_made(&campaign, "Watch notes", &WorldType::NONE, "").unwrap();
    assert_eq!(plain.id, note_id("Notes/Watch notes.md"));
    assert_eq!(desk.read(&plain.relative), "# Watch notes\n");
    desk.put("Notes/Game.md", &other_campaign());
    let undo = unmake(&campaign, &plain);
    assert!(
        desk.exists(&plain.relative),
        "the picker must not remove another campaign’s note"
    );
    assert!(undo.is_err_and(|why| why.reason().contains(&plain.relative)));
    fs::remove_file(desk.dir.path().join("Notes/Game.md")).unwrap();
    // A template of a type fills in the campaign too. A word that Splat does not know stays.
    desk.put(
        "Sessions/Templates/Organization.md",
        "{{campaign}}, {{tale}}\n",
    );
    let guild = create_made(&campaign, "Ash Hand", &WorldType::ORGANIZATION, "").unwrap();
    let filled = format!("# Ash Hand\n\n{}, {{{{tale}}}}\n", campaign.name);
    let text = desk.read(&guild.relative);
    assert!(text.ends_with(&filled), "{text}");
    desk.load();
    let index = desk.index.clone();
    for bad in [
        ".hidden",
        "???",
        "/x",
        "../../oops",
        "Places/.secret/Ford",
        "Places/",
        "Sessions/Templates/Ford",
        "Sessions/Recordings/Ford",
        "Sessions/Timeline",
        "./Trackers",
        "Notes/Watch notes",
    ] {
        let path = new_entry_path(Some(&index), bad, &WorldType::NONE);
        assert!(entry_path_problem(&index, &path).is_some(), "{bad}");
        assert!(
            create_placed(&campaign, Some(&index), None, bad, &WorldType::NONE, "").is_err(),
            "{bad}"
        );
    }

    let other = other_campaign();
    desk.put("Old/Game.md", &other);
    let plain = &WorldType::NONE;
    let stale = planned_entry(&campaign, Some(&desk.index), "Old/Inn", plain);
    assert!(stale.is_err_and(|why| why.contains("Old/Inn.md")));
    desk.load();
    let path = "Old/Inn.md";
    let reason = entry_path_problem(&desk.index, path);
    assert!(
        reason
            .as_deref()
            .is_some_and(|why| why.contains("another campaign")),
        "{reason:?}"
    );
    for seen in [Some(desk.index.as_ref()), None] {
        let why =
            String::from(create_placed(&campaign, seen, None, "Old/Inn", plain, "").unwrap_err());
        assert!(why.contains(path) && !desk.exists(path), "{why}");
    }
    desk.put("Notes/Campaign.md", &other);
    let stale = Some(desk.index.as_ref());
    let made = create_placed(&campaign, stale, None, "Ford", plain, "");
    assert!(
        made.is_err() && !desk.exists("Notes/Ford.md"),
        "a campaign arrived after the last read"
    );
    let why = String::from(made.unwrap_err());
    assert!(
        why.contains("Notes/Campaign.md") && why.contains("Notes/Ford.md"),
        "{why}"
    );
    desk.load();
    assert!(planned_entry(&campaign, Some(&desk.index), "Ford", plain).is_err());
    fs::remove_file(campaign.path.join("Notes/Campaign.md")).unwrap();
    desk.load();
    assert_eq!(
        planned_entry(&campaign, Some(&desk.index), "Ford", plain).unwrap(),
        "Notes/Ford.md"
    );

    // The place of a kept form must still be that location when the note is saved.
    let gate = desk.item(place).entry.id;
    let picked = SuggestedPlace::picked(&index, gate).unwrap();
    let kept = serde_yaml_ng::to_value(&picked).unwrap();
    let kept: SuggestedPlace = serde_yaml_ng::from_value(kept).unwrap();
    // The campaign can have another name than when the index was read.
    let renamed = Campaign::local(campaign.id, "Renamed", &campaign.path);
    let save = |index: &ContentIndex| {
        create_placed(&renamed, Some(index), Some(&kept), "Nerava", &npc, "")
    };
    let original = desk.read(place);
    for changed in [
        original.replace("splat_type: location", "splat_type: faction"),
        original.replace(&gate.to_string(), &Uuid::from_u128(50).to_string()),
        original.replace(
            "splat_type: location",
            "splat_type: location\nsplat_in: '[[Gate]]'",
        ),
    ] {
        desk.put(place, &changed);
        assert!(save(&index).is_err(), "before the new read");
        desk.load();
        assert!(save(&desk.index).is_err(), "after it");
        assert!(!desk.exists("NPCs/Nerava.md"));
    }
    desk.put(place, &(original + "\nA guard arrives.\n"));
    let made = save(&index).unwrap();
    desk.load();
    assert_eq!(desk.index.place_of(made.id), desk.index.position(gate));

    // Undo of a new note: another NPC, a new link or other words in the file keep it.
    desk.files.record(&renamed, made, None);
    let path = "NPCs/Nerava.md";
    let written = desk.read(path);
    desk.put("Other.md", "---\nsource: '[[Nerava]]'\n---\n");
    assert!(desk.undo_file().unwrap_err().contains("Other.md"));
    fs::remove_file(desk.dir.path().join("Other.md")).unwrap();
    desk.put(path, &(written.clone() + "From Obsidian.\n"));
    assert!(desk.undo_file().is_err());
    assert!(desk.read(path).ends_with("From Obsidian.\n"));
    desk.put(path, &written.replace('\n', "\r\n"));
    // A package file that Splat cannot read is no file of the campaign.
    let folder = tempfile::tempdir().unwrap();
    let package = folder.path().join("mods");
    let package = crate::library::create_module(&package, "Mods", "mods").unwrap();
    fs::write(
        package.path.join("Torn.md"),
        "---\nsplat_schema: 2\nsplat_id: [\n---\n",
    )
    .unwrap();
    desk.index = Arc::new(ContentIndex::load(&[package], Some(&campaign)).unwrap());
    let faults = &desk.index.errors;
    assert!(
        faults
            .iter()
            .any(|fault| fault.starts_with("Mods / Torn.md: "))
    );
    (desk.files).follow(Some(&campaign), Some(&desk.index), true);
    desk.undo_file().unwrap();
    assert!(!desk.exists(path));

    let mut stat = note_entry("Creatures/Varra.md", "Varra", "A captain.".into());
    stat.kind = "creature".into();
    let made = make_npc_note(&campaign, None, &stat).unwrap();
    let npc = Entry::parse(&made.relative, &desk.read(&made.relative)).unwrap();
    assert_eq!(creature(&npc), Some(Reference::Id(stat.id)));
    assert!(make_npc_note(&campaign, None, &stat).is_err());

    // An editor takes the path or changes the session folder after the link was planned.
    let plain = &WorldType::NONE;
    let plan = |name| planned_entry(&campaign, Some(&index), name, plain).unwrap();
    let make = |name| create_placed(&campaign, Some(&index), None, name, plain, "");
    let path = plan("Ford");
    desk.put(&path, "An outside edit.\n");
    assert!(make("Ford").is_err());
    assert_eq!(desk.read(&path), "An outside edit.\n");
    let names = [
        "Nights/timeline",
        "Nights/Templates/Map",
        "Nights/Recordings/Day/Map",
    ];
    let paths = names.map(plan);
    fs::create_dir(campaign.path.join("Nights")).unwrap();
    desk.put("Game.md", &campaign_note("splat_session_folder: Nights\n"));
    for (name, path) in names.into_iter().zip(paths) {
        let why = String::from(make(name).unwrap_err());
        assert!(why.contains("is reserved") && !desk.exists(&path), "{why}");
    }
}

#[test]
fn two_files_with_one_id_are_two_notes_after_a_choice() {
    let copy = "NPCs/Hob copy.md";
    let mut desk = Desk::hob(&[(copy, &hob())]);
    let shelf = tempfile::tempdir().unwrap();
    let about = crate::library::note_text("Gate", "package", Some("gate"));
    outside::create(shelf.path().join("Package.md"), &about).unwrap();
    let packages = [crate::persistence::Module {
        id: crate::content_workspace::note_id(&about).unwrap(),
        name: "Gate".into(),
        path: shelf.path().to_owned(),
    }];
    desk.load_with_modules(&packages);
    let two = desk.index.duplicate_world[copy].clone();
    let twin = two.iter().find(|twin| twin.path() == copy).unwrap();
    // A link with a path names one file; a write to either file waits for the choice.
    for path in [HOB, copy] {
        let link = path.strip_suffix(".md").unwrap();
        let Go::Item(at, _) = desk.index.resolve_link(link, None) else {
            panic!("{link} names one file");
        };
        assert_eq!(desk.index.items[at].entry.path, path);
        let from = crate::lookup::NoteFile::new(Uuid::from_u128(1), path);
        let own = desk.index.resolve_link("#Log", Some(&from));
        assert!(matches!(own, Go::Own(_)), "a heading of its own file");
    }
    // The copy holds another note now: the repair writes nothing.
    let other = typed(8, "Sparrow", "splat_type: npc", "");
    desk.put(copy, &other);
    desk.reader.separate(twin, &packages);
    assert!(desk.reader.acts.refusal().is_some());
    assert_eq!(desk.read(copy), other);
    // A sync can keep the ID and change the words this action would replace.
    for changed in [
        hob().replace("Hob", "Corin"),
        hob().replace("# Hob", "# HOB"),
        hob().replace("splat_type:", "splat_key: gate:hob\nsplat_type:"),
    ] {
        desk.put(copy, &changed);
        desk.reader.separate(twin, &packages);
        assert_eq!(desk.read(copy), changed);
        assert!(desk.reader.acts.refusal().unwrap().contains(copy));
    }

    let later = hob().replace("calm", "calm # From a sync.") + "Later words.\n";
    desk.put(copy, &later);
    // Even the same number of copies can mean a different choice.
    let moved = "NPCs/Hob moved.md";
    fs::rename(desk.dir.path().join(HOB), desk.dir.path().join(moved)).unwrap();
    desk.reader.separate(twin, &packages);
    assert_eq!(desk.read(copy), later);
    assert!(desk.reader.acts.refusal().is_some());
    desk.put(HOB, &hob());
    desk.reader.separate(twin, &packages);
    assert_eq!(desk.read(copy), later, "a third copy needs another choice");
    fs::remove_file(desk.dir.path().join(moved)).unwrap();
    // The conflict is still open when sync adds a copy outside the campaign.
    let third = shelf.path().join("Arrival.md");
    outside::create(&third, hob()).unwrap();
    desk.reader.separate(twin, &packages);
    assert_eq!(desk.read(copy), later, "a package copy needs Library");
    assert!(desk.reader.acts.refusal().unwrap().contains("Arrival.md"));
    assert_eq!(fs::read_to_string(&third).unwrap(), hob());
    fs::remove_file(third).unwrap();
    desk.reader.separate(twin, &packages);
    let separated = desk.read(copy);
    assert_eq!(desk.read(HOB), hob());
    let entry = Entry::parse(copy, &separated).unwrap();
    assert_ne!(entry.id, Uuid::from_u128(1));
    assert_eq!(entry.name, "Hob copy");
    assert!(separated.contains("\n# Hob copy\n"));
    assert!(separated.contains("calm # From a sync."));
    assert!(separated.ends_with("Later words.\n"));
    desk.load();
    assert!(desk.index.duplicate_world.is_empty());
    // A path still names the separated file. A link by ID has only one target again.
    let from = NoteFile::new(Uuid::from_u128(7), "NPCs/Watch.md");
    let Go::Item(at, _) = desk.index.resolve_link("./Hob copy", Some(&from)) else {
        panic!("a relative path still opens the copy");
    };
    assert_eq!(desk.index.items[at].entry.id, entry.id);
    assert_eq!(
        desk.index.items[desk.index.one_file(Uuid::from_u128(1)).unwrap()]
            .entry
            .path,
        HOB
    );

    // A link to the new id keeps it.
    desk.put("Canvases/Map.canvas", &format!(r#"{{"nodes":[{{"type":"file","id":"a","x":0,"y":0,"width":240,"height":180,"file":"{copy}","splatNoteId":"{}"}}],"edges":[]}}"#, entry.id));
    assert!(desk.undo().is_err());
    assert_eq!(desk.read(copy), separated);
    fs::remove_file(desk.dir.path().join("Canvases/Map.canvas")).unwrap();

    // A roster saved after leaving the reader can hold the NPC ID separately
    // from its stat block. Undo must check the file even before the next read.
    desk.reader.clear();
    let patrol = "Encounters/Patrol.md";
    let encounter = |npc: Option<Uuid>| {
        let person = npc.map_or_else(String::new, |id| format!(", npc_id: {id}"));
        let fields = format!(
            "splat_id: {}\nsplat_kind: encounter\nsplat_name: Patrol\nsplat_encounter:\n  roster:\n  - {{key: actor_one, side: enemies, creature: {{key: dnd2024:creatures/goblin_warrior}}, controller: {{kind: manual, role: gm}}{person}}}\n",
            Uuid::from_u128(9)
        );
        crate::content::formats::fixture(patrol, &fields, "See [[NPCs/Hob copy]].\n").unwrap()
    };
    let saved = encounter(Some(entry.id));
    desk.put(patrol, &saved);
    let why = desk.undo().unwrap_err();
    assert!(why.contains(patrol) && why.contains(copy), "{why}");
    assert_eq!(desk.read(copy), separated);
    assert_eq!(desk.read(HOB), hob());
    assert_eq!(desk.read(patrol), saved);
    // Keep the link by path and the creature. Only the NPC ID goes away.
    let safe = encounter(None);
    desk.put(patrol, &safe);
    desk.undo().unwrap();
    assert_eq!(desk.read(copy), later);
    assert_eq!(desk.read(HOB), hob());
    assert_eq!(desk.read(patrol), safe);

    // A waiting Log belongs to the shared ID. Removing the copy during
    // review must leave the original with that ID and the line still in draft.
    let mut desk = Desk::hob(&[]);
    desk.reader.add_to_log();
    desk.reader.set_log_words("Arrived at dusk.");
    desk.put(copy, &hob());
    desk.load();
    assert_eq!(desk.reader.waiting().len(), 1);
    let original = desk.index.duplicate_world[HOB]
        .iter()
        .find(|file| file.path() == HOB)
        .unwrap();
    fs::remove_file(desk.dir.path().join(copy)).unwrap();
    desk.reader.separate(original, &[]);
    assert_eq!(desk.read(HOB), hob());
    assert!(desk.reader.acts.refusal().unwrap().contains(copy));
    desk.load();
    desk.show(HOB);
    let log = desk.reader.log_view(desk.item(HOB), &desk.index);
    assert_eq!(log.unwrap().words, "Arrived at dusk.");
    desk.reader.save_log();
    assert!(desk.read(HOB).contains("Arrived at dusk."));

    // A rule counts in the review even though only Library can separate it.
    let rule =
        typed(1, "Watch", "splat_rule: {}", "").replace("splat_kind: world", "splat_kind: rule");
    let mut desk = Desk::hob(&[]);
    desk.reader.add_to_log();
    desk.reader.set_log_words("Keep the gate open.");
    desk.put("A rule.md", &rule);
    desk.load();
    let choices = reader::separations(desk.item(HOB), &desk.index);
    assert_eq!(choices.len(), 1);
    let (note, ..) = &choices[0];
    assert_eq!(note.path(), HOB);
    desk.put("A rule.md", &rule.replace("Watch", "Scout"));
    desk.reader.separate(note, &[]);
    assert_eq!(desk.read(HOB), hob());
    assert!(desk.reader.acts.refusal().unwrap().contains("A rule.md"));
    desk.put("A rule.md", &rule);
    desk.reader.separate(note, &[]);
    assert_ne!(
        Entry::parse(HOB, &desk.read(HOB)).unwrap().id,
        Uuid::from_u128(1)
    );
    assert_eq!(desk.read("A rule.md"), rule);
    desk.load();
    assert!(desk.index.duplicate_world.is_empty());
    let waiting = desk.reader.waiting();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].words, "Keep the gate open.");
    assert!(waiting[0].message.contains("A rule.md"));
}

#[test]
fn a_note_is_found_by_its_role_and_not_its_folder() {
    let ledger = "---\n\"trackers_version\": 1\nchanges: []\n---\n";
    let session = "---\nsession_id: x\n---\nWe met.\n";
    let marked = "---\nmarked_model: x\n---\nbest\n";
    let desk = Desk::new(&[
        ("Setting.md", "# Setting\n"),
        ("Sessions/Beside.md", "World\n"),
        ("Sessions/Session 1.md", session),
        ("Sessions/Timeline.md", "---\ntimeline_version: 3\n---\n"),
        (
            "Sessions/Templates/Lazy.md",
            "---\nsplat_type: faction\n---\n# {{title}}\n",
        ),
        ("Sessions/Recordings/a/a.transcript.md", "raw\n"),
        ("Sessions/Recordings/a/a.marked.md", marked),
        ("Sessions/Recordings/a/a.review.md", "no\n"),
        ("Trackers.md", ledger),
        ("Entry.md", "---\nsplat_schema: 2\n---\n"),
        (".obsidian/README.md", "no\n"),
        (".trash/Old.md", "no\n"),
        ("Map.PNG", ""),
    ]);
    let root = desk.dir.path();
    let found = scan(root, &root.join("Sessions"));
    let roles: Vec<_> = (found.notes.iter())
        .map(|note| (note.path.as_str(), note.role))
        .collect();
    assert_eq!(
        roles,
        [
            ("Sessions/Beside.md", Role::World),
            ("Sessions/Recordings/a/a.marked.md", Role::Transcript),
            ("Sessions/Session 1.md", Role::Session),
            ("Setting.md", Role::World),
        ]
    );
    assert!(matches!(found.images.find("map.png"), ImageFound::Found(_)));
    // The DM's own note with a reserved name is a note, also with the sessions at the root.
    desk.put("Trackers.md", "---\ntags: [race]\n---\n\n# Trackers\n");
    let names = |found: Scan| found.notes.into_iter().map(|note| note.path);
    assert!(names(scan(root, root)).any(|path| path == "Trackers.md"));
}

#[test]
fn unread_values_are_named_with_their_line() {
    let help = "Write each group as a link, such as [[Arena Guild]].";
    for (front, expected) in [
        (
            "splat_part_of: [Guild, {id: 1}] # A note.",
            Some(format!(
                "Line 7: Part of “[Guild, {{id: 1}}]” was not read. {help}"
            )),
        ),
        (
            "splat_part_of: 17",
            Some(format!("Line 7: Part of “17” was not read. {help}")),
        ),
        (
            "splat_part_of: # Kept.\n- '[[Zarel]]'\n- [[Verori]]\n\n- {link: '[[Lost]]'} # Old.",
            Some(format!(
                "Line 11: Part of “{{link: '[[Lost]]'}}” was not read. {help}"
            )),
        ),
        ("splat_part_of:\n- '[[Zarel]]'\n- [[Verori]]", None),
        ("splat_part_of:", None),
        (
            "splat_part_of:\n  x: 1",
            Some(format!("Line 7: Part of “” was not read. {help}")),
        ),
        (
            "splat_in:\n  x: 1",
            Some("Line 7: In “” was not read. Use one place name or link.".into()),
        ),
        (
            "splat_status: [alive] # Old.",
            Some("Line 7: Status “[alive]” was not read. Use a short word, such as alive.".into()),
        ),
    ] {
        let text = typed(
            1,
            "Rook",
            &format!("splat_type: npc\n{front}"),
            "- HP: 30\n",
        );
        let entry = Entry::parse("NPCs/Rook.md", &text).unwrap();
        let flags = entry.flags.iter().map(|flag| flag.message.clone());
        assert_eq!(
            flags.collect::<Vec<_>>(),
            Vec::from_iter(expected),
            "{front}"
        );
    }
}

#[test]
fn list_values_keep_words_of_the_dm_and_an_empty_list_leaves_no_property() {
    for field in [InlineField::Tags, InlineField::Aliases] {
        let append = |words: &str, value: &str| {
            field
                .suggestion(words, words.len(), |_| true)
                .apply(field, words, value.into())
        };
        let complete = |words: &str, at, filter: &str, value: &str| {
            let plan = field.suggestion(words, at, |_| false);
            assert_eq!(plan.filter(), filter);
            plan.apply(field, words, value.into())
        };
        let words = append("The Fox; ", "Red; gold");
        assert_eq!(words, r"The Fox; Red\; gold");
        assert_eq!(append(&words, "The Fox"), words);
        let partial = r"The Fox; Red\; go";
        assert_eq!(
            complete(partial, partial.len(), "Red; go", "Red; gold"),
            words
        );
        assert_eq!(complete("The Fox; ", 9, "", "Red; gold"), words);
        let kept = r"Fox\; Red;  Old Mill";
        assert_eq!(append(kept, "Bay"), format!("{kept}; Bay"));
        let partial = r"Fox\; Red;  Old M";
        assert_eq!(complete(partial, partial.len(), "Old M", "Old Mill"), kept);
        assert_eq!(complete("The Fox; Fo", 11, "Fo", "The Fox"), "The Fox");
        let middle = r"Île\; Nord;  Old M  ;  A\\B";
        assert_eq!(
            complete(middle, middle.find("Old").unwrap(), "Old M", "Old; Mill"),
            r"Île\; Nord;  Old\; Mill  ;  A\\B"
        );
        assert_eq!(complete("Fo;  The Fox", 2, "Fo", "The Fox"), "The Fox");
        assert_eq!(complete("Fox; ; Elm", 5, "", "Bay"), "Fox; Bay; Elm");
        assert_eq!(
            field.value(&words).unwrap(),
            Value::Sequence(vec!["The Fox".into(), "Red; gold".into()])
        );
    }
    let roles = InlineField::Relationships;
    let role = |words: &str| roles.suggestion(words, words.len(), |_| false);
    assert_eq!(role("Mentor of [[Pell]]").filter(), "");
    assert_eq!(role("[[Pell]]").filter(), "");
    let words = role("[[Pell]]; ").apply(roles, "[[Pell]]; ", "Knows".into());
    assert_eq!(words, "[[Pell]]; Knows");
    assert!(
        roles.value(&words).is_err(),
        "the first link still needs a role"
    );
    let before = typed(1, "Zarel", "splat_type: npc", "Keep this.\n");
    for (key, flat, first, second) in [
        ("part_of", "splat_part_of", "[[Arena Guild]]", "[[Verori]]"),
        (
            "participants",
            "splat_participants",
            "[[Mara|the fox]]",
            "[[Finn]]",
        ),
        (
            "relationships",
            "splat_relationships",
            "Owes [[Mara]]",
            "Knows [[Finn]]",
        ),
        ("aliases", "aliases", "The Fox", "Zarel, the red"),
        ("aliases", "alias", "The Fox", "Zarel, the red"),
        ("tags", "tag", "harbor", "guild"),
    ] {
        let with = |raw: &str| {
            before.replace(
                "splat_type: npc",
                &format!("splat_type: npc\n{flat}: {raw}"),
            )
        };
        let list =
            |values: &[&str]| Value::Sequence(values.iter().map(|&value| value.into()).collect());
        let original = with(&format!("['{first}']"));
        let updated = fields::patch(&original, key, list(&[first, second])).unwrap();
        assert_eq!(fields::patch(&updated, key, list(&[])).unwrap(), before);
        // A comment after a tab is one too, and so is one with the words of another comment.
        let comments = [" # keep this", "\t# keep this", " # Checked."].map(|comment| {
            with(&format!(
                "['{first}']{comment}\nsplat_mood: can't # Checked."
            ))
        });
        let marks = |text: &str| text.matches('#').count();
        for comment in &comments {
            for (key, value) in [(key, list(&[first, second])), ("status", "alive".into())] {
                let after = fields::patch(comment, key, value).unwrap();
                assert_eq!(marks(&after), marks(comment), "{after}");
            }
        }
        let tab = with(&format!(
            "['{first}']\nsplat_status:\talive # as of session 3"
        ));
        let dead = fields::patch(&tab, "status", "dead".into()).unwrap();
        assert_eq!(dead, tab.replace("\talive", "\tdead"));
        // The value goes, and the comment beside it would go too.
        let beside = with(&format!("\n- '{second}'\n- '{first}' # keep this"));
        let why = fields::patch(&beside, key, list(&[second])).unwrap_err();
        assert!(
            why.starts_with(flat) && why.contains("“# keep this”"),
            "{why}"
        );
        let kept = fields::patch(&beside, key, list(&[first])).unwrap();
        assert_eq!(kept, with(&format!("\n- '{first}' # keep this")));
        // A `#` in a value is no comment.
        let hash = original.replace(
            "splat_type: npc",
            "splat_type: npc\nsplat_occupation: 'sour #1'",
        );
        let mood = fields::patch(&hash, "occupation", "calm".into()).unwrap();
        assert_eq!(mood, hash.replace("'sour #1'", "calm"));
        let unread = with("[17]");
        assert!(fields::patch(&unread, key, list(&[first])).is_err());
        let other = fields::patch(&unread, "occupation", "Sailor".into()).unwrap();
        assert_eq!(
            other,
            unread.replacen("\n---\n\n", "\nsplat_occupation: Sailor\n---\n\n", 1)
        );
        if key == "aliases" {
            for comment in &comments {
                let renamed = fields::keep_alias(comment, second).unwrap();
                assert_eq!(marks(&renamed), marks(comment), "{renamed}");
            }
            for input in [original, with(&format!("'{first}'"))] {
                let renamed = fields::keep_alias(&input, second).unwrap();
                let entry = Entry::parse("Zarel.md", &renamed).unwrap();
                assert_eq!(aliases(&entry), [first, second]);
                assert_eq!(fields::keep_alias(&renamed, first).unwrap(), renamed);
            }
            let blank = with(&format!("['{first} ']"));
            assert_eq!(fields::keep_alias(&blank, first).unwrap(), blank);
            assert!(fields::keep_alias(&unread, second).is_err());
        }
    }
}

#[test]
fn note_text_reads_as_obsidian_reads_it() {
    let words = "# One\ntext\n## Two ##\n```\n# Not\n```\n#nope\n### Three\n";
    assert_eq!(headings(words), ["One", "Two", "Three"]);
    let shown = "%% ![[old.png]] %%\n\n`![[code.png]]`\n\n![x](https://a/b.png) ![Ana](ana.png)\n\n![[later.png]]\n";
    assert_eq!(first_image(shown).as_deref(), Some("ana.png"));
    assert_eq!(
        first_image("![[a map.png|200]]").as_deref(),
        Some("a map.png")
    );

    let mut images = Images::default();
    for path in [
        "Map.png",
        "Cellar/plan.png",
        "Castle/plan.png",
        "Maps/Old/keep.png",
        "Tower/Gate.png",
        "Tower/gate.png",
    ] {
        images.add(path, Path::new("/c").join(path));
    }
    images.add_outside("Art.png");
    let shows = |words: &str| with_named_links(words, &images, &HashMap::new(), false);
    for (written, read) in [
        ("See [[Verori]].", "[Verori](<splat-note:Verori>)"),
        ("[[Gates#Lock]]", "[Lock](<splat-note:Gates#Lock>)"),
        ("[[Kaun|the East]]", "[the East](<splat-note:Kaun>)"),
        ("`[[code]]`", "`[[code]]`"),
        ("```\n[[fence]]\n```", "\n[[fence]]\n"),
        ("![[map.png]]", "[image](<splat-file:/c/Map.png>)"),
        (
            "![[castle/PLAN.png]]",
            "[image](<splat-file:/c/Castle/plan.png>)",
        ),
        (
            "![[Old/keep.png]]",
            "[image](<splat-file:/c/Maps/Old/keep.png>)",
        ),
        (
            "![[Tower/gate.png]]",
            "[image](<splat-file:/c/Tower/gate.png>)",
        ),
        (
            "![[plan.png]]",
            "(Several images are named plan\\.png. Write the folder in the link.)",
        ),
        ("![[Attic/map.png]]", "(Image not found: Attic\\/map\\.png)"),
        (
            "![[art.png]]",
            "(Image outside the campaign: art\\.png. Move it into the campaign folder to show it here.)",
        ),
        // A link whose bar is a cell's bar is no link, and the table stays.
        (
            "| [[Kaun|the East]] | Cost |\n| --- | --- |\n| Ace | two |",
            "| [[Kaun|the East]] | Cost |",
        ),
        (
            "| [[Kaun\\|the East]] | Cost |\n| --- | --- |\n| Ace | two |",
            "[the East](<splat-note:Kaun>)",
        ),
    ] {
        let text = shows(written);
        assert!(text.contains(read), "{written}: {text}");
    }
    assert_eq!(
        links_in("[[Timeline#^t-1|Storm]] [[Timeline]] ![[Map.png]] `[[x]]`"),
        [(24, "timeline".to_owned()), (38, "map.png".to_owned())]
    );
}

#[test]
fn dates_and_types_read_in_words() {
    assert_eq!(ago("About 2 years ago"), Some(2 * 12 * 30 * 24 * 60));
    assert_eq!(ago("around two days and 3h ago"), Some(51 * 60));
    assert_eq!(ago("a year ago"), ago("1 year ago"));
    assert_eq!((ago("long ago"), ago("2 years")), (None, None));
    for (fields, words, warning) in [
        (
            "splat_when: 70 years ago\nsplat_until: 45 years ago",
            Some("70 to 45 years ago"),
            None,
        ),
        (
            "splat_when: 2 years ago\nsplat_until: 6 months ago",
            Some("2 years ago to 6 months ago"),
            None,
        ),
        ("splat_status: done", None, None),
        (
            "splat_when: 10 years ago\nsplat_until: 12 years ago",
            Some("10 to 12 years ago"),
            Some("earlier"),
        ),
        (
            "splat_when: after dusk\nsplat_until: dawn",
            Some("after dusk to dawn"),
            None,
        ),
    ] {
        let text = typed(1, "Event", &format!("splat_type: event\n{fields}"), "");
        let event = Entry::parse("Event.md", &text).unwrap();
        assert_eq!(date_words(&event).as_deref(), words, "{fields}");
        let found = date_warning(&event);
        assert_eq!(found.is_some(), warning.is_some(), "{fields}: {found:?}");
        assert!(warning.is_none_or(|word| found.unwrap().contains(word)));
    }
    let entries = [
        ("Places/A.md", "location"),
        ("Places/B.md", "location"),
        ("Old/C.md", "location"),
        ("Zed/D.md", "team"),
        ("Alpha/E.md", "team"),
        ("F.md", "lore"),
    ];
    let folders = type_folders(
        entries
            .iter()
            .map(|&(path, kind)| (path, WorldType::from_words(kind))),
    );
    let folder = |kind| folders.preferred(&WorldType::from_words(kind));
    assert_eq!(folder("location").as_deref(), Some("Places"));
    assert_eq!(
        folder("team").as_deref(),
        Some("Alpha"),
        "the first by name"
    );
    assert_eq!(folder("lore").as_deref(), Some(""));
    assert_eq!(folder("npc"), None);
    assert_eq!(type_group(&WorldType::from_words("company")), "Companies");
}

#[test]
fn a_name_from_the_file_replaces_a_heading_with_other_capitals() {
    const VANE: &str = "NPCs/Vane.md";
    for (name, heading) in [("Élan", "élan"), ("Rook", "rook")] {
        let text = typed(1, name, "splat_type: npc", "Keeps the gate.\n");
        let old = format!("# {heading}");
        let text = text.replacen(&format!("# {name}"), &old, 1);
        let mut desk = Desk::new(&[(VANE, text.as_str())]);
        desk.show(VANE);
        let body = &desk.item(VANE).entry.body;
        assert_eq!(edit::editor_body(body, name), "Keeps the gate.\n");
        let sections = crate::library::presentation::reading_sections(body, name);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].body.trim(), "Keeps the gate.");
        for changed in [
            text.replace(&old, &format!("# {name}")),
            text.replace("splat_type:", "splat_key: town:gate\nsplat_type:"),
            text.replace(
                &Uuid::from_u128(1).to_string(),
                &Uuid::from_u128(2).to_string(),
            ),
        ] {
            desk.put(VANE, &changed);
            desk.reader.rename_note("Vane");
            assert_eq!(desk.read(VANE), changed);
            assert!(desk.reader.acts.refusal().unwrap().contains(VANE));
        }
        desk.put(VANE, &text);
        desk.put("Another.md", &text);
        desk.reader.rename_note("Vane");
        assert_eq!(
            desk.read(VANE),
            text,
            "a new duplicate needs a choice first"
        );
        fs::remove_file(desk.dir.path().join("Another.md")).unwrap();
        desk.reader.rename_note("Vane");
        assert_eq!(desk.reader.acts.refusal(), None);
        let after = desk.read(VANE);
        assert!(after.contains("splat_name: Vane\n"), "{after}");
        assert!(
            after.contains("\n# Vane\n\nKeeps the gate.\n") && !after.contains(&old),
            "the title in the note gets the new name too: {after}"
        );
        desk.load();
        desk.undo().unwrap();
        assert_eq!(desk.read(VANE), text);
        desk.load();
        desk.type_text(VANE, "Watches the gate.\n");
        desk.reader.texts().save_pending();
        assert_eq!(desk.read(VANE), text.replace("Keeps", "Watches"));
    }
    // The reader expands a link for display. Compare and preserve the source.
    let text = typed(1, "Rook", "splat_type: npc", "").replace("# Rook", "# [[Gate]]");
    let mut desk = Desk::new(&[(VANE, &text)]);
    desk.show(VANE);
    desk.reader.rename_note("Vane");
    assert_eq!(
        desk.read(VANE),
        text.replace("splat_name: Rook", "splat_name: Vane")
    );
}
