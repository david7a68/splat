//! Draw the same Markdown the input edits, one row per editor segment. The Reader's parse
//! supplies the controls and destinations. A table, image or comment shows its original text.
use super::{
    Block, BlockSource, Lines, Look, Paragraph, Parsed, PreparedBlocks, SourceByte, Type, TypeFace,
    Words, colors, heading_type, source,
};
use crate::gui::kit::markdown_source::{decoration, skip_spelling};
use splat_content_ui::markdown_source::{Runs, source_looks};
use splat_content_ui::note_editor::{BlockKind, Managed, segments_with};
use std::ops::Range;
use std::rc::Rc;

/// Slice the document's styles at the segment edges, keeping every byte in order.
fn words(text: &str, runs: &Runs, span: Range<usize>, ty: Type, line: gpui::Pixels) -> Words {
    let mut map = source::Map::default();
    map.push(
        span.len(),
        SourceByte(span.start)..SourceByte(span.end),
        true,
    );
    let mut looks = Vec::new();
    let first = runs.partition_point(|(range, _)| range.end <= span.start);
    for (range, look) in runs[first..]
        .iter()
        .take_while(|(range, _)| range.start < span.end)
    {
        let part = range.start.saturating_sub(span.start)..range.end.min(span.end) - span.start;
        if skip_spelling(*look) {
            map.skip_spelling.push(part.clone());
        }
        let (face, style) = decoration(*look);
        let role = if ty == Type::Mono {
            ty
        } else {
            face.unwrap_or(ty)
        };
        looks.push((
            part,
            Look {
                slant: style.font_style.is_some(),
                struck: style.strikethrough.is_some(),
                fill: style.background_color,
                ..Look::plain(role, style.color.unwrap_or(colors().text))
            },
        ));
    }
    Words {
        text: text[span].to_owned(),
        looks,
        source: Some(Rc::new(map)),
        line,
    }
}

pub(super) fn rows(
    parsed: Parsed,
    text: &str,
    lines: &Lines,
    managed: Option<Managed>,
) -> PreparedBlocks {
    let (runs, rules) = source_looks(text);
    let mut out = Parsed::new(true);
    let mut parsed = parsed.blocks.into_iter().zip(parsed.lines).peekable();
    for segment in segments_with(text, managed) {
        let span = segment.text;
        let start = Some(span.start);
        let first = lines.line(SourceByte(span.start));
        let end = lines.line(SourceByte(span.end)) + 1;
        let range = lines.bytes(first..end);
        let source = BlockSource {
            lines: lines.starts_of(&range, end - first),
            range,
            line_count: end - first,
            rows: Vec::new(),
        };
        let mut links = Vec::new();
        let mut fold = None;
        let mut task = None;
        let mut task_source = None;
        while let Some((block, _)) = parsed.next_if(|(_, at)| at.is_none_or(|at| at <= span.end)) {
            match block {
                Block::Heading(_) | Block::Anchor(_) => {
                    out.push(block, Some(source.clone()), start)
                }
                Block::Paragraph(paragraph) => {
                    fold = fold.or(paragraph.fold);
                    if paragraph.task_source.is_some() {
                        task = paragraph.task;
                        task_source = paragraph.task_source;
                    }
                    if let Some(map) = paragraph.words.source {
                        for mut link in paragraph.links {
                            let label = map.range(link.range);
                            if label.start.0 >= span.start
                                && label.end.0 <= span.end
                                && !label.is_empty()
                            {
                                link.range = label.start.0 - span.start..label.end.0 - span.start;
                                links.push(link);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if segment.kind == BlockKind::Blank && text[span.clone()].trim().is_empty() {
            out.push(Block::Blank, Some(source), start);
            continue;
        }
        let ty = match segment.kind {
            BlockKind::Heading(level) => pulldown_cmark::HeadingLevel::try_from(level as usize)
                .map_or(Type::Prose, |level| heading_type(level, false)),
            BlockKind::Code | BlockKind::Table => Type::Mono,
            _ => Type::Prose,
        };
        let line = if segment.kind == BlockKind::Code {
            Type::Prose.line_px()
        } else {
            ty.line_px()
        };
        let mut words = words(text, &runs, span.clone(), ty, line);
        // The existing task target sits over the literal check mark, with the same label.
        let words_at = segment.mark.filter(|_| task.is_some()).map(|mark| mark.end);
        let lead = words_at.map(|at| {
            let cut = at - span.start;
            let (mark, rest) = std::mem::take(&mut words).split(cut);
            words = rest;
            links.retain_mut(|link| {
                if link.range.start < cut {
                    return false;
                }
                link.range = link.range.start - cut..link.range.end - cut;
                true
            });
            mark
        });
        out.push(
            Block::Paragraph(Box::new(Paragraph {
                words,
                links,
                lead,
                task,
                task_source,
                words_at,
                depth: 0,
                after: gpui::Pixels::default(),
                size: ty.size_px(),
                section_rule: rules.binary_search(&span.end).is_ok(),
                fold,
            })),
            Some(source),
            start,
        );
    }
    out.rows()
}
