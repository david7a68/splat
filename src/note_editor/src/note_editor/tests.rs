use super::history::{BodyRevision, path};
use super::markdown_keys::{
    Declared,
    MarkdownKey::{self, *},
    tests::samples::{any_words, boundary},
};
use super::reader::{EMPHASIS, STRONG, Shown, read, same};
use super::*;
use proptest::prelude::*;
use pulldown_cmark::TagEnd;
use splat_content_ui::{note_draft::NoteBody, note_editor::segments};

/// The draft and one view of it, joined as the kit joins them.
pub(super) struct Doc {
    pub words: NoteBody,
    pub model: NoteModel,
    pub at: BodyRevision,
    /// Each state that an edit gave.
    seen: Vec<String>,
}

impl Doc {
    pub fn new(source: &str) -> Self {
        let words = NoteBody::new(source);
        Self {
            model: NoteModel::new(words.to_string()),
            at: words.revision(),
            seen: vec![words.to_string()],
            words,
        }
    }

    /// The draft takes the model's edit.
    pub fn hand(&mut self, edit: Edit) {
        self.at = self.words.edit(self.at, edit).revision;
        assert_eq!(self.words.as_str(), self.model.source());
        self.seen.push(self.words.to_string());
    }

    /// Replace bytes of the displayed text, as a key or a paste does.
    pub fn put(&mut self, range: Range<usize>, words: &str) {
        let (old, seat) = (self.words.to_string(), self.model.seat().unwrap().range());
        let mut text = self.model.display().unwrap().text.to_owned();
        text.replace_range(range.clone(), words);
        let caret = Selection::caret(range.start + words.len());
        if let Taken::Edited(edit) = self.model.type_display(&text, caret, Some(range)) {
            self.hand(edit);
        }
        self.model.settle();
        // Only the open block changes. A blank line can go in above its own line. The indent of an
        // empty line can go.
        let (new, line) = (self.words.as_str(), line_start(&old, seat.start));
        assert!(new.starts_with(&old[..line]) && new.ends_with(&old[seat.end..]));
        let own = new[line..].trim_start_matches('\n');
        let mark = &old[line..seat.start];
        let blank = seat.is_empty() && mark.trim().is_empty();
        assert!(own.starts_with(mark) || blank, "its mark stays");
    }

    pub fn type_words(&mut self, words: &str) {
        self.put(self.model.display().unwrap().selection.range(), words);
    }

    pub fn follow(&mut self) {
        let snapshot = self.words.snapshot();
        let changes = path(&snapshot, self.at, Some(snapshot.revision)).unwrap();
        self.model
            .follow(&snapshot.words, snapshot.header, &changes);
        self.at = snapshot.revision;
    }

    pub fn step(&mut self, undo: bool) -> bool {
        let done = self.words.step(undo);
        self.follow();
        done
    }

    fn state(&self) -> (String, Option<Selection>) {
        (self.words.to_string(), self.model.selection())
    }

    /// One Undo gives back the words and the selection exactly, and Redo the words after them.
    fn goes_back_to(&mut self, before: &(String, Option<Selection>)) {
        let now = self.words.to_string();
        assert!(self.step(true));
        assert_eq!(&self.state(), before);
        assert!(self.step(false));
        assert_eq!(self.words.as_str(), now);
    }
}

/// The characters that the Reader draws from the bytes `range`, without blanks, the marks of items
/// and the destinations of links.
fn drawn(words: &str, range: &Range<usize>) -> String {
    let all = read(words).into_iter();
    let words = all.filter(|shown| !matches!(shown.kind, Some(TagEnd::Item | TagEnd::Link)));
    let own = words.filter(|shown| range.contains(&shown.at) && !shown.char.is_whitespace());
    own.map(|shown| shown.char).collect()
}

/// The rule for a key that adds, moves or takes away marks, as the Reader draws both notes: all that
/// stands outside the bytes `chosen` is in the same blocks, each with its kind, level, parent,
/// number and style. Gives the letters inside, before and after.
fn rest_stays(old: &str, new: &str, chosen: &Range<usize>) -> Result<[String; 2], TestCaseError> {
    let (mut before, after) = (read(old), read(new));
    let head = before.partition_point(|shown| shown.at < chosen.start);
    let tail = before.partition_point(|shown| shown.at < chosen.end);
    let items = |all: &[Shown]| all.iter().filter(|shown| shown.mark()).count();
    let (first, had, has) = (items(&before[..head]), items(&before), items(&after));
    for item in before.iter_mut().filter_map(|shown| shown.item.as_mut()) {
        // An item below counts from the end.
        *item = if *item < first {
            *item
        } else {
            (*item + has).saturating_sub(had)
        };
    }
    let end = (after.len() + tail)
        .checked_sub(before.len())
        .filter(|end| *end >= head);
    // A number that the DM chose stays in the file, so its item shows it where a new list begins.
    let mut chose = before.clone();
    for item in chose.iter_mut().filter(|shown| shown.number.is_some()) {
        let digits = old[item.at..].split(['.', ')']).next();
        item.number = digits.and_then(|digits| digits.parse().ok());
    }
    let stays = end.is_some_and(|end| {
        [&before, &chose].into_iter().any(|before| {
            same(&before[..head], &after[..head], None)
                && same(&before[tail..], &after[end..], None)
        })
    });
    prop_assert!(
        stays,
        "{:?} is not all that changes from {:?} to {:?}",
        chosen,
        old,
        new
    );
    let inside = |all: &[Shown]| {
        let words = all.iter().filter(|shown| !shown.mark());
        let letters = words.map(|shown| shown.char);
        letters.filter(|c| !c.is_whitespace()).collect::<String>()
    };
    Ok([
        inside(&before[head..tail]),
        inside(&after[head..end.unwrap()]),
    ])
}

/// The words of the file without blanks and without the letters that mark a heading or a quote.
fn unmarked(words: &str) -> String {
    words.replace(|c: char| c.is_whitespace() || "#=->".contains(c), "")
}

/// The bytes of the item at `at` with all that it holds, and where its list ends.
fn held(words: &str, at: usize) -> Option<(Range<usize>, usize)> {
    let all = read(words);
    // The item of the words on the line, else of what stands above.
    let line = all
        .iter()
        .find(|shown| shown.at >= at && shown.at < line_end(words, at));
    let last = line.filter(|shown| !shown.mark());
    let last = last.or_else(|| all.iter().rfind(|shown| shown.at < at))?;
    let nth = match last.mark() {
        true => all
            .iter()
            .filter(|shown| shown.mark() && shown.at < last.at)
            .count(),
        false => last.item?,
    };
    let own = (0..all.len()).filter(|&at| all[at].mark()).nth(nth)?;
    let ends = |more: &dyn Fn(&Shown) -> bool| {
        let next = all[own + 1..].iter().find(|shown| !more(shown));
        next.map_or(words.len(), |next| next.at)
    };
    let (depth, list) = (all[own].depth, all[own].item);
    let item = ends(&|shown| shown.depth > depth);
    let ends = ends(&|shown| shown.depth > depth || (shown.mark() && shown.item == list));
    Some((all[own].at..item, ends))
}

