use super::{History, Version, Why, rules, store};
use crate::file_batch::{
    self, Change, FileAct, NoteDeletion, Print, outside,
    trash::{TestTrash, set_test_trash},
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const NOTE: &str = "---\nsplat_id: 1\n---\n\n# The inn\n\nAryn sleeps.\n";

fn now() -> i64 {
    let since = std::time::UNIX_EPOCH.elapsed();
    since.unwrap().as_millis() as i64
}

struct Home {
    dir: tempfile::TempDir,
    history: History,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let history = History::open(&config, dir.path(), now);
        Self { dir, history }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn list(&self, search: &str) -> Vec<Version> {
        let words = search.to_lowercase();
        let find = |path: &str, lost: &str| {
            let text = format!("{path}\n{lost}").to_lowercase();
            let line = lost
                .lines()
                .find(|line| line.to_lowercase().contains(&words));
            let all = words.split_whitespace().all(|word| text.contains(word));
            all.then(|| (line.map(str::to_owned), 0..0))
        };
        let find: Option<super::Find<'_>> = (!words.is_empty()).then_some(&find);
        self.history.list(None, find).unwrap()
    }

    fn removed(&self, search: &str) -> Vec<String> {
        let list = self.list(search).into_iter();
        list.map(|version| self.lost(&version)).collect()
    }

    fn lost(&self, version: &Version) -> String {
        lost(&self.file("config/history.sqlite"), version.id.row)
    }

    /// Something else has the place of the history's file.
    fn block(&self) -> PathBuf {
        let file = self.file("config/history.sqlite");
        fs::create_dir_all(&file).unwrap();
        file
    }
}

fn lost(file: &Path, id: i64) -> String {
    let db = rusqlite::Connection::open(file).unwrap();
    db.query_row("SELECT removed FROM version WHERE id = ?1", [id], |row| {
        row.get(0)
    })
    .unwrap()
}

fn all(store: &mut store::Store, now: i64) -> Vec<Version> {
    let ask = super::Ask {
        file: None,
        find: None,
    };
    store.with(|db| store::list(db, &ask, now)).ok().unwrap()
}

fn bytes_of(store: &mut store::Store, id: super::Id) -> Vec<u8> {
    store.with(|db| store::bytes(db, id)).ok().unwrap()
}

fn save(path: &Path, before: Option<&str>, after: &str) {
    file_batch::write(path, before.map(str::as_bytes), after.as_bytes()).unwrap();
}

#[test]
fn a_save_keeps_the_lines_that_it_takes_and_nothing_when_the_dm_only_types_more() {
    let home = Home::new();
    let note = home.file("Inn.md");
    save(&note, None, NOTE);
    let typed = NOTE.replace("sleeps.", "sleeps by the red door.");
    save(&note, Some(NOTE), &typed);
    save(&note, Some(&typed), &format!("{typed}\nRain.\n"));
    assert!(home.list("").is_empty(), "each word is still in the note");
    assert!(!home.file("config").exists(), "no file before it is needed");

    // Each word of the line is somewhere else in the note, and the line is gone.
    let door = "The red door by the inn.\n";
    let with = format!("{typed}\n{door}\nRain.\n");
    save(&note, Some(&format!("{typed}\nRain.\n")), &with);
    save(&note, Some(&with), &format!("{typed}\nRain.\n"));
    assert_eq!(home.removed(""), [door]);
    let version = home.list("RED door").remove(0);
    assert_eq!((version.why, &version.path), (Why::Replaced, &note));
    let bytes = home.history.bytes(version.id).unwrap();
    assert_eq!(bytes, with.as_bytes(), "the whole note, to the byte");
    assert_eq!(version.words(&bytes).unwrap(), with);
    assert!(home.list("blue").is_empty());
    assert!(home.list("%").is_empty(), "a sign is only a sign");
    assert_eq!(home.list("inn.md door").len(), 1, "the path counts, too");

    // Other line endings are no change of the words.
    let windows = format!("{typed}\nRain.\n").replace('\n', "\r\n");
    outside::write(&note, &windows).unwrap();
    save(&note, Some(&windows), &format!("{typed}\nRain.\n"));
    assert_eq!(home.list("").len(), 1);
}

#[test]
fn each_way_to_take_a_file_keeps_its_bytes() {
    type Take = fn(&Home, &Path);
    let ways: [(&str, Take, Why); 8] = [
        (
            "replace",
            |_, note| save(note, Some(NOTE), "New.\n"),
            Why::Replaced,
        ),
        (
            "replace what the DM saw",
            |_, note| {
                let seen = Print::of(NOTE.as_bytes());
                file_batch::replace_seen(note, &seen, b"New.\n").unwrap();
            },
            Why::Replaced,
        ),
        (
            "overwrite what the DM saw",
            |_, note| {
                let seen = Print::of(NOTE.as_bytes());
                file_batch::overwrite_seen(note, &seen, b"New.\n").unwrap();
            },
            Why::Replaced,
        ),
        (
            "overwrite with a draft",
            |_, note| super::keep_first(note).unwrap(),
            Why::Replaced,
        ),
        (
            "remove",
            |_, note| drop(file_batch::remove_read(note, NOTE.as_bytes()).unwrap()),
            Why::Deleted,
        ),
        (
            "trash",
            |home, note| {
                set_test_trash(TestTrash {
                    data: Some(home.file("share")),
                    top: None,
                });
                let print = Print::of(NOTE.as_bytes());
                let plan = NoteDeletion::new(note, print);
                set_test_trash(Default::default());
                plan.delete(note, &print).unwrap();
            },
            Why::Deleted,
        ),
        (
            "batch",
            |_, note| {
                let other = Change::text(note.with_file_name("New.md"), None, Some("New.\n"));
                let gone = Change::text(note.to_owned(), Some(NOTE), None);
                file_batch::apply(&[other, gone]).unwrap();
            },
            Why::Deleted,
        ),
        (
            "undo",
            |_, note| {
                let new = Change::text(note.to_owned(), Some("Old.\n"), Some(NOTE));
                FileAct::completed(vec![new]).undo().unwrap();
            },
            Why::Replaced,
        ),
    ];
    for (way, take, why) in ways {
        let home = Home::new();
        let note = home.file("Aryn.md");
        outside::write(&note, NOTE).unwrap();
        take(&home, &note);
        let [version] = &*home.list("") else {
            panic!("{way}: {:?}", home.list(""));
        };
        assert_eq!((version.why, &version.path), (why, &note), "{way}");
        assert!(home.lost(version).contains("Aryn sleeps."), "{way}");
        assert_eq!(version.line, "Aryn sleeps.", "{way}");
        let bytes = home.history.bytes(version.id).unwrap();
        assert_eq!(bytes, NOTE.as_bytes(), "{way}");
    }
    // The same version is there once.
    let home = Home::new();
    let note = home.file("Aryn.md");
    save(&note, None, NOTE);
    for _ in 0..2 {
        save(&note, Some(NOTE), "New.\n");
        outside::write(&note, NOTE).unwrap();
    }
    assert_eq!(home.list("").len(), 1);
    // The bytes of a move are in the other file, and the versions go there too.
    let (moved, kept) = (note.with_file_name("Moved.md"), home.list("").len());
    for file in [&note, &moved] {
        outside::write(file, "Aryn sailed.\n").unwrap();
    }
    file_batch::remove_copied(&note, &moved, b"Aryn sailed.\n").unwrap();
    assert!(home.list("sailed").is_empty());
    let places: Vec<_> = home.list("").into_iter().map(|old| old.path).collect();
    assert_eq!(places, vec![moved; kept]);
}

#[test]
fn a_file_over_the_limit_has_no_version() {
    let home = Home::new();
    let note = home.file("Aryn.md");
    let large = "Aryn sleeps.\n".repeat(super::LARGEST / 13 + 1);
    save(&note, None, &large);
    super::keep_first(&note).unwrap();
    save(&note, Some(&large), "New.\n");
    assert!(home.list("").is_empty());
    save(&note, Some("New.\n"), "Last.\n");
    assert_eq!(home.list("").len(), 1, "a file that fits");
}

#[test]
fn a_draft_that_goes_is_kept_also_when_a_note_has_its_words() {
    let home = Home::new();
    let note = home.file("Inn.md");
    save(&note, None, "Yes, and yes again.\n");
    let drafts = home.file("config/drafts-1.json");
    fs::create_dir_all(drafts.parent().unwrap()).unwrap();
    let file = |entries: serde_json::Value| {
        let file = json!({"campaign": null, "entries": entries});
        serde_json::to_string(&file).unwrap()
    };
    let steps = [
        json!({"world-answer": "Ye", "canvas-text": ["card 1", "A long plan"]}),
        json!({"world-answer": "Yes", "canvas-text": ["card 1", "A long plan"]}),
        json!({"canvas-text": ["card 1", "A long plan for the inn"], "session-form": {"hp": 1}}),
        json!({"canvas-text": ["card 2", "Another card"], "session-form": {"hp": 2}}),
    ];
    let mut before = None;
    for step in steps {
        let after = file(step);
        save(&drafts, before.as_deref(), &after);
        before = Some(after);
    }
    let list = home.list("");
    let kept: Vec<_> = list
        .iter()
        .map(|kept| (kept.draft.as_str(), kept.why, home.lost(kept)))
        .collect();
    let canvas = "card 1\nA long plan for the inn\n".to_owned();
    assert_eq!(
        kept,
        [
            ("canvas-text", Why::Replaced, canvas),
            ("world-answer", Why::Deleted, "Yes".to_owned()),
        ]
    );
    let id = home.list("plan")[0].id;
    let value: serde_json::Value =
        serde_json::from_slice(&home.history.bytes(id).unwrap()).unwrap();
    assert_eq!(value, json!(["card 1", "A long plan for the inn"]));
}

#[test]
fn a_change_in_a_long_text_names_only_its_own_lines() {
    let long: String = (0..3000).map(|n| format!("Line {n} é\n")).collect();
    let lost = |after: &str| rules::lost(long.as_bytes(), Some(after.as_bytes()), false);
    assert_eq!(lost(&long), None);
    for at in [0, 1500, 2999] {
        let line = format!("Line {at} é\n");
        let gone = long.replacen(&line, "", 1);
        assert_eq!(lost(&gone).as_deref(), Some(&*line), "{line}");
        let other = long.replacen(&line, "Line è\n", 1);
        assert_eq!(lost(&other).as_deref(), Some(&*line), "{line}");
        let more = long.replacen(&line, &format!("Line {at} é, and rain\n"), 1);
        assert_eq!(lost(&more), None, "{line}");
    }
    assert_eq!(lost(long.trim_end()), None, "the last line end is no word");
    assert_eq!(lost(&format!("{long}{long}")), None);
    assert_eq!(
        lost(&long[..long.len() / 2]).unwrap().lines().last(),
        long.lines().last()
    );
    // The first and the last byte of き are in お and in ろ.
    let typed = |after: &str| rules::lost("あき".as_bytes(), Some(after.as_bytes()), false);
    assert_eq!(typed("あおいろ").as_deref(), Some("あき\n"));
    assert_eq!(typed("あおいろき"), None);
}

fn put(store: &mut store::Store, path: &str, bytes: &str, at: i64) {
    put_of(store, "", path, bytes, at);
}

fn put_of(store: &mut store::Store, note: &str, path: &str, bytes: &str, at: i64) {
    let row = store::Row {
        path: Path::new(path),
        draft: "".into(),
        note: note.to_owned(),
        why: Why::Replaced,
        bytes: bytes.as_bytes().into(),
        removed: "a line\n".into(),
    };
    assert!(store.keep(&[row], at).is_ok());
}

/// Every order of five acts on one file: each line that was ever in it is in it now, or in the
/// lines that a version names.
#[test]
fn no_sequence_of_saves_and_removals_takes_a_line_for_good() {
    const TEXTS: [&str; 5] = ["", "one\n", "one\ntwo\n", "two\n", "three\none\n"];
    const LENGTH: u32 = 5;
    // The act after the texts removes the file.
    const ACTS: usize = TEXTS.len() + 1;
    let dir = tempfile::tempdir().unwrap();
    std::thread::scope(|scope| {
        for first in 0..ACTS {
            let file = dir.path().join(format!("{first}.sqlite"));
            scope.spawn(move || {
                let mut store = store::Store::at(file.clone());
                let mut ends = BTreeMap::new();
                for rest in 0..ACTS.pow(LENGTH - 1) {
                    // Each order has its own place in the store.
                    let order: Vec<_> = (0..LENGTH - 1)
                        .map(|at| rest / ACTS.pow(at) % ACTS)
                        .collect();
                    let order = [&[first], order.as_slice()].concat();
                    let place = format!("{order:?}");
                    let (mut now, mut seen) = (None::<&str>, BTreeSet::new());
                    for (at, act) in order.iter().enumerate() {
                        let after = TEXTS.get(*act).copied();
                        let removed = now.and_then(|before| {
                            rules::lost(before.as_bytes(), after.map(str::as_bytes), false)
                        });
                        if let Some(removed) = removed {
                            let row = store::Row {
                                path: Path::new("Note.md"),
                                draft: place.as_str().into(),
                                note: String::new(),
                                why: Why::Replaced,
                                bytes: now.unwrap().as_bytes().into(),
                                removed,
                            };
                            assert!(store.keep(&[row], 40 * rules::DAY + at as i64).is_ok());
                        }
                        now = after;
                        seen.extend(now.unwrap_or_default().lines());
                    }
                    let held: BTreeSet<_> =
                        now.unwrap_or_default().lines().map(str::to_owned).collect();
                    ends.insert(place, (held, seen));
                }
                let db = rusqlite::Connection::open(&file).unwrap();
                let mut kept = db.prepare("SELECT draft, removed FROM version").unwrap();
                let mut kept = kept.query([]).unwrap();
                while let Some(row) = kept.next().unwrap() {
                    let (held, _) = ends.get_mut(&row.get::<_, String>(0).unwrap()).unwrap();
                    let removed: String = row.get(1).unwrap();
                    held.extend(removed.lines().map(str::to_owned));
                }
                assert_eq!(ends.len(), ACTS.pow(LENGTH - 1));
                for (order, (held, seen)) in &ends {
                    assert!(held.iter().eq(seen.iter()), "{order}: {held:?} of {seen:?}");
                }
            });
        }
    });
}

#[test]
fn a_version_stays_for_30_days_and_shares_its_pieces() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("history.sqlite");
    let mut store = store::Store::at(file.clone());
    // 60 KB with no line that repeats.
    let long: String = (0..1200)
        .map(|n| format!("Line {n} of a long evening at the inn, {}\n", n * 7919))
        .collect();
    let note = |store: &mut store::Store, bytes: &str, at: i64| put(store, "Note.md", bytes, at);
    let start = 100 * rules::DAY;
    note(&mut store, &long, start);
    for version in 1..=100 {
        let line = format!("Line {}", version * 11);
        note(
            &mut store,
            &long.replacen(&line, "Changed", 1),
            start + version,
        );
    }
    let pieces = |file: &Path| {
        let db = rusqlite::Connection::open(file).unwrap();
        db.query_row(
            "SELECT count(*), sum(length(bytes)) FROM piece",
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .unwrap()
    };
    let (_, bytes) = pieces(&file);
    let one = long.len() as i64;
    assert!(
        bytes < 6 * one,
        "101 versions take {bytes} bytes, one takes {one}"
    );
    let kept = all(&mut store, start + 200);
    assert_eq!(kept.len(), 101);
    for version in &kept {
        assert_eq!(bytes_of(&mut store, version.id).len() as u64, version.size);
    }

    // The next day, a version with most of the same pieces keeps them young.
    let young = long.replacen("Line 5 ", "Changed ", 1);
    note(&mut store, &young, start + 5 * rules::DAY);
    note(&mut store, "Other words\n", start + 31 * rules::DAY);
    let left = all(&mut store, start + 31 * rules::DAY);
    assert_eq!(left.len(), 2, "the versions of day 0 are gone");
    assert_eq!(bytes_of(&mut store, left[1].id), young.as_bytes());
    // The list leaves out an old version before the next save removes it.
    assert!(all(&mut store, start + 62 * rules::DAY).is_empty());
    note(&mut store, "Last words\n", start + 62 * rules::DAY);
    assert_eq!(pieces(&file).0, 1, "no piece stays without a version");
}

#[test]
fn a_version_is_its_own_bytes_through_a_move_and_a_damaged_piece() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("history.sqlite");
    let mut store = store::Store::at(file.clone());
    let start = 100 * rules::DAY;

    // The later version takes the row of the first one, and the first id finds nothing.
    put(&mut store, "Inn.md", "Aryn", start);
    let first = all(&mut store, start)[0].id;
    put(&mut store, "Inn.md", "Aryn sleeps", start + 1);
    let second = all(&mut store, start + 1)[0].id;
    assert_eq!(first.row, second.row);
    assert!(store.with(|db| store::bytes(db, first)).is_err());
    assert_eq!(bytes_of(&mut store, second), b"Aryn sleeps");

    // The next version with a damaged piece repairs it, for each version that has it.
    let db = rusqlite::Connection::open(&file).unwrap();
    assert_eq!(db.execute("UPDATE piece SET bytes = 'x'", []).unwrap(), 2);
    put(&mut store, "Hall.md", "Aryn sleeps", start + 2);
    assert_eq!(bytes_of(&mut store, second), b"Aryn sleeps");
    // A version that comes again repairs its own list of pieces.
    let damage = "UPDATE version SET pieces = x'00' WHERE path = 'Hall.md'";
    assert_eq!(db.execute(damage, []).unwrap(), 1);
    put(&mut store, "Hall.md", "Aryn sleeps", start + 2);
    let hall = all(&mut store, start + 2).remove(0);
    assert_eq!(hall.path, Path::new("Hall.md"));
    assert_eq!(bytes_of(&mut store, hall.id), b"Aryn sleeps");

    // A file moves to the name of another one with the same words: the later 30 days stay.
    let late = start + 29 * rules::DAY;
    for (inn, hall) in [(start + 3, late), (late, start + 3)] {
        put(&mut store, "Inn.md", "Aryn sleeps", inn);
        put(&mut store, "Hall.md", "Aryn sleeps", hall);
        let moved = store.moved(Path::new("Inn.md"), Path::new("Hall.md"), "");
        assert!(moved.is_ok());
        let left = all(&mut store, late + 20 * rules::DAY);
        let left: Vec<_> = left.iter().map(|old| (&*old.path, old.at)).collect();
        assert_eq!(left, [(Path::new("Hall.md"), late)], "{inn} to {hall}");
    }

    // Two notes had the same bytes at one path, one after the other. Each has its own version.
    for note in ["one", "two", "one"] {
        put_of(&mut store, note, "Barn.md", "Aryn sleeps", late + 1);
    }
    let barn = all(&mut store, late + 1);
    let barn = barn.iter().filter(|old| old.path == Path::new("Barn.md"));
    assert_eq!(barn.count(), 2);
}

