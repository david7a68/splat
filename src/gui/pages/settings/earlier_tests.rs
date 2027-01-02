//! The DM finds words that Splat replaced or removed, and takes them back.
use crate::fixtures::Seed;
use crate::gui::harness::{Shell, layout};
use crate::hermetic::{FIXED_NOW, with_now};
use crate::{Page, SettingsTab};
use splat_campaign::file_batch::{self, outside};
use splat_campaign::history::broken;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const SEARCH: &str = "Search earlier versions";

/// Splat writes each version in turn, this many hours ago. The last one is in the file now.
fn versions(path: &Path, texts: &[(u64, &str)]) {
    let mut before: Option<&str> = None;
    for (hours, text) in texts {
        let before = before.replace(text).map(str::as_bytes);
        with_now(FIXED_NOW - hours * 3600, || {
            file_batch::write(path, before, text.as_bytes()).unwrap();
        });
    }
}

fn captain(door: &str, song: &str) -> String {
    format!(
        "# Grey Captain\n\nThe Captain runs the night ferry at Saltmarsh.\n\n## Secrets\n\n- {door}\n- She owes Wren forty gold.\n\n## At the table\n\n{song}\n"
    )
}

/// A month of work: one note with three earlier versions, and 40 notes with one each.
fn month(shell: &mut Shell) -> PathBuf {
    let folder = shell.campaign().path;
    for at in 1..=40 {
        let text = |word: &str| format!("# Ferry stop {at}\n\nThe bell rings {word} at dusk.\n");
        let path = folder.join(format!("World/Ferry stop {at}.md"));
        versions(&path, &[(600, &text("twice")), (30 + at, &text("once"))]);
    }
    let note = folder.join("World/Grey Captain.md");
    let (red, blue) = (
        "The red door in the cellar opens with a silver key.",
        "The blue door in the cellar has no key.",
    );
    let (hums, sings) = ("She hums when she lies.", "She sings when the fog comes.");
    versions(
        &note,
        &[
            (50, &captain(red, hums)),
            (26, &captain(blue, hums)),
            (3, &captain(blue, sings)),
            (1, &captain("Nobody knows about the door.", sings)),
        ],
    );
    note
}

fn open(shell: &mut Shell) {
    shell.click("Settings");
    shell.click("Earlier versions");
    assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Earlier));
    settled(shell);
}

/// The search and the reader answer from the background.
fn settled(shell: &mut Shell) {
    shell.wait_until("the earlier versions", |root| {
        root.pages.settings.earlier.at_rest(root)
    });
}

