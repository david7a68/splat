//! Markdown note syntax shared by the app and saved data readers.

pub use splat_content::content::links::NOTE_LINK;

/// The frontmatter block with its fences, and the body after it. Line endings are not words: each
/// line may end in `\n`, `\r\n` or a lone `\r`, so a file whose opening fence ends in `\r\n`
/// and whose closing fence ends in `\n` keeps its frontmatter (and with it the note's id). The
/// block ends after the closing fence's own line ending; the closing fence comes after at least
/// one line.
pub fn split_note(text: &str) -> Option<(&str, &str)> {
    let mut at = text.len() - text.strip_prefix('\u{feff}').unwrap_or(text).len();
    // The line after the opening fence: 0 is the fence itself, and the closing fence comes after
    // at least one line.
    let mut lines = 0;
    while at < text.len() {
        let rest = &text[at..];
        let line = rest.find(['\r', '\n']).unwrap_or(rest.len());
        let ending = if rest[line..].starts_with("\r\n") {
            2
        } else {
            usize::from(line < rest.len())
        };
        let fence = &rest[..line] == "---";
        if lines == 0 && !(fence && ending > 0) {
            return None;
        }
        at += line + ending;
        if fence && lines > 1 {
            return Some((&text[..at], &text[at..]));
        }
        lines += 1;
    }
    None
}

/// The first number of an XP line: `XP 1,250 for 3 at 0 HP` is 1,250.
pub fn first_number(words: &str) -> Option<u64> {
    let start = words.find(|c: char| c.is_ascii_digit())?;
    let digits: String = words[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::split_note;

    #[test]
    fn the_fences_read_any_line_ending() {
        for (text, front, body) in [
            ("---\nid: 1\n---\nBody\n", "---\nid: 1\n---\n", "Body\n"),
            (
                "---\r\nid: 1\r\n---\r\nBody\r\n",
                "---\r\nid: 1\r\n---\r\n",
                "Body\r\n",
            ),
            ("---\r\nid: 1\n---\nBody\n", "---\r\nid: 1\n---\n", "Body\n"),
            ("---\nid: 1\r---", "---\nid: 1\r---", ""),
            ("\u{feff}---\nid: 1\n---\n", "\u{feff}---\nid: 1\n---\n", ""),
            ("---\n\n---\nBody", "---\n\n---\n", "Body"),
            (
                "---\na: 1\n---not the end\n---\nBody",
                "---\na: 1\n---not the end\n---\n",
                "Body",
            ),
        ] {
            assert_eq!(split_note(text), Some((front, body)), "{text:?}");
        }
        for text in [
            "Body\n---\n",
            "---\n---\n",
            "---\nid: 1\n",
            "--- \nid\n---\n",
            "---",
        ] {
            assert_eq!(split_note(text), None, "{text:?}");
        }
    }
}
