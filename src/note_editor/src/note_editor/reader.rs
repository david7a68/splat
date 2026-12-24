//! The rule for each key that adds, moves or takes away marks: the note then shows the same words,
//! and each block that the DM did not select is as it was. Both notes are read as the Reader draws
//! them.
use super::history::Edit;
use super::markdown_keys::{Declared, Proposal};
use super::{callout::callout, comments::comments, line_start, parse};
use pulldown_cmark::{Event, HeadingLevel, Tag, TagEnd};
use std::ops::Range;

pub(super) const EMPHASIS: usize = 1;
pub(super) const STRONG: usize = 2;
pub(super) const STRUCK: usize = 4;
pub(super) const CODE: usize = 8;
const LINK: usize = 16;
/// Not a style that a key puts on: a comment in the words is one.
const HTML: usize = 32;

/// A character of the note's words, of a link's destination or of a rule, or a list item's mark.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    pub at: usize,
    pub char: char,
    pub kind: Option<TagEnd>,
    /// The styles on it, as one number.
    pub style: usize,
    pub quotes: usize,
    pub depth: usize,
    /// The place in the note of the innermost list item around it.
    pub item: Option<usize>,
    /// The place in the note of its block.
    pub block: usize,
    pub number: Option<u64>,
    /// The item begins its list.
    pub first: bool,
}

impl Shown {
    pub fn mark(&self) -> bool {
        self.kind == Some(TagEnd::Item)
    }
}

fn nth_mark(shown: &[Shown], nth: usize) -> Option<usize> {
    let mut marks = (0..shown.len()).filter(|at| shown[*at].mark());
    marks.nth(nth)
}

pub(super) fn read(words: &str) -> Vec<Shown> {
    let (mut out, mut kinds) = (Vec::<Shown>::new(), Vec::new());
    let (mut styles, mut quotes, mut block) = (Vec::new(), 0, 0);
    let (mut lists, mut items, mut count) = (Vec::new(), Vec::new(), 0);
    for (event, range) in parse(words) {
        let mut push = |text: &str, kind, style| {
            let raw = &words[range.clone()];
            // The words of code start after its ticks.
            let from = match &event {
                Event::Code(_) => raw.find(text),
                _ => raw.starts_with(text).then_some(0),
            };
            // A blank counts where the note shows it as written.
            let exactly = matches!(kind, Some(TagEnd::CodeBlock | TagEnd::HtmlBlock));
            let chars = text.char_indices();
            let chars = chars.filter(|(_, c)| exactly || !c.is_whitespace());
            out.extend(chars.map(|(at, char)| Shown {
                at: range.start + from.map_or(0, |from| from + at),
                char,
                kind,
                style,
                quotes,
                depth: items.len(),
                item: items.last().copied(),
                block,
                number: None,
                first: false,
            }));
        };
        let style = styles.iter().fold(0, |all, style| all | style);
        match &event {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                push(dest_url, Some(TagEnd::Link), 0);
            }
            Event::Start(Tag::Item) => push("•", Some(TagEnd::Item), 0),
            Event::Code(text) => push(text, kinds.last().copied(), style | CODE),
            Event::InlineHtml(text) => push(text, kinds.last().copied(), style | HTML),
            Event::Text(text) | Event::Html(text) => push(text, kinds.last().copied(), style),
            Event::Rule => push(&words[range.clone()], Some(TagEnd::Table), 0),
            _ => {}
        }
        match &event {
            Event::Start(Tag::Emphasis) => styles.push(EMPHASIS),
            Event::Start(Tag::Strong) => styles.push(STRONG),
            Event::Start(Tag::Strikethrough) => styles.push(STRUCK),
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => styles.push(LINK),
            Event::End(
                TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            ) => {
                styles.pop();
            }
            Event::Start(_) | Event::End(_) | Event::Rule => block += 1,
            _ => {}
        }
        match event {
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            Event::Start(Tag::List(first)) => lists.push((first, true)),
            Event::Start(Tag::Item) => {
                if let (Some(mark), Some((next, first))) = (out.last_mut(), lists.last_mut()) {
                    (mark.number, mark.first) = (*next, *first);
                    (*next, *first) = (next.map(|next| next + 1), false);
                }
                items.push(count);
                count += 1;
            }
            Event::TaskListMarker(done) => {
                if let Some(mark) = out.iter_mut().rfind(|shown| shown.mark()) {
                    mark.char = if done { '☑' } else { '☐' };
                }
            }
            Event::Start(
                tag @ (Tag::Heading { .. } | Tag::CodeBlock(_) | Tag::TableCell | Tag::HtmlBlock),
            ) => kinds.push(tag.to_end()),
            Event::End(end) => match end {
                TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::TableCell | TagEnd::HtmlBlock => {
                    kinds.pop();
                }
                TagEnd::Item => {
                    items.pop();
                }
                TagEnd::List(_) => {
                    lists.pop();
                }
                _ => {}
            },
            _ => {}
        }
    }
    out
}