#[test]
fn a_dm_finds_replaced_words_and_puts_a_deleted_file_back() {
    let mut shell = Shell::new("earlier-versions", Seed::World);
    shell.click("Settings");
    shell.click("Earlier versions");
    settled(&mut shell);
    shell.expect_words("No earlier versions yet");
    shell.capture("earlier-versions__00-none");
    let note = month(&mut shell);
    settled(&mut shell);
    shell.type_in(SEARCH, "silver KEY");
    settled(&mut shell);
    assert_eq!(
        shell.whole_rows("earlier-row:"),
        1,
        "one note had the words"
    );
    shell.expect_contains("The red door in the cellar opens with a silver key.");
    shell.expect_contains("Nobody knows about the door.");
    shell.capture("earlier-versions__01-found");
    shell.click("Copy this version");
    let copied = shell.clipboard_text().unwrap();
    assert!(
        copied.contains("silver key") && copied.contains("She hums"),
        "{copied}"
    );

    // Without the words, the same note has each of its versions, the newest one first.
    shell.click("Clear search");
    settled(&mut shell);
    shell.expect_words("Version 3 of 3");
    shell.expect_words("Replaced today 02:00");
    shell.click("Older version");
    shell.click("Older version");
    settled(&mut shell);
    shell.expect_words("Version 1 of 3");
    shell.expect_contains("silver key");

    // Splat gives the open note another name, and the Undo of that gives the old name back. The
    // note has no id, so its row is another one each time, below the row of another file.
    let first = note.with_file_name("Ferry stop 4.md");
    file_batch::remove_read(&first, &std::fs::read(&first).unwrap()).unwrap();
    let renamed = note.with_file_name("Captain.md");
    for (from, to) in [(&note, &renamed), (&renamed, &note)] {
        file_batch::move_new(from, to).unwrap();
        settled(&mut shell);
        shell.expect_words("Version 1 of 3");
        shell.click("Copy this version");
        let copied = shell.clipboard_text().unwrap();
        assert!(copied.contains("silver key"), "{to:?}: {copied}");
    }

    // The file goes, and one press puts the exact bytes back. Undo takes it away again.
    let seen = std::fs::read(&note).unwrap();
    file_batch::remove_read(&note, &seen).unwrap();
    // A later version of another note, so the Undo gives this one a new row in the history.
    let later = note.with_file_name("Ferry stop 3.md");
    file_batch::remove_read(&later, &std::fs::read(&later).unwrap()).unwrap();
    settled(&mut shell);
    shell.expect_words("Version 1 of 4");
    shell.expect_contains("silver key");
    shell.click("Newer version");
    shell.click("Newer version");
    shell.click("Newer version");
    settled(&mut shell);
    shell.expect_words("This file is not there now.");
    shell.capture("earlier-versions__02-gone");
    shell.click("Put the file back");
    settled(&mut shell);
    assert_eq!(std::fs::read(&note).unwrap(), seen);
    shell.expect_words("Grey Captain.md is back.");
    shell.expect_no_target("Put the file back", "the file is there");
    shell.press("ctrl-z");
    assert!(!note.exists(), "Undo");
    shell.press("ctrl-shift-z");
    assert_eq!(std::fs::read(&note).unwrap(), seen, "Redo");

    // Each file has its own result. An Undo of one leaves the other, and a hidden one asks first.
    let other = note.with_file_name("Ferry stop 2.md");
    let stop = std::fs::read(&other).unwrap();
    file_batch::remove_read(&other, &stop).unwrap();
    settled(&mut shell);
    shell.click_starting("Ferry stop 2 · ");
    settled(&mut shell);
    shell.expect_no_target("Undo put back Grey Captain.md", "it is not in the reader");
    shell.click("Put the file back");
    settled(&mut shell);
    shell.click_starting("Grey Captain · ");
    settled(&mut shell);
    shell.expect_no_target("Undo put back Ferry stop 2.md", "it is not in the reader");
    shell.click_through(&["Recent actions", "Undo put back Grey Captain.md"]);
    assert!(!note.exists() && std::fs::read(&other).unwrap() == stop);
    shell.press("ctrl-z");
    shell.expect_contains("Ferry stop 2.md is back. Press again to undo.");
    assert_eq!(
        std::fs::read(&other).unwrap(),
        stop,
        "the key names it first"
    );
    outside::write(&other, "Mine.\n").unwrap();
    shell.press("ctrl-z");
    assert_eq!(
        std::fs::read(&other).unwrap(),
        b"Mine.\n",
        "an outside edit"
    );

    // Another program makes the file again while the button still shows. Its words stay.
    settled(&mut shell);
    shell.expect_unclipped("Put the file back");
    outside::write(&note, "From Obsidian\n").unwrap();
    shell.click("Put the file back");
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "From Obsidian\n");
    shell.expect_contains("Grey Captain.md already exists. No file was replaced.");

    // With Lookup beside it, the reader takes the place of the list.
    shell.press("ctrl-k");
    settled(&mut shell);
    shell.expect_contains("From Obsidian");
    shell.expect_no_target(SEARCH, "the page has room for the reader only");
    shell.capture("earlier-versions__04-narrow-reader");
    shell.click("All earlier versions");
    shell.expect_unclipped(SEARCH);
    shell.expect_no_target("Copy this version", "the page has room for the list only");
    shell.capture("earlier-versions__05-narrow-list");
    shell.click_starting("Ferry stop 2 · ");
    settled(&mut shell);
    shell.click("Open in Lookup");
    shell.settle();
    let open = shell.lookup_entry_name();
    assert_eq!(
        open.as_deref(),
        Some("Ferry stop 2"),
        "the note is beside it"
    );
    shell.expect_unclipped("Copy this version");
}

