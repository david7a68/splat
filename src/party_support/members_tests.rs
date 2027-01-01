#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;

fn form(name: &str, level: &str) -> Form {
    Form {
        name: name.into(),
        level: level.into(),
        class: "Rogue".into(),
        armor_class: "14".into(),
        max_hp: "21".into(),
        initiative: "+3".into(),
        perception: "13".into(),
        insight: "11".into(),
        guest: true,
        ..Form::default()
    }
}

/// A new member's note reads back as a by-hand member with the form's facts; an edit
/// changes only what the form writes and keeps the DM's words.
#[test]
fn a_member_made_by_hand_reads_back_and_edits_keep_other_words() {
    let (path, text) = new_note(&form("Mira Vey", "3")).unwrap();
    assert_eq!(path, "Characters/Mira Vey.md");
    assert!(
        text.contains("Splat data (edit in Splat)") && !text.contains("D&D Beyond"),
        "a hand-made note is edited in Splat: {text}"
    );
    let entry = Entry::parse(&path, &text).unwrap();
    assert_eq!(
        source(&entry, Some("123")),
        Some(Source::ByHand { guest: true })
    );
    let made = read_entry(&entry).unwrap();
    assert_eq!((made.level, made.investigation), (Some(3), None));
    assert_eq!(Form::of(&entry), form("Mira Vey", "3"));
    // The same note elsewhere in the campaign is not a member: the Party page reads only
    // its folder, and the encounters agree.
    for elsewhere in ["World/Mira Vey.md", "Retired/Characters/Mira Vey.md"] {
        let elsewhere = Entry::parse(elsewhere, &text).unwrap();
        assert_eq!(source(&elsewhere, None), None, "{}", elsewhere.path);
    }
    // A copy without its campaign belongs to no campaign, also where none is linked.
    let mut copy = entry.clone();
    let from = serde_yaml_ng::from_str("{provider: dndbeyond, character_id: '17'}").unwrap();
    copy.fields.insert("splat_external".into(), from);
    assert_eq!(source(&copy, None), None);

    let with_words = format!("{text}\nKeep these words.\n");
    let mut changed = form("Mira Vey", "4");
    changed.guest = false;
    changed.perception.clear();
    let after = edited_note(&with_words, &form("Mira Vey", "3"), &changed).unwrap();
    assert!(after.contains("Keep these words."), "{after}");
    let entry = Entry::parse(&path, &after).unwrap();
    assert_eq!(read_entry(&entry).unwrap().level, Some(4));
    assert_eq!(read_entry(&entry).unwrap().perception, None);
    assert_eq!(source(&entry, None), Some(Source::ByHand { guest: false }));

    // The conditions are one list in the note, where a fight reads them. An older note has none.
    let (old, mut now) = (Form::of(&entry), Form::of(&entry));
    now.conditions = vec!["Poisoned".into(), "Exhaustion (2)".into()];
    let tired = edited_note(&after, &old, &now).unwrap();
    let rows = "splat_initial:\n>   conditions:\n>   - Poisoned\n>   - Exhaustion (2)\n";
    assert!(tired.contains(rows), "{tired}");
    let read = Form::of(&Entry::parse(&path, &tired).unwrap());
    assert_eq!(read, now);
    let none = edited_note(&tired, &read, &old).unwrap();
    assert_eq!(Form::of(&Entry::parse(&path, &none).unwrap()), old);
    // One name goes in an empty list, and in a list on one line.
    let mut poisoned = now.clone();
    poisoned.conditions.truncate(1);
    let line = "splat_initial:\n>   conditions: [Prone]\n> splat_party:";
    let written = after.replacen("splat_party:", line, 1);
    let empty = written.replacen(" [Prone]", "", 1);
    let bare = empty.replacen(">   conditions:\n", "", 1);
    for list in [&none, &written, &empty, &bare] {
        let read = Form::of(&Entry::parse(&path, list).unwrap());
        let one = edited_note(list, &read, &poisoned).unwrap();
        let read = Form::of(&Entry::parse(&path, &one).unwrap());
        assert_eq!(read, poisoned, "{one}");
    }
    // The DM's own words there stay.
    for mine in [
        "Poisoned # by the well",
        "Poisoned\t# by the well",
        "Poisoned\n>#  - Stunned",
        "'Poisoned #2' # by the well",
        "{name: Poisoned, from: the well}",
    ] {
        let mine = tired.replacen("Poisoned", mine, 1);
        let read = Form::of(&Entry::parse(&path, &mine).unwrap());
        assert!(edited_note(&mine, &read, &old).is_err(), "{mine}");
    }
    let march = "Exhaustion (2) from the march";
    let why = "The conditions of Mira Vey have more details. Change them in the note.";
    let cases: [(&str, &[&str], Option<&str>); 4] = [
        (march, &["Poisoned", "Exhaustion (3)"], Some(why)),
        (march, &["Poisoned"], Some(why)),
        (march, &["Poisoned", march, "Prone"], None),
        ("Exhaustion 2", &["Poisoned", "Exhaustion (3)"], None),
    ];
    for (row, conditions, refused) in cases {
        let mine = tired.replacen("Exhaustion (2)", row, 1);
        let read = Form::of(&Entry::parse(&path, &mine).unwrap());
        let mut changed = read.clone();
        changed.conditions = conditions.iter().map(|name| (*name).into()).collect();
        let after = edited_note(&mine, &read, &changed);
        assert_eq!(after.as_ref().err().map(String::as_str), refused, "{mine}");
    }
    // A `#` in quotation marks is a part of the name. A list over two lines can have a comment.
    let quoted = tired.replacen("Poisoned", "'Poisoned #2'", 1);
    let read = Form::of(&Entry::parse(&path, &quoted).unwrap());
    let none = edited_note(&quoted, &read, &old).unwrap();
    assert_eq!(Form::of(&Entry::parse(&path, &none).unwrap()), old);
    let two = written.replacen("[Prone]", "[Prone, # by the well\n>     Stunned]", 1);
    let read = Form::of(&Entry::parse(&path, &two).unwrap());
    assert!(edited_note(&two, &read, &poisoned).is_err(), "{two}");
    assert_eq!(
        new_note(&now).map(|(_, text)| text.contains(rows)),
        Ok(true)
    );
}