/// Whether the note shows the same characters in the same blocks. An item with others before it in
/// its list counts on from them. An item that begins a list, or did, has the number that it had.
/// `split`: the place where a new block may begin.
pub(super) fn same(before: &[Shown], after: &[Shown], split: Option<usize>) -> bool {
    let parted = |all: &[Shown], at: usize| at > 0 && all[at].block != all[at - 1].block;
    before.len() == after.len()
        && (0..before.len()).all(|at| {
            let (old, new) = (&before[at], &after[at]);
            let counts_on = !old.first && !new.first && old.number.is_some();
            let number = new.number.filter(|_| counts_on).or(old.number);
            let expected = Shown {
                at: new.at,
                block: new.block,
                first: new.first,
                number,
                ..old.clone()
            };
            expected == *new && (split == Some(at) || parted(before, at) == parted(after, at))
        })
}

/// Words that no style can go on: comments, link titles and a callout's first line.
fn hidden(words: &str) -> Vec<String> {
    let comments = comments(words).into_iter();
    let mut out: Vec<_> = comments.map(|at| words[at].to_owned()).collect();
    out.extend(parse(words).filter_map(|(event, range)| match event {
        Event::Start(Tag::Link { title, .. } | Tag::Image { title, .. }) => Some(title.to_string()),
        Event::Start(Tag::BlockQuote(_)) => {
            let quote = &words[range];
            let callout = callout(quote)?;
            Some(quote[callout.marker.start..callout.line_end].to_owned())
        }
        _ => None,
    }));
    out.sort_unstable();
    out
}

pub(super) fn applied(words: &str, edit: &Edit) -> String {
    let mut after = words.to_owned();
    after.replace_range(edit.range.clone(), &edit.text);
    after
}

/// Why the note does not take a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Words that the DM did not select would look different.
    Words,
    /// The list would count another number for the words that begin with one.
    Number,
}

/// Whether the key changes what it declares and nothing else.
pub(super) fn accepts(words: &str, proposal: &Proposal) -> bool {
    check(words, proposal).is_ok()
}

pub(super) fn check(words: &str, proposal: &Proposal) -> Result<(), Refused> {
    declared(words, proposal).unwrap_or(Err(Refused::Words))
}