#[test]
fn a_history_with_a_fault_stops_only_what_takes_words_for_good() {
    let home = Home::new();
    let note = home.file("Inn.md");
    let blocked = home.block();
    save(&note, None, NOTE);
    save(&note, Some(NOTE), "New.\n");
    let fault = home.history.fault().expect("the DM hears of it");
    assert!(
        fault
            .message()
            .contains("keep earlier versions in history.sqlite")
    );
    let after = Some("New.\n");

    // The Trash has the words, so the deletion goes on.
    let print = Print::of(b"New.\n");
    set_test_trash(TestTrash {
        data: Some(home.file("share")),
        top: None,
    });
    let plan = NoteDeletion::new(&note, print);
    set_test_trash(Default::default());
    plan.delete(&note, &print).unwrap();
    assert!(!note.exists());
    save(&note, None, "New.\n");

    let for_good = NoteDeletion::new(&note, print).confirmed();
    let undo = FileAct::completed(vec![Change::text(note.clone(), Some(NOTE), after)]);
    let one = FileAct::completed(vec![Change {
        path: note.clone(),
        before: NOTE.to_owned(),
        after: "New.\n".to_owned(),
    }]);
    let removal = Change::text(note.clone(), after, None);
    let seen = Print::of(b"New.\n");
    let refused: [(&str, String); 8] = [
        (
            "remove",
            file_batch::remove_read(&note, b"New.\n")
                .unwrap_err()
                .words(&note),
        ),
        ("for good", for_good.delete(&note, &print).unwrap_err()),
        ("batch", file_batch::apply(&[removal]).unwrap_err()),
        ("undo", undo.undo().unwrap_err()),
        (
            "undo of one",
            one.restore_at(&note).unwrap().unwrap_err().words(&note),
        ),
        (
            "overwrite what the DM saw",
            file_batch::overwrite_seen(&note, &seen, b"Other.\n")
                .unwrap_err()
                .words(&note),
        ),
        ("overwrite", super::keep_first(&note).unwrap_err()),
        (
            "a save in an Undo",
            super::or_stop(|| file_batch::write(&note, Some(b"New.\n"), b"Other.\n"))
                .unwrap_err()
                .words(&note),
        ),
    ];
    for (act, words) in refused {
        assert!(words.starts_with("Nothing changed"), "{act}: {words}");
        assert_eq!(fs::read_to_string(&note).unwrap(), "New.\n", "{act}");
    }

    // The next act works after the DM repairs the folder, and the fault ends.
    fs::remove_dir(&blocked).unwrap();
    undo.undo().unwrap();
    assert!(home.history.fault().is_none());
    assert_eq!(home.removed(""), ["New.\n"]);
}