/// A note the DM filled in by hand: a subclass, a second class, a stat's `unit` and
/// `includes`, comments in the properties and in the data.
fn rich_note() -> String {
    let (_, text) = new_note(&form("Ana", "5")).unwrap();
    text        .replacen("splat_name: Ana", "splat_name: Ana # her table name", 1)
        .replacen(
            "- name: Rogue\n>     level: 5\n",
            "- name: Rogue # the first class\n>     level: 3\n>     subclass: Thief\n>   - name: Wizard\n>     level: 2\n",
            1,
        )
        .replacen(
            "max_hp:\n>     value: 21\n",
            "max_hp:\n>     value: 21\n>     includes:\n>     - constitution\n",
            1,
        )
        .replacen(
            "passive_perception:\n>     value: 13\n",
            "passive_perception:\n>     value: 13 # with the feat\n>     unit: points\n",
            1,
        )
}

/// Save changes only what the DM changed, each value in
/// its place, and every other byte of the note stays. Two classes are shown and cannot
/// change here.
#[test]
fn a_save_changes_only_what_the_dm_changed() {
    let rich = rich_note();
    let entry = Entry::parse("Characters/Ana.md", &rich).unwrap();
    assert_eq!(
        locked(&entry).as_deref(),
        Some("Ana has 2 classes. Edit them in the note.")
    );
    let saved = Form::of(&entry);
    assert_eq!(
        (saved.class.as_str(), saved.level.as_str()),
        ("Rogue / Wizard", "5")
    );
    // Guest only: one word of the note changes.
    let mut guest = saved.clone();
    guest.guest = false;
    assert_eq!(
        edited_note(&rich, &saved, &guest).as_deref(),
        Ok(rich.replacen("guest: true", "guest: false", 1).as_str()),
        "a Guest change keeps every other byte"
    );
    // A passive with its unit and comment: only its number changes.
    let mut passive = saved.clone();
    passive.perception = "15".into();
    assert_eq!(
        edited_note(&rich, &saved, &passive).as_deref(),
        Ok(rich.replacen("value: 13 #", "value: 15 #", 1).as_str())
    );
    let tab = rich.replacen("value: 13 #", "value: 13\t#", 1);
    assert_eq!(
        edited_note(&tab, &saved, &passive).as_deref(),
        Ok(tab.replacen("value: 13", "value: 15", 1).as_str())
    );
    // The closing line may lack its space. The DM's code block below is not data.
    for words in ["", "\n```\npassive_perception: mine\n```\n"] {
        let below = format!("{}{words}", rich.replacen("\n> ```\n", "\n>```\n", 1));
        assert_eq!(
            edited_note(&below, &saved, &passive).as_deref(),
            Ok(below.replacen("value: 13 #", "value: 15 #", 1).as_str())
        );
    }
    // A score with more than its value does not go: the DM's words would go with it.
    let bare = rich.replacen(" # with the feat", "", 1);
    let noted = rich.replacen("\n>     unit: points", "", 1);
    passive.perception.clear();
    for (note, why) in [
        (
            &bare,
            "The passive perception of Ana has more details. Remove it in the note.",
        ),
        (
            &noted,
            "Splat cannot change the passive perception without changing other words in the note. Make this change in the note.",
        ),
    ] {
        assert_eq!(
            edited_note(note, &saved, &passive),
            Err(why.to_owned()),
            "{note}"
        );
    }
    // A passive the note does not have yet is added; one the DM cleared goes. The other
    // lines stay, in their order.
    let mut added = saved.clone();
    added.investigation = "12".into();
    added.insight.clear();
    let after = edited_note(&rich, &saved, &added).unwrap();
    let read = read_entry(&Entry::parse("Characters/Ana.md", &after).unwrap()).unwrap();
    assert_eq!((read.investigation, read.insight), (Some(12), None));
    let mut kept = after.lines();
    for line in rich
        .lines()
        .filter(|line| !line.contains("passive_insight"))
    {
        if line.trim_start_matches(['>', ' ']) == "value: 11" {
            continue;
        }
        assert!(
            kept.any(|l| l == line),
            "{line:?} stays in its place:\n{after}"
        );
    }
    // The class and level wait for the note.
    let mut class = saved.clone();
    class.level = "6".into();
    assert_eq!(
        edited_note(&rich, &saved, &class),
        Err("Ana has 2 classes. Edit them in the note.".to_owned())
    );
    // With one class, its name and level change in place; its subclass stays.
    let one = rich.replacen(">   - name: Wizard\n>     level: 2\n", "", 1);
    let entry = Entry::parse("Characters/Ana.md", &one).unwrap();
    assert_eq!(locked(&entry), None);
    let saved = Form::of(&entry);
    let mut level = saved.clone();
    level.level = "6".into();
    level.class = "Ranger".into();
    let after = edited_note(&one, &saved, &level).unwrap();
    assert_eq!(
        after,
        one.replacen("level: 5", "level: 6", 1)
            .replacen("level: 3\n", "level: 6\n", 1)
            .replacen("name: Rogue #", "name: Ranger #", 1),
        "the class row keeps its subclass and comment"
    );
    level.class.clear();
    let why = edited_note(&one, &saved, &level).unwrap_err();
    assert!(
        why.contains("Remove it in the note"),
        "the subclass is not on screen: {why}"
    );
    // A `#` inside quotes is not a comment.
    let quoted = one.replacen("splat_name: Ana #", "splat_name: 'Ana #2' #", 1);
    let mut name = saved.clone();
    name.name = "Bex".into();
    assert_eq!(
        edited_note(&quoted, &saved, &name).unwrap(),
        one.replacen("splat_name: Ana #", "splat_name: Bex #", 1)
    );
}