/// `None` is `Refused::Words` too.
fn declared(words: &str, proposal: &Proposal) -> Option<Result<(), Refused>> {
    use Declared::{
        Heading, HeadingGone, ItemGone, ItemOut, Letters, Link, Nest, NewItem, Pair, QuoteGone,
        QuoteLine, Style, TaskGone, Words,
    };
    let edit = &proposal.edit;
    let selected = edit.before.range();
    let changed = applied(words, edit);
    let (mut before, mut after) = (read(words), read(&changed));
    let marks = matches!(proposal.declared, Style { .. } | Pair | Heading(_));
    if marks && hidden(words) != hidden(&changed) {
        return None;
    }
    if !matches!(
        proposal.declared,
        Style { .. } | Pair | Letters | Link(_) | Nest { .. }
    ) {
        before.retain(|shown| !selected.contains(&shown.at));
    }
    let above = |shown: &&Shown| shown.mark() && shown.at < selected.start;
    let items = before.iter().filter(above).count();
    let below = |shown: &&mut Shown| shown.at >= selected.start;
    let own = edit.range.start..edit.range.start + edit.text.len();
    // Takes away the marks that show as letters, and gives their count.
    let take = |all: &mut Vec<Shown>, own: &dyn Fn(usize) -> bool| {
        let count = all.len();
        all.retain(|shown| !own(shown.at));
        count - all.len()
    };
    match &proposal.declared {
        Style {
            before: from,
            after: to,
            style,
            on,
            typed,
        } => {
            let comments = comments(words);
            let unseen = |at| comments.iter().any(|comment| comment.contains(&at));
            let put = |shown: &mut Shown, within: &Range<usize>| {
                let words = !matches!(shown.kind, Some(TagEnd::Link | TagEnd::Item));
                let inside = within.contains(&shown.at) && words;
                let right = !inside || (shown.style & style != 0) == *on;
                if inside {
                    shown.style = (shown.style & !style) | if *on { *style } else { 0 };
                }
                right
            };
            let mut changes = false;
            for shown in &mut before {
                changes |= !put(shown, from) && !unseen(shown.at);
            }
            if !(changes || *typed) || !after.iter_mut().all(|shown| put(shown, to)) {
                return None;
            }
        }
        Words { own, stars } => {
            let words = after.extract_if(.., |shown| own.contains(&shown.at));
            let words: Vec<_> = words
                .map(|shown| shown.style & (EMPHASIS | STRONG))
                .collect();
            if words.is_empty() || words.iter().any(|style| style != stars) {
                return None;
            }
        }
        Letters => {
            if take(&mut after, &|at| at == own.start || at + 1 == own.end) != 2 {
                return None;
            }
        }
        Link(url) => {
            let to = |shown: &Shown| shown.kind == Some(TagEnd::Link);
            let own = after.extract_if(.., |shown| to(shown) && shown.at == own.start);
            if own.map(|shown| shown.char).ne(url.chars()) {
                return None;
            }
            for shown in &mut before {
                if edit.range.contains(&shown.at) && !to(shown) {
                    shown.style |= LINK;
                }
            }
        }
        Pair => {
            for (all, own) in [(&mut before, &edit.range), (&mut after, &own)] {
                if take(all, &|at| own.contains(&at)) != own.len() {
                    return None;
                }
            }
        }
        Nest { moved, out } => {
            let inside = |shown: &Shown| moved.contains(&shown.at);
            let marks: Vec<_> = before.iter().filter(|shown| shown.mark()).collect();
            let list = marks.iter().find(|mark| inside(mark))?.item;
            let own = |mark: &&Shown| inside(mark) && mark.item == list;
            let last = marks.iter().rposition(own)?;
            let to = if *out {
                marks[list?].item
            } else {
                let above = |mark: &&Shown| mark.at < moved.start && mark.item == list;
                Some(marks.iter().rposition(above)?)
            };
            let mut taken = *out;
            for (old, new) in before.iter_mut().zip(&after) {
                let moves = inside(old);
                if moves {
                    old.depth = old.depth.wrapping_add_signed(if *out { -1 } else { 1 });
                }
                if !old.mark() || old.item != list || old.at < moved.start {
                    continue;
                }
                taken &= moves || !old.first;
                if moves || taken {
                    // It counts in its new list.
                    old.item = if moves { to } else { Some(last) };
                    (old.number, old.first) = (old.number.and(new.number), new.first);
                }
            }
        }
        NewItem => {
            let new = nth_mark(&after, items).map(|at| after.remove(at))?;
            let marks = before.iter().filter(above).enumerate();
            let (own, old) = marks.filter(|(_, mark)| mark.item == new.item).last()?;
            let next = Shown {
                at: new.at,
                char: if old.char == '•' { '•' } else { '☐' },
                block: new.block,
                number: old.number.map(|number| number + 1),
                first: false,
                ..old.clone()
            };
            if new != next {
                return None;
            }
            for shown in before.iter_mut().filter(below) {
                shown.item = shown.item.map(|item| match item {
                    _ if item >= items => item + 1,
                    _ if item == own => items,
                    _ => item,
                });
            }
        }
        ItemGone { restarts } => {
            let gone = items.checked_sub(1)?;
            let at = nth_mark(&before, gone)?;
            let mark = before.remove(at);
            let mut later = before[at..].iter_mut().zip(after.get(at..)?);
            let next = later.find(|(old, _)| old.mark() && old.item == mark.item && !old.first);
            if let Some((old, new)) = next.filter(|_| *restarts) {
                old.number = old.number.and(new.number);
            }
            let own = before[at..].iter_mut();
            for shown in own.take_while(|shown| shown.depth > mark.depth) {
                shown.depth -= 1;
                if shown.item == Some(gone) {
                    shown.item = mark.item;
                }
            }
            for item in before.iter_mut().filter_map(|shown| shown.item.as_mut()) {
                *item -= usize::from(*item > gone);
            }
        }
        TaskGone => {
            let at = nth_mark(&before, items.checked_sub(1)?)?;
            before[at].char = '•';
        }
        HeadingGone => {
            let (mut at, mut made) = (0, 0);
            while at < before.len() {
                let block = before[at].block;
                let more = before[at..].iter().take_while(|shown| shown.block == block);
                let mut end = at + more.count();
                let mut heading = false;
                for shown in &mut before[at..end] {
                    // The address of a link in a heading stays an address.
                    let own = matches!(shown.kind, Some(TagEnd::Heading(_)));
                    if own && edit.range.contains(&shown.at) {
                        (shown.kind, heading) = (None, true);
                    }
                }
                if heading {
                    // Words that start with the mark of an item are that item, as typed words are.
                    if after.get(at).is_some_and(Shown::mark) {
                        let mark = after.remove(at);
                        // The letters that go are its mark as the DM wrote it (`01.` is 1). With
                        // another number, the list would count past the DM's.
                        let letters = before[at..end].iter().map(|shown| shown.char);
                        let digits: String =
                            letters.clone().take_while(char::is_ascii_digit).collect();
                        let own = at..at + digits.len() + 1;
                        match (mark.number, letters.clone().nth(digits.len())?) {
                            (Some(number), '.' | ')') => {
                                if digits.parse() != Ok(number) {
                                    return Some(Err(Refused::Number));
                                }
                            }
                            (None, '-' | '*' | '+') if digits.is_empty() => {}
                            _ => return None,
                        }
                        end -= own.len();
                        before.drain(own);
                        let nth = before[..at].iter().filter(|shown| shown.mark()).count() + made;
                        made += 1;
                        for shown in &mut before[at..end] {
                            (shown.depth, shown.item) = (shown.depth + 1, Some(nth));
                        }
                        let items = before.iter_mut().enumerate();
                        let items = items.filter(|(place, _)| !(at..end).contains(place));
                        for item in items.filter_map(|(_, shown)| shown.item.as_mut()) {
                            *item += usize::from(*item >= nth);
                        }
                    }
                }
                // Of `## -` no letter is left.
                at = end;
            }
            // The items around it count as before.
            let numbers = |all: &[Shown]| all.iter().map(|shown| shown.number).collect::<Vec<_>>();
            if numbers(&before) != numbers(&after) {
                return None;
            }
        }
        Heading(level) => {
            let level = HeadingLevel::try_from(usize::from(*level)).ok()?;
            let inside = |shown: &&mut Shown| edit.range.contains(&shown.at) && !shown.mark();
            for shown in before.iter_mut().filter(inside) {
                // The words around it can be one paragraph with it before.
                shown.block = usize::MAX - line_start(words, shown.at);
                if matches!(shown.kind, None | Some(TagEnd::Heading(_))) {
                    shown.kind = Some(TagEnd::Heading(level));
                }
            }
        }
        QuoteGone { inside, mark } => {
            before.retain(|shown| !mark.contains(&shown.at));
            for shown in &mut before {
                shown.quotes -= usize::from(inside.contains(&shown.at));
            }
        }
        ItemOut => {
            let own = items.checked_sub(1);
            let at = own.and_then(|own| nth_mark(&before, own))?;
            let list = before[at].item;
            let parent = list.and_then(|list| nth_mark(&before, list))?;
            before[at] = Shown {
                char: before[at].char,
                block: before[at].block,
                number: before[parent].number.map(|number| number + 1),
                first: false,
                ..before[parent].clone()
            };
            let marks = before.iter_mut().filter(below).filter(|shown| shown.mark());
            for mark in marks.filter(|mark| mark.item == list) {
                mark.item = own;
            }
        }
        QuoteLine => {}
    }
    let breaks = matches!(proposal.declared, NewItem | QuoteLine);
    let split = before.iter().position(|shown| shown.at >= selected.start);
    let same = same(&before, &after, split.filter(|_| breaks));
    Some(if same { Ok(()) } else { Err(Refused::Words) })
}

#[cfg(test)]
mod tests;