/// The text area hands over the letters typed over its selection.
fn type_over(model: &mut NoteModel, typed: &str) -> Taken {
    let view = model.display().unwrap();
    let (range, mut text) = (view.selection.range(), view.text.to_owned());
    text.replace_range(range.clone(), typed);
    let caret = Selection::caret(range.start + typed.len());
    model.type_display(&text, caret, Some(range))
}

/// The keys that add, move or take away marks, for the property test.
impl Doc {
    /// The edit keeps all outside `chosen`, and one Undo takes it back.
    fn hand_kept(
        &mut self,
        edit: Edit,
        chosen: &Range<usize>,
    ) -> Result<[String; 2], TestCaseError> {
        let before = (self.words.to_string(), Some(edit.before));
        self.hand(edit);
        let inside = rest_stays(&before.0, self.words.as_str(), chosen)?;
        self.goes_back_to(&before);
        Ok(inside)
    }

    /// A mark typed over any words, or over whole words. A second `[` or Backspace can follow it.
    fn mark_over(&mut self, a: usize, b: usize, whole: bool) -> Result<(), TestCaseError> {
        use BlockKind::{Code, Html, Rule, Table};
        let words = self.words.to_string();
        let mut range = [a, a.wrapping_add(b % 40)].map(|at| boundary(&words, at));
        range.sort_unstable();
        let [mut from, mut to] = range;
        if whole {
            let word = |c: char| c.is_alphanumeric();
            from = words[..from].trim_end_matches(word).len();
            to = words.len() - words[to..].trim_start_matches(word).len();
        }
        self.model
            .set_selection(select(from..to, b.is_multiple_of(2)));
        let (before, steps) = (self.state(), self.words.steps());
        let chosen = before.1.unwrap().range();
        let view = self.model.display().unwrap();
        let (text, over) = (view.text.to_owned(), view.selection.range());
        let (kind, raw) = (self.model.seat_kind(), self.model.is_source());
        if text[over.clone()].trim().is_empty() {
            return Ok(());
        }
        let (mark, close) = [
            ("*", "*"),
            ("_", "_"),
            ("`", "`"),
            ("~", "~"),
            ("\"", "\""),
            ("(", ")"),
            ("[", "]"),
            ("https://w.example/Gate", ""),
        ][(a / 7) % 8];
        let fault = format!("{mark} over {chosen:?} of {words:?}");
        let link = close.is_empty();
        let taken = match link {
            false => type_over(&mut self.model, mark),
            true => match self.model.paste_link(mark) {
                Some(taken) => taken,
                None => {
                    prop_assert!(self.model.literal(), "no link for {}", fault);
                    return Ok(());
                }
            },
        };
        let edit = match taken {
            Taken::Edited(edit) => edit,
            Taken::Refused(_) => {
                // Whole words with no mark on their line always take one.
                let plain = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '.' | ',');
                let bare = self.model.view().is_some_and(|view| view.text == text)
                    && drawn(&words, &chosen) == text[over.clone()].replace(' ', "");
                // `[x]` is a task, and `(word)` under a link's definition is its title.
                let other = words.contains("%%") || words.contains("]:");
                let own = whole && bare && text.chars().all(plain) && !other;
                let task = mark == "[" && text[over].trim() == "x";
                let known = matches!(
                    kind,
                    Some(BlockKind::Paragraph | BlockKind::Item | BlockKind::Heading(_))
                );
                prop_assert!(!own || task || !known, "no {}", fault);
                prop_assert_eq!(self.state(), before);
                return Ok(());
            }
            other => return Err(TestCaseError::fail(format!("{other:?} for {fault}"))),
        };
        // A run of marks shows the same letters wherever the new mark parts it.
        let runs = ['*', '_', '~'];
        let from = words[..edit.range.start].trim_end_matches(runs).len();
        let to = words.len() - words[edit.range.end..].trim_start_matches(runs).len();
        self.hand(edit);
        let new = self.words.to_string();
        if raw && !link {
            let own = [&words[..chosen.start], mark, &words[chosen.clone()], close];
            prop_assert_eq!(&new, &(own.concat() + &words[chosen.end..]));
        } else {
            let [was, is] =
                rest_stays(&words, &new, &(from..to))?.map(|text| text.replace(runs, ""));
            let own = [from..to, chosen.clone()].map(|at| drawn(&words, &at).replace(runs, ""));
            prop_assert_eq!(&own[0], &own[1], "{}", fault);
            let letters =
                matches!(kind, Some(Code | Html | Rule | Table)) || "\"([".contains(mark) || link;
            let own = if letters {
                [mark, &was, close].concat()
            } else {
                was
            };
            prop_assert_eq!(is, own.replace(runs, ""), "{}", fault);
        }
        if link {
            self.goes_back_to(&before);
            return Ok(());
        }
        let view = self.model.display().unwrap();
        let now = view.selection.range();
        if !raw && (drawn(&words, &chosen).is_empty() || text[over.clone()].contains("<!--")) {
            // Only source was selected, such as a code block's fence.
            return Ok(());
        }
        let plain = |text: &str| {
            text.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
        };
        prop_assert_eq!(
            plain(&view.text[now.clone()]),
            plain(&text[over]),
            "{}",
            fault
        );
        match b % 3 {
            0 if mark == "[" => {
                let Taken::Linked(edit) = type_over(&mut self.model, "[") else {
                    return Err(TestCaseError::fail(format!("no link for {fault}")));
                };
                self.hand(edit);
                prop_assert_eq!((self.state(), self.words.steps()), (before, steps));
            }
            1 if !raw => {
                self.put(now, "");
                let rest =
                    [0..chosen.start, chosen.end..words.len()].map(|rest| drawn(&words, &rest));
                let (rest, mut left) = (rest.concat(), self.words.as_str().chars());
                let mut rest = rest.chars().filter(|c| c.is_alphanumeric());
                prop_assert!(
                    rest.all(|c| left.any(|left| left == c)),
                    "Backspace after {} gives {:?}",
                    fault,
                    self.words.as_str()
                );
            }
            _ => self.goes_back_to(&before),
        }
        Ok(())
    }

    /// Backspace at the first letter of an item moves or changes that item alone.
    fn backspace_at_mark(&mut self) -> Result<(), TestCaseError> {
        let before = self.state();
        if !self.model.at_mark() {
            return Ok(());
        }
        let (item, _) = held(&before.0, before.1.unwrap().head.0).unwrap();
        if let Some(edit) = self.model.markdown_key(Unmark).ok().flatten() {
            let [was, is] = self.hand_kept(edit, &item)?;
            prop_assert_eq!(was, is);
        } else {
            // Other Markdown under the item, such as a row of a table, can read as another block.
            // An item with no words of its own cannot hold a paragraph. A line with a smaller indent
            // than the item's words goes into the list that follows. A blank line goes into the code
            // of a fence that has no end. A line of dashes makes a heading of a paragraph.
            let words = &before.0;
            let (above, below) = words.split_at(item.start);
            let all = read(words);
            let marks = || all.iter().filter(|shown| shown.mark());
            let own = marks().find(|shown| shown.at == item.start).unwrap();
            let column = |shown: &Shown| shown.at - line_start(words, shown.at);
            let odd = |shown: &Shown| shown.item == own.item && column(shown) != column(own);
            let dashes =
                |line: &str| line.starts_with('-') && line.trim_matches(['-', ' ']).is_empty();
            let mark = |line: &str| {
                let line = line.trim_start();
                line.starts_with(|c: char| c == '-' || c.is_ascii_digit())
            };
            let mut inner = below.lines().skip(1).filter(|line| line.starts_with(' '));
            let next = words[line_start(words, item.end)..].starts_with(' ');
            let known = below.contains(|c: char| "|=<>%#`[]\t".contains(c))
                || below.lines().any(dashes)
                || above.contains("```")
                || marks().any(odd)
                || !inner.all(mark)
                || all
                    .iter()
                    .rfind(|shown| shown.at < item.start)
                    .is_some_and(Shown::mark)
                || (next && column(own) == 0);
            prop_assert!(known, "Backspace does nothing at {:?}", before);
        }
        Ok(())
    }

    /// A key that only takes marks writes no digit, and takes no letter but its marks.
    fn kept_from(&self, old: &str, declared: &Declared) -> Result<(), TestCaseError> {
        let new = self.words.as_str();
        if *declared == Declared::HeadingGone {
            prop_assert_eq!(unmarked(old), unmarked(new), "{:?} to {:?}", old, new);
        } else if matches!(declared, Declared::TaskGone | Declared::QuoteGone { .. }) {
            let digits = |words: &str| words.replace(|c: char| !c.is_ascii_digit(), "");
            prop_assert_eq!(digits(old), digits(new), "{:?} to {:?}", old, new);
        }
        Ok(())
    }

    /// Enter, Tab, a space, then one or `two` items: they are one level in, and all else is as
    /// without Tab.
    fn nest_a_new_item(&mut self, own: char, two: bool, marks: &str) -> Result<(), TestCaseError> {
        let Some(edit) = self.model.markdown_key(Enter).ok().flatten() else {
            return Ok(());
        };
        self.hand(edit);
        let (before, mut outer) = (self.state(), self.model.clone());
        if self.model.markdown_key(Nest).ok().flatten().is_some() || !self.model.is_nested() {
            self.model = outer;
            return Ok(());
        }
        prop_assert_eq!(type_over(&mut self.model, " "), Taken::Same);
        for mark in marks.chars().map(String::from).filter(|_| !two) {
            let Taken::Edited(edit) = type_over(&mut self.model, &mark) else {
                return Err(TestCaseError::fail("the mark is not taken"));
            };
            self.hand(edit);
            type_over(&mut outer, &mark);
        }
        let at = before.1.unwrap().head.0;
        let line = &before.0[line_start(&before.0, at)..at];
        let mark = line.trim_start_matches([' ', '\t', '>']);
        let put = |mark: &str| match two {
            true => format!("{own}{own}\n{}{own}", mark.replace("[ ] ", "")),
            false => own.to_string(),
        };
        let words = (
            type_over(&mut self.model, &put(mark)),
            type_over(&mut outer, &put(line)),
        );
        let (Taken::Edited(edit), Taken::Edited(_)) = words else {
            return Err(TestCaseError::fail("the words are not taken"));
        };
        self.hand(edit);
        let (new, outer) = (self.words.as_str(), outer.source());
        let ends =
            [outer.find(own), outer.rfind(own)].map(|at| held(outer, at.unwrap()).unwrap().0);
        let [was, is] = rest_stays(outer, new, &(ends[0].start..ends[1].end))?;
        prop_assert_eq!(was, is);
        let level = |words: &str| {
            let own = read(words).into_iter().filter(|shown| shown.char == own);
            own.map(|shown| shown.depth).collect::<Vec<_>>()
        };
        let deeper: Vec<_> = level(outer).iter().map(|depth| depth + 1).collect();
        prop_assert_eq!(level(new), deeper, "{:?}", new);
        self.goes_back_to(&before);
        Ok(())
    }

    /// Enter, a style or an indent, at the selection.
    fn press(&mut self, key: MarkdownKey) -> Result<(), TestCaseError> {
        let made = self.model.markdown_proposal(key);
        if let Some(edit) = self.model.markdown_key(key).ok().flatten() {
            let (declared, range) = (made.unwrap().declared, edit.before.range());
            let item = held(self.words.as_str(), range.start);
            let chosen = match (&declared, item) {
                (Declared::Nest { moved, out: false }, _) => moved.clone(),
                // The next items of its list become its own. Each keeps its words and its look.
                (Declared::Nest { moved, .. }, _) => {
                    let words = self.words.as_str();
                    let all = read(words);
                    let first = all
                        .iter()
                        .find(|shown| shown.mark() && moved.contains(&shown.at));
                    let end = held(words, first.unwrap().at + 1).unwrap().1.max(moved.end);
                    let looks = |words: &str, count: Option<usize>| {
                        let mut all = read(words);
                        let from = count.map_or_else(
                            || all.partition_point(|shown| shown.at < moved.end),
                            |count| all.len() - count,
                        );
                        let rest = all.drain(from..);
                        rest.map(|shown| {
                            (
                                shown.char,
                                shown.kind,
                                shown.style,
                                shown.quotes,
                                shown.depth,
                            )
                        })
                        .collect::<Vec<_>>()
                    };
                    let mut new = words.to_owned();
                    new.replace_range(edit.range.clone(), &edit.text);
                    let old = looks(words, None);
                    prop_assert_eq!(looks(&new, Some(old.len())), old, "{:?}", words);
                    moved.start..end
                }
                (Declared::NewItem, Some((item, _))) => item,
                // On an empty line the item is the one that holds the line.
                (Declared::ItemGone { .. }, _) if matches!(key, Level(_)) => {
                    let words = self.words.as_str();
                    let own = |shown: &Shown| shown.mark() && edit.range.contains(&shown.at);
                    let first = read(words).into_iter().find(own).unwrap();
                    let end = held(words, first.at + 1).unwrap().1;
                    edit.range.start..end.max(edit.range.end)
                }
                // The items after an empty one are a list of their own, or go with it.
                (Declared::ItemGone { .. } | Declared::ItemOut, Some((item, end))) => {
                    item.start..end
                }
                (Declared::QuoteLine, _) => derived(&segments(&self.words), edit.before).range(),
                _ => edit.range.clone(),
            };
            let old = self.words.to_string();
            let [was, is] = self.hand_kept(edit, &chosen)?;
            self.kept_from(&old, &declared)?;
            // Words that start with the mark of an item are that item.
            if declared == Declared::HeadingGone {
            } else if declared != Declared::Pair && (key != Enter || range.is_empty()) {
                prop_assert_eq!(was, is);
            }
        }
        self.model.end_nested();
        Ok(())
    }

    /// A style waits at the caret. Typed words have it, or no longer have it. Pasted words never do.
    fn wait_for_words(
        &mut self,
        key: MarkdownKey,
        paste: bool,
        own: char,
    ) -> Result<(), TestCaseError> {
        self.model.set_selection(
            self.model
                .caret(self.model.selection().map_or(0, |now| now.head.0)),
        );
        self.model.stop_waiting();
        let caret = self.model.selection().unwrap();
        // A star in a hidden comment can pair with a star of the words.
        let mut unseen = super::comments::comments(self.words.as_str()).into_iter();
        if unseen.any(|comment| self.words.as_str()[comment].contains(['*', '_'])) {
            return Ok(());
        }
        if let Some(map) = self.model.projection() {
            // The text area has a caret at the edges of hidden marks only.
            let at = caret.head.0 - self.model.seat().unwrap().start.0;
            let edges = [true, false].map(|left| map.source(map.shown(at), left));
            if !edges.contains(&at) {
                return Ok(());
            }
        }
        let (bit, mut plain) = (
            if key == Strong { STRONG } else { EMPHASIS },
            self.model.clone(),
        );
        if self.model.markdown_key(key) != Ok(None) {
            self.model = plain;
            return Ok(());
        }
        let look = |words: &str, own: char| {
            let own = read(words).into_iter().find(|shown| shown.char == own);
            own.map(|shown| shown.style & (STRONG | EMPHASIS))
        };
        let word = own.to_string();
        let there = plain.insert(&word).and_then(|_| look(plain.source(), own));
        let at = caret.range();
        // A letter beside a mark can break it, also without a key.
        let free = rest_stays(self.words.as_str(), plain.source(), &at).is_ok();
        let Some(there) = there.filter(|_| free) else {
            return Ok(());
        };
        let mut pasted = own;
        if !paste {
            let Taken::Edited(edit) = type_over(&mut self.model, &word) else {
                return Err(TestCaseError::fail("the word is not taken"));
            };
            let (at, before) = (edit.before.range(), self.words.to_string());
            self.hand(edit);
            let [_, typed] = rest_stays(&before, self.words.as_str(), &at)?;
            prop_assert_eq!(
                typed,
                word,
                "{:?} from {:?} at {:?}",
                self.words.as_str(),
                before,
                at
            );
            let style = look(self.words.as_str(), own);
            prop_assert_eq!(
                style,
                Some(there ^ bit),
                "{:?} at {:?} of {:?}",
                key,
                caret,
                before
            );
            let ends = self.model.markdown_key(key);
            let words = self.words.as_str();
            let mut cells = read(words).into_iter();
            let row = |shown: Shown| shown.char == own && shown.kind == Some(TagEnd::TableCell);
            let source = self.model.literal() || words.contains("]:") || cells.any(row);
            let star = |words: &str| drawn(words, &(0..words.len())).contains('*');
            let stars = there > 0 || star(&before) || star(words);
            if ends.is_err() && (stars || source) {
                // The stars of another style, or stars that show as letters, can take these stars.
                // A line under a table or a link's definition can be a part of its source.
                return Ok(());
            }
            prop_assert_eq!(ends, Ok(None), "{:?} on {:?}", key, self.state());
            pasted = own.to_lowercase().next().unwrap();
        }
        let edit = self.model.insert(&pasted.to_string()).unwrap();
        let at = edit.before.range();
        let [_, inside] = self.hand_kept(edit, &at)?;
        prop_assert_eq!(inside, pasted.to_string(), "{:?}", self.words.as_str());
        prop_assert_eq!(
            look(self.words.as_str(), pasted),
            Some(there & !bit),
            "{:?}",
            self.words.as_str()
        );
        Ok(())
    }
}