#[test]
fn the_form_names_its_first_wrong_value() {
    for (field, words, why) in [
        (Field::Name, "", "Still needed: name."),
        (
            Field::Level,
            "21",
            "Level must be a whole number from 1 to 20.",
        ),
        (Field::ArmorClass, "", "Still needed: armor class."),
        (
            Field::Insight,
            "x",
            "Passive insight must be a whole number from 1 to 50.",
        ),
        (
            Field::MaxHp,
            "10000",
            "Maximum HP must be a whole number from 1 to 9,999.",
        ),
    ] {
        let mut form = form("A", "2");
        assert!(form.check().is_ok());
        *form.words(field) = words.into();
        assert_eq!(
            form.check().err().map(|(_, words)| words).as_deref(),
            Some(why)
        );
    }
}
/// A note that does not parse, and two copies of one member, each stop only themselves and
/// are named; the other members stay.
#[test]
fn a_wrong_note_stops_only_itself() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join(FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    let (_, good) = new_note(&form("Ana", "2")).unwrap();
    let (_, copied) = new_note(&form("Bex", "2")).unwrap();
    std::fs::write(folder.join("Ana.md"), &good).unwrap();
    std::fs::write(folder.join("Bex.md"), &copied).unwrap();
    std::fs::write(folder.join("Bex (conflict).md"), &copied).unwrap();
    let broken = good.replace("level: 2", "level: two").replace(
        &Entry::parse("a.md", &good).unwrap().id.to_string(),
        &Uuid::new_v4().to_string(),
    );
    std::fs::write(folder.join("Cal.md"), broken).unwrap();
    // Readable, with hit points the form refuses: the reader keeps to the form's check.
    let (_, huge) = new_note(&form("Dee", "2")).unwrap();
    let huge = huge.replace("value: 21", "value: 1000000000000");
    std::fs::write(folder.join("Dee.md"), huge).unwrap();
    std::fs::write(folder.join("Notes.md"), "Not a character.\n").unwrap();
    let read = read(root.path(), Uuid::from_u128(1));
    assert_eq!(
        read.members
            .iter()
            .map(|m| m.facts.name.as_str())
            .collect::<Vec<_>>(),
        ["Ana"],
        "only the readable member with one copy"
    );
    let mut faults: Vec<_> = read.faults.iter().map(|f| f.path.as_str()).collect();
    faults.sort();
    assert_eq!(
        faults,
        [
            "Characters/Bex (conflict).md",
            "Characters/Bex.md",
            "Characters/Cal.md",
            "Characters/Dee.md"
        ]
    );
    let dee = read.faults.iter().find(|f| f.path == "Characters/Dee.md");
    assert_eq!(
        dee.map(|f| f.reason.as_str()),
        Some("Maximum HP must be a whole number from 1 to 9,999."),
        "the reader names the value the form would refuse"
    );
}

