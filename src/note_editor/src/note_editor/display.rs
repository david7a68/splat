//! The text area holds displayed text. All else holds bytes of the note's Markdown.
use super::history::{Edit, Joining, LinkEdit};
use super::markdown_keys::{Declared, Proposal, bare_line};
use super::projection::Projection;
use super::reader::{CODE, EMPHASIS, STRONG, STRUCK, accepts};
use super::{
    BlockKind, NoteByte, NoteModel, Seat, SeatByte, Selection, Since, Taken, View, ViewSelection,
    common, line_end, line_start, normalise_line_endings, normalised_at, owner, parse,
    segments_with, slice,
};
use pulldown_cmark::{Event, Tag};
use std::{ops::Range, sync::Arc};

const NOTE_CLIPBOARD: &str = "splat:markdown\n";
pub const NO_STYLE: &str = "Select words in one paragraph or cell, outside code and marks.";
pub const HIDDEN_WORDS: &str = "A hidden comment is in the selection. Select words beside it.";
pub const UNDER_TABLE: &str = "A paragraph needs an empty line below the table.";
pub const KEEPS_WORDS: &str = "This would change other words, a style or a link here.";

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

    pub fn paste(self, model: &mut NoteModel) -> NotePaste<'a> {
        if let Some(edit) = model.paste_copied_link(self.markdown) {
            return NotePaste::Link(edit);
        }
        let same = model
            .copied()
            .is_some_and(|(text, markdown)| self.text == Some(&text) && self.markdown == markdown);
        NotePaste::Words(self.text.filter(|_| same).unwrap_or(self.markdown))
    }
}

impl NoteModel {
    pub fn is_source(&self) -> bool {
        self.source_view
    }

    pub fn toggle_source(&mut self) {
        self.stop_waiting();
        self.source_view = !self.source_view;
        self.projection.take();
        self.settle();
        if !self.source_view {
            self.resume_cell();
        }
    }

    /// The text area shows the Markdown of the open block as it is written.
    pub(super) fn literal(&self) -> bool {
        use BlockKind::{Code, Html, Managed, Rule, Table};
        self.source_view || matches!(self.seat_kind(), Some(Managed | Code | Table | Html | Rule))
    }

    pub fn projection(&self) -> Option<&Arc<Projection>> {
        if self.source_view {
            return None;
        }
        let make = || {
            let seat = self.seat()?;
            let (context, start) = self.style_source();
            let map = if self.literal() {
                return None;
            } else if self.split.references && context.contains('[') {
                Projection::in_note(&self.source, seat.range())
            } else {
                Projection::in_note(context, start..context.len())
            };
            (map.has_gaps()).then(|| Arc::new(map))
        };
        self.projection.get_or_init(make).as_ref()
    }