fn select(range: Range<usize>, reversed: bool) -> Selection {
    Selection::of(range, reversed)
}

/// A Splat data call-out or a Splat comment, as World manages them.
fn managed(block: &str) -> Option<String> {
    ["> [!note]- Splat data", "<!-- splat:"]
        .iter()
        .any(|start| block.starts_with(start))
        .then(|| "Splat data".to_owned())
}

/// Each note of three blocks, with one or two selected or all: Ctrl+0 keeps each digit and letter
/// of the file, or does nothing.
#[test]
fn ctrl_0_keeps_the_numbers_of_the_dm() {
    let blocks = [
        "## 1. Gate",
        "## 3. Vault",
        "## 1492. Fall",
        "## 1499. Siege",
        "## 02) Elm",
        "## - Oak",
        "Wet.",
        "1. Rope\n1. Hook",
        "3. Map\n5. Key",
    ];
    let mut wrong = Vec::new();
    let mut taken = 0;
    for nth in 0..blocks.len().pow(3) {
        let own = [nth / 81, nth / 9 % 9, nth % 9].map(|at| blocks[at]);
        for part in ["\n", "\n\n"] {
            let words = own.join(part);
            let second = own[0].len() + part.len();
            let last = second + own[1].len();
            for range in [0..words.len(), 0..last, second..words.len(), second..last] {
                let mut note = NoteModel::new(words.clone());
                note.set_selection(select(range, false));
                let headings = words.matches("## ").count();
                if note.markdown_key(Level(0)).ok().flatten().is_some()
                    && note.source().matches("## ").count() < headings
                {
                    taken += 1;
                    if unmarked(note.source()) != unmarked(&words) {
                        wrong.push((words.clone(), note.source().to_owned()));
                    }
                }
            }
        }
    }
    // `None`: a number would not stay, so nothing changes.
    for (words, after) in [
        ("## 1. Gate\n## 2. Hall", Some("1. Gate\n\n2. Hall")),
        ("## 1. Gate\n\n## 2. Hall", Some("1. Gate\n\n2. Hall")),
        ("## 1. Gate\n\n## 3. Vault", None),
        ("## 01. Gate", Some("01. Gate")),
        ("## 02) Elm\n\n## 03) Oak", Some("02) Elm\n\n03) Oak")),
        ("## -\n\n## Elm", Some("-\n\nElm")),
        ("## 1492. Fall\n\n## 1499. Siege", None),
        (
            "## 1. Gate\n\nWet.\n\n1. Rope\n1. Hook\n\nDry.\n\n## 2. Hall",
            Some("1. Gate\n\nWet.\n\n1. Rope\n1. Hook\n\nDry.\n\n2. Hall"),
        ),
        (
            "## 1. Gate\n\nWet.\n\n3. Rope\n5. Hook\n\nDry.\n\n## 5. Hall",
            Some("1. Gate\n\nWet.\n\n3. Rope\n5. Hook\n\nDry.\n\n5. Hall"),
        ),
    ] {
        let mut note = NoteModel::new(words);
        note.set_selection(select(0..words.len(), false));
        _ = note.markdown_key(Level(0));
        if note.source() != after.unwrap_or(words) {
            wrong.insert(0, (words.to_owned(), note.source().to_owned()));
        }
    }
    let count = wrong.len();
    wrong.truncate(8);
    assert!(wrong.is_empty(), "{count} of {taken}: {wrong:#?}");
    assert!(taken > 1000, "{taken}");
}