fn campaign(id: u128) -> String {
    let id = Uuid::from_u128(id);
    let fields = format!(
        "splat_id: {id}\nsplat_kind: campaign\nsplat_name: Sample\nsplat_namespace: sample\n"
    );
    formats::fixture("Campaign.md", &fields, "").unwrap()
}

fn open(root: &Path) -> ByHand {
    let mut party = ByHand::default();
    party.sync(Some((Uuid::from_u128(1), root.to_path_buf())));
    party
}

fn add(party: &mut ByHand, name: &str) -> Uuid {
    party.add();
    for (field, words) in [
        (Field::Name, name),
        (Field::Level, "2"),
        (Field::ArmorClass, "15"),
        (Field::MaxHp, "18"),
    ] {
        party.edit(field, words);
    }
    party.save();
    shown(party).unwrap()
}

fn shown(party: &ByHand) -> Option<Uuid> {
    party.form.as_ref()?.id()
}

/// Answers the question of a disk without Trash, as the page does.
fn delete(party: &mut ByHand, id: Uuid) {
    if let Some(plan) = party.deletion(id) {
        party.delete(id, &plan.confirmed());
    }
}

/// A Trash in `data`, and the files that it holds.
fn trash_in(data: &Path) -> PathBuf {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    set_test_trash(TestTrash {
        data: Some(data.to_owned()),
        top: None,
    });
    data.join("Trash/files")
}

