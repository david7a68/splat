//! A generated character note and the personal notes kept on every refresh.
use super::Entry;
use pulldown_cmark::{Event, Tag};
use sha2::{Digest, Sha256};
use std::borrow::Cow;

pub const MARKER: &str = "\n<!-- splat-generated-sha256:";
pub const PERSONAL_NOTES: &str =
    "\n## Personal notes\n\nThis section is kept when the sheet refreshes.\n";

/// True for the data that Splat wrote in a note. The words below it are the DM's.
pub fn starts_data(event: &Event<'_>, words: &str) -> bool {
    match event {
        Event::Start(Tag::BlockQuote(_)) => words.starts_with("> [!note]- Splat data"),
        Event::Html(_) => words.starts_with(MARKER.trim_start()),
        _ => false,
    }
}

/// A generated note as its words: a byte order mark and `\r\n` make no difference.
pub struct Parts<'a> {
    text: Cow<'a, str>,
    generated: usize,
    notes: Option<usize>,
    pub intact: bool,
}

impl Parts<'_> {
    pub fn generated(&self) -> &str {
        &self.text[..self.generated]
    }

    /// The DM's words below the generated part. None when nothing in the note shows where they start.
    pub fn notes(&self) -> Option<&str> {
        self.notes.map(|at| &self.text[at..])
    }
}

/// The DM's words start at the first checksum line or the first heading of the personal notes,
/// whichever is higher. Splat writes no such heading above its checksum line, and a checksum line
/// below the heading came with words that the DM pasted. This gives the end of the generated part,
/// the end of that line, and the words of a checksum line.
fn first_line_of_notes(text: &str) -> Option<(usize, usize, Option<&str>)> {
    let heading = PERSONAL_NOTES.trim_start().lines().next();
    let mut end = 0;
    text.split_inclusive('\n').find_map(|line| {
        let start = end;
        end += line.len();
        let checksum = line.strip_prefix(MARKER.trim_start());
        (checksum.is_some() || Some(line.trim_end()) == heading).then_some((
            start.saturating_sub(1),
            end,
            checksum,
        ))
    })
}

/// The part of a note above the DM's words.
pub fn above_notes(text: &str) -> &str {
    first_line_of_notes(text).map_or(text, |(end, ..)| &text[..end])
}

pub fn parts(text: &str) -> Parts<'_> {
    let text = crate::normalise_line_endings(text.strip_prefix('\u{feff}').unwrap_or(text));
    let (generated, notes, intact) = match first_line_of_notes(&text) {
        None => (text.len(), None, false),
        Some((start, _, None)) => (start, Some(start), false),
        Some((start, end, Some(line))) => {
            let (hash, after) = line.split_once("-->").unwrap_or_default();
            // Words after the comment on its own line are the DM's too.
            let words = if after.trim().is_empty() { "" } else { after };
            let intact = hash.trim() == checksum(&text[..start]);
            (start, Some(end - words.len()), intact)
        }
    };
    Parts {
        text,
        generated,
        notes,
        intact,
    }
}

/// The HP that a sheet had when Splat read it, as its note says it.
pub fn hp_sentence(hp: i64, temporary: i64) -> String {
    format!(" HP: {hp}; temporary HP: {temporary}.")
}

/// The words to search in a note. A sheet's note loses the HP sentence that Splat wrote, because
/// Party has the present HP. With one other letter in it the sentence is the DM's, and it stays.
pub fn searched_body(entry: &Entry) -> Cow<'_, str> {
    let sheet = entry.fields.contains_key("splat_external");
    let initial = entry.fields.get("splat_initial").filter(|_| sheet);
    let hp = |key: &str| initial?.get(key)?.as_i64();
    match (hp("hp"), hp("temporary_hp")) {
        (Some(hp), Some(temporary)) => {
            Cow::Owned(entry.body.replacen(&hp_sentence(hp, temporary), "", 1))
        }
        _ => Cow::Borrowed(&entry.body),
    }
}

pub fn checksum(generated: &str) -> String {
    format!("{:x}", Sha256::digest(generated.as_bytes()))
}
/// The heading of the personal notes starts the DM's words. In a description from D&D Beyond it
/// gets a backslash, so that it is a line of text there.
pub fn stamped(generated: &str, notes: &str) -> String {
    let generated = &generated.replace("\n## Personal notes", "\n\\## Personal notes");
    format!("{generated}{MARKER}{} -->\n{notes}", checksum(generated))
}

#[test]
fn the_heading_of_the_personal_notes_in_a_description_starts_no_notes() {
    let notes = format!("{PERSONAL_NOTES}Mine.\n");
    let note = stamped("# Wand\n\n## Personal notes\n\nIt hums.\n", &notes);
    let parts = parts(&note);
    assert!(parts.intact && parts.generated().ends_with("It hums.\n"));
    assert_eq!(parts.notes(), Some(&*notes));
}

#[test]
fn only_the_hp_that_splat_wrote_in_a_sheet_leaves_the_search() {
    let sheet = "splat_external: {provider: test}\nsplat_initial: {hp: 27, temporary_hp: 0}";
    let searched = |fields: &str, hp: &str| {
        let fields = format!(
            "splat_id: {}\nsplat_kind: creature\nsplat_name: Iselle\nsplat_creature: {{}}\n{fields}\n",
            uuid::Uuid::new_v4()
        );
        let body = format!("Level 6 Elf · Wizard.{hp} Iselle owes the smith.\n");
        let text = super::formats::fixture("Iselle.md", &fields, &body).unwrap();
        let entry = Entry::parse("Iselle.md", &text).unwrap();
        let words = searched_body(&entry);
        words.trim_start().lines().next().unwrap().to_owned()
    };
    let written = hp_sentence(27, 0);
    let without = "Level 6 Elf · Wizard. Iselle owes the smith.";
    assert_eq!(searched(sheet, &written), without);
    for (fields, hp) in [
        (sheet, " HP: 27 before Emberfall; temporary HP: 0."),
        (sheet, " HP: 12; temporary HP: 0."),
        ("splat_initial: {hp: 27, temporary_hp: 0}", &written),
        ("", &written),
    ] {
        let words = format!("Level 6 Elf · Wizard.{hp} Iselle owes the smith.");
        assert_eq!(searched(fields, hp), words, "{fields}");
    }
}
