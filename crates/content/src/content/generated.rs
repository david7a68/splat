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

pub struct Parts<'a> {
    pub generated: &'a str,
    pub notes: &'a str,
    pub intact: bool,
}
pub fn parts(text: &str) -> Parts<'_> {
    if let Some((generated, tail)) = text.rsplit_once(MARKER)
        && let Some((hash, notes)) = tail.split_once(" -->\n")
    {
        return Parts {
            generated,
            notes,
            intact: hash == checksum(generated),
        };
    }
    Parts {
        generated: text,
        notes: PERSONAL_NOTES,
        intact: false,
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
pub fn stamped(generated: &str, notes: &str) -> String {
    format!("{generated}{MARKER}{} -->\n{notes}", checksum(generated))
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
