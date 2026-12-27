//! Campaign content, note formats, and the mechanics shared by character and execution code.
pub mod combat;
pub mod content;
pub mod dice;
pub mod file_fault;
pub mod markdown_events;
pub mod matching;
pub mod memo;
pub mod recovery;
pub mod stamp;
pub mod watch;

pub fn normalise_line_endings(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\r') {
        return std::borrow::Cow::Borrowed(text);
    }
    std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// The properties with their fences, and the text under them.
pub fn split_note(text: &str) -> Option<(&str, &str)> {
    let mut at = text.len() - text.strip_prefix('\u{feff}').unwrap_or(text).len();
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

/// The YAML of the properties: the lines between the fences, as they are.
pub fn properties_yaml(text: &str) -> Option<&str> {
    let front = split_note(text)?.0.trim_start_matches('\u{feff}');
    let inner = front.strip_prefix("---")?;
    let inner = inner.strip_prefix("\r\n").unwrap_or_else(|| &inner[1..]);
    inner.trim_end_matches(['\r', '\n']).strip_suffix("---")
}
