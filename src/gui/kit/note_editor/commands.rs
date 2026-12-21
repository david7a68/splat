//! The `/` commands: what the words after the mark can mean.
use super::link_source::NoteLinks;
use crate::world::{BUILTINS, WorldDefinition};
use splat_content_ui::note_editor::slice;
use splat_content_ui::note_editor::table::Size;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Link,
    Create(&'static WorldDefinition),
    GenerateNpc,
    Image,
    Table(Result<Size, &'static str>),
}

impl Command {
    pub(super) fn word(self) -> &'static str {
        match self {
            Self::Link => "Link a note",
            Self::Create(definition) => definition.command,
            Self::GenerateNpc => "Generate NPC",
            Self::Image => "Image from a file…",
            Self::Table(_) => "Insert table",
        }
    }

    /// `alone`: the only row, so a table's size is already chosen.
    pub(super) fn hint(self, alone: bool, links: &NoteLinks, owner: &str) -> String {
        match self {
            Self::Link => "Find a note and link it".into(),
            Self::Create(definition) => match links.entry_name(definition.kind(), owner) {
                Some(name) => format!("Continue “{}”", name.words),
                None => definition.description.into(),
            },
            Self::GenerateNpc if links.held_npc().is_some() => "Continue the NPC draft".into(),
            Self::GenerateNpc => "Roll a new NPC and link it".into(),
            Self::Image => "PNG, JPEG or WebP".into(),
            Self::Table(_) if !alone => "3 × 3 · Set size with /4x3".into(),
            Self::Table(Ok(size)) if !previews(size) => {
                let (rows, columns) = (size.rows(), size.columns());
                format!("{rows} × {columns} · First row is the header")
            }
            Self::Table(_) => "First row is the header".into(),
        }
    }

    pub(super) fn matches(self, typed: &str) -> bool {
        let (typed, word) = (typed.to_lowercase(), self.word().to_lowercase());
        word.starts_with(&typed) || word.split(' ').any(|part| part.starts_with(&typed))
    }
}

/// A table small enough to draw as a grid beside its size.
pub(super) fn previews(size: Size) -> bool {
    size.rows() <= 6 && size.columns() <= 6
}

pub(super) fn table_command(typed: &str) -> Option<Command> {
    let typed = typed.to_lowercase();
    if "table".starts_with(&typed) || "insert table".starts_with(&typed) {
        return Some(Command::Table(Ok(Size::DEFAULT)));
    }
    let size = typed.strip_prefix("insert ").unwrap_or(&typed);
    let size = size.strip_prefix("table ").unwrap_or(size);
    let digits = |words: &str| words.bytes().all(|c| c.is_ascii_digit());
    let Some((rows, columns)) = size.split_once(['x', '×']) else {
        let unsized_table = Command::Table(Err("Type rows × columns, such as /4x3."));
        return digits(size).then_some(unsized_table);
    };
    if rows.is_empty() || !digits(rows) || !digits(columns) {
        return None;
    }
    let none = |count: &str| count.trim_matches('0').is_empty();
    Some(Command::Table(if columns.is_empty() {
        Err("Type the number of columns.")
    } else if none(rows) || none(columns) {
        Err("Use at least 1 row and 1 column.")
    } else {
        let size = rows.parse().ok().zip(columns.parse().ok());
        size.and_then(|(rows, columns)| Size::checked(rows, columns))
            .ok_or("Use positive sizes up to 10,000 cells.")
    }))
}

/// `block`: the command is alone on its line, where a table can go.
pub(super) fn commands(typed: &str, block: bool) -> Vec<Command> {
    if typed.contains('\n') {
        return Vec::new();
    }
    let table = table_command(typed).filter(|_| block && typed.len() <= 24);
    std::iter::once(Command::Link)
        .chain(BUILTINS.iter().map(Command::Create))
        .chain([Command::GenerateNpc, Command::Image])
        .filter(|command| command.matches(typed))
        .chain(table)
        .collect()
}

/// A `/` just before the caret, where a line or a word starts.
pub(super) fn starts_command(words: &str, caret: usize) -> bool {
    let mut before = slice(words, 0..caret).chars().rev();
    before.next() == Some('/') && before.next().is_none_or(char::is_whitespace)
}

/// The command typed at the end of `before`: its first byte and the words after the mark.
pub(super) fn name_command(before: &str) -> Option<(usize, &str)> {
    let (_, typed) = before.rsplit('\n').next()?.rsplit_once('/')?;
    let start = before.len() - typed.len() - 1;
    starts_command(before, start + 1).then_some((start, typed))
}

/// The key of a command's unfinished name: its line's number and words.
pub(super) fn command_owner(before: &str) -> String {
    let line = before.matches('\n').count() + 1;
    format!("/{line} {}", before.rsplit('\n').next().unwrap_or_default())
}

/// Where the command of an unfinished name still is in the note.
pub(super) fn saved_command(
    words: &str,
    definition: &'static WorldDefinition,
    owner: &str,
) -> Option<Range<usize>> {
    let (number, prefix) = owner.strip_prefix('/')?.split_once(' ')?;
    let line = number.parse::<usize>().ok()?.checked_sub(1)?;
    let start: usize = words.split_inclusive('\n').take(line).map(str::len).sum();
    let end = start + prefix.len();
    let before = words.get(..end)?;
    let (slash, typed) = name_command(before)?;
    let same = command_owner(before) == owner && Command::Create(definition).matches(typed);
    let ends = words[end..].chars().next().is_none_or(char::is_whitespace);
    (same && ends).then_some(slash..end)
}

/// The words after `[[` while they can still name a note.
pub(super) fn link_words(typed: &str) -> Option<&str> {
    let ends = ["\n", "\r", "[[", "]]"];
    (!ends.iter().any(|end| typed.contains(end)) && typed.chars().count() <= 64).then_some(typed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_opens_only_where_it_starts_a_name_or_a_word() {
        for (words, opens) in [
            ("/", true),
            ("Met /", true),
            ("Met\n/", true),
            ("and/", false),
            ("3/", false),
            ("https:/", false),
            ("Met ", false),
        ] {
            assert_eq!(starts_command(words, words.len()), opens, "{words:?}");
        }
        for typed in ["", "npc", "Generate NPC"] {
            assert!(Command::GenerateNpc.matches(typed), "{typed:?}");
        }
        assert!(Command::Link.matches("LIN"));
        for (typed, block) in [(" ", true), ("x", true), ("4x3", false)] {
            assert!(commands(typed, block).is_empty(), "{typed:?}");
        }
        let sized = Command::Table(Ok(Size::checked(4, 3).unwrap()));
        for typed in ["4x3", "4X3", "4×3", "table 4x3", "insert table 4x3"] {
            assert_eq!(commands(typed, true), [sized], "{typed:?}");
        }
        for typed in ["4", "table 4x", "0x1", "1x0", "200x200"] {
            let found = commands(typed, true);
            assert!(matches!(found[..], [Command::Table(Err(_))]), "{typed:?}");
        }
        assert_eq!(commands("table", true), [Command::Table(Ok(Size::DEFAULT))]);
        assert_eq!(link_words("Bran"), Some("Bran"));
        assert_eq!(link_words("Bran\n"), None);
        assert_eq!(link_words("Bran]]"), None);
    }
}
