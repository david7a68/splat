//! The text area holds displayed text. All else holds bytes of the note's Markdown.
use super::history::{Edit, Joining};
use super::markdown_keys::MarkdownKey;
use super::projection::{Projection, copy_except};
use super::{
    BlockKind, ModeMove, NoteByte, NoteModel, Seat, SeatByte, Selection, Since, Taken, View,
    ViewSelection, common, floor_boundary, normalise_line_endings,
};
use std::{ops::Range, sync::Arc};

const NOTE_CLIPBOARD: &str = "splat:markdown\n";

/// A copy from a note: its Markdown travels as metadata beside the displayed text.
pub struct CopiedNote<'a> {
    text: Option<&'a str>,
    markdown: &'a str,
}

pub enum NotePaste<'a> {
    Link(Edit),
    Words(&'a str),
}

impl<'a> CopiedNote<'a> {
    pub fn read(text: Option<&'a str>, metadata: &'a str) -> Option<Self> {
        let markdown = metadata.strip_prefix(NOTE_CLIPBOARD)?;
        Some(Self { text, markdown })
    }

    /// A whole link replaces the link that is selected. The words that are selected already go
    /// in as text, which keeps the marks inside them.
    pub fn paste(self, model: &mut NoteModel) -> NotePaste<'a> {
        if let Some(edit) = model.paste_copied_link(self.markdown) {
            return NotePaste::Link(edit);
        }
        let same = model
            .copied(std::iter::empty())
            .is_some_and(|(text, markdown)| self.text == Some(&text) && self.markdown == markdown);
        NotePaste::Words(self.text.filter(|_| same).unwrap_or(self.markdown))
    }
}

impl Projection {
    fn displayed(&self, selection: ViewSelection) -> ViewSelection {
        selection.map(|at| self.shown(at))
    }
}

impl NoteModel {
    pub fn is_source(&self) -> bool {
        self.source_view
    }

    pub fn toggle_source(&mut self) {
        self.cancel_style();
        self.source_view = !self.source_view;
        self.projection.take();
        self.settle();
        if !self.source_view {
            self.resume_cell();
        }
    }

    /// The seat's words without their marks, unless they show as they are.
    pub fn projection(&self) -> Option<&Arc<Projection>> {
        if self.source_view {
            return None;
        }
        let make = || {
            let seat = self.seat()?;
            let literal = matches!(
                self.seat_kind(),
                Some(
                    BlockKind::Managed
                        | BlockKind::Code
                        | BlockKind::Table
                        | BlockKind::Html
                        | BlockKind::Rule
                )
            );
            let (context, start) = self.style_source();
            let map = if literal {
                return None;
            } else if self.references && context.contains('[') {
                Projection::in_note(&self.source, seat.range())
            } else {
                Projection::in_note(context, start..context.len())
            };
            (!map.is_identity()).then(|| Arc::new(map))
        };
        self.projection.get_or_init(make).as_ref()
    }

    pub(super) fn toggle_stars(&mut self, key: MarkdownKey) {
        self.pending_stars ^= if key == MarkdownKey::Strong { 2 } else { 1 };
    }