/// An Undo can leave its write to an ordinary save, which goes on without the history.
#[test]
fn an_undo_starts_only_when_the_history_can_keep() {
    let home = Home::new();
    let note = home.file("Inn.md");
    let run = |ends: Result<(), String>| {
        let mut ran = false;
        let done = super::undo(|| {
            ran = true;
            assert!(super::stops(), "each write in it stops at a fault");
            ends
        });
        assert!(!super::stops());
        (ran, done)
    };
    let blocked = home.block();
    let (ran, done) = run(Ok(()));
    let why = done.unwrap_err();
    assert!(!ran && why.starts_with("Nothing changed. ") && why.contains("history.sqlite"));
    assert!(home.history.fault().is_some(), "the rail says so");
    fs::remove_dir(blocked).unwrap();
    let own = Err("The note changed.".to_owned());
    assert_eq!(run(own.clone()), (true, own));
    assert_eq!(run(Ok(())), (true, Ok(())));
    assert!(home.history.fault().is_none());

    // The newest history of this thread answers, until it closes.
    let config = tempfile::tempdir().unwrap();
    let broken = super::broken(config.path(), home.dir.path());
    assert!(!run(Ok(())).0);
    drop(broken);
    assert!(run(Ok(())).0);
    std::thread::scope(|scope| {
        scope.spawn(|| assert!(super::undo(|| Ok(())).is_ok()));
    });
    save(&note, None, NOTE);
    assert!(
        home.list("").is_empty(),
        "an Undo keeps no version of its own"
    );
}