fn undo(party: &mut ByHand, object: impl ToString) -> Option<String> {
    let id = party.acts.of(object.to_string()).unwrap().id;
    crate::design::acts::undo(party, |party| &mut party.acts, id)
}

fn typed(party: &ByHand, field: Field) -> String {
    party.form.as_ref().unwrap().form.value(field)
}

#[test]
fn a_discard_keeps_its_values_for_undo() {
    let root = tempfile::tempdir().unwrap();
    let mut party = open(root.path());
    let (ana, bex) = (add(&mut party, "Ana"), add(&mut party, "Bex"));
    party.open(ana);
    party.edit(Field::Level, "5x");
    party.discard();
    assert_eq!(typed(&party, Field::Level), "2");
    party.open(bex);
    party.edit(Field::Level, "9");
    assert_eq!(undo(&mut party, ana).as_deref(), Some(SAVE_OR_DISCARD));
    assert_eq!(typed(&party, Field::Level), "9");
    let file = root.path().join("Characters/Bex.md");
    let outside = format!(
        "{}\nBex’s promise.\n",
        std::fs::read_to_string(&file).unwrap()
    );
    std::fs::write(&file, &outside).unwrap();
    party.reload();
    let why = party.acts.of(ana).unwrap().refused.as_deref().unwrap();
    assert!(
        why.contains("Keep my edits") && why.contains("Load the file"),
        "{why}"
    );
    assert_eq!(typed(&party, Field::Level), "9");
    party.discard();
    assert_eq!(undo(&mut party, ana), None);
    assert_eq!(std::fs::read_to_string(file).unwrap(), outside);
    assert_eq!(
        (typed(&party, Field::Level).as_str(), shown(&party)),
        ("5x", Some(ana))
    );
    party.discard();
    party.edit(Field::Level, "6");
    assert!(
        party.acts.of(ana).is_none(),
        "the next change of Ana ends her Undo"
    );
    party.discard();
    party.add();
    party.edit(Field::Name, "Cal");
    party.discard();
    assert_eq!(shown(&party), Some(ana), "Discard closes the new form");
    assert_eq!(typed(&party, Field::Name), "Ana");
    assert_eq!(undo(&mut party, "new"), None);
    assert_eq!(typed(&party, Field::Name), "Cal");
}

