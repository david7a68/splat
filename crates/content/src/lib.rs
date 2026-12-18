//! Campaign content, note formats, and the mechanics shared by character and execution code.
pub mod combat;
pub mod content;
pub mod dice;
pub mod file_fault;
pub mod markdown_events;
pub mod matching;
pub mod memo;
pub mod recovery;

/// Read Markdown as LF. Keep the original bytes separately for write checks and Undo.
pub fn normalise_line_endings(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\r') {
        return std::borrow::Cow::Borrowed(text);
    }
    std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
}
