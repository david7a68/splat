//! The DM finds words that Splat replaced or removed, and takes them back.
use crate::SettingsTab;
use crate::fixtures::Seed;
use crate::gui::harness::{Shell, layout};
use crate::hermetic::{FIXED_NOW, with_now};
use splat_campaign::file_batch::{self, outside};
use std::path::{Path, PathBuf};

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