    pub fn pending_style(&self) -> Option<&'static str> {
        [None, Some("Italic"), Some("Bold"), Some("Bold and italic")][self.pending_stars]
    }

    pub fn cancel_style(&mut self) {
        self.pending_stars = 0;
    }

    pub fn shown(&self, at: SeatByte) -> usize {
        self.projection().map_or(at.0, |map| map.shown(at.0))
    }

    pub fn input_caret(&self, at: usize) -> SeatByte {
        NoteByte(self.projection().map_or(at, |map| map.caret(at)))
    }

    /// An act that writes Markdown must not remove a comment that the DM does not see.
    pub(super) fn touches_hidden_comment(&self, range: &Range<usize>) -> bool {
        self.seat()
            .zip(self.projection())
            .is_some_and(|(seat, map)| {
                let local = |at: usize| at.saturating_sub(seat.start.0);
                map.touches_comment(local(range.start)..local(range.end))
            })
    }

    pub fn display(&self) -> Option<View<'_>> {
        let view = self.view()?;
        Some(self.projection().map_or(view, |map| View {
            text: map.text(),
            selection: map.displayed(view.selection),
        }))
    }

    /// What Copy writes: the words, and the Markdown as metadata, without the `hidden` sections.
    pub fn copy_with_metadata(
        &self,
        hidden: impl Iterator<Item = Range<usize>>,
    ) -> Option<(String, String)> {
        let (text, markdown) = self.copied(hidden)?;
        Some((text, format!("{NOTE_CLIPBOARD}{markdown}")))
    }

    /// Cut keeps all that it removes, also through a clipboard that holds only text.
    pub fn cut_markdown(&self) -> Option<String> {
        let (_, markdown) = self.copied(std::iter::empty())?;
        Some(markdown)
    }

    /// `None` leaves ordinary text to the text area.
    fn copied(&self, hidden: impl Iterator<Item = Range<usize>>) -> Option<(String, String)> {
        let view = self.view()?;
        let range = view.selection.range();
        let start = self.seat()?.start.0;
        let omit: Vec<_> = hidden
            .map(|body| body.start.saturating_sub(start)..body.end.saturating_sub(start))
            .filter(|body| body.start < range.end && range.start < body.end)
            .collect();
        let folded = !omit.is_empty();
        let Some(map) = self.projection() else {
            let text = folded.then(|| copy_except(view.text, range, omit))?;
            return Some((text.clone(), text));
        };
        let shown = |r: &Range<usize>| map.shown(r.start)..map.shown(r.end);
        let text = copy_except(map.text(), shown(&range), omit.iter().map(shown));
        let markdown = map.copied(view.text, range, omit);
        (folded || (!text.is_empty() && markdown != text)).then_some((text, markdown))
    }

    /// Take what the text area holds: its text, its selection, and the bytes of the text it held
    /// before that its input replaced.
    pub fn take_display(
        &mut self,
        text: &str,
        selection: ViewSelection,
        replaced: Option<Range<usize>>,
    ) -> Taken {
        let (Some(seat), Some(before), Some(view), Some(shown)) =
            (self.seat(), self.selection(), self.view(), self.display())
        else {
            return Taken::Same;
        };
        let mut selection = selection.map(|at| normalised_at(text, at));
        let text = normalise_line_endings(text);
        let map = self.projection();
        if replaced.is_none() && shown.text == text {
            if selection == shown.selection {
                return Taken::Same;
            }
            let range = selection.range();
            let range = match map {
                None => range,
                Some(map) if range.is_empty() => map.caret(range.start)..map.caret(range.start),
                Some(map) => map.source(range.start, false)..map.source(range.end, true),
            };
            let view = Selection::of(range, selection.reversed());
            let now = seat.selection(view).map(|at| self.byte(at).0);
            self.since = Since::Move;
            self.go(ModeMove::Track(now, seat));
            return Taken::Moved;
        }
        let (mut range, added) = replacement(shown.text, &text, replaced, shown.selection.range());
        let mut added = added.to_owned();
        if let Some(map) = map {
            let selected = view.selection.range();
            let caret;
            if selected == (0..view.text.len())
                && !selected.is_empty()
                && !map.has_comments()
                && range == (0..shown.text.len())
            {
                if added == shown.text {
                    view.text.clone_into(&mut added);
                }
                (range, caret) = (selected, added.len());
            } else {
                (range, added, caret) = map.edit(view.text, range, &added, selected);
            }
            selection = Selection::caret(caret);
        }
        let old = view.text.len();
        let (mut lead, mut trail) = ("", "");
        // An empty line, or a section with no line: the first words make it.
        let gap = self.gap().filter(|line| seat.range() == (line.at..line.at));
        if let Some(line) = gap {
            if added.is_empty() {
                return Taken::Same;
            }
            (lead, trail) = (line.before, line.then);
        } else if let Some(cell) = seat.cell {
            (lead, trail) = cell.fit(
                &self.source,
                seat.range(),
                &mut range,
                &mut added,
                &mut selection,
            );
        } else if self.since == Since::TypingPosition
            && seat.start == seat.end
            && !added.starts_with([' ', '\t', '\n'])
            && !added.is_empty()
            && !self.source[..seat.start.0].ends_with([' ', '\t'])
            && let segment = self.owner(seat.start.0)
            && segment.mark.is_some()
            && segment.words_start() == seat.start.0
        {
            // A bare list mark gets its space with the first words.
            lead = " ";
        }
        let styled = range.is_empty() && self.add_stars(&mut added, range.start, &mut selection);
        let joining = match std::mem::take(&mut self.since) {
            Since::Edit if !styled => Joining::Continues,
            Since::FreshLine(_) if !added.contains('\n') => Joining::NewThought,
            _ => Joining::AfterMove,
        };
        let start = seat.start.0 + lead.len();
        let edited = Seat {
            start: NoteByte(start),
            end: NoteByte(start + old - range.len() + added.len()),
            ..seat
        };
        let range = seat.start.0 + range.start..seat.start.0 + range.end;
        let text = format!("{lead}{added}{trail}");
        self.replace_bytes(range.clone(), &text);
        let after = edited.selection(selection).map(|at| self.in_words(at));
        self.go(match gap {
            Some(_) => ModeMove::Open(after),
            None => ModeMove::Track(after, edited),
        });
        Taken::Edited(Edit {
            joining,
            cell: seat.cell.is_some(),
            ..Edit::alone(range, text, before, after)
        })
    }

    /// Put the pending marks around the words typed at `at`, with the blanks outside them.
    fn add_stars(&self, added: &mut String, at: usize, selection: &mut Selection) -> bool {
        let words = added.trim();
        if self.pending_stars == 0 || words.is_empty() || words.contains('\n') {
            return false;
        }
        let marks = &"***"[..self.pending_stars];
        let start = added.len() - added.trim_start().len();
        let end = start + words.len();
        *selection = selection.map(|byte| {
            let open = usize::from(byte >= at + start);
            byte + (open + usize::from(byte > at + end)) * marks.len()
        });
        added.insert_str(end, marks);
        added.insert_str(start, marks);
        true
    }
}

/// Byte `at` of `text` after `normalise_line_endings`.
fn normalised_at(text: &str, at: usize) -> usize {
    let (before, after) = text.split_at(floor_boundary(text, at));
    let split = before.ends_with('\r') && after.starts_with('\n');
    before.len() - before.matches("\r\n").count() - usize::from(split)
}

/// The edit that made `new` from `old`: the reported one, else the selected words replaced,
/// else what is between the ends that stayed. An input method can report all of the text when it
/// does not know the place.
fn replacement<'a>(
    old: &str,
    new: &'a str,
    reported: Option<Range<usize>>,
    selected: Range<usize>,
) -> (Range<usize>, &'a str) {
    let reported = reported.filter(|r| *r != (0..old.len()) || *r == selected);
    for range in reported.into_iter().chain([selected]) {
        if let Some((prefix, suffix)) = old.get(..range.start).zip(old.get(range.end..))
            && let Some(rest) = new.strip_prefix(prefix)
            && let Some(added) = rest.strip_suffix(suffix)
        {
            return (range, added);
        }
    }
    let (prefix, suffix) = common(old, new);
    (prefix..old.len() - suffix, &new[prefix..new.len() - suffix])
}