/// The form was open when another program changed the note.
#[test]
fn an_outside_change_stays_until_the_dm_chooses() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("Characters/Ana.md");
    let manifest = root.path().join("Campaign.md");
    std::fs::write(&manifest, campaign(1)).unwrap();
    let mut party = open(root.path());
    let ana = add(&mut party, "Ana");
    let bex = add(&mut party, "Bex");
    let second = file.with_file_name("Bex.md");
    let kept = std::fs::read(&second).unwrap();
    party.open(ana);
    party.edit(Field::Level, "5");
    let text = std::fs::read_to_string(&file).unwrap();

    // The root can change owner while the form is open. Another reader
    // can also see a nested campaign before sync leaves that file empty.
    let nested = file.with_file_name("Game.md");
    for changed in [&manifest, &nested] {
        std::fs::write(changed, campaign(2)).unwrap();
        if changed == &nested {
            let owner = Uuid::from_u128(1);
            let read = crate::content::read_campaign(root.path(), Some(owner)).unwrap();
            assert!(read.other_campaigns.contains("Characters/Ana.md"));
            std::fs::write(changed, "").unwrap();
        }
        delete(&mut party, bex);
        party.save();
        assert_eq!(
            (
                std::fs::read_to_string(&file).unwrap() == text,
                second.exists()
            ),
            (true, true),
            "Save and Delete must leave another campaign’s members alone"
        );
        assert_eq!(std::fs::read(&second).unwrap(), kept);
        assert!(party.members().is_empty());
        assert!(
            party
                .faults()
                .iter()
                .any(|f| f.path == FOLDER && f.reason.contains("another campaign"))
        );
        assert!(party.dirty() && typed(&party, Field::Level) == "5");
        std::fs::remove_file(changed).unwrap();
        std::fs::write(&manifest, campaign(1)).unwrap();
        party.reload();
        assert!(party.member(ana).is_some() && party.member(bex).is_some());
    }

    // The form cannot show the first change. Save still leaves it alone.
    let unseen = format!("{text}\nA promise to Bex.\n");
    let outside = unseen.replace("value: 15", "value: 17");
    party.add();
    assert_eq!(party.acts.refusal(), Some(SAVE_OR_DISCARD));
    for outside in [&unseen, &outside] {
        std::fs::write(&file, outside).unwrap();
        party.save();
        assert!(party.dirty() && party.save_state().unwrap().conflict);
        assert_eq!(party.acts.refusal(), None, "Save cannot resolve a conflict");
        assert!(!party.may_leave());
        assert_eq!(
            party.acts.refusal(),
            None,
            "the form already shows the choices"
        );
        assert_eq!(shown(&party), Some(ana));
        assert_eq!(typed(&party, Field::Level), "5");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), *outside);
    }
    party.acts.refuse("A different action needs attention.");
    party.reload();
    assert_eq!(
        party.acts.refusal(),
        Some("A different action needs attention.")
    );
    party.discard();
    assert_eq!(
        (
            typed(&party, Field::Level).as_str(),
            typed(&party, Field::ArmorClass).as_str()
        ),
        ("2", "17")
    );
    undo(&mut party, ana);
    party.save();
    assert!(
        party.save_state().unwrap().conflict,
        "the old edit still waits"
    );
    let config = tempfile::tempdir().unwrap();
    let history = splat_campaign::history::broken(config.path(), root.path());
    party.keep_edits();
    assert!(party.acts.refusal().unwrap().contains("history.sqlite"));
    assert!(party.save_state().unwrap().conflict, "the choice stays");
    drop(history);
    party.keep_edits();
    // The note changes once more after the choice: that change shows before Save.
    let outside = outside.replace("value: 17", "value: 19");
    std::fs::write(&file, &outside).unwrap();
    party.save();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);
    let shown = party.on_disk(party.form.as_ref().unwrap());
    assert!(matches!(shown, OnDisk::Changed(form) if form.armor_class == "19"));
    party.keep_edits();
    party.save();
    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(after, outside.replace("level: 2", "level: 5"));

    // The note is gone, then unreadable, then there twice. The typed value stays each time.
    party.edit(Field::Level, "6");
    let copy = root.path().join("Characters/Ana (conflict).md");
    for fault in 0..3 {
        match fault {
            0 => std::fs::remove_file(&file).unwrap(),
            1 => std::fs::write(&file, "---\nsplat_party: [\n").unwrap(),
            _ => {
                std::fs::write(&file, &after).unwrap();
                std::fs::write(&copy, &after).unwrap();
            }
        }
        party.save();
        assert!(party.dirty() && party.save_state().unwrap().conflict);
        let now = party.on_disk(party.form.as_ref().unwrap());
        assert_eq!(
            matches!(now, OnDisk::Gone),
            fault == 0,
            "a note that is there is not gone"
        );
        party.discard();
        assert!(party.form.is_none());
        undo(&mut party, ana);
        assert_eq!(typed(&party, Field::Level), "6");
    }
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), after);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), after);
    // Both are gone: the DM keeps the typed values, and Save makes the note again.
    std::fs::remove_file(&copy).unwrap();
    std::fs::remove_file(&file).unwrap();
    party.save();
    assert!(!file.exists());
    party.keep_edits();
    party.save();
    assert!(!party.dirty());
    let back = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        back,
        after.replace("level: 5", "level: 6"),
        "the same note, with its words"
    );
}