#[test]
fn each_block_and_blank_run_is_one_segment() {
    use BlockKind::*;
    // `¦` parts the segments.
    for (source, kinds) in [
        (
            "\n¦# Title¦¦Words on\ntwo lines.¦\n¦- a¦- [ ] b\n  more of b¦  - c¦- loose¦¦  second¦¦> q\n> r¦>¦> s",
            &[
                Blank,
                Heading(1),
                Blank,
                Paragraph,
                Blank,
                Item,
                Item,
                Item,
                Item,
                Blank,
                Paragraph,
                Blank,
                Paragraph,
                Blank,
                Paragraph,
            ][..],
        ),
        (
            "| a |\n| - |\n| 1 |¦```\ncode\n\nmore\n```¦---¦<!-- note -->¦last¦",
            &[Table, Code, Rule, Html, Paragraph, Blank],
        ),
        (
            "Words.¦¦> [!note]- Splat data\n> - hp: 12\n>\n> - ac: 14¦¦<!-- splat:rolls d20 -->¦last",
            &[Paragraph, Blank, Managed, Blank, Managed, Paragraph],
        ),
        // A line of quote marks is blank only in a quote and in no other block.
        (
            "Lazy\n    >¦¦    >\n    x¦¦> > a¦> >¦> > b",
            &[Paragraph, Blank, Code, Blank, Paragraph, Blank, Paragraph],
        ),
        (
            "- Alder\n      >\n  reed¦- Fir¦\n>¦> Ash",
            &[Item, Item, Blank, Paragraph],
        ),
        ("", &[Blank]),
    ] {
        let texts: Vec<_> = source.split('¦').collect();
        let source = texts.join("\n");
        let found = segments_with(&source, Some(managed));
        let found = found
            .iter()
            .map(|part| (&source[part.text.clone()], part.kind));
        assert!(
            found.eq(texts.into_iter().zip(kinds.iter().copied())),
            "{source}"
        );
    }
    // An empty item keeps its mark. An item that starts with another block opens as source.
    let source = "-\n- # h\n- > q\n- [ ]\n- - a\n> - q\n1.  one\n- [x] \n- a\n\t- tab";
    let marks = segments(source).into_iter();
    let marks: Vec<_> = marks
        .map(|part| part.mark.map_or("", |mark| &source[mark]))
        .collect();
    let expected = ["-", "", "", "- [ ]", "", "- ", "1.  ", "- [x] ", "- ", "- "];
    assert_eq!(marks, expected);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Any moves, edits and writes, with any numbers: the view caches the draft, its selection
    /// is a place in the words, and Undo goes back to the first words through states that the DM
    /// saw. No `\r` gets in. A key that adds, moves or takes away marks changes nothing that the DM
    /// did not select, and one Undo takes it back.
    #[test]
    fn any_steps_keep_the_words_and_undo_them(
        source in any_words(),
        literal in any::<bool>(),
        steps in prop::collection::vec((0..13usize, any::<usize>(), any::<usize>(), any::<bool>()), 1..30),
    ) {
        let mut doc = Doc::new(&source);
        if literal {
            doc.model.toggle_source();
        }
        let mut first = doc.words.to_string();
        for ((kind, a, b, flag), own) in steps.into_iter().zip('А'..) {
            let words = doc.words.to_string();
            let kept = doc.model.stamp(());
            let items: Vec<_> = segments(&words).into_iter().filter(|part| part.mark.is_some()).collect();
            let item = items.get(a % items.len().max(1));
            let pick = (a, b);
            let (a, b) = if flag { (a % (words.len() + 2), b % (words.len() + 2)) } else { (a, b) };
            match kind {
                0 => doc.model.set_selection(doc.model.caret(a)),
                1 => doc.model.set_selection(doc.model.select(a..b, flag)),
                2 => {
                    if let Some(edit) = doc.model.toggle_task(NoteByte(a)) {
                        doc.hand(edit);
                    }
                }
                3 => {
                    if let Some(view) = doc.model.display() {
                        let (a, b) = (boundary(view.text, a), boundary(view.text, b));
                        let put = ["x", "", "x\r\ny\rz", "**", "\n"][b % 5];
                        doc.put(a.min(b)..a.max(b), put);
                    }
                }
                4 | 5 => {
                    doc.step(kind == 4);
                    prop_assert!(doc.seen.contains(&doc.words.to_string()), "a step gives words the DM saw");
                }
                6 => {
                    doc.model.widen(if flag { Toward::Start } else { Toward::End });
                    doc.model.settle();
                }
                7 | 8 => doc.mark_over(pick.0, pick.1, flag)?,
                9 if flag => {
                    let parts = segments(&words);
                    let start = parts[pick.0 % parts.len()].text.start;
                    doc.model.set_selection(doc.model.caret(start));
                    let made = doc.model.markdown_proposal(Unmark);
                    if doc.model.takes_mark()
                        && let Some(edit) = doc.model.markdown_key(Unmark).ok().flatten()
                    {
                        doc.hand(edit);
                        if let Ok(made) = made {
                            doc.kept_from(&words, &made.declared)?;
                        }
                    }
                }
                9 => {
                    let mark = item.and_then(|item| item.mark.clone());
                    doc.model.set_selection(doc.model.caret(mark.map_or(0, |mark| mark.end)));
                    doc.backspace_at_mark()?;
                }
                10 => {
                    doc.model.set_selection(doc.model.caret(item.map_or(0, |item| item.text.end)));
                    let marks = ["", "-", "*", "+", "1", ">", "#", "[", "`", "**"][pick.1 % 10];
                    doc.nest_a_new_item(own, flag, marks)?;
                }
                11 => {
                    let level = Level((pick.1 % 5) as u8);
                    doc.press([Enter, Strong, Emphasis, Nest, Unnest, level][pick.0 % 6])?;
                }
                _ if flag => doc.wait_for_words([Strong, Emphasis][pick.0 % 2], pick.1 % 2 == 0, own)?,
                _ => {
                    doc.words.act(&words[..boundary(&words, a)]);
                    doc.follow();
                    first = doc.words.to_string();
                    doc.seen = vec![first.clone()];
                }
            }
            prop_assert_eq!(doc.words.as_str(), doc.model.source());
            let text = doc.model.source();
            prop_assert!(!text.contains('\r'));
            let parts = segments(text);
            let parts: Vec<_> = parts.iter().map(|part| &text[part.text.clone()]).collect();
            prop_assert_eq!(parts.join("\n"), text);
            if let Some(selection) = doc.model.selection() {
                let own = doc.model.select(selection.anchor.0..selection.head.0, false);
                prop_assert_eq!(own.range(), selection.range(), "a place in the words");
            }
            prop_assert!(doc.model.read(&kept).is_none() || text == words);
        }
        while doc.step(true) {}
        prop_assert_eq!(doc.words.as_str(), first);
    }
}

