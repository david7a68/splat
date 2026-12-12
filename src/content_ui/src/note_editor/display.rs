//! Only the input field uses offsets in displayed text. Everything the draft, the
//! clipboard commands and other views keep is a position in the original Markdown.
use super::projection::Projection;
use super::{BlockKind, NoteModel, SeatByte, Taken, View, ViewSelection};
use std::ops::Range;
use std::sync::{Arc, OnceLock};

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

impl NoteModel {
    pub fn is_source(&self) -> bool {
        matches!(self.presentation, Presentation::Source)
    }

    /// An explicit view change does not move either end of the selection.
    pub fn toggle_source(&mut self) {
        self.presentation = match self.presentation {
            Presentation::Source => Presentation::default(),
            Presentation::Formatted(_) => Presentation::Source,
        };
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

    /// Empty emphasis delimiters are syntax only when the formatting command
    /// just made them. A hand-written row of stars can be a horizontal rule.
    pub(super) fn empty_pair(&mut self, width: usize) {
        if !self.is_source()
            && let Some(view) = self.view()
        {
            let (context, start) = self.style_source();
            let map = Projection::empty_pair(context, start, view.selection.head.get(), width);
            self.presentation = Presentation::Formatted(OnceLock::from(Some(Arc::new(map))));
        }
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
        let range = view.selection.range();
        Some(View {
            text: map.text(),
            selection: ViewSelection::of(
                map.shown(range.start)..map.shown(range.end),
                view.selection.reversed(),
            ),
        })
    }

    /// The plain clipboard text and its Markdown when the two differ.
    pub fn copied(&self) -> Option<(&str, String)> {
        let view = self.view()?;
        let map = self.projection()?;
        let range = view.selection.range();
        let text = &map.text()[map.shown(range.start)..map.shown(range.end)];
        if text.is_empty() {
            return None;
        }
        let markdown = map.copied(view.text, range);
        (markdown != text).then_some((text, markdown))
    }

    /// Map one input report back to a source edit. Never replace a Markdown
    /// block with its displayed text, even when a native edit omits its range.
    pub fn take_display(
        &mut self,
        text: &str,
        selection: ViewSelection,
        replaced: Option<Range<usize>>,
    ) -> Taken {
        let Some(map) = self.projection() else {
            return self.take_view(text, selection, replaced);
        };
        let view = self.view().expect("projection of an open block");
        let old = map.text();
        if replaced.is_none() && old == text {
            let wanted = self.display().expect("open block").selection;
            if wanted == selection {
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
        let displayed = map.shown(selected.start)..map.shown(selected.end);
        let (range, added) = replacement(old, text, replaced, displayed);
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
