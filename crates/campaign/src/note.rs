pub use splat_content::content::links::NOTE_LINK;
pub use splat_content::split_note;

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