#[test]
fn a_pasted_address_links_the_words_or_says_why() {
    let url = "https://w.example/Gate_(ruin)";
    let link = |marked: &str, pasted: &str| {
        let (start, end) = (marked.find('«').unwrap(), marked.find('»').unwrap());
        let mut model = NoteModel::new(marked.replace(['«', '»'], ""));
        model.set_selection(select(start..end - '«'.len_utf8(), false));
        let taken = model.paste_link(pasted)?;
        Some(match taken {
            Taken::Edited(_) => model.source().to_owned(),
            Taken::Refused(why) => why.to_owned(),
            taken => panic!("{taken:?}"),
        })
    };
    let made = format!("[gate](<{url}>)");
    for (words, linked) in [
        ("The «gate».", format!("The {made}.")),
        (
            "A %% secret %% «gate» here.",
            format!("A %% secret %% {made} here."),
        ),
        (
            "| A |\n| - |\n| «gate» |",
            format!("| A |\n| - |\n| {made} |"),
        ),
        ("«Red %%secret%% gate»", HIDDEN_WORDS.into()),
        ("«The\ngate».", NO_STYLE.into()),
        ("Go «**red» gate**", KEEPS_WORDS.into()),
        ("A «] in» [words.", KEEPS_WORDS.into()),
        ("See [«Gate»](old.md)", KEEPS_WORDS.into()),
    ] {
        assert_eq!(link(words, &format!(" {url} ")), Some(linked), "{words}");
    }
    for (words, pasted) in [
        ("The gate«».", url),
        ("The «gate».", "see https://example.com"),
        ("The «gate».", "mailto:dm@example.com"),
        ("The «gate».", "HTTPS://example.com"),
        ("The «gate».", "https://example.com/<a>"),
        ("```\nthe «gate»\n```", url),
    ] {
        assert_eq!(link(words, pasted), None, "{pasted} on {words}");
    }
}

