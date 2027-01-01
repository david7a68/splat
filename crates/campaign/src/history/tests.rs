use super::{Version, Why, rules, store};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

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
