//! A Markdown key acts only where the note keeps its words, its blocks and its links.
use gpui::App;
use pulldown_cmark::{Event, Tag, TagEnd};
use splat_content_ui::note_editor::history::Edit;
use splat_content_ui::note_editor::markdown_keys::{Declared, LinkProposal, Proposal};
use splat_content_ui::note_editor::{Managed, callout::callout, comments::comments, parse};
use std::ops::Range;

/// A character of the note's words, of a link's destination or of a rule, or a list item's mark.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    at: usize,
    char: char,
    kind: Option<TagEnd>,
    strong: bool,
    emphasis: bool,
    quotes: usize,
    depth: usize,
    /// The place in the note of the innermost list item around it.
    item: Option<usize>,
    number: Option<u64>,
}

impl Shown {
    fn mark(&self) -> bool {
        self.kind == Some(TagEnd::Item)
    }
}

fn nth_mark(shown: &[Shown], nth: usize) -> Option<usize> {
    let mut marks = (0..shown.len()).filter(|at| shown[*at].mark());
    marks.nth(nth)
}

fn shown(words: &str) -> Vec<Shown> {
    let (mut out, mut kinds) = (Vec::<Shown>::new(), Vec::new());
    let (mut strong, mut emphasis, mut quotes) = (0, 0, 0);
    let (mut lists, mut items, mut count) = (Vec::new(), Vec::new(), 0);
    for (event, range) in parse(words) {
        let mut push = |text: &str, kind, strong, emphasis| {
            let exact = words[range.start..].starts_with(text);
            // A blank counts where the note shows it as written.
            let exactly = matches!(kind, Some(TagEnd::CodeBlock | TagEnd::HtmlBlock));
            let chars = text.char_indices();
            let chars = chars.filter(|(_, c)| exactly || !c.is_whitespace());
            out.extend(chars.map(|(at, char)| Shown {
                at: range.start + if exact { at } else { 0 },
                char,
                kind,
                strong,
                emphasis,
                quotes,
                depth: items.len(),
                item: items.last().copied(),
                number: None,
            }));
        };
        match &event {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                push(dest_url, Some(TagEnd::Link), false, false);
            }
            Event::Start(Tag::Item) => push("•", Some(TagEnd::Item), false, false),
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
                push(text, kinds.last().copied(), strong > 0, emphasis > 0);
            }
            Event::Rule => push(&words[range.clone()], Some(TagEnd::Table), false, false),
            _ => {}
        }
        match event {
            Event::Start(Tag::Strong) => strong += 1,
            Event::End(TagEnd::Strong) => strong -= 1,
            Event::Start(Tag::Emphasis) => emphasis += 1,
            Event::End(TagEnd::Emphasis) => emphasis -= 1,
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            Event::Start(Tag::List(first)) => lists.push(first),
            Event::Start(Tag::Item) => {
                if let (Some(mark), Some(Some(next))) = (out.last_mut(), lists.last_mut()) {
                    mark.number = Some(*next);
                    *next += 1;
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

/// Words that no mark can style: comments, link titles and a callout's first line.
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

fn applied(words: &str, edit: &Edit) -> String {
    let mut after = words.to_owned();
    after.replace_range(edit.range.clone(), &edit.text);
    after
}

fn same_but_declared(words: &str, proposal: &Proposal) -> Option<bool> {
    let edit = &proposal.edit;
    let selected = edit.before.range();
    let changed = applied(words, edit);
    let (mut before, mut after) = (shown(words), shown(&changed));
    if matches!(proposal.declared, Declared::Style { .. } | Declared::Pair)
        && hidden(words) != hidden(&changed)
    {
        return None;
    }
    if !matches!(
        proposal.declared,
        Declared::Style { .. } | Declared::Pair | Declared::Nest { .. }
    ) {
        before.retain(|shown| !selected.contains(&shown.at));
    }
    let above = |shown: &&Shown| shown.mark() && shown.at < selected.start;
    let items = before.iter().filter(above).count();
    let below = |shown: &&mut Shown| shown.at >= selected.start;
    // The next items of this item's list may count one more, or be a list with their own numbers.
    let mut counts = None;
    match &proposal.declared {
        Declared::Style {
            before: from,
            after: to,
            strong,
            on,
        } => {
            let comments = comments(words);
            let unseen = |at| comments.iter().any(|comment| comment.contains(&at));
            let style = |shown: &mut Shown, within: &Range<usize>| {
                let words = !matches!(shown.kind, Some(TagEnd::Link | TagEnd::Item));
                let inside = within.contains(&shown.at) && words;
                let look = if *strong {
                    &mut shown.strong
                } else {
                    &mut shown.emphasis
                };
                let right = !inside || *look == *on;
                if inside {
                    *look = *on;
                }
                right
            };
            let mut changes = false;
            for shown in &mut before {
                changes |= !style(shown, from) && !unseen(shown.at);
            }
            if !changes || !after.iter_mut().all(|shown| style(shown, to)) {
                return None;
            }
        }
        Declared::Pair => {
            let own = edit.range.start..edit.range.start + edit.text.len();
            for (all, own) in [(&mut before, &edit.range), (&mut after, &own)] {
                let count = all.len();
                all.retain(|shown| shown.char != '*' || !own.contains(&shown.at));
                if count - all.len() != own.len() {
                    return None;
                }
            }
        }
        Declared::Nest { moved, out, .. } => {
            for shown in before.iter_mut().filter(|shown| moved.contains(&shown.at)) {
                let by = if *out { -1 } else { 1 };
                shown.depth = shown.depth.wrapping_add_signed(by);
            }
            let marks = before.iter_mut().chain(&mut after);
            for mark in marks.filter(|shown| shown.mark()) {
                (mark.item, mark.number) = (None, mark.number.and(Some(0)));
            }
        }
        Declared::NewItem => {
            let new = nth_mark(&after, items).map(|at| after.remove(at))?;
            let marks = before.iter().filter(above).enumerate();
            let (own, old) = marks.filter(|(_, mark)| mark.item == new.item).last()?;
            let next = Shown {
                at: new.at,
                char: if old.char == '•' { '•' } else { '☐' },
                number: old.number.map(|number| number + 1),
                ..old.clone()
            };
            if new != next {
                return None;
            }
            counts = Some((new.item, Some(1)));
            for shown in before.iter_mut().filter(below) {
                shown.item = shown.item.map(|item| match item {
                    _ if item >= items => item + 1,
                    _ if item == own => items,
                    _ => item,
                });
            }
        }
        Declared::ItemGone => {
            let gone = items.checked_sub(1)?;
            let at = nth_mark(&before, gone)?;
            let mark = before.remove(at);
            let own = before[at..].iter_mut();
            for shown in own.take_while(|shown| shown.depth > mark.depth) {
                shown.depth -= 1;
                if shown.item == Some(gone) {
                    shown.item = mark.item;
                }
            }
            counts = Some((mark.item, None));
            for item in before.iter_mut().filter_map(|shown| shown.item.as_mut()) {
                *item -= usize::from(*item > gone);
            }
        }
        Declared::TaskGone => {
            let at = nth_mark(&before, items.checked_sub(1)?)?;
            before[at].char = '•';
        }
        Declared::ItemOut => {
            let own = items.checked_sub(1);
            let at = own.and_then(|own| nth_mark(&before, own))?;
            let list = before[at].item;
            let parent = list.and_then(|list| nth_mark(&before, list))?;
            before[at] = Shown {
                char: before[at].char,
                number: before[parent].number.map(|number| number + 1),
                ..before[parent].clone()
            };
            counts = Some((before[at].item, Some(1)));
            let marks = before.iter_mut().filter(below).filter(|shown| shown.mark());
            for mark in marks.filter(|mark| mark.item == list) {
                mark.item = own;
            }
        }
        _ => {}
    }
    let same = |(a, b): (&Shown, &Shown)| {
        let next = counts.filter(|(list, _)| {
            a.mark() && a.at >= selected.start && a.item == *list && a.number != b.number
        });
        let next = next.and_then(|(_, more)| match more {
            Some(more) => a.number?.checked_add(more),
            None => b.number,
        });
        Shown {
            at: b.at,
            number: next.or(a.number),
            ..a.clone()
        } == *b
    };
    Some(before.len() == after.len() && before.iter().zip(&after).all(same))
}

pub(crate) struct KeyReader;

impl KeyReader {
    pub fn of(_: &App) -> Self {
        Self
    }

    pub fn accepts(
        &self,
        words: &str,
        proposal: &Proposal,
        _: Option<&crate::lookup::NoteFile>,
        _: Option<Managed>,
    ) -> bool {
        same_but_declared(words, proposal).unwrap_or(false)
    }

    pub fn accepts_link(
        &self,
        words: &str,
        proposal: &LinkProposal,
        _: Option<&crate::lookup::NoteFile>,
        _: Option<Managed>,
    ) -> bool {
        let after = applied(words, &proposal.edit);
        let mut links = parse(&after).filter_map(|(event, range)| match event {
            Event::Start(Tag::Link { dest_url, .. }) => Some((dest_url, range)),
            _ => None,
        });
        let count = |words: &str| {
            let link = |event: &Event| matches!(event, Event::Start(Tag::Link { .. }));
            parse(words).filter(|(event, _)| link(event)).count()
        };
        count(words) + 1 == count(&after)
            && links.any(|(url, range)| {
                *url == *proposal.url
                    && range.start + 1 == proposal.label.start
                    && range.end == proposal.edit.range.start + proposal.edit.text.len()
            })
    }
}

#[cfg(test)]
mod tests;