#[test]
fn typing_joins_until_the_dm_moves_or_starts_a_line() {
    let mut doc = Doc::new("Road.\n\nWolves.\n");
    doc.model.set_selection(Selection::caret(4));
    let steps = |doc: &Doc| doc.words.steps().0;
    for key in ["a", "b", "c"] {
        doc.type_words(key);
    }
    assert_eq!(steps(&doc), 1);
    doc.model.set_selection(Selection::caret(7));
    for key in ["d", "\n", "e", "f"] {
        doc.type_words(key);
    }
    assert_eq!(steps(&doc), 4);
    doc.put(10..11, "");
    doc.put(9..10, "");
    assert_eq!(steps(&doc), 5, "deletes that go on join");
    doc.type_words("g");
    assert_eq!(doc.words.as_str(), "Roadabcd\ng.\n\nWolves.\n");
    assert!(doc.step(true) && doc.step(true));
    assert_eq!(doc.words.as_str(), "Roadabcd\nef.\n\nWolves.\n");
    assert!(doc.step(false));
    // A link whose file could not be made goes again, and Redo stays.
    let ferry = doc.words.to_string();
    let link = doc.model.pick(9..9, "[[Oak]]", LinkEdit::Insert).unwrap();
    let cancel = LinkEdit::Cancel(link.before);
    doc.hand(link);
    let gone = doc.model.pick(9..16, "", cancel).unwrap();
    doc.hand(gone);
    assert!(doc.words.as_str() == ferry && doc.step(false));
    assert_eq!(doc.words.as_str(), "Roadabcd\ng.\n\nWolves.\n");
    assert!(doc.step(true));
    doc.type_words("h");
    assert!(!doc.step(false), "a new edit ends Redo");

    // A formatting key waits for the words, which are one step with their marks.
    let before = (doc.words.to_string(), doc.model.selection());
    let made = doc.model.markdown_key(MarkdownKey::Strong);
    assert!(made.is_ok_and(|edit| edit.is_none()));
    for key in ["F", "é", " ", "e"] {
        doc.type_words(key);
    }
    assert_eq!(doc.words.as_str(), before.0.replace("h.", "h**Fé e**."));
    assert!(doc.step(true));
    assert_eq!((doc.words.to_string(), doc.model.selection()), before);

    // Words that start as a mark does leave the list with all their letters.
    let mut listed = Doc::new("- Ash\n");
    listed.model.set_selection(Selection::caret(6));
    listed.type_words("-");
    listed.type_words("5");
    assert_eq!(listed.words.as_str(), "- Ash\n\n-5");

    // Long typing breaks between words, and a paste is a step of its own.
    let mut doc = Doc::new("Old");
    doc.model.set_selection(select(0..3, true));
    let first = "Mara found the missing silver key in the flour sack by the old quay. Jon took the";
    for letter in first.chars().chain(" ferry".chars()) {
        doc.type_words(letter.encode_utf8(&mut [0; 4]));
    }
    doc.type_words(&"雪".repeat(100));
    assert!(doc.step(true) && doc.step(true));
    assert_eq!(doc.words.as_str(), first);
    assert!(doc.step(true));
    assert_eq!(doc.words.as_str(), "Old");
    assert_eq!(doc.model.selection(), Some(select(0..3, true)));
    // A step takes a word after 79 bytes, and never more than 128 bytes.
    let words = "a".repeat(79);
    let keys = vec!["é"; 65];
    for (typed, first) in [
        (vec![&*words, " y"], 81),
        (vec![&*words, "b", " y"], 80),
        (keys, 128),
    ] {
        let mut doc = Doc::new("");
        doc.model.open();
        typed.iter().for_each(|key| doc.type_words(key));
        while doc.words.steps().0 > 1 {
            doc.step(true);
        }
        assert_eq!(doc.words.as_str().len(), first);
    }
}