#[test]
fn the_menu_of_a_note_opens_its_earlier_versions() {
    let mut shell = Shell::new("earlier-from-note", Seed::World);
    let rook = shell.world_entry("NPCs/Rook Ambry.md", "npc", "");
    let path = shell.campaign().path.join("NPCs/Rook Ambry.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let new = text.replace("A note for tonight.", "He left.");
    file_batch::write(&path, Some(text.as_bytes()), new.as_bytes()).unwrap();
    shell.show_page(Page::World);
    shell.open_note(rook);
    shell.click_through(&["More actions for Rook Ambry", "Earlier versions"]);
    settled(&mut shell);
    shell.expect_focus(SEARCH);
    shell.expect_contains("A note for tonight.");
    shell.expect_contains("He left.");
    shell.expect_words("Only Rook Ambry");
    shell.capture("earlier-from-note__00-only");
    shell.press("alt-left");
    assert_eq!(shell.page(), Page::World, "Back goes to the note");

    // A note with a part of that name has no earlier version, and no other note takes its place.
    let ambry = shell.world_entry("NPCs/Ambry.md", "npc", "");
    shell.open_note(ambry);
    shell.click_through(&["More actions for Ambry", "Earlier versions"]);
    settled(&mut shell);
    shell.expect_words("Splat has no earlier version of Ambry.");
    shell.expect_no_target("Copy this version", "no version of this note");
    shell.capture("earlier-from-note__01-none");
    shell.click("Show all files");
    settled(&mut shell);
    shell.expect_contains("A note for tonight.");

    // Obsidian renames the note. It is the same note, and a second copy of it cannot come back.
    let renamed = path.with_file_name("Rook the Pilot.md");
    outside::rename(&path, &renamed).unwrap();
    shell.update_and_notify(|root| root.pages.settings.earlier.look_again());
    settled(&mut shell);
    shell.click("Put the file back");
    assert!(!path.exists(), "the notes that Splat read before are old");
    shell.expect_contains("This note is now in ");
    shell.update_and_notify(|root| root.app.check_files());
    shell.wait_until("the new file name", |root| {
        let index = root.app.lookup.index().unwrap();
        index.path_with_id(rook).as_ref() == Some(&renamed)
    });
    shell.update_and_notify(|root| root.pages.settings.earlier.look_again());
    settled(&mut shell);
    shell.expect_contains("NPCs/Rook the Pilot.md");
    shell.expect_contains("He left.");
    shell.expect_no_target("Put the file back", "the note has another name");

    // No list of notes has the campaign's own note. It too comes back only when no file has it.
    let own = shell.campaign().path.join("Campaign.md");
    let text = std::fs::read_to_string(&own).unwrap();
    let toll = |price: &str| format!("{text}\nThe toll is {price}.\n");
    versions_from(&own, &text, &toll("one silver"));
    versions_from(&own, &toll("one silver"), &toll("two gold"));
    let renamed = own.with_file_name("Marches.md");
    outside::rename(&own, &renamed).unwrap();
    shell.update_and_notify(|root| root.pages.settings.earlier.look_again());
    settled(&mut shell);
    shell.click_starting("Campaign · ");
    settled(&mut shell);
    shell.expect_contains("The toll is one silver.");
    shell.click("Put the file back");
    assert!(!own.exists(), "a second copy of the campaign's note");
    shell.expect_contains("Marches.md.");
    outside::rename(&renamed, renamed.with_extension("old")).unwrap();
    shell.click("Put the file back");
    assert_eq!(std::fs::read_to_string(&own).unwrap(), toll("one silver"));
}

/// The menu of `path` opened the page.
fn of_file(shell: &mut Shell, path: &Path) {
    let path = path.to_owned();
    shell.update_and_notify(move |root| super::earlier::open_file(root, &path));
    settled(shell);
}

/// Splat reads the folders again, and no file has this note.
fn gone(shell: &mut Shell, note: u128) {
    let note = Uuid::from_u128(note);
    shell.update_and_notify(|root| root.app.check_files());
    shell.wait_until("the note to be gone", move |root| {
        let index = root.app.lookup.index().unwrap();
        let mut sessions = root.app.sessions.gv_notes().iter();
        index.path_with_id(note).is_none() && sessions.all(|own| own.id != note)
    });
    shell.update_and_notify(|root| root.pages.settings.earlier.look_again());
    settled(shell);
}

fn shows(shell: &mut Shell, words: &str) -> bool {
    shell.has_text(|text| text.contains(words))
}

/// The rows of one question never stay for the next one.
#[test]
fn another_note_at_the_same_path_has_its_own_versions() {
    let mut shell = Shell::new("earlier-next-question", Seed::World);
    let path = shell.campaign().path.join("World/Mill.md");
    let text = |id: u128, words: &str| {
        let id = Uuid::from_u128(id);
        format!("---\nsplat_id: {id}\n---\n\n# Mill\n\n{words}\n")
    };
    let stands = [
        (3, &*text(1, "The wheel stands.")),
        (2, &text(1, "It turns.")),
    ];
    versions(&path, &stands);
    of_file(&mut shell, &path);
    shell.expect_contains("The wheel stands.");
    // Obsidian gives the name to another note.
    outside::rename(&path, path.with_file_name("Old mill.md")).unwrap();
    outside::write(&path, text(2, "The millstone.")).unwrap();
    of_file(&mut shell, &path);
    shell.expect_words("Splat has no earlier version of Mill.");
    shell.expect_no_target("Copy this version", "the version of another note");
    assert!(!shows(&mut shell, "The wheel stands."));
    // And then to a plain note, which has only its own versions.
    outside::rename(&path, path.with_file_name("Millstone.md")).unwrap();
    outside::write(&path, "# Mill\n\nFlour.\n").unwrap();
    of_file(&mut shell, &path);
    shell.expect_words("Splat has no earlier version of Mill.");
    versions_from(&path, "# Mill\n\nFlour.\n", "# Mill\n\nRye.\n");
    of_file(&mut shell, &path);
    assert_eq!(shell.whole_rows("earlier-row:"), 1);
    shell.expect_contains("Flour.");
    shell.expect_no_target("Older version", "the note had only one");
    // A note that lost its properties still has its versions: no other file has its id.
    let old = path.with_file_name("Old mill.md");
    outside::write(&old, "# Mill\n\nIt turns.\n").unwrap();
    of_file(&mut shell, &path);
    assert_eq!(shell.whole_rows("earlier-row:"), 2);

    // A question with no answer shows no row, and the next answer has them again.
    shell.click("Show all files");
    settled(&mut shell);
    shell.expect_contains("The wheel stands.");
    shell.click_starting("Mill · today 01:00 · ");
    settled(&mut shell);
    let dir = tempfile::tempdir().unwrap();
    let fault = broken(dir.path(), dir.path());
    let history = shell.update_app(|app| app.recovery.history.replace(fault));
    settled(&mut shell);
    shell.expect_contains("history.sqlite");
    assert!(!shows(&mut shell, "The wheel stands."));
    std::fs::remove_dir(dir.path().join("history.sqlite")).unwrap();
    shell.click("Try again");
    settled(&mut shell);
    shell.expect_words("No earlier versions yet");
    shell.update_app(|app| app.recovery.history = history);
    settled(&mut shell);
    shell.expect_contains("The wheel stands.");
    // The file that was open is open again. The other one has the first row.
    shell.click("Copy this version");
    let copied = shell.clipboard_text().unwrap();
    assert!(copied.contains("The wheel stands."), "{copied}");
}

/// A copy of a campaign has the same ids. Splat puts a file back into the open campaign, its
/// session folder or a package, and into no other folder.
#[test]
fn each_campaign_has_its_own_earlier_versions() {
    let mut shell = Shell::new("earlier-owners", Seed::World);
    let here = shell.campaign();
    crate::gui::tests::add_campaigns(&mut shell, [("copy".into(), "The copy".into())]);
    let copy = shell.read_app(|app| {
        let mut all = app.campaigns.all().iter();
        all.find(|own| own.name == "The copy").unwrap().clone()
    });
    let text = |id: u128, words: &str| {
        let id = Uuid::from_u128(id);
        format!(
            "---\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Ferry\n---\n\n# Ferry\n\n{words}\n"
        )
    };
    let [ours, theirs] = [&here, &copy].map(|own| own.path.join("World/Ferry.md"));
    for (path, words) in [(&ours, "It leaks."), (&theirs, "It sank.")] {
        versions(path, &[(3, &text(7, words)), (2, &text(7, "It floats."))]);
    }
    open(&mut shell);
    assert_eq!(
        shell.whole_rows("earlier-row:"),
        2,
        "a row for each of the two"
    );
    for (path, its, other) in [
        (&ours, "It leaks.", "It sank."),
        (&theirs, "It sank.", "It leaks."),
    ] {
        of_file(&mut shell, path);
        shell.expect_contains(its);
        assert!(!shows(&mut shell, other), "{path:?}");
        file_batch::remove_read(path, &std::fs::read(path).unwrap()).unwrap();
    }
    let blocked = |shell: &mut Shell, path: &Path, why: &str| {
        of_file(shell, path);
        let button = shell.expect_unclipped("Put the file back");
        shell.click("Put the file back");
        assert!(!path.exists());
        shell.hint_at(button.center(), why);
    };
    let no_owner = "No open campaign or package has this folder. Copy this version.";
    blocked(
        &mut shell,
        &theirs,
        "Open The copy first. The file belongs to it.",
    );
    shell.update_and_notify(move |root| root.app.campaigns.remove_from_splat(copy.id));
    blocked(&mut shell, &theirs, no_owner);

    // The session folder of the open campaign, outside its own folder.
    let sessions = here.path.with_file_name("Journals");
    std::fs::create_dir(&sessions).unwrap();
    let own = here.path.join("Campaign.md");
    let setting = format!("splat_session_folder: {}\n", sessions.display());
    let words = std::fs::read_to_string(&own).unwrap();
    outside::write(
        &own,
        words.replace("splat_session_folder: Sessions\n", &setting),
    )
    .unwrap();
    shell.reload_index(None);
    let folder = shell.read_app(|app| app.lookup.index().unwrap().timeline_folder.clone());
    assert_eq!(folder.as_ref(), Some(&sessions), "the new session folder");
    let night = sessions.join("Night.md");
    let session = |words: &str| {
        let id = Uuid::from_u128(8);
        format!("---\nsession_id: {id}\nsession_number: 1\n---\n\n{words}\n")
    };
    versions(&night, &[(3, &session("Rain.")), (2, &session("Snow."))]);
    file_batch::remove_read(&night, session("Snow.").as_bytes()).unwrap();
    of_file(&mut shell, &night);
    shell.expect_unclipped("Put the file back");
    // A file whose properties do not read still claims the session.
    let damaged = night.with_file_name("Copy.md");
    let claims = session("Snow.").replace("session_number: 1", "session_number: [");
    outside::write(&damaged, claims).unwrap();
    shell.click("Put the file back");
    assert!(!night.exists(), "a second file of one session");
    shell.expect_contains("This note is now in ");
    outside::rename(&damaged, damaged.with_extension("old")).unwrap();
    gone(&mut shell, 8);
    shell.click("Put the file back");
    assert_eq!(std::fs::read_to_string(&night).unwrap(), session("Snow."));
    // A sync gives the campaign its other session folder: no act changes this one now.
    let here_now = std::fs::read_to_string(&own).unwrap();
    outside::write(&own, &words).unwrap();
    shell.press("ctrl-z");
    assert!(night.exists(), "the folder is not the campaign's");
    outside::write(&own, &here_now).unwrap();
    shell.click("Undo put back Night.md");
    assert!(!night.exists());
    outside::write(&own, &words).unwrap();
    shell.press("ctrl-shift-z");
    assert!(!night.exists(), "the folder is not the campaign's");
    shell.expect_contains(no_owner);
    outside::write(&own, &here_now).unwrap();
    // Redo looks for another file of the session again, also outside the session folder. A refused
    // Redo ends, so each of the two starts with a new act.
    let archive = here.path.join("Archive/Night.md");
    for other in [&damaged, &archive] {
        shell.reload_index(None);
        gone(&mut shell, 8);
        shell.click("Put the file back");
        assert!(night.exists());
        shell.press("ctrl-z");
        assert!(!night.exists());
        outside::create(other, session("Hail.")).unwrap();
        shell.press("ctrl-shift-z");
        assert!(!night.exists(), "a second file of one session: {other:?}");
        shell.expect_contains(&format!("This note is now in {}.", other.display()));
        outside::rename(other, other.with_extension("old")).unwrap();
    }
    // A sync brings the session folder after Splat read the campaign, and the session is in it.
    versions(&archive, &[(3, &session("Fog.")), (2, &session("Hail."))]);
    file_batch::remove_read(&archive, session("Hail.").as_bytes()).unwrap();
    let parked = sessions.with_file_name("Parked");
    outside::rename(&sessions, &parked).unwrap();
    outside::create(parked.join("Night.md"), session("Sleet.")).unwrap();
    shell.reload_index(None);
    let folder = shell.read_app(|app| app.lookup.index().unwrap().timeline_folder.clone());
    assert_eq!(folder, None, "the folder is not there yet");
    of_file(&mut shell, &archive);
    shell.expect_unclipped("Put the file back");
    outside::rename(&parked, &sessions).unwrap();
    shell.click("Put the file back");
    assert!(!archive.exists(), "a second file of one session");
    shell.expect_contains(&format!("This note is now in {}.", night.display()));

    // A package.
    let package = shell.read_app(|app| app.campaigns.modules()[0].path.clone());
    let note = package.join("Ferry.md");
    versions(&note, &[(3, &text(9, "Oak.")), (2, &text(9, "Ash."))]);
    file_batch::remove_read(&note, text(9, "Ash.").as_bytes()).unwrap();
    of_file(&mut shell, &note);
    shell.expect_unclipped("Put the file back");
    let renamed = note.with_file_name("Boat.md");
    outside::write(&renamed, text(9, "Elm.")).unwrap();
    shell.click("Put the file back");
    assert!(!note.exists(), "a second file of one note");
    outside::rename(&renamed, renamed.with_extension("old")).unwrap();
    gone(&mut shell, 9);
    shell.click("Put the file back");
    assert_eq!(std::fs::read_to_string(&note).unwrap(), text(9, "Ash."));
}

#[test]
fn a_history_that_cannot_keep_says_so_in_the_rail() {
    let mut shell = Shell::new("earlier-fault", Seed::World);
    let folder = shell.read_app(|app| app.ui_store.draft_path(None).unwrap());
    std::fs::create_dir_all(folder.with_file_name("history.sqlite")).unwrap();
    let note = shell.campaign().path.join("World/Ford.md");
    versions(&note, &[(2, "# Ford\n\nDeep.\n"), (1, "# Ford\n\nDry.\n")]);
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "# Ford\n\nDry.\n");
    shell.settle();
    shell.click("Earlier versions not kept");
    settled(&mut shell);
    shell.expect_contains("Splat cannot keep earlier versions in history.sqlite.");
    shell.capture("earlier-versions__03-fault");
    // The disk is good again, and the next save keeps its version.
    std::fs::remove_dir(folder.with_file_name("history.sqlite")).unwrap();
    versions_from(&note, "# Ford\n\nDry.\n", "# Ford\n\nA ferry.\n");
    settled(&mut shell);
    shell.expect_no_target("Earlier versions not kept", "the history works");
    shell.expect_contains("Dry.");
}