    /// The style that waits for its first letter.
    pub fn pending_style(&self) -> Option<&'static str> {
        let stars = self.style.filter(|_| self.since != Since::Edit)?;
        [None, Some("Italic"), Some("Bold"), Some("Bold and italic")][stars]
    }

    fn stars(&self, at: usize) -> usize {
        let map = self.projection().zip(self.view());
        map.map_or(0, |(map, view)| map.stars(view.text, at))
    }

    /// Turns bold (2) or italic (1) on or off for the words typed next. `plain`: the caret is in
    /// words that can take a mark.
    pub(super) fn toggle_style(&mut self, mark: usize, plain: bool) -> bool {
        let Some(view) = self.view() else {
            return false;
        };
        let at = view.selection.head.0;
        let around = self.stars(at);
        let stars = self.style.unwrap_or(around) ^ mark;
        let beside = around > 0 || view.text[..at].trim_end().ends_with(['*', '_']);
        let takes = stars == around || self.styled(stars, at, "x").is_some();
        if !takes || !(plain || beside) {
            return false;
        }
        self.style = Some(stars);
        if self.since == Since::Edit {
            self.since = Since::Move;
        }
        true
    }

    /// The edit of the open block that types `added` at byte `at` with other `stars` than the words
    /// there have, and the caret after it. `None`: they have them, or the marks would show.
    fn styled(
        &self,
        stars: usize,
        at: usize,
        added: &str,
    ) -> Option<(Range<usize>, String, usize)> {
        let (seat, text) = (self.seat()?.range(), self.view()?.text);
        let (words, around) = (added.trim(), self.stars(at));
        let (leaves, takes) = (around & !stars, stars & !around);
        if takes > 0 && added.contains('\n') {
            return None;
        }
        let from = at + leaves;
        let closing = text.get(at..from)?;
        let last_mark = |find: &dyn Fn(Range<usize>) -> bool| {
            let map = self.projection();
            map.is_some_and(|map| map.last_marks().any(find))
        };
        if words.is_empty()
            || stars == around
            || !closing.trim_matches(['*', '_']).is_empty()
            || (leaves > 0 && !last_mark(&|mark| mark.start == at))
        {
            return None;
        }
        let (lead, trail) = added.split_once(words)?;
        // Words after a space go on in the marks that end before it.
        let last = text[..from].trim_end_matches([' ', '\t']);
        let bare = last.trim_end_matches('*').len();
        let line = self.gap().filter(|line| seat == (line.at..line.at));
        let (above, below) = line.map_or(("", ""), |line| (line.before, line.then));
        // Pasted words can hold marks of their own. One letter shows that the style ends before it.
        let marks = |c: &char| !matches!(c, '*' | '_' | '~' | '`' | '[' | '\\');
        let letter = words.chars().next().filter(marks).unwrap_or('x');
        let tried = if takes > 0 {
            words.to_owned()
        } else {
            letter.to_string()
        };
        let goes_on = leaves == 0 && last_mark(&|mark| mark.end == last.len());
        let ended = if goes_on { last.len() - bare } else { 0 };
        [takes & ended, 0].into_iter().find_map(|kept| {
            let start = if kept > 0 { last.len() - kept } else { from };
            let marks = &"***"[kept..takes];
            let open = format!("{}{lead}{marks}", &text[start + kept..from]);
            let end = start + open.len() + words.len();
            let put = format!("{open}{words}{marks}{}{trail}", &"***"[..kept]);
            let caret = if trail.is_empty() {
                end
            } else {
                start + put.len()
            };
            let new = format!("{above}{open}{tried}{marks}{}{below}", &"***"[..kept]);
            let own = seat.start + start + above.len() + open.len();
            let caret_now = Selection::caret(seat.start + at);
            let made = Proposal {
                edit: Edit::alone(
                    seat.start + start..seat.start + from,
                    new,
                    caret_now,
                    caret_now,
                ),
                declared: Declared::Words {
                    own: own..own + tried.len(),
                    stars,
                },
            };
            accepts(&self.source, &made).then_some((start..from, put, caret))
        })
    }

    /// Pastes `words` over the selection, as a step of its own. They take no style that waits, and
    /// stay out of a style that the DM ended.
    pub fn insert(&mut self, words: &str) -> Option<Edit> {
        let around = self.stars(self.view()?.selection.head.0);
        self.style = self.style.map(|stars| stars & around);
        let view = self.display()?;
        let range = view.selection.range();
        let caret = Selection::caret(range.start + words.len());
        let mut text = view.text.to_owned();
        text.replace_range(range.clone(), words);
        let Taken::Edited(mut edit) = self.take_display(&text, caret, Some(range)) else {
            return None;
        };
        edit.joining = Joining::Alone;
        Some(edit)
    }

    /// Takes what the DM typed in the text area. A mark over selected words goes around them and
    /// they stay selected, or it goes nowhere. It never takes their place.
    pub fn type_display(
        &mut self,
        text: &str,
        selection: ViewSelection,
        replaced: Option<Range<usize>>,
    ) -> Taken {
        let selected = self.display().map(|view| view.selection.range());
        let mark = selected
            .filter(|selected| replaced.as_ref() == Some(selected))
            .and_then(|selected| text.get(selected.start..selection.range().end));
        let marked = mark.and_then(|mark| self.surround(mark));
        marked.unwrap_or_else(|| {
            let shown = self.display().map_or(0, |view| view.text.len());
            let gone = replaced.as_ref().map_or(0, Range::len);
            let last = slice(text, 0..selection.range().end).chars().next_back();
            // A space or a full stop ends the word before it, and the word after it is whole.
            let deletes = text.len() + gone == shown;
            let word = deletes || last.is_some_and(splat_content_ui::spelling::in_word);
            let taken = self.take_display(text, selection, replaced);
            self.typing |= word && matches!(taken, Taken::Edited(_));
            taken
        })
    }

    /// `None`: the typed letters are no mark, or no words are selected.
    fn surround(&mut self, mark: &str) -> Option<Taken> {
        let (close, style) = match mark {
            "*" | "_" => (mark, EMPHASIS | STRONG),
            "`" => (mark, CODE),
            "~" => (mark, STRUCK),
            "\"" => (mark, 0),
            "(" => (")", 0),
            "[" => ("]", 0),
            _ => return None,
        };
        if let Some(edit) = (mark == "[").then(|| self.unbracket()).flatten() {
            return Some(Taken::Linked(edit));
        }
        let (before, style) = (self.selection()?, if self.literal() { 0 } else { style });
        let taken = self.around(mark, close, |words| match style {
            0 => Declared::Letters,
            _ => Declared::Style {
                after: words.start + 1..words.end + 1,
                before: words,
                style,
                on: true,
                typed: true,
            },
        });
        if mark == "[" && matches!(taken, Some(Taken::Edited(_))) {
            self.since = Since::Bracket(before);
        }
        taken
    }

    /// A web address pasted over words makes them a link, or it goes nowhere. `None`: it is no
    /// address, no words are selected, or the words are source: it takes their place.
    pub fn paste_link(&mut self, pasted: &str) -> Option<Taken> {
        let url = pasted.trim();
        let other = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>');
        if !super::web_link(url) || url.contains(other) {
            return None;
        }
        let close = match url.contains(['(', ')']) {
            true => format!("](<{url}>)"),
            false => format!("]({url})"),
        };
        let taken = self.around("[", &close, |_| Declared::Link(url.to_owned()));
        taken.filter(|taken| !matches!(taken, Taken::Refused(_)) || !self.literal())
    }

    /// Puts `open` and `close` around the selected words. `None`: no words are selected.
    fn around(
        &mut self,
        open: &str,
        close: &str,
        declared: impl Fn(Range<usize>) -> Declared,
    ) -> Option<Taken> {
        let (before, start) = (self.selection()?, self.seat()?.start.0);
        let range = before.range();
        let words = &self.source[range.clone()];
        if words.trim().is_empty() {
            return None;
        }
        if self.touches_hidden_comment(&range) {
            return Some(Taken::Refused(HIDDEN_WORDS));
        }
        if words.contains('\n') || !self.can_pick(&range) {
            return Some(Taken::Refused(NO_STYLE));
        }
        // The mark of a style beside a space, or a letter before an indent, does not stand there.
        let from = range.start + words.len() - words.trim_start().len();
        let bare = from..from + words.trim().len();
        let range = match declared(bare.clone()) {
            Declared::Style { .. } => bare.clone(),
            _ => range,
        };
        // The ends of the selection, else past the hidden marks beside them. Never over words.
        let outer = self.projection().map(|map| {
            let [from, to] = [range.start, range.end].map(|at| map.shown(at - start));
            start + map.source(from, true)..start + map.source(to, false)
        });
        let outer = outer.filter(|outer| !self.touches_hidden_comment(outer));
        let places = [Some(range), outer, Some(bare)].into_iter().flatten();
        let edit = places.into_iter().find_map(|range| {
            let declared = declared(range.clone());
            let link = matches!(declared, Declared::Link(_));
            let text = format!("{open}{}{close}", &self.source[range.clone()]);
            let after = match link {
                true => Selection::caret(range.start + text.len()),
                false => Selection::of(range.start + 1..range.end + 1, before.reversed()),
            };
            let edit = Edit::alone(range, text, before, after);
            let made = Proposal { edit, declared };
            let source = self.source_view && !link;
            (source || accepts(&self.source, &made)).then_some(made.edit)
        });
        Some(match edit {
            Some(edit) => Taken::Edited(self.write(edit)),
            None => Taken::Refused(KEEPS_WORDS),
        })
    }

    /// Takes back the `[` that the DM just typed over the selected words.
    fn unbracket(&mut self) -> Option<Edit> {
        let Since::Bracket(before) = self.since else {
            return None;
        };
        let Range { start, end } = self.selection()?.range();
        let words = self.source[start..end].to_owned();
        self.pick(start - 1..end + 1, &words, LinkEdit::Cancel(before))
    }

    pub fn shown(&self, at: SeatByte) -> usize {
        self.projection().map_or(at.0, |map| map.shown(at.0))
    }

    pub fn input_caret(&self, at: usize) -> SeatByte {
        NoteByte(self.projection().map_or(at, |map| map.caret(at)))
    }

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
            selection: view.selection.map(|at| map.shown(at)),
        }))
    }

    pub fn copy_with_metadata(&self) -> Option<(String, String)> {
        let (text, markdown) = self.copied()?;
        Some((text, format!("{NOTE_CLIPBOARD}{markdown}")))
    }

    pub fn cut_markdown(&self) -> Option<String> {
        let (_, markdown) = self.copied()?;
        Some(markdown)
    }

    fn copied(&self) -> Option<(String, String)> {
        let (view, map) = (self.view()?, self.projection()?);
        let range = view.selection.range();
        let text = map.text()[map.shown(range.start)..map.shown(range.end)].to_owned();
        let markdown = map.copied(view.text, range);
        (!text.is_empty() && markdown != text).then_some((text, markdown))
    }

    pub(super) fn take_display(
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
            self.moved();
            self.set_open(now, seat);
            return Taken::Moved;
        }
        let (mut range, added) = replacement(shown.text, &text, replaced, shown.selection.range());
        let mut added = added.to_owned();
        let caret = view.selection.head.0;
        let typed = range == (shown.selection.head.0..shown.selection.head.0);
        if self.since == Since::Nested && typed && added.trim_matches([' ', '\t']).is_empty() {
            // The item waits for its first word where Tab drew it.
            return Taken::Same;
        }
        let style = self.style.filter(|_| typed);
        if let Some(made) = style.and_then(|stars| self.styled(stars, caret, &added)) {
            let caret;
            (range, added, caret) = made;
            selection = Selection::caret(caret);
        } else if let Some(map) = map {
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
        let caret = selection.head.0.saturating_sub(range.start);
        let gone = seat.start.0 + range.start..seat.start.0 + range.end;
        if added.is_empty() && before.range().is_empty() && self.makes_row(&gone) {
            return Taken::Refused(UNDER_TABLE);
        }
        let own_line = if self.since == Since::Nested && typed {
            self.nested(&added, caret)
        } else if range.is_empty() && self.gap().is_none() {
            self.parted(seat.start.0 + range.start, &added, caret)
        } else {
            None
        };
        if let Some(edit) = own_line {
            let (style, edit) = (self.style, self.write(edit));
            (self.since, self.style) = (Since::Edit, style);
            return Taken::Edited(edit);
        }
        let old = view.text.len();
        let (mut lead, mut trail) = ("", "");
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
        let broke = added.ends_with('\n') || self.since == Since::LineBreak;
        let joining = match std::mem::take(&mut self.since) {
            _ if gap.is_some() && !added.contains('\n') => Joining::NewThought,
            Since::Edit | Since::LineBreak => Joining::Continues,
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
        let style = self.style.filter(|_| !added.contains('\n'));
        self.replace_bytes(range.clone(), &text);
        let after = edited.selection(selection).map(|at| self.in_words(at));
        match gap {
            Some(_) => self.go(after),
            None => self.set_open(after, edited),
        }
        self.style = style;
        let line = line_start(&self.source, after.head.0);
        if broke && opens_mark(&self.source[line..after.head.0]) {
            self.since = Since::LineBreak;
        }
        Taken::Edited(Edit {
            joining,
            cell: seat.cell.is_some(),
            ..Edit::alone(range, text, before, after)
        })
    }

    /// Without the bytes `gone`, the words after them stand right under a table, as a row of it.
    fn makes_row(&self, gone: &Range<usize>) -> bool {
        let above = line_start(&self.source, gone.start).saturating_sub(1);
        let above = self.owner(above);
        let below = &self.source[gone.end..line_end(&self.source, gone.end)];
        let words = below.trim_start();
        if self.source_view
            || above.kind != BlockKind::Table
            || above.text.end >= gone.end
            || words.is_empty()
            || words.starts_with('|')
        {
            return false;
        }
        // A heading or an item ends the table.
        let rows = |text: &str| {
            let rows = parse(text).filter(|(event, _)| *event == Event::Start(Tag::TableRow));
            rows.count()
        };
        let table = self.source[above.text.clone()].trim_end();
        rows(table) < rows(&format!("{table}\n{below}"))
    }

    /// The first words `added` at the end `at` of an empty line under a list, a quote or a table: a
    /// blank line parts them, so that they are the paragraph that the DM sees. A line that can
    /// still become a mark waits. An indented line goes on with an item. The indent goes: after a
    /// blank line it can make the words code.
    fn parted(&self, at: usize, added: &str, caret: usize) -> Option<Edit> {
        let (start, end) = (line_start(&self.source, at), line_end(&self.source, at));
        let had = &self.source[start..at];
        let line = format!("{had}{added}");
        if self.source_view
            || self.since == Since::LineBreak
            || !self.source[at..end].trim().is_empty()
            || start == 0
            || line.starts_with('\n')
            || !opens_mark(had)
            || opens_mark(&line)
        {
            return None;
        }
        let mut words = self.source.clone();
        words.insert_str(at, added);
        let parts = segments_with(&words, self.managed);
        let own = &parts[owner(&parts, start)];
        let item = own.kind == BlockKind::Item || own.style_start < own.text.start;
        let first = line.trim_start_matches([' ', '\t']);
        let quote = words[own.text.clone()].trim_start().starts_with('>');
        let inside = (item && first == line)
            || (own.kind == BlockKind::Table && !first.starts_with('|'))
            || (quote && !first.starts_with('>'));
        if !inside || own.text.start >= start {
            return None;
        }
        let indent = line.len() - first.len();
        let below = end < self.source.len() && !bare_line(&self.source, end + 1);
        let text = format!("\n{first}{}", if below { "\n" } else { "" });
        let after = Selection::caret((at + 1 + caret).saturating_sub(indent).max(start + 1));
        Some(Edit {
            joining: Joining::NewThought,
            ..Edit::alone(start..at, text, self.selection()?, after)
        })
    }
}

/// Whether the start of a line can still become the mark of a list or a heading.
fn opens_mark(line: &str) -> bool {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() < line.len() {
        matches!(rest, "" | "." | ")" | ". " | ") ")
    } else {
        line.trim_matches(['-', '*', '+', '#', ' ', '\t'])
            .is_empty()
    }
}

/// The edit that made `new` from `old`: the reported one, else the selected words replaced,
/// else what differs. An input method can report all of the text.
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