/// An unfinished form survives a restart, and a finished Save retires it. A note with `\r\n`
/// lines and a byte-order mark is not an outside change.
#[test]
fn a_draft_survives_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let mut drafts = recovery::Drafts::new(Some(Uuid::from_u128(1)));
    let mut party = open(root.path());
    let restart = |party: &mut ByHand, drafts: &mut recovery::Drafts| {
        party.recover(drafts);
        drafts.restart();
        *party = open(root.path());
        party.recover(drafts);
    };
    party.add();
    party.edit(Field::Name, "Ana");
    party.edit(Field::Level, "2x");
    restart(&mut party, &mut drafts);
    assert!(party.members().is_empty() && typed(&party, Field::Level) == "2x");
    party.edit(Field::Level, "2");
    party.edit(Field::ArmorClass, "15");
    party.edit(Field::MaxHp, "18");
    party.recover(&mut drafts);
    party.save();
    let ana = shown(&party).unwrap();
    drafts.restart();
    party = open(root.path());
    party.recover(&mut drafts);
    assert!(!party.dirty() && shown(&party) == Some(ana));
    let file = root.path().join("Characters/Ana.md");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("\u{feff}{}", text.replace('\n', "\r\n"))).unwrap();
    party.reload();
    party.add();
    party.edit(Field::Name, "Cal");
    party.edit(Field::Level, "4x");
    party.cancel();
    assert_eq!(shown(&party), Some(ana));
    party.edit(Field::Level, "3");
    restart(&mut party, &mut drafts);
    assert_eq!(typed(&party, Field::Level), "3");
    party.save();
    let saved = std::fs::read_to_string(&file).unwrap();
    assert_eq!(saved, text.replace("level: 2", "level: 3"));
    party.add();
    assert_eq!(typed(&party, Field::Name), "Cal");
    assert_eq!(typed(&party, Field::Level), "4x");
    assert!(!root.path().join("Characters/Cal.md").exists());
}

