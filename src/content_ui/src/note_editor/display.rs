//! Only the input field uses offsets in displayed text. Everything the draft, the
//! clipboard commands and other views keep is a position in the original Markdown.
use super::markdown_keys::MarkdownKey;
use super::projection::{Projection, copy_except};
use super::{BlockKind, NoteModel, SeatByte, Taken, View, ViewSelection};
use std::ops::Range;
use std::sync::{Arc, OnceLock};

const NOTE_CLIPBOARD: &str = "splat:markdown\n";

/// The two representations travel together. Only note metadata can turn a
/// plain clipboard string into a formatted paste.
pub struct CopiedNote<'a> {
    text: Option<&'a str>,
    markdown: &'a str,
}

pub enum NotePaste<'a> {
    Link(super::history::Edit),
    Words(&'a str),
}

impl<'a> CopiedNote<'a> {
    pub fn read(text: Option<&'a str>, metadata: &'a str) -> Option<Self> {
        Some(Self {
            text,
            markdown: metadata.strip_prefix(NOTE_CLIPBOARD)?,
        })
    }

    /// Test the whole link before considering the display text. Identical
    /// Markdown can use the input's ordinary same-text edit to preserve spans.
    pub fn paste(self, model: &mut NoteModel) -> NotePaste<'a> {
        if let Some(edit) = model.paste_copied_link(self.markdown) {
            return NotePaste::Link(edit);
        }
        match (self.text, model.copied(std::iter::empty())) {
            (Some(text), Some((old, markdown))) if old == text && markdown == self.markdown => {
                NotePaste::Words(text)
            }
            _ => NotePaste::Words(self.markdown),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) enum PendingStyle {
    #[default]
    Plain,
    Bold,
    Italic,
    Both,
}

impl PendingStyle {
    pub(super) fn toggle(&mut self, key: MarkdownKey) {
        use MarkdownKey::{Emphasis, Strong};
        use PendingStyle::{Bold, Both, Italic, Plain};
        *self = match (*self, key) {
            (Plain, Strong) | (Both, Emphasis) => Bold,
            (Plain, Emphasis) | (Both, Strong) => Italic,
            (Bold, Emphasis) | (Italic, Strong) => Both,
            _ => Plain,
        };
    }

    /// Keep blanks outside the pair and a caret at the end of a word inside it.
    /// An inline style cannot cross a paragraph break or wrap an empty line.
    pub(super) fn wrap(
        self,
        added: &str,
        prefix: usize,
        selection: &mut ViewSelection,
    ) -> Option<String> {
        let marks = match self {
            Self::Plain => return None,
            Self::Bold => "**",
            Self::Italic => "*",
            Self::Both => "***",
        };
        let words = added.trim();
        if words.is_empty() || words.contains('\n') {
            return None;
        }
        let start = added.len() - added.trim_start().len();
        let end = start + words.len();
        let moved = |at: SeatByte| {
            let open = usize::from(at.get() >= prefix + start);
            let close = usize::from(at.get() > prefix + end);
            SeatByte::new(at.get() + (open + close) * marks.len())
        };
        selection.anchor = moved(selection.anchor);
        selection.head = moved(selection.head);
        Some(format!(
            "{}{marks}{words}{marks}{}",
            &added[..start],
            &added[end..]
        ))
    }
}

#[derive(Clone, Debug)]
pub(super) enum Presentation {
    Formatted(OnceLock<Option<Arc<Projection>>>),
    Source,
}

impl Default for Presentation {
    fn default() -> Self {
        Self::Formatted(OnceLock::new())
    }
}

impl Presentation {
    pub(super) fn invalidate(&mut self) {
        if let Self::Formatted(kept) = self {
            kept.take();
        }
    }
}

impl Projection {
    fn displayed_selection(&self, selection: ViewSelection) -> ViewSelection {
        let range = selection.range();
        ViewSelection::of(
            self.shown(range.start)..self.shown(range.end),
            selection.reversed(),
        )
    }
}

impl NoteModel {
    pub fn is_source(&self) -> bool {
        matches!(self.presentation, Presentation::Source)
    }

    /// Switch every block in this editor's window. Keep both ends of the selection.
    pub fn toggle_source(&mut self) {
        self.cancel_style();
        self.presentation = match self.presentation {
            Presentation::Source => Presentation::default(),
            Presentation::Formatted(_) => Presentation::Source,
        };
        self.settle();
        if !self.is_source() {
            self.resume_cell();
        }
    }

    /// Per seat, rebuilt only when its range, words or presentation change.
    /// Blocks with their own source editor stay literal.
    pub fn projection(&self) -> Option<&Arc<Projection>> {
        let Presentation::Formatted(kept) = &self.presentation else {
            return None;
        };
        kept.get_or_init(|| {
            self.seat()?;
            if matches!(
                self.seat_kind(),
                Some(
                    BlockKind::Managed
                        | BlockKind::Code
                        | BlockKind::Table
                        | BlockKind::Html
                        | BlockKind::Rule
                )
            ) {
                return None;
            }
            let (context, start) = self.style_source();
            let map = if self.references && context.contains('[') {
                Projection::in_note(&self.source, self.seat()?.range())
            } else {
                Projection::new(context, start)
            };
            (!map.is_identity()).then(|| Arc::new(map))
        })
        .as_ref()
    }

    pub fn pending_style(&self) -> Option<&'static str> {
        match self.pending_style {
            PendingStyle::Plain => None,
            PendingStyle::Bold => Some("Bold"),
            PendingStyle::Italic => Some("Italic"),
            PendingStyle::Both => Some("Bold and italic"),
        }
    }