#[test]
fn a_damaged_history_moves_aside_for_a_new_one() {
    let home = Home::new();
    let note = home.file("Inn.md");
    let file = home.file("config/history.sqlite");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    outside::write(
        &file,
        "not a database, and long enough to have a header\n".repeat(40),
    )
    .unwrap();
    save(&note, None, NOTE);
    save(&note, Some(NOTE), "New.\n");
    assert!(home.history.fault().is_none());
    assert_eq!(home.list("").len(), 1);
    let aside = home.history.set_aside().unwrap();
    assert!(
        fs::read_to_string(aside)
            .unwrap()
            .starts_with("not a database")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "only this user reads the notes");
    }
}

/// Splat renames a file, and Obsidian renames a note: the earlier versions stay with their note.
#[test]
fn a_note_keeps_its_versions_when_its_file_has_a_new_name() {
    let home = Home::new();
    let of = |path: &Path| {
        let here = |other: &Path| other.parent() == path.parent();
        let kept = home.history.list(Some((path, &here)), None).unwrap();
        let kept = kept.into_iter().map(|version| (version.line, version.path));
        kept.collect::<Vec<_>>()
    };
    let (inn, tavern) = (home.file("Inn.md"), home.file("Tavern.md"));
    let canvas = home.file("Plan.canvas");
    const ID: &str = "3f0e4b52-57a4-4a7c-9a5e-0d6c1a3e9f10";
    let text = |words: &str| format!("---\nsplat_id: {ID}\n---\n\n# The inn\n\n{words}\n");

    // A note with no id, and a canvas.
    let board = |x: u32, words: &str| {
        let card = |id: u32, text: &str| json!({"id": format!("card {id}"), "x": x, "text": text});
        json!({"nodes": [card(1, words), card(2, "The ferry")]}).to_string()
    };
    save(&inn, None, "Red.\n");
    save(&inn, Some("Red.\n"), "Blue.\n");
    save(&canvas, None, &board(1, "A plan"));
    save(&canvas, Some(&board(1, "A plan")), &board(2, "A plan"));
    assert!(of(&canvas).is_empty(), "a card that moves takes no words");
    save(&canvas, Some(&board(2, "A plan")), &board(2, "A trap"));
    assert_eq!(of(&canvas).len(), 1);
    // A canvas is a new file and a removal in one act. Undo takes the same way.
    let map = home.file("Map.canvas");
    let words = fs::read_to_string(&canvas).unwrap();
    let renamed = || {
        let made = Change::text(map.clone(), None, Some(&words));
        FileAct::write(vec![made, Change::text(canvas.clone(), Some(&words), None)])
    };
    let undo = renamed().unwrap();
    undo.undo().unwrap();
    assert_eq!((of(&canvas).len(), of(&map).len()), (1, 0), "Undo");
    renamed().unwrap();
    file_batch::move_new(&inn, &tavern).unwrap();
    for (from, to) in [(&inn, &tavern), (&canvas, &map)] {
        assert_eq!(of(to).len(), 1, "{to:?}");
        assert_eq!(&of(to)[0].1, to, "a search for the new name finds it");
        assert!(of(from).is_empty(), "{from:?}");
    }

    // Another note comes to the free name, and its versions are its own.
    save(&inn, None, &text("Aryn sleeps."));
    save(&inn, Some(&text("Aryn sleeps.")), &text("Aryn wakes."));
    outside::rename(&inn, home.file("Hall.md")).unwrap();
    save(
        &home.file("Hall.md"),
        Some(&text("Aryn wakes.")),
        &text("Aryn eats."),
    );
    let lines = |path: &Path| {
        of(path)
            .into_iter()
            .map(|(line, _)| line)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lines(&home.file("Hall.md")),
        ["Aryn wakes.", "Aryn sleeps."]
    );
    assert_eq!(lines(&tavern), ["Red."]);
    file_batch::move_new(&tavern, &inn).unwrap();
    file_batch::move_new(&inn, &tavern).unwrap();
    assert_eq!(lines(&home.file("Hall.md")).len(), 2, "another note's name");
    assert_eq!(lines(&tavern), ["Red."]);

    // The name has another note now, and a note that gets its own id takes its versions along.
    let other = ID.replace('3', "4");
    let copy = |words: &str| text(words).replace(ID, &other);
    save(&inn, None, &text("Aryn sings."));
    save(&inn, Some(&text("Aryn sings.")), &copy("Aryn hums."));
    save(&inn, Some(&copy("Aryn hums.")), &copy("Aryn rests."));
    assert_eq!(lines(&inn)[0], "Aryn hums.");
    assert_eq!(lines(&inn).len(), 2, "its own two versions");
    assert_eq!(
        lines(&home.file("Hall.md")).len(),
        2,
        "and none of them here"
    );

    // A note gets its own id, the DM takes that back, and it gets another one.
    let yard = home.file("yard/Yard.md");
    let (words, last) = (text("Aryn waits."), ID.replace('3', "5"));
    let (second, last) = (copy("Aryn waits."), words.replace(ID, &last));
    save(&yard, None, &words);
    for step in [&words, &second, &words, &last].windows(2) {
        save(&yard, Some(step[0]), step[1]);
    }
    let of_last = home.history.list(Some((&yard, &|_| true)), None).unwrap();
    let [before] = &*of_last else {
        panic!("{of_last:?}");
    };
    assert_eq!(home.history.bytes(before.id).unwrap(), words.as_bytes());

    // A copy of the campaign has the same ids, and each of the two notes has its own versions.
    let hall = home.file("Hall.md");
    let copied = home.file("copy/Hall.md");
    save(&copied, None, &text("Aryn eats."));
    save(&copied, Some(&text("Aryn eats.")), &text("Aryn swims."));
    assert_eq!(lines(&copied), ["Aryn eats."]);
    assert_eq!(lines(&hall), ["Aryn wakes.", "Aryn sleeps."]);
    // A note can have its ending in capitals.
    let capitals = home.file("Hall.MD");
    outside::rename(&hall, &capitals).unwrap();
    save(&capitals, Some(&text("Aryn eats.")), &text("Aryn sits."));
    assert_eq!(
        lines(&capitals),
        ["Aryn eats.", "Aryn wakes.", "Aryn sleeps."]
    );
}

#[test]
fn a_save_does_not_wait_for_a_search_and_a_draft_names_each_line_once() {
    let home = Home::new();
    let note = home.file("Inn.md");
    save(&note, None, NOTE);
    save(&note, Some(NOTE), "New.\n");
    let during = |_: &str, _: &str| {
        save(&note, Some("New.\n"), "Other.\n");
        outside::write(&note, "New.\n").unwrap();
        None
    };
    assert!(home.history.list(None, Some(&during)).unwrap().is_empty());
    assert_eq!(home.list("").len(), 2, "the save in the middle of a search");

    let draft = json!({"source": "# Inn\n\nRed.\nBlue.\n", "words": "Red.\nBlue.\n"});
    let lost = rules::lost(draft.to_string().as_bytes(), None, true).unwrap();
    assert_eq!(lost, "# Inn\n\nRed.\nBlue.\n");
}