fn hits(source: &str, word: &str) -> Vec<Range<usize>> {
    let found = source.match_indices(word);
    found.map(|(at, _)| at..at + word.len()).collect()
}

/// Replace `word` where it stands in `source`, and give the new words.
fn replaced(source: &str, literal: bool, word: &str, with: &str) -> String {
    let mut doc = Doc::new(source);
    doc.model.set_selection(select(0..source.len(), false));
    if literal {
        doc.model.toggle_source();
    }
    let hits = hits(source, word);
    if let Some((edit, _)) = doc.model.replace_matches(&hits, with, |_, _| true) {
        doc.hand(edit);
        assert_eq!(doc.words.steps(), (1, 0));
        let new = doc.words.to_string();
        assert!(doc.step(true) && doc.words.as_str() == source && doc.step(false));
        return new;
    }
    source.to_owned()
}

#[test]
fn replace_keeps_destinations_cells_and_marks() {
    let links =
        "[[Gate]] [Gate][] [Gate](path) ![[Gate|Gate]] <https://Gate.org> Gate\n\n[Gate]: Gate.md";
    let kept =
        "[[Gate]] [Gate][] [Door](path) ![[Gate|Door]] <https://Gate.org> Door\n\n[Gate]: Gate.md";
    assert_eq!(replaced(links, false, "Gate", "Door"), kept);
    let boat = "The **last boat** left";
    for (source, word, with, new) in [
        ("[Gate](path)", "Gate", "A]", "[Gate](path)"),
        ("[Gate](path) on", "Gate", "", " on"),
        (boat, "last ", "", "The **boat** left"),
        (boat, "last", "", boat),
        (boat, "last boat", "*", boat),
        (boat, "last boat", "", "The  left"),
        ("**MaraMara**", "Mara", "", ""),
    ] {
        assert_eq!(replaced(source, false, word, with), new);
    }
    let links = "[](/Jon) ![](Jon.png) <Jon@example.org> [[Jon]]";
    assert_eq!(replaced(links, false, "Jon", "Sam"), links);
    let new = links.replace("Jon", "Sam").replace("[[Sam", "[[Jon");
    assert_eq!(replaced(links, true, "Jon", "Sam"), new);
    let table = "[[Ford|Mara]]\n\n| Name | Promise |\n| --- | --- |\n| Mara | [Mara](Mara.md) |";
    let alias = table.replacen("Mara", "Mara|Mist", 1);
    assert_eq!(replaced(table, false, "Mara", "Mara|Mist"), alias);
    // Without a leading bar, a word can make the row another block.
    let plain = "Count|Promise\n---|---\nFive|Return the key";
    for with in ["", "Five\\", "> 5"] {
        assert_eq!(replaced(plain, false, "Five", with), plain);
    }
    // A section's Replace stays in the section.
    let body = "Jon above.\n\nStart here.\n\n[Boat](Jon.md)\n\nBelow Jon.";
    let rule = |words: &str| words.find("Start").unwrap()..words.find("\nBelow").unwrap();
    let rule = PartRule::Bounded(std::rc::Rc::new(rule));
    let mut section = NoteModel::new(body).with_part(rule);
    section.toggle_source();
    section.replace_matches(&hits(body, "Jon"), "Sam", |_, _| true);
    assert_eq!(section.source(), body.replace("Jon.md", "Sam.md"));
}

#[test]
fn the_seat_widens_and_settles() {
    let mut model = NoteModel::new("One.\n\nTwo.\n- [ ] Feed\n");
    let open = |model: &NoteModel| model.view().unwrap().text.to_owned();
    assert!(!model.widen(Toward::Start), "nothing is open");
    model.open();
    assert!(model.widen(Toward::End) && open(&model) == "One.\n");
    model.settle();
    assert!(model.widen_to_words(Toward::End) && open(&model) == "One.\n\nTwo.");
    assert!(!model.widen(Toward::Start));
    // An item opens at its words, and widens by its mark first.
    model.set_selection(Selection::caret(17));
    assert_eq!(
        (&*open(&model), model.seat_kind()),
        ("Feed", Some(BlockKind::Item))
    );
    assert!(model.widen_by_mark() && !model.widen_by_mark() && open(&model) == "- [ ] Feed");
    assert!(model.widen(Toward::Start) && open(&model) == "Two.\n- [ ] Feed");
    model.settle();
    assert_eq!(open(&model), "Feed");
    // The last empty line continues ordinary prose only, within this view of the note.
    for (body, expected) in [
        ("One.\nTwo.\n", "One.\nTwo.\n"),
        ("One.\n\n", "\n"),
        ("# One\n", ""),
        ("- One\n", ""),
        ("- One\n\n  Two.\n", ""),
        ("> Two.\n", ""),
        ("~~~\nTwo.\n~~~\n", ""),
        ("A|B\n---|---\na|b\n", ""),
    ] {
        let mut model = NoteModel::new(body);
        model.set_selection(model.caret(body.len()));
        assert_eq!(open(&model), expected, "{body:?}");
    }
    let body = "Above.\n";
    let mut model = NoteModel::new(body).with_part(PartRule::ToTheEnd(str::len));
    model.set_selection(model.caret(body.len()));
    assert_eq!(open(&model), "");
}

/// The title lines that the page shows in its own head are only in Source.
#[test]
fn the_caret_stays_below_a_hidden_title() {
    let body = "# Session 8: Dusk\n\n2026-01-02\n\nThe bell.\n\nDawn.";
    let (start, len) = (body.find("The").unwrap(), body.len());
    let mut model = NoteModel::new(body);
    model.follow(body, start, &[]);
    let selected = |model: &NoteModel| model.selection().unwrap().range();
    model.set_selection(Selection::caret(3));
    assert_eq!(selected(&model), start..start);
    assert!(!model.widen(Toward::Start));
    model.set_selection(model.select(0..len, false));
    assert_eq!(selected(&model), start..len);
    model.toggle_source();
    model.set_selection(Selection::caret(3));
    assert_eq!(selected(&model), 3..3);
    model.toggle_source();
    assert_eq!(selected(&model), start..start);
    // With no line below it, the title shows: a letter never goes into words that are out of view.
    for (body, first) in [("# Dusk", 0), ("# Dusk\n", 7), ("# Dusk\n\n", 8)] {
        let mut model = NoteModel::new(body);
        model.follow(body, body.len(), &[]);
        assert_eq!(model.window().start().get(), first, "{body:?}");
        model.move_to_edge(Toward::End);
        assert_eq!(selected(&model), body.len()..body.len());
    }
    // A table that is open as Markdown stays open. From another place the first cell opens.
    let table = "| Post | Oak |\n| --- | --- |\n| East | Elm |\n\nDawn.";
    let mut model = NoteModel::new(table);
    model.jump_to(table.find("Elm").unwrap());
    model.table_source();
    model.move_to_edge(Toward::Start);
    assert_eq!((model.active_cell(), selected(&model)), (None, 0..0));
    assert_eq!(model.seat_kind(), Some(BlockKind::Table));
    let dawn = table.find("Dawn").unwrap();
    for from in [select(dawn..dawn, false), select(0..table.len(), false)] {
        model.set_selection(from);
        model.move_to_edge(Toward::Start);
        assert!(model.active_cell().is_some(), "{from:?}");
    }
}

