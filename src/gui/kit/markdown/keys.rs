//! The Markdown keys' guard. A key's rule (`markdown_keys::markdown_key`) proposes its edit and
//! says what the edit changes (`Declared`); here the Reader itself decides: the Reader's blocks
//! of the words before the edit and after it, with the campaign's index and art, as the note
//! editor draws them (`Source::Written`). A key acts only where
//!
//! - every link and image of the note keeps its destination as written;
//! - every block that does not hold the edit is drawn the same (`Block::drawn_eq`), but for the
//!   numbers of the next items of the list that the edit gives one item more or less;
//! - the links of the blocks that hold it go to the same targets, and their figures, captions,
//!   table structure and headings are the same;
//! - their words are the same, with the same looks, but for what the rule declares, and what it
//!   declares happens: a new item's mark (the next number, an empty task box), a quote's new
//!   line, the item gone or one level out, the quote's end, the key's style on (or off) its
//!   words, every one of them words the Reader shows (and the Lookup link of a bold name the
//!   campaign knows), a pair's own stars, the moved list items one level in or out (the list's
//!   numbers may change with them).
//!
//! It runs once for each key press, never on a frame, in two tiers. The one parse of the words
//! before and after the edit (cheap, O(the note)) says that every top-level block outside the
//! edit is the same, event for event, only moved; the Reader then prepares only the top-level
//! blocks that hold the edit (`Tier::Units`). Where those cannot stand alone (the note has
//! reference definitions, or a block outside the edit changed), it prepares the whole note
//! (`Tier::Whole`): never a weaker guard, only a dearer one.
use super::parse::{self, Block, Inputs, Look, Paragraph, Source};
use super::source::{ShownByte, SourceByte};
use crate::markdown_view::LinkTarget;
use gpui::{App, Pixels};
use pulldown_cmark::{Event, Tag};
use splat_content_ui::note_editor::Managed;
use splat_content_ui::note_editor::history::Replacement;
use splat_content_ui::note_editor::markdown_keys::{Declared, LinkProposal, Proposal};
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;

/// What the Reader reads besides the words: the campaign's index and its art, from the app.
pub(crate) struct KeyReader {
    ctx: Option<crate::state_context::StateContext>,
    index: Option<std::sync::Arc<crate::lookup::ContentIndex>>,
}

impl KeyReader {
    /// The Reader of the window's app: its link index and its art, as the Markdown view reads
    /// them.
    pub fn of(cx: &App) -> Self {
        let ctx = super::host(cx);
        let index = ctx.as_ref().and_then(super::link_index);
        Self { ctx, index }
    }

    /// Whether the Reader agrees with `proposal` on `words` (`accepts`), for the note `from`
    /// and the blocks its caller manages.
    pub fn accepts(
        &self,
        words: &str,
        proposal: &Proposal,
        from: Option<&crate::lookup::NoteFile>,
        managed: Option<Managed>,
    ) -> bool {
        let art = |url: &str| {
            self.ctx
                .as_ref()
                .and_then(|ctx| crate::art::link_art(ctx, url))
        };
        accepts(words, proposal, self.index.as_deref(), from, &art, managed)
    }
}

impl KeyReader {
    /// Whether the Reader draws the one link a pasted URL proposes (`accepts_link`).
    pub fn accepts_link(
        &self,
        words: &str,
        proposal: &LinkProposal,
        from: Option<&crate::lookup::NoteFile>,
        managed: Option<Managed>,
    ) -> bool {
        let art = |url: &str| {
            self.ctx
                .as_ref()
                .and_then(|ctx| crate::art::link_art(ctx, url))
        };
        accepts_link(words, proposal, self.index.as_deref(), from, &art, managed)
    }
}

/// Whether the Reader agrees with a pasted link (`markdown_keys::link_over`) on `words`: every
/// link and image keeps its destination as written, the one new destination is the URL, and
/// the Reader draws a link to that URL over the label's bytes and no others. So a label that
/// its words cut short, a link inside another, or a link the Reader does not follow is
/// refused, and the paste goes in as text. It runs once for each paste, never on a frame:
/// O(the note).
pub(crate) fn accepts_link(
    words: &str,
    proposal: &LinkProposal,
    index: Option<&crate::lookup::ContentIndex>,
    from: Option<&crate::lookup::NoteFile>,
    art: &dyn Fn(&str) -> Option<PathBuf>,
    managed: Option<Managed>,
) -> bool {
    let Replacement { range, text, .. } = &proposal.edit;
    let mut after = words.to_owned();
    after.replace_range(range.clone(), text);
    let (old, new) = (Read::of(words), Read::of(&after));
    let mut added = new.destinations().collect::<Vec<_>>();
    let Some(at) = added.iter().position(|url| *url == proposal.url) else {
        return false;
    };
    added.remove(at);
    if old.destinations().ne(added) {
        return false;
    }
    let target = LinkTarget::Url(proposal.url.clone());
    let prepared = parse::prepare(
        &after,
        &Inputs {
            index,
            from,
            art,
            managed,
            ..Inputs::reader(Source::Written)
        },
    );
    let label = &proposal.label;
    let drawn: Vec<Range<usize>> = prepared
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Paragraph(paragraph) => Some(paragraph),
            _ => None,
        })
        .flat_map(|paragraph| {
            paragraph
                .links
                .iter()
                .filter(|link| link.target == target)
                .filter_map(|link| {
                    let map = paragraph.words.source.as_ref()?;
                    let start = map.at(ShownByte(link.range.start), false)?;
                    let end = map.at(ShownByte(link.range.end), true)?;
                    Some(start.0..end.0)
                })
        })
        .collect();
    // One link to the URL, drawn from the label's bytes: its words start and end inside them.
    matches!(&drawn[..], [one] if label.start <= one.start && one.end <= label.end && one.start < one.end)
}

