//! The Markdown keys' guard. A key's rule (`markdown_keys::markdown_key`) proposes its edit and
//! says what the edit changes (`Declared`); here the Reader itself decides: the Reader's blocks
//! of the words before the edit and after it, with the campaign's index and art, as the note
//! editor draws them (`Source::Written`). A key acts only where
//!
//! - every block that does not hold the edit is drawn the same (`Block::drawn_eq`), but for the
//!   numbers of the next items of the list that the edit gives one item more or less;
//! - the links of the blocks that hold it go to the same targets, and their figures, captions,
//!   tables and headings are the same;
//! - their words are the same, with the same looks, but for what the rule declares: a new
//!   item's mark (the next number, an empty task box), a quote's new line, the item gone or one
//!   level out, the quote's end, the key's style on its words (and the Lookup link of a bold
//!   name the campaign knows), a pair's own stars.
//!
//! It runs once for each key press, never on a frame: two preparations of the note (each
//! O(the note)), and a walk of the blocks that hold the edit.
use super::parse::{self, Block, Inputs, Look, Mode, Paragraph, Source};
use super::source::{ShownByte, SourceByte};
use crate::markdown_view::LinkTarget;
use gpui::{App, Pixels};
use splat_content_ui::note_editor::Managed;
use splat_content_ui::note_editor::history::Edit;
use splat_content_ui::note_editor::markdown_keys::{Declared, Proposal};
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
        from: Option<uuid::Uuid>,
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

/// Whether the Reader agrees with `proposal` on `words`: what it draws after the edit is what it
/// drew before, changed by what the rule declares and by nothing else (the module's rules).
pub(crate) fn accepts(
    words: &str,
    proposal: &Proposal,
    index: Option<&crate::lookup::ContentIndex>,
    from: Option<uuid::Uuid>,
    art: &dyn Fn(&str) -> Option<PathBuf>,
    managed: Option<Managed>,
) -> bool {
    let Edit::Replace {
        range,
        text,
        before: selection,
        ..
    } = &proposal.edit
    else {
        return false;
    };
    let declared = &proposal.declared;
    // Enter replaces the selection first: the words without it are the ones the rule declares
    // against, and the edit's bytes are the same bytes without the selection.
    let enter = !matches!(declared, Declared::Style { .. } | Declared::Pair);
    let (base, cut) = if enter {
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
    let mut after = base.clone();
    after.replace_range(cut.clone(), text);
    let prepare = |words: &str| {
        parse::prepare(
            words,
            &Inputs {
                mode: Mode::Reader,
                index,
                from,
                art,
                managed,
                source: Source::Written,
            },
        )
    };
    let old = prepare(&base);
    let new = prepare(&after);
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
    let renumber = renumbering(declared, &a[first..], &old_sources[first..], &cut);
    let mut last = 0;
    while last < (a.len() - first).min(b.len() - first) {
        let (i, j) = (a.len() - 1 - last, b.len() - 1 - last);
        let (Some(x), Some(y)) = (span(old_sources, i), span(new_sources, j)) else {
            break;
        };
        let shifted = |at: usize| (at as isize + moved) as usize;
        if x.start < cut.end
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
    let holds = |blocks: &[Block],
                 sources: &[Option<super::source::BlockSource>],
                 at: usize,
                 edit: &Range<usize>| {
        !inked(&blocks[at])
            || matches!(blocks[at], Block::QuoteStart | Block::QuoteEnd)
            || span(sources, at).is_some_and(|x| x.start <= edit.end && x.end >= edit.start)
    };
    if !held_old.clone().all(|at| holds(a, old_sources, at, &cut))
        || !held_new
            .clone()
            .all(|at| holds(b, new_sources, at, &edited))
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
        } => {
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
            own(&mut before, &base, &old_sources[held_old.clone()], &cut);
            own(&mut now, &after, &new_sources[held_new.clone()], &edited);
        }
        Declared::NewLine => {
            let at = place(&before, cut.start);
            before.insert(at, (Token::Char('\n', None), None));
        }
        Declared::NewItem => {
            let at = place(&before, cut.start);
            let Some(Token::Para(item)) = before[..at]
                .iter()
                .rev()
                .map(|(token, _)| token)
                .find(|token| matches!(token, Token::Para(para) if para.lead.is_some()))
                .cloned()
            else {
                return false;
            };
            let Some(lead) = item.lead else {
                return false;
            };
            let new = Para {
                lead: Some(Lead {
                    number: lead.number.map(|number| number + 1),
                    task: lead.task.map(|_| false),
                }),
                section_rule: false,
                ..item
            };
            before.insert(at, (Token::Para(new), None));
        }
        Declared::ItemGone | Declared::ItemOut => {
            // The item on the edit's line: the last that starts before the edit's end.
            let Some(at) = before.iter().rposition(|(token, start)| {
                matches!(token, Token::Para(para) if para.lead.is_some())
                    && start.is_some_and(|start| start <= cut.end)
            }) else {
                return false;
            };
            if matches!(declared, Declared::ItemGone) {
                before.remove(at);
            } else {
                let Token::Para(item) = &mut before[at].0 else {
                    unreachable!()
                };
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
        Declared::QuoteEnds => {
            let quote = |token: &Token| matches!(token, Token::Other(Other::Quote(_)));
            before.retain(|(token, _)| !quote(token));
            now.retain(|(token, _)| !quote(token));
        }
    }
    links.0 == links.1 && normal(before) == normal(now)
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

/// The list whose next items the edit makes count one more or one less: their depth and by how
/// much. `held` are the blocks from the first that the edit can hold, with their sources.
fn renumbering(
    declared: &Declared,
    held: &[Block],
    sources: &[Option<super::source::BlockSource>],
    cut: &Range<usize>,
) -> Option<(usize, i64)> {
    let item = held.iter().zip(sources).find_map(|(block, source)| {
        let source = source.as_ref()?;
        match block {
            Block::Paragraph(paragraph)
                if paragraph.lead.is_some()
                    && source.range.start.0 <= cut.end
                    && source.range.end.0 >= cut.start =>
            {
                Some(paragraph.depth)
            }
            _ => None,
        }
    })?;
    match declared {
        Declared::NewItem => Some((item, 1)),
        Declared::ItemGone => Some((item, -1)),
        Declared::ItemOut => Some((item.checked_sub(1)?, 1)),
        _ => None,
    }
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
            Block::Rule => Other::Rule,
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
                for (at, c) in words.text.char_indices() {
                    let source = words
                        .source
                        .as_ref()
                        .and_then(|map| map.at(ShownByte(at), false))
                        .map(|SourceByte(at)| at);
                    let token = if c.is_whitespace() {
                        Token::Char(if c == '\n' { '\n' } else { ' ' }, None)
                    } else {
                        let look = words
                            .looks
                            .iter()
                            .find(|(range, _)| range.contains(&at))
                            .map(|(_, look)| *look);
                        Token::Char(c, look)
                    };
                    tokens.push((token, source));
                }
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
            Block::Figures(figures, caption) => Other::Drawn(format!(
                "figures {:?} {caption}",
                figures
                    .iter()
                    .map(|figure| &figure.path)
                    .collect::<Vec<_>>()
            )),
            Block::Table(table) => Other::Drawn(format!(
                "table {:?} {:?} {} {:?}",
                table.rows, table.columns, table.compact, table.rolls
            )),
            Block::Fields(rows) => Other::Drawn(format!("fields {rows:?}")),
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