#[test]
fn a_task_box_changes_one_byte() {
    let source = "- [ ] Feed the horses\n- [X] Pay the toll\n\nNot [ ] a task.\n";
    let mut doc = Doc::new(source);
    let boxes = ["[ ]", "[X]", "[ ] a"].map(|mark| NoteByte(source.find(mark).unwrap()));
    for at in &boxes[..2] {
        let edit = doc.model.toggle_task(*at).unwrap();
        doc.hand(edit);
    }
    assert!(doc.model.toggle_task(boxes[2]).is_none());
    let new = source.replacen("[ ]", "[x]", 1).replace("[X]", "[ ]");
    assert_eq!(doc.words.as_str(), new);
    assert!(doc.step(true) && doc.step(true));
    assert_eq!(doc.words.as_str(), source);
    // A press made on older words can mean another item's box.
    let press = doc.model.toggle_task(boxes[0]).unwrap();
    doc.words.act("- [ ] Birch");
    doc.words.edit(doc.at, press);
    assert_eq!(doc.words.as_str(), "- [ ] Birch");
}

/// A write moves the selection with its words. One that the write cuts becomes a caret.
#[test]
fn a_selection_follows_a_write() {
    let mut doc = Doc::new("14 11 18");
    doc.model.set_selection(Selection::caret(4));
    doc.words.loaded("15 11 19");
    doc.follow();
    assert_eq!(doc.model.selection(), Some(Selection::caret(4)));
    let old = "The scout reached the red tower at noon.\n";
    for (words, now) in [("reached", "reached"), ("ower at noon", "")] {
        let mut doc = Doc::new(old);
        let at = old.find(words).unwrap();
        doc.model.set_selection(select(at..at + words.len(), true));
        let new = old.replace("scout", "guard").replace("red tower", "mill");
        let again = new.replace("The", "Then the");
        doc.words.own_words(&new, None);
        // Words from the file move it too.
        doc.words.loaded(&again);
        doc.follow();
        let selection = doc.model.selection().unwrap();
        assert_eq!(&again[selection.range()], now);
        assert_eq!(selection.reversed(), !now.is_empty());
    }
    // Only the heading is the same line. The blank lines below it are no place to go to.
    let mut doc = Doc::new("## Recap\n\n## Plan\n\n## What happened\n\n");
    doc.model.move_to_edge(Toward::End);
    let new = "## What happened\n\nBells rang.\n\nGulls came.\n\nWait.";
    doc.words.own_words(new, None);
    doc.follow();
    let caret = doc.model.selection().unwrap().head.get();
    assert_eq!(&new[..caret], "## What happened\n\n");
}

#[test]
fn a_hold_keeps_the_seat_until_it_ends() {
    let source = "One two.\n\nThree four.\n\nFive [the ford](ford.md) now.\n";
    let at = |words: &str| source.find(words).unwrap();
    let (three, five, now) = (at("Three"), at("Five"), at(" now"));
    let mut model = NoteModel::new(source);
    model.set_selection(Selection::caret(4));
    let seat = model.seat();
    model.hold(NoteByte(4), NoteByte(five + 2));
    assert_eq!((model.holding(), model.seat()), (true, seat));
    assert_eq!(model.drawn_selection().first(), Some(&(8..five + 2)));
    let moved = model.take_display("One two.", Selection::caret(2), None);
    assert_eq!((moved, model.holding()), (Taken::Moved, false));
    model.set_selection(Selection::caret(three + 1));
    model.hold(NoteByte(five + 1), NoteByte(1));
    assert_eq!(model.drawn_selection(), [1..three, three + 11..five + 1]);
    // At rest with no block to open, the page draws all of them, and the next frame has no work.
    let code = "```\nAsh\n```\n```\nElm\n```";
    let mut resting = NoteModel::new(code);
    resting.set_selection(resting.select(0..code.len(), false));
    assert!(resting.rest() && resting.covered() && !resting.rest());
    assert_eq!(resting.drawn_selection().first(), Some(&(0..code.len())));
    // From rest or another block a drag takes a link whole. In the open block or in Source it
    // keeps its exact bytes.
    let label = at("the ford") + 2;
    for (seat, literal, anchor, head, taken) in [
        (Some(three), false, five + 1, 1, 1..five + 1),
        (Some(five), false, label, five, five..label),
        (None, false, now, label, at("[the")..now),
        (None, true, now, label, label..now),
    ] {
        let mut model = NoteModel::new(source);
        if literal {
            model.toggle_source();
        }
        if let Some(seat) = seat {
            model.set_selection(Selection::caret(seat));
        }
        model.hold(NoteByte(anchor), NoteByte(head));
        model.end_hold(None);
        assert_eq!(model.selection(), Some(select(taken, true)));
    }
}

/// Another view of the note changes the words. The caret of this view keeps its place in them.
#[test]
fn the_caret_of_a_second_view_stays_at_its_words() {
    let table = "| A | B |\n| --- | --- |\n| ash | oak |\n| fir | elm |";
    for (source, literal, caret, new, now) in [
        // Undo of an unquote.
        ("ash\nelm", true, 0, "> ash\n> elm", 2),
        ("ash", true, 0, "## ash", 3),
        ("Ash. Elm.", true, 5, "Ash. Oak. Elm.", 10),
        // The column of the caret goes, then the words of all cells.
        (table, false, 33, "| A |\n| --- |\n| ash |\n| fir |", 19),
        (
            table,
            false,
            33,
            "| Name | Cost |\n| --- | --- |\n| inn | 2 gp |\n| ale | 3 cp |",
            42,
        ),
    ] {
        let mut doc = Doc::new(source);
        if literal {
            doc.model.toggle_source();
        }
        doc.model.jump_to(caret);
        let (start, end) = (Selection::caret(0), 0..source.len());
        doc.words
            .edit(doc.at, Edit::alone(end, new.into(), start, start));
        let snapshot = doc.words.snapshot();
        let changes = path(&snapshot, doc.at, None).unwrap();
        doc.model.follow(&snapshot.words, 0, &changes);
        let at = doc.model.selection().unwrap().head.get();
        assert_eq!((&new[..at], at), (&new[..now], now), "{source:?}");
    }
}