/// Whether the Reader agrees with `proposal` on `words`: what it draws after the edit is what it
/// drew before, changed by what the rule declares and by nothing else (the module's rules).
pub(crate) fn accepts(
    words: &str,
    proposal: &Proposal,
    index: Option<&crate::lookup::ContentIndex>,
    from: Option<&crate::lookup::NoteFile>,
    art: &dyn Fn(&str) -> Option<PathBuf>,
    managed: Option<Managed>,
) -> bool {
    accepts_by(words, proposal, index, from, art, managed, Tier::Units)
}

/// What the Reader prepares for a key: the top-level blocks that hold the edit, or the whole
/// note. Both give one answer (a test runs the key tables through both).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tier {
    Units,
    Whole,
}

/// `accepts`, with the Reader preparing what `tier` says.
pub(crate) fn accepts_by(
    words: &str,
    proposal: &Proposal,
    index: Option<&crate::lookup::ContentIndex>,
    from: Option<&crate::lookup::NoteFile>,
    art: &dyn Fn(&str) -> Option<PathBuf>,
    managed: Option<Managed>,
    tier: Tier,
) -> bool {
    let Replacement {
        range,
        text,
        before: selection,
        ..
    } = &proposal.edit;
    // Enter replaces the selection first: the words without it are the ones the rule declares
    // against, and the edit's bytes are the same bytes without the selection.
    let enter = !matches!(
        proposal.declared,
        Declared::Style { .. } | Declared::Pair | Declared::Nest { .. }
    );
    let (whole_base, cut) = if enter {
        let selection = selection.range();
        if selection.start < range.start || range.end < selection.end {
            return false;
        }
        let mut base = words.to_owned();
        base.replace_range(selection.clone(), "");
        (base, range.start..range.end - selection.len())
    } else {
        (words.to_owned(), range.clone())
    };
    let mut whole_after = whole_base.clone();
    whole_after.replace_range(cut.clone(), text);
    let moved = (cut.start + text.len()) as isize - cut.end as isize;
    let (old, new) = (Read::of(&whole_base), Read::of(&whole_after));
    // Every link and image keeps its destination as written: a key's marks never go into one.
    if old.destinations().ne(new.destinations()) {
        return false;
    }
    // A figure is in the words (`[image](url)`): while its art loads, the Reader still reads
    // it as one, so the answer does not hang on when the art is there.
    let pictures: HashSet<&str> = old
        .pictures(&whole_base)
        .chain(new.pictures(&whole_after))
        .collect();
    let art = |url: &str| art(url).or_else(|| pictures.contains(url).then(|| PathBuf::from(url)));
    let units = (tier == Tier::Units && !old.references && !new.references)
        .then(|| held(&whole_base, &old, &new, &cut, moved))
        .flatten();
    let (start, end) = units.unwrap_or((0, whole_base.len()));
    let shift = |at: usize| at - start;
    let base = &whole_base[start..end];
    let after = &whole_after[start..(end as isize + moved) as usize];
    #[cfg(test)]
    PREPARED.with(|prepared| prepared.set(prepared.get() + base.len() + after.len()));
    let cut = shift(cut.start)..shift(cut.end);
    let declared = &match &proposal.declared {
        Declared::Style {
            before,
            after,
            strong,
            on,
        } => Declared::Style {
            before: shift(before.start)..shift(before.end),
            after: shift(after.start)..shift(after.end),
            strong: *strong,
            on: *on,
        },
        Declared::Nest { moved, out, list } => Declared::Nest {
            moved: shift(moved.start)..shift(moved.end),
            out: *out,
            list: shift(list.start)..shift(list.end),
        },
        other => other.clone(),
    };
    let prepare = |words: &str| {
        parse::prepare(
            words,
            &Inputs {
                index,
                from,
                art: &art,
                managed,
                ..Inputs::reader(Source::Written)
            },
        )
    };
    let old = prepare(base);
    let new = prepare(after);
    let (Some(old_sources), Some(new_sources)) = (&old.source, &new.source) else {
        return false;
    };
    let edited = cut.start..cut.start + text.len();
    let span = |sources: &[Option<super::source::BlockSource>], at: usize| {
        sources[at]
            .as_ref()
            .map(|source| source.range.start.0..source.range.end.0)
    };
    let (a, b) = (&old.blocks, &new.blocks);
    // The blocks before the edit: the same, with the same source; a paragraph's gap below it
    // follows the next block, which the edit can change as it declares.
    let mut first = 0;
    while first < a.len().min(b.len()) {
        let (Some(x), Some(y)) = (span(old_sources, first), span(new_sources, first)) else {
            // A block with no source bytes (a gap the parse adds) holds no edit: it matches
            // when both sides draw it the same.
            if span(old_sources, first).is_none()
                && span(new_sources, first).is_none()
                && a[first].drawn_eq(&b[first])
            {
                first += 1;
                continue;
            }
            break;
        };
        if x.end > cut.start || x != y || !same_but_gap(&a[first], &b[first]) {
            break;
        }
        first += 1;
    }
    // The blocks after it: the same, their source moved by the edit; the next items of the
    // list the edit changes may count one more or one less.
    let moved = edited.end as isize - cut.end as isize;
    let item = match declared {
        Declared::NewItem | Declared::ItemGone | Declared::ItemOut => {
            list_item(a, old_sources, shift(selection.range().start))
        }
        _ => None,
    };
    let renumber = item.and_then(|p| match declared {
        Declared::NewItem => Some((p.depth, 1)),
        Declared::ItemGone => Some((p.depth, -1)),
        Declared::ItemOut => Some((p.depth.checked_sub(1)?, 1)),
        _ => None,
    });
    let mut last = 0;
    while last < (a.len() - first).min(b.len() - first) {
        let (i, j) = (a.len() - 1 - last, b.len() - 1 - last);
        let (Some(x), Some(y)) = (span(old_sources, i), span(new_sources, j)) else {
            if span(old_sources, i).is_none()
                && span(new_sources, j).is_none()
                && a[i].drawn_eq(&b[j])
            {
                last += 1;
                continue;
            }
            break;
        };
        let shifted = |at: usize| (at as isize + moved) as usize;
        // A block of the moved items is held, also where the edit's bytes end before it: its
        // declared depth is checked with the rest.
        let in_moved = matches!(declared, Declared::Nest { moved, .. } if moved.contains(&x.start));
        if in_moved
            || x.start < cut.end
            || y.start < edited.end
            || (shifted(x.start)..shifted(x.end)) != y
            || !(a[i].drawn_eq(&b[j])
                || renumber.is_some_and(|(depth, by)| renumbered(&a[i], &b[j], depth, by)))
        {
            break;
        }
        last += 1;
    }
    let (held_old, held_new) = (first..a.len() - last, first..b.len() - last);
    // Every other block with words holds the edit: it starts in it or before it and ends in it
    // or after. (A gap or a blank line draws nothing, and a quote's start and end mark no
    // bytes; the stream compares the quote marks.)
    // A nested list item's move declares its whole list: an item after the edit in it may
    // count again.
    let (list_old, list_new) = match declared {
        Declared::Nest { list, .. } => (
            Some(list.clone()),
            Some(list.start..(list.end as isize + moved) as usize),
        ),
        _ => (None, None),
    };
    let holds = |blocks: &[Block],
                 sources: &[Option<super::source::BlockSource>],
                 at: usize,
                 edit: &Range<usize>,
                 list: &Option<Range<usize>>| {
        !inked(&blocks[at])
            || matches!(blocks[at], Block::QuoteStart | Block::QuoteEnd)
            || span(sources, at).is_some_and(|x| {
                (x.start <= edit.end && x.end >= edit.start)
                    || list
                        .as_ref()
                        .is_some_and(|list| list.start <= x.start && x.end <= list.end)
            })
    };
    // A blank quoted line pushes the second half of the caret's paragraph just past
    // the original newline. Only that paragraph can start there.
    let split = matches!(declared, Declared::SplitQuote);
    if !held_old
        .clone()
        .all(|at| holds(a, old_sources, at, &cut, &list_old))
        || !held_new.clone().all(|at| {
            holds(b, new_sources, at, &edited, &list_new)
                || (split
                    && matches!(b[at], Block::Paragraph(_))
                    && span(new_sources, at).is_some_and(|x| x.start == edited.end + 1))
        })
    {
        return false;
    }
    let (mut before, before_links) = stream(&a[held_old.clone()], &old_sources[held_old.clone()]);
    let (mut now, now_links) = stream(&b[held_new.clone()], &new_sources[held_new.clone()]);
    let mut links = (before_links, now_links);
    match declared {
        Declared::Style {
            before: words_before,
            after: words_after,
            strong,
            on,
        } => {
            // What the key declares happens: the words it styles are words the Reader shows,
            // the same before and after, every one with the key's mark on after it (or off,
            // but where a mark inside them holds it), and at least one changed; nothing else
            // of their look changes but what the mark draws (and a Lookup link of a bold name).
            let mark = |look: &Look| if *strong { look.strong } else { look.emphasis };
            let kept = |look: &Look| {
                (
                    look.struck,
                    look.fill,
                    look.icon,
                    if *strong { look.emphasis } else { look.strong },
                )
            };
            let shown = |stream: &[(Token, Option<usize>)], words: &Range<usize>| {
                stream
                    .iter()
                    .filter_map(|(token, at)| match token {
                        Token::Char(c, Some(look)) if at.is_some_and(|at| words.contains(&at)) => {
                            Some((*c, *look))
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let (was, is) = (shown(&before, words_before), shown(&now, words_after));
            // Marks inside the words stay: words they hold keep their style when the key
            // takes its own marks off.
            let happens = !was.is_empty()
                && was.iter().map(|(c, _)| c).eq(is.iter().map(|(c, _)| c))
                && was
                    .iter()
                    .zip(&is)
                    .all(|((_, x), (_, y))| mark(y) == *on || (!*on && mark(x) == mark(y)))
                && was
                    .iter()
                    .zip(&is)
                    .any(|((_, x), (_, y))| mark(x) != *on && mark(y) == *on)
                && was
                    .iter()
                    .zip(&is)
                    .all(|((_, x), (_, y))| kept(x) == kept(y));
            if !happens {
                return false;
            }
            // The styled words as the Reader shows them.
            let mut styled = String::new();
            for (token, at) in &mut before {
                if at.is_some_and(|at| words_before.contains(&at)) {
                    if let Token::Char(c, _) = token {
                        styled.push(*c);
                    }
                    token.free();
                }
            }
            for (token, at) in &mut now {
                if at.is_some_and(|at| words_after.contains(&at)) {
                    token.free();
                }
            }
            // Bold words the campaign knows are a link to Lookup: the strong key's to give.
            let named = |link: &(String, LinkTarget)| {
                matches!(&link.1, LinkTarget::Lookup(_)) && link.0.trim() == styled.trim()
            };
            links.0.retain(|link| !named(link));
            links.1.retain(|link| !named(link));
        }
        Declared::Pair => {
            // The pair's stars show as they are, or as a rule on their own line: the stars of
            // the edit, and a rule with no star but the edit's.
            let own = |stream: &mut Vec<(Token, Option<usize>)>,
                       words: &str,
                       sources: &[Option<super::source::BlockSource>],
                       edit: &Range<usize>| {
                stream.retain(|(token, at)| match token {
                    Token::Char('*', _) => !at.is_some_and(|at| edit.contains(&at)),
                    Token::Other(Other::Rule) => !sources.iter().flatten().any(|source| {
                        let rule = source.range.start.0..source.range.end.0;
                        Some(rule.start) == *at
                            && !words[rule.start..edit.start.max(rule.start)].contains('*')
                            && !words[edit.end.min(rule.end)..rule.end].contains('*')
                    }),
                    _ => true,
                });
                without_empty_paragraphs(stream);
            };
            own(&mut before, base, &old_sources[held_old.clone()], &cut);
            own(&mut now, after, &new_sources[held_new.clone()], &edited);
        }
        Declared::NewLine => {
            let at = place(&before, cut.start);
            before.insert(at, (Token::Char('\n', None), None));
        }
        Declared::SplitQuote => {
            // The existing line break becomes a paragraph boundary. Keep the quote,
            // the paragraph's appearance, and every word on both sides of the break.
            // A hard break starts at the trailing spaces before the newline.
            let at = place(
                &before,
                base[..cut.start].trim_end_matches([' ', '\t']).len(),
            );
            if !matches!(before.get(at), Some((Token::Char('\n', _), _))) {
                return false;
            }
            let Some((Token::Para(para), _)) = before[..at]
                .iter()
                .rev()
                .find(|(token, _)| !matches!(token, Token::Char(..)))
            else {
                return false;
            };
            before[at].0 = Token::Para(para.clone());
        }
        Declared::NewItem => {
            let at = place(&before, shift(selection.range().start));
            let Some(item) = item else { return false };
            let Some(lead) = lead_of(item) else {
                return false;
            };
            let new = Para {
                lead: Some(Lead {
                    number: lead.number.map(|number| number + 1),
                    task: lead.task.map(|_| false),
                }),
                section_rule: false,
                depth: item.depth,
                size: item.size,
            };
            before.insert(at, (Token::Para(new), None));
        }
        Declared::ItemGone | Declared::ItemOut => {
            // The item on the edit's line: the last that starts before the edit's end.
            let Some((at, item)) =
                before
                    .iter_mut()
                    .enumerate()
                    .rev()
                    .find_map(|(at, (token, start))| {
                        let Token::Para(para) = token else {
                            return None;
                        };
                        (para.lead.is_some() && start.is_some_and(|start| start <= cut.end))
                            .then_some((at, para))
                    })
            else {
                return false;
            };
            if matches!(declared, Declared::ItemGone) {
                before.remove(at);
            } else {
                let Some(depth) = item.depth.checked_sub(1) else {
                    return false;
                };
                // The item one level out comes after its parent: the next number in its list.
                let parent = a[..first].iter().rev().find_map(|block| match block {
                    Block::Paragraph(paragraph)
                        if paragraph.depth == depth && paragraph.lead.is_some() =>
                    {
                        Some(lead_of(paragraph))
                    }
                    _ => None,
                });
                let Some(Some(parent)) = parent else {
                    return false;
                };
                item.depth = depth;
                if let Some(lead) = &mut item.lead {
                    lead.number = parent.number.map(|number| number + 1);
                }
            }
        }
        Declared::Nest { moved, out, .. } => {
            // The items that start in the moved lines, and everything in them, are one level
            // deeper (or out); the list's numbers may change, but not whether an item has one.
            for (token, start) in &mut before {
                if let Token::Para(para) = token
                    && start.is_some_and(|start| moved.contains(&start))
                {
                    let Some(depth) = (if *out {
                        para.depth.checked_sub(1)
                    } else {
                        Some(para.depth + 1)
                    }) else {
                        return false;
                    };
                    para.depth = depth;
                }
            }
            for (token, _) in before.iter_mut().chain(now.iter_mut()) {
                if let Token::Para(Para {
                    lead: Some(lead), ..
                }) = token
                {
                    lead.number = lead.number.map(|_| 0);
                }
            }
            // Only indents change: every character stays exactly, blanks too (a code block's
            // words keep their indent).
            let exact = |stream: Vec<(Token, Option<usize>)>| {
                stream
                    .into_iter()
                    .map(|(token, _)| token)
                    .collect::<Vec<_>>()
            };
            return links.0 == links.1 && exact(before) == exact(now);
        }
        Declared::QuoteEnds => {
            let quote = |token: &Token| matches!(token, Token::Other(Other::Quote(_)));
            before.retain(|(token, _)| !quote(token));
            now.retain(|(token, _)| !quote(token));
        }
    }
    links.0 == links.1 && normal(before) == normal(now)
}

#[cfg(test)]
thread_local! {
    /// The bytes of words the guard gave the Reader to prepare, before and after the edit (a
    /// test reads it: a press on a long note prepares only the blocks that hold the edit).
    pub(crate) static PREPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The blocks and comments the guard looked at to find the bytes it prepares (a test reads
    /// it: a press on a long note with comments looks at a few, not every one for each comment).
    pub(crate) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The one parse of a note's words (`note_editor::parse`): its events, each with the top-level
/// block it is in; the top-level blocks' bytes; its comments (`note_editor::comments`: one can
/// run over many blocks, and its `%%` marks pair over the whole note); and whether the note has
/// reference definitions (a link in one block can then read a definition in another).
struct Read<'a> {
    events: Vec<(Event<'a>, Range<usize>, usize)>,
    units: Vec<Range<usize>>,
    comments: Vec<Range<usize>>,
    references: bool,
}

impl<'a> Read<'a> {
    fn of(words: &'a str) -> Self {
        let mut parser = splat_content_ui::note_editor::parse(words);
        let (mut events, mut units, mut depth) = (Vec::new(), Vec::new(), 0_usize);
        let mut marks = splat_content_ui::note_editor::comments::Marks::of(words);
        for (event, range) in parser.by_ref() {
            if depth == 0 {
                units.push(range.clone());
            }
            if let Some(marks) = &mut marks {
                marks.read(&event, &range);
            }
            match event {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth = depth.saturating_sub(1),
                _ => {}
            }
            events.push((event, range, units.len() - 1));
        }
        let references = parser.reference_definitions().iter().next().is_some();
        Self {
            events,
            units,
            comments: marks.map_or_else(Vec::new, |marks| marks.comments()),
            references,
        }
    }

    /// Each link's and image's destination as written, in order.
    fn destinations(&self) -> impl Iterator<Item = &str> {
        self.events.iter().filter_map(|(event, ..)| match event {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                Some(&**dest_url)
            }
            _ => None,
        })
    }

    /// The destinations of the links written as a figure's (`[image](url)`).
    fn pictures<'w>(&'w self, words: &'w str) -> impl Iterator<Item = &'w str> {
        self.events
            .iter()
            .filter_map(move |(event, range, _)| match event {
                Event::Start(Tag::Link { dest_url, .. })
                    if words[range.clone()].starts_with("[image](") =>
                {
                    Some(&**dest_url)
                }
                _ => None,
            })
    }

    /// The events of the top-level blocks `units`, with their bytes.
    fn of_units(&self, units: Range<usize>) -> impl Iterator<Item = (&Event<'a>, &Range<usize>)> {
        let from = self
            .events
            .partition_point(|(.., unit)| *unit < units.start);
        self.events[from..]
            .iter()
            .take_while(move |(.., unit)| *unit < units.end)
            .map(|(event, range, _)| (event, range))
    }

    /// The top-level blocks that end at or before `at`, and those that start before `end`.
    fn split(&self, at: usize, end: usize) -> Range<usize> {
        self.units.partition_point(|unit| unit.end <= at)
            ..self.units.partition_point(|unit| unit.start < end)
    }
}

/// The bytes of the words before the edit (`words`, with the edit at `cut`, `moved` the bytes it
/// adds) that the Reader prepares: the top-level blocks that hold the edit, before or after it,
/// and one more on each side (the Reader reads a block beside another: a roll table's marker
/// before it, a bold caption before a table), from the start of the first one's line. A comment
/// is never cut: the bytes hold all of each comment they touch, before the edit and after it, so
/// their `%%` marks pair as the whole note's do. `None` where a top-level block outside them is
/// not the same, event for event (moved by the edit after it): the whole note is prepared.
fn held(
    words: &str,
    old: &Read,
    new: &Read,
    cut: &Range<usize>,
    moved: isize,
) -> Option<(usize, usize)> {
    let edited_end = (cut.end as isize + moved) as usize;
    // A block of the words after the edit, in bytes of the words before it.
    let back = |unit: &Range<usize>| {
        let at = |at: usize, end: bool| {
            if at <= cut.start {
                at
            } else if at >= edited_end {
                (at as isize - moved) as usize
            } else if end {
                cut.end
            } else {
                cut.start
            }
        };
        at(unit.start, false)..at(unit.end, true)
    };
    let (mut start, mut end) = (cut.start, cut.end);
    let grow = |unit: Range<usize>, start: &mut usize, end: &mut usize| {
        let grown = unit.start < *start || unit.end > *end;
        *start = (*start).min(unit.start);
        *end = (*end).max(unit.end);
        grown
    };
    // Each block and each comment that overlaps the bytes, before the edit or after it, until
    // none is left. Each list is in order and its ranges are apart, and `back` keeps their
    // starts and their ends in order: the ranges of one list that overlap the bytes are one run,
    // and two searches find its ends. A chain of comments over the whole note (a stray `%%`
    // pairs each mark with the next block's) then costs O(log n) for each link, not O(n).
    let lists = [
        (&old.units, false),
        (&old.comments, false),
        (&new.units, true),
        (&new.comments, true),
    ];
    let close = |start: &mut usize, end: &mut usize| loop {
        let mut grown = false;
        for (list, after) in lists {
            let at = |unit: &Range<usize>| {
                #[cfg(test)]
                LOOKED.with(|looked| looked.set(looked.get() + 1));
                if after { back(unit) } else { unit.clone() }
            };
            let first = list.partition_point(|unit| at(unit).end <= *start);
            let last = list.partition_point(|unit| at(unit).start < *end);
            if first < last {
                grown |= grow(at(&list[first]), start, end);
                grown |= grow(at(&list[last - 1]), start, end);
            }
        }
        if !grown {
            break;
        }
    };
    // The blocks that hold the edit or touch it, and what overlaps those.
    for unit in &old.units {
        if unit.start <= cut.end && unit.end >= cut.start {
            grow(unit.clone(), &mut start, &mut end);
        }
    }
    for unit in &new.units {
        if unit.start <= edited_end && unit.end >= cut.start {
            grow(back(unit), &mut start, &mut end);
        }
    }
    close(&mut start, &mut end);
    let around = old.split(start, end);
    if let Some(before) = around.start.checked_sub(1) {
        start = old.units[before].start;
    }
    if let Some(after) = old.units.get(around.end) {
        end = after.end;
    }
    // A block beside them can hold part of a comment that runs on past it.
    close(&mut start, &mut end);
    start = words[..start].rfind('\n').map_or(0, |n| n + 1);
    let end_after = (end as isize + moved) as usize;
    let (held_old, held_new) = (old.split(start, end), new.split(start, end_after));
    let inside = |read: &Read, held: &Range<usize>, end: usize| {
        read.units[held.clone()]
            .iter()
            .all(|unit| start <= unit.start && unit.end <= end)
    };
    let same_before = old
        .of_units(0..held_old.start)
        .eq(new.of_units(0..held_new.start));
    let same_after = old
        .of_units(held_old.end..old.units.len())
        .map(|(event, range)| {
            (
                event,
                range.start as isize + moved..range.end as isize + moved,
            )
        })
        .eq(new
            .of_units(held_new.end..new.units.len())
            .map(|(event, range)| (event, range.start as isize..range.end as isize)));
    (inside(old, &held_old, end) && inside(new, &held_new, end_after) && same_before && same_after)
        .then_some((start, end))
}

/// Whether `a` and `b` are drawn the same, but for a paragraph's gap below it.
fn same_but_gap(a: &Block, b: &Block) -> bool {
    a.drawn_eq(b)
        || matches!((a, b), (Block::Paragraph(x), Block::Paragraph(y)) if {
            let mut y = y.clone();
            y.after = x.after;
            x.drawn_eq(&y)
        })
}

/// Whether `block` draws anything: a gap, a blank line and a hidden block draw nothing.
const fn inked(block: &Block) -> bool {
    !matches!(
        block,
        Block::Gap(_) | Block::Blank | Block::Hidden { comment: false }
    )
}

/// The paragraph with the marker of the caret's item. A later paragraph has the
/// same depth but no marker. Skip deeper items, even if they share the marker line.
fn list_item<'a>(
    blocks: &'a [Block],
    sources: &[Option<super::source::BlockSource>],
    caret: usize,
) -> Option<&'a Paragraph> {
    let row = blocks.iter().zip(sources).rposition(|(block, source)| {
        matches!(block, Block::Paragraph(_))
            && source
                .as_ref()
                .is_some_and(|s| s.range.start.0 <= caret && caret <= s.range.end.0)
    })?;
    let Block::Paragraph(here) = &blocks[row] else {
        return None;
    };
    blocks[..=row].iter().rev().find_map(|block| match block {
        Block::Paragraph(p) if p.depth == here.depth && p.lead.is_some() => Some(p.as_ref()),
        _ => None,
    })
}

/// Whether `b` is `a` drawn the same but for its list number, `by` more, at `depth`.
fn renumbered(a: &Block, b: &Block, depth: usize, by: i64) -> bool {
    let (Block::Paragraph(a), Block::Paragraph(b)) = (a, b) else {
        return false;
    };
    let (Some(Some(x)), Some(Some(y))) = (
        lead_of(a).map(|lead| lead.number),
        lead_of(b).map(|lead| lead.number),
    ) else {
        return false;
    };
    let mut same = b.clone();
    same.lead = a.lead.clone();
    a.depth == depth && y as i64 == x as i64 + by && a.drawn_eq(&same)
}

/// A list item's mark as the Reader draws it: its number (none for a bullet) and its task box.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lead {
    number: Option<u64>,
    task: Option<bool>,
}

fn lead_of(paragraph: &Paragraph) -> Option<Lead> {
    let lead = paragraph.lead.as_ref()?;
    let digits: String = lead
        .text
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    Some(Lead {
        number: digits.parse().ok(),
        task: paragraph.task,
    })
}

/// A paragraph's start in the stream: what it draws besides its words.
#[derive(Clone, Debug, PartialEq)]
struct Para {
    depth: usize,
    lead: Option<Lead>,
    size: Pixels,
    section_rule: bool,
}

/// A block with ink that is not a paragraph, as the stream compares it.
#[derive(Clone, Debug, PartialEq)]
enum Other {
    Rule,
    /// A quote's start (`true`) or end.
    Quote(bool),
    /// Anything else: its kind and everything it draws.
    Drawn(String),
}

/// One element of what the blocks that hold the edit draw, in order.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Para(Para),
    /// A character of the words with its look; a blank or a line break with none, and a
    /// character whose look the key may change (`free`) with none.
    Char(char, Option<Look>),
    Other(Other),
}

impl Token {
    /// A character whose look the key may change: its look is not compared.
    fn free(&mut self) {
        if let Token::Char(_, look) = self {
            *look = None;
        }
    }
}

/// A paragraph and a table cell use the same test for the characters the key styles.
fn characters(
    tokens: &mut Vec<(Token, Option<usize>)>,
    text: &str,
    looks: &[(Range<usize>, Look)],
    map: Option<&super::source::Map>,
) {
    let mut looks = looks.iter().peekable();
    for (at, c) in text.char_indices() {
        let source = map
            .and_then(|map| map.at(ShownByte(at), false))
            .map(|SourceByte(at)| at);
        let token = if c.is_whitespace() {
            Token::Char(if c == '\n' { '\n' } else { ' ' }, None)
        } else {
            while looks.next_if(|(range, _)| range.end <= at).is_some() {}
            let look = looks
                .peek()
                .filter(|(range, _)| range.contains(&at))
                .map(|(_, look)| *look);
            Token::Char(c, look)
        };
        tokens.push((token, source));
    }
}

/// The stream of `blocks` (with their sources): each token with the source byte it starts at,
/// and their links' words and targets, in order.
#[allow(clippy::type_complexity)]
fn stream(
    blocks: &[Block],
    sources: &[Option<super::source::BlockSource>],
) -> (Vec<(Token, Option<usize>)>, Vec<(String, LinkTarget)>) {
    let mut tokens = Vec::new();
    let mut links = Vec::new();
    for (block, source) in blocks.iter().zip(sources) {
        let start = source.as_ref().map(|source| source.range.start.0);
        let other = match block {
            Block::Gap(_) | Block::Blank | Block::Hidden { comment: false } => continue,
            Block::Rule { .. } => Other::Rule,
            Block::QuoteStart => Other::Quote(true),
            Block::QuoteEnd => Other::Quote(false),
            Block::Paragraph(paragraph) => {
                tokens.push((
                    Token::Para(Para {
                        depth: paragraph.depth,
                        lead: lead_of(paragraph),
                        size: paragraph.size,
                        section_rule: paragraph.section_rule,
                    }),
                    start,
                ));
                let words = &paragraph.words;
                characters(
                    &mut tokens,
                    &words.text,
                    &words.looks,
                    words.source.as_deref(),
                );
                links.extend(paragraph.links.iter().map(|link| {
                    (
                        words
                            .text
                            .get(link.range.clone())
                            .unwrap_or_default()
                            .to_owned(),
                        link.target.clone(),
                    )
                }));
                continue;
            }
            Block::Hidden { comment: true } => Other::Drawn("comment".into()),
            Block::Managed(name) => Other::Drawn(format!("managed {name}")),
            Block::Heading(words) => Other::Drawn(format!("heading {words}")),
            Block::Anchor(id) => Other::Drawn(format!("block ^{id}")),
            Block::Section { title, .. } => Other::Drawn(format!("section {title}")),
            Block::Figures(figures, caption) => Other::Drawn(format!(
                "figures {:?} {caption}",
                figures
                    .iter()
                    .map(|figure| &figure.path)
                    .collect::<Vec<_>>()
            )),
            Block::Table(table) => {
                // Keep every cell's exact text and position, including hidden columns.
                // The style comparison also needs the visible words with their source bytes.
                let shape = Other::Drawn(format!(
                    "table {:?} {:?} {} {:?} {}",
                    table.rows, table.columns, table.compact, table.rolls, table.implied
                ));
                tokens.push((Token::Other(shape), start));
                for row in 0..table.rows.len() {
                    for (position, &column) in table.columns.iter().enumerate() {
                        characters(
                            &mut tokens,
                            table.cell(row, position),
                            table.cell_looks(row, position),
                            table.sources.get(row).and_then(|maps| maps.get(column)),
                        );
                    }
                }
                continue;
            }
            Block::Fields(rows) => Other::Drawn(format!("fields {rows:?}")),
            Block::Embed(embed) => Other::Drawn(format!("embed {:?}", embed.shown)),
        };
        tokens.push((Token::Other(other), start));
    }
    (tokens, links)
}

/// Where a token that starts at source byte `at` goes in `stream`: before the first token that
/// starts at or after it.
fn place(stream: &[(Token, Option<usize>)], at: usize) -> usize {
    stream
        .iter()
        .position(|(_, start)| start.is_some_and(|start| start >= at))
        .unwrap_or(stream.len())
}

/// `stream` without a paragraph that draws nothing (a line the pair's stars alone made).
fn without_empty_paragraphs(stream: &mut Vec<(Token, Option<usize>)>) {
    let mut at = 0;
    while at < stream.len() {
        let empty = matches!(&stream[at].0, Token::Para(para) if para.lead.is_none())
            && stream[at + 1..]
                .iter()
                .take_while(|(token, _)| matches!(token, Token::Char(..)))
                .all(|(token, _)| matches!(token, Token::Char(' ' | '\n', None)));
        if empty {
            stream.remove(at);
            while matches!(stream.get(at), Some((Token::Char(' ' | '\n', None), _))) {
                stream.remove(at);
            }
        } else {
            at += 1;
        }
    }
}

/// The tokens alone, with each run of blanks one blank, and none beside a line break, a block
/// or the ends: a line break the edit puts in can take the blank beside it. A line break at a
/// paragraph's start or end draws nothing, and goes too.
fn normal(stream: Vec<(Token, Option<usize>)>) -> Vec<Token> {
    let soft = |token: &Token| matches!(token, Token::Char(' ' | '\n', None));
    let block = |token: &Token| !matches!(token, Token::Char(..));
    let mut out: Vec<Token> = Vec::with_capacity(stream.len());
    for (token, _) in stream {
        let blank = matches!(token, Token::Char(' ', None));
        let line = matches!(token, Token::Char('\n', None));
        if blank
            && out
                .last()
                .is_none_or(|last| block(last) || matches!(last, Token::Char(' ' | '\n', None)))
        {
            continue;
        }
        if line && out.last().is_none_or(block) {
            continue;
        }
        if line {
            while matches!(out.last(), Some(Token::Char(' ', None))) {
                out.pop();
            }
        }
        if block(&token) {
            while out.last().is_some_and(soft) {
                out.pop();
            }
        }
        out.push(token);
    }
    while out.last().is_some_and(soft) {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests;