#[test]
fn a_delete_waits_for_a_change_and_its_undo_writes_the_same_bytes() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("Characters/Ana.md");
    let mut party = open(root.path());
    let ana = add(&mut party, "Ana");
    let bytes = std::fs::read(&file).unwrap();
    let outside = [bytes.as_slice(), b"\nNew words.\n"].concat();
    std::fs::write(&file, &outside).unwrap();
    delete(&mut party, ana);
    assert_eq!(
        std::fs::read(&file).unwrap(),
        outside,
        "the DM has not seen these words"
    );
    // A second note of Ana (a sync conflict): Delete removes neither.
    let copy = root.path().join("Characters/Ana (conflict).md");
    std::fs::write(&copy, &outside).unwrap();
    delete(&mut party, ana);
    assert!(file.exists() && copy.exists());
    std::fs::remove_file(&copy).unwrap();
    party.reload();
    let bex = add(&mut party, "Bex");
    // The answer is for the words that the question showed.
    let plan = party.deletion(ana).unwrap();
    assert!(plan.needs_confirmation());
    party.delete(ana, &plan);
    assert_eq!(std::fs::read(&file).unwrap(), outside, "no answer yet");
    std::fs::write(&file, &bytes).unwrap();
    party.reload();
    party.delete(ana, &plan.confirmed());
    assert_eq!(std::fs::read(&file).unwrap(), bytes, "other words");
    std::fs::write(&file, &outside).unwrap();
    party.reload();
    let data = tempfile::tempdir().unwrap();
    let trashed = trash_in(data.path()).join("Ana.md");
    delete(&mut party, ana);
    assert!(!file.exists());
    assert_eq!(std::fs::read(&trashed).unwrap(), outside);
    delete(&mut party, bex);
    std::fs::write(&file, "Other words.\n").unwrap();
    assert!(undo(&mut party, ana).is_some());
    assert_eq!(std::fs::read(&file).unwrap(), b"Other words.\n");
    std::fs::remove_file(&file).unwrap();
    let game = file.with_file_name("Game.md");
    let other = splat_content_ui::library::note_text("Old", "campaign", Some("old"));
    let walks = crate::content::work::folders_walked();
    let (_, foreign) = new_note(&form("Cal", "3")).unwrap();
    std::fs::write(file.with_file_name("Cal.md"), &foreign).unwrap();
    // A sync can leave this known campaign file empty.
    for words in [other.as_str(), ""] {
        std::fs::write(&game, words).unwrap();
        party.reload();
        assert!(
            party.members().is_empty(),
            "Cal plays in the other campaign"
        );
        assert!(undo(&mut party, ana).is_some_and(|why| why.contains(FOLDER)));
        assert!(!file.exists());
        party.add();
        party.form.as_mut().unwrap().form = form("Dia", "3");
        party.save();
        assert!(!file.with_file_name("Dia.md").exists() && party.dirty());
        party.discard();
    }
    std::fs::remove_file(&game).unwrap();
    std::fs::remove_file(file.with_file_name("Cal.md")).unwrap();
    assert!(trashed.exists(), "a refused Undo keeps the Trash copy");
    assert_eq!(undo(&mut party, ana), None);
    assert_eq!(std::fs::read(&file).unwrap(), outside);
    assert!(!trashed.exists() && trashed.with_file_name("Bex.md").exists());
    assert_eq!(party.members().len(), 1, "Bex stays deleted");
    assert_eq!(
        crate::content::work::folders_walked(),
        walks,
        "Party reread the campaign"
    );
}

#[test]
fn undo_follows_the_open_campaign_when_its_folder_moves() {
    use crate::content::work::{EntryWork, entry_work_done};
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Here");
    let moved = dir.path().join("Moved");
    fs::create_dir_all(root.join("Archive")).unwrap();
    fs::write(root.join("Campaign.md"), campaign(1)).unwrap();
    fs::write(root.join("Archive/Game.md"), campaign(2)).unwrap();
    let reads = || entry_work_done()[EntryWork::FolderNote as usize];
    let before = reads();
    let mut party = open(&root);
    let opening = reads() - before;
    let ana = add(&mut party, "Ana");
    let path = "Characters/Ana.md";
    let seen = fs::read(root.join(path)).unwrap();
    let trashed = trash_in(&dir.path().join("Home")).join("Ana.md");
    delete(&mut party, ana);
    assert!(!root.join(path).exists() && trashed.exists());

    // A different campaign now uses the old location.
    fs::rename(&root, &moved).unwrap();
    fs::create_dir_all(root.join(FOLDER)).unwrap();
    fs::write(root.join("Campaign.md"), campaign(3)).unwrap();
    party.sync(Some((Uuid::from_u128(1), moved.clone())));
    assert_eq!(undo(&mut party, ana), None);
    assert!(
        !root.join(path).exists(),
        "Undo wrote into the previous folder"
    );
    assert_eq!(fs::read(moved.join(path)).unwrap(), seen);
    assert!(!trashed.exists());
    assert!(party.member(ana).is_some());
    assert_eq!(
        opening, 1,
        "opening checked the root file and skipped Archive"
    );
}
