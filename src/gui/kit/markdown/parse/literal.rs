//! The Markdown itself, one block for each segment of the editor. The Reader's blocks give the
//! links, folds and task boxes.
use super::page::heading_type;
use super::{Block, Blocks, Ground, Lines, Look, Paragraph, Type, TypeFace, Words, colors};
use crate::gui::kit::markdown_source::{decoration, skip_spelling};
use pulldown_cmark::HeadingLevel;
use splat_content_ui::markdown_source::{Runs, source_looks};
use splat_content_ui::note_editor::{BlockKind, Managed, segments_with};
use std::ops::Range;
use std::rc::Rc;

fn words(text: &str, runs: &Runs, span: Range<usize>, ty: Type, line: gpui::Pixels) -> Words {
    let mut words = Words {
        line,
        ..Words::default()
    };
    let first = runs.partition_point(|(range, _)| range.end <= span.start);
    for (range, look) in runs[first..]
        .iter()
        .take_while(|(range, _)| range.start < span.end)
    {
        let part = range.start.max(span.start)..range.end.min(span.end);
        if skip_spelling(*look) {
            Rc::make_mut(&mut words.source).skip(part.len());
        }
        let (face, style) = decoration(*look);
        let own = |face: &Type| ty == Type::Prose || *face == Type::Mono;
        let role = face.filter(own).unwrap_or(ty);
        let look = Look {
            slant: style.font_style.is_some(),
            struck: style.strikethrough.is_some(),
            ground: style.background_color.map(|_| Ground::Code),
            ..Look::plain(role, style.color.unwrap_or(colors().text))
        };
        words.push(&text[part.clone()], look, line, part, true);
    }
    words
}

pub(super) fn blocks(
    parsed: Blocks,
    text: &str,
    lines: &Lines,
    managed: Option<Managed>,
) -> Blocks {
    let runs = source_looks(text);
    let mut out = Blocks::default();
    let mut parsed = parsed.blocks.into_iter().zip(parsed.sources).peekable();
    for segment in segments_with(text, managed) {
        let span = segment.text;
        let words_at = segment.mark.map(|mark| mark.end);
        let body = words_at.unwrap_or(span.start)..span.end;
        let source = lines.block(lines.line(span.start)..lines.line(span.end) + 1);
        let (mut links, mut fold, mut task) = (Vec::new(), None, None);
        while let Some((block, _)) = parsed.next_if(|(block, at)| {
            let quote = matches!(block, Block::QuoteStart(_) | Block::QuoteEnd);
            quote || at.as_ref().is_none_or(|at| at.range.start <= span.end)
        }) {
            match block {
                Block::Heading(_) | Block::Anchor(_) => out.push(block, Some(source.clone())),
                Block::Paragraph(paragraph) => {
                    fold = fold.or(paragraph.fold);
                    task = paragraph.task.zip(paragraph.task_source).or(task);
                    for mut link in paragraph.links {
                        let label = paragraph.words.source.range(link.range);
                        if label.start >= body.start && label.end <= span.end && !label.is_empty() {
                            link.range = label.start - body.start..label.end - body.start;
                            links.push(link);
                        }
                    }
                }
                _ => {}
            }
        }
        if segment.kind == BlockKind::Blank && text[span.clone()].trim().is_empty() {
            let height = Type::Prose.line_px() * source.lines.len() as f32;
            out.push(Block::Blank(height), Some(source));
            continue;
        }
        let heading = match segment.kind {
            BlockKind::Heading(level) => HeadingLevel::try_from(level as usize).ok(),
            _ => None,
        };
        let ty = match segment.kind {
            BlockKind::Heading(_) => heading.map_or(Type::Prose, heading_type),
            BlockKind::Code | BlockKind::Table => Type::Mono,
            _ => Type::Prose,
        };
        let line = match segment.kind {
            BlockKind::Code => Type::Prose.line_px(),
            _ => ty.line_px(),
        };
        let paragraph = Paragraph {
            words: words(text, &runs, body, ty, line),
            links,
            lead: words_at.map(|at| words(text, &runs, span.start..at, ty, line)),
            task: task.map(|(done, _)| done),
            task_source: task.map(|(_, at)| at),
            words_at,
            heading,
            size: ty.size_px(),
            fold,
            ..Paragraph::default()
        };
        out.push(Block::Paragraph(Box::new(paragraph)), Some(source));
    }
    out
}