    /// Drop the untyped style on Escape, blur, Undo or a move of the caret.
    pub fn cancel_style(&mut self) {
        self.pending_style = PendingStyle::Plain;
    }

    /// Map a byte in the active Markdown to the text input and back.
    pub fn shown(&self, at: SeatByte) -> usize {
        self.projection()
            .map_or(at.get(), |map| map.shown(at.get()))
    }

    pub fn input_caret(&self, at: usize) -> SeatByte {
        SeatByte::new(self.projection().map_or(at, |map| map.caret(at)))
    }

    /// Commands that splice raw Markdown cannot remove a hidden comment.
    /// Ordinary text input moves the comment around the replacement instead.
    pub(super) fn touches_hidden_comment(&self, range: &Range<usize>) -> bool {
        let Some(seat) = self.seat() else {
            return false;
        };
        let start = seat.start().get();
        self.projection().is_some_and(|map| {
            map.touches_comment(range.start.saturating_sub(start)..range.end.saturating_sub(start))
        })
    }

    pub fn display(&self) -> Option<View<'_>> {
        let view = self.view()?;
        let Some(map) = self.projection() else {
            return Some(view);
        };
        Some(View {
            text: map.text(),
            selection: map.displayed_selection(view.selection),
        })
    }

    /// Copy skips sections hidden during the drag in both representations.
    pub fn copy_with_metadata(
        &self,
        hidden: impl Iterator<Item = Range<usize>>,
    ) -> Option<(String, String)> {
        let (text, markdown) = self.copied(hidden)?;
        Some((text, format!("{NOTE_CLIPBOARD}{markdown}")))
    }

    /// Cut must keep everything it removes, even through a text-only clipboard.
    pub fn cut_markdown(&self) -> Option<String> {
        self.copied(std::iter::empty())
            .map(|(_, markdown)| markdown)
    }

    /// Leave ordinary text to the native input.
    fn copied(&self, hidden: impl Iterator<Item = Range<usize>>) -> Option<(String, String)> {
        let view = self.view()?;
        let range = view.selection.range();
        let start = self.seat()?.start().get();
        let omit: Vec<_> = hidden
            .map(|body| body.start.saturating_sub(start)..body.end.saturating_sub(start))
            .filter(|body| body.start < range.end && range.start < body.end)
            .collect();
        let Some(map) = self.projection() else {
            if omit.is_empty() {
                return None;
            }
            let text = copy_except(view.text, range, omit);
            return Some((text.clone(), text));
        };
        let shown = |r: &Range<usize>| map.shown(r.start)..map.shown(r.end);
        let text = copy_except(map.text(), shown(&range), omit.iter().map(shown));
        let folded = !omit.is_empty();
        let markdown = map.copied(view.text, range, omit);
        (folded || (!text.is_empty() && markdown != text)).then_some((text, markdown))
    }

    /// Map one input report back to a source edit. Never replace a Markdown
    /// block with its displayed text, even when a native edit omits its range.
    pub fn take_display(
        &mut self,
        text: &str,
        selection: ViewSelection,
        replaced: Option<Range<usize>>,
    ) -> Taken {
        let Some((map, view)) = self.projection().zip(self.view()) else {
            return self.take_view(text, selection, replaced);
        };
        let old = map.text();
        let displayed = map.displayed_selection(view.selection);
        if replaced.is_none() && old == text {
            if displayed == selection {
                return Taken::Same;
            }
            let range = selection.range();
            let actual = if range.is_empty() {
                let at = map.caret(range.start);
                at..at
            } else {
                map.source(range.start, false)..map.source(range.end, true)
            };
            let selection = ViewSelection::of(actual, selection.reversed());
            if let Some(seat) = self.seat() {
                let moved = seat.selection(selection);
                self.since = super::Since::Move;
                self.go(super::ModeMove::Track(moved, seat));
            }
            return Taken::Moved;
        }
        let selected = view.selection.range();
        let (range, added) = replacement(old, text, replaced, displayed.range());
        let (range, add, caret) = if selected == (0..view.text.len())
            && !selected.is_empty()
            && !map.has_comments()
            && range == (0..old.len())
        {
            let put = if old == added { view.text } else { added };
            (selected, put.to_owned(), put.len())
        } else {
            map.edit(view.text, range, added, selected)
        };
        let mut source = view.text.to_owned();
        source.replace_range(range.clone(), &add);
        self.take_view(&source, ViewSelection::of(caret..caret, false), Some(range))
    }
}

/// A reported edit is authoritative, including a paste over identical words.
/// For an unreported change, keep both unchanged ends on character boundaries.
fn replacement<'a>(
    old: &str,
    new: &'a str,
    reported: Option<Range<usize>>,
    selected: Range<usize>,
) -> (Range<usize>, &'a str) {
    // An input method can report the entire buffer when it cannot locate the
    // start of composition. Preserve matching ends unless all words were selected.
    let reported = reported.filter(|r| *r != (0..old.len()) || *r == selected);
    for range in reported.into_iter().chain([selected]) {
        if let Some(prefix) = old.get(..range.start)
            && let Some(suffix) = old.get(range.end..)
            && let Some(added) = new
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(suffix))
        {
            return (range, added);
        }
    }
    let common = |(a, b): &(char, char)| a == b;
    let start: usize = old
        .chars()
        .zip(new.chars())
        .take_while(common)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let suffix: usize = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(common)
        .map(|(c, _)| c.len_utf8())
        .sum();
    (start..old.len() - suffix, &new[start..new.len() - suffix])
}
