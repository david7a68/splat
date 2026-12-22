//! A Markdown key acts only where the note keeps its words, their kinds and its links.
use gpui::App;
use pulldown_cmark::{Event, Tag, TagEnd};
use splat_content_ui::note_editor::history::Replacement;
use splat_content_ui::note_editor::markdown_keys::{Declared, LinkProposal, Proposal};
use splat_content_ui::note_editor::{Managed, parse};
use std::ops::Range;

/// One character the Reader shows, or one of a link's destination.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    at: usize,
    char: char,
    kind: Option<TagEnd>,
    strong: bool,
    emphasis: bool,
}

fn shown(words: &str) -> Vec<Shown> {
    let (mut out, mut kinds) = (Vec::new(), Vec::new());
    let (mut strong, mut emphasis) = (0, 0);
    for (event, range) in parse(words) {
        let mut push = |text: &str, kind, strong, emphasis| {
            let exact = words.get(range.clone()) == Some(text);
            let chars = text.char_indices().filter(|(_, c)| !c.is_whitespace());
            out.extend(chars.map(|(at, char)| Shown {
                at: range.start + if exact { at } else { 0 },
                char,
                kind,
                strong,
                emphasis,
            }));
        };
        match &event {
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                push(dest_url, Some(TagEnd::Link), false, false);
            }
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
                push(text, kinds.last().copied(), strong > 0, emphasis > 0);
            }
            Event::Rule => push("***", None, false, false),
            _ => {}
        }
        match event {
            Event::Start(Tag::Strong) => strong += 1,
            Event::End(TagEnd::Strong) => strong -= 1,
            Event::Start(Tag::Emphasis) => emphasis += 1,
            Event::End(TagEnd::Emphasis) => emphasis -= 1,
            Event::Start(
                tag @ (Tag::Heading { .. } | Tag::CodeBlock(_) | Tag::TableCell | Tag::HtmlBlock),
            ) => kinds.push(tag.to_end()),
            Event::End(
                TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::TableCell | TagEnd::HtmlBlock,
            ) => {
                kinds.pop();
            }
            _ => {}
        }
    }
    out
}

fn applied(words: &str, edit: &Replacement) -> String {
    let mut after = words.to_owned();
    after.replace_range(edit.range.clone(), &edit.text);
    after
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
        let edit = &proposal.edit;
        let (mut before, mut after) = (shown(words), shown(&applied(words, edit)));
        match &proposal.declared {
            Declared::Style {
                before: from,
                after: to,
                strong,
                on,
            } => {
                let style = |shown: &mut Shown, within: &Range<usize>| {
                    let inside = within.contains(&shown.at) && shown.kind != Some(TagEnd::Link);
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
                for shown in &mut before {
                    style(shown, from);
                }
                if !after.iter_mut().all(|shown| style(shown, to)) {
                    return false;
                }
            }
            Declared::Pair => {
                let words = |shown: &Shown| shown.char != '*' || shown.kind == Some(TagEnd::Link);
                before.retain(words);
                after.retain(words);
            }
            Declared::Nest { .. } => {}
            _ => {
                let selected = edit.before.range();
                before.retain(|shown| !selected.contains(&shown.at));
            }
        }
        let same = |a: &Shown, b: &Shown| {
            Shown {
                at: b.at,
                ..a.clone()
            } == *b
        };
        before.len() == after.len() && before.iter().zip(&after).all(|(a, b)| same(a, b))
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