fn versions_from(path: &Path, before: &str, after: &str) {
    file_batch::write(path, Some(before.as_bytes()), after.as_bytes()).unwrap();
}

#[test]
fn earlier_versions_layout() {
    let views = layout(
        "earlier-versions-layout",
        Seed::World,
        |shell| {
            month(shell);
            open(shell);
            if shell.has_target("id:earlier-list") && !shell.has_target("Copy this version") {
                shell.click_starting("Grey Captain · ");
                settled(shell);
            }
        },
        |shell| {
            shell.expect_unclipped("Copy this version");
            let rows = shell.whole_rows("earlier-row:");
            let heading = shell.expect_unclipped("In the file now");
            (rows, heading.size.width)
        },
    );
    let rows = views.map(|(rows, _)| *rows);
    let width = views.map(|(_, width)| *width);
    // A higher window shows more files, until each of them has a row.
    assert!(
        rows.compact < rows.desktop && rows.desktop < rows.tall,
        "{rows:?}"
    );
    assert_eq!((rows.tall, rows.full_4k), (41, 41));
    // At one height, a wider window gives each text longer lines.
    assert!(width.compact < width.desktop, "{width:?}");
    assert!(width.narrow < width.desktop, "{width:?}");
    assert!(width.tall < width.full_4k, "{width:?}");
}
