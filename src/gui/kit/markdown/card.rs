//! A read-only excerpt that opens the editor at the word under the pointer.
//! Use the reader’s source maps even when Markdown hides part of a link.
use super::{
    parse::{self, Block, Inputs, Source},
    source::{self, Map},
};
use crate::gui::{
    kit,
    theme::{Type, TypeExt, TypeFace, XS, colors},
};
use gpui::{
    AnyElement, IntoElement, ParentElement, Pixels, Point, Styled, StyledText, TextLayout, TextRun,
    Window, div,
};
use std::rc::Rc;

#[derive(Default)]
pub(crate) struct CardHits(Vec<(TextLayout, Rc<Map>)>);

impl CardHits {
    pub(crate) fn at(&self, point: Point<Pixels>) -> usize {
        self.0
            .iter()
            .find_map(|(layout, map)| {
                if !layout.bounds().contains(&point) {
                    return None;
                }
                let (byte, left) = source::closest(layout, &layout.text(), point);
                map.at(byte, left).map(|byte| byte.0)
            })
            .unwrap_or_default()
    }
}

pub(crate) fn card(
    words: &str,
    width: Pixels,
    height: Pixels,
    hits: &mut CardHits,
    window: &Window,
) -> AnyElement {
    let mut column = kit::v_flex().w_full().gap(XS);
    let lines = (height / Type::Prose.line_px()).ceil() as usize;
    let columns = (width / XS).ceil() as usize;
    let prefix = words.chars().take(lines * columns).collect::<String>();
    let mut rows = Vec::new();
    for block in parse::prepare(&prefix, &Inputs::reader(Source::Note)).blocks {
        match block {
            Block::Paragraph(p) if !p.words.text.is_empty() => {
                let role = if p.section_rule || p.size > Type::Prose.size_px() {
                    Type::Strong
                } else {
                    Type::Prose
                };
                rows.push((role, p.words.text, p.words.source));
            }
            Block::Table(table) => {
                for (row, maps) in table.rows.into_iter().zip(table.sources) {
                    let mut text = String::new();
                    let mut map = Map::default();
                    for (cell, source) in row.into_iter().zip(maps) {
                        if !text.is_empty() {
                            let at = source.range(0..0);
                            map.push(3, at, false);
                            text.push_str(" | ");
                        }
                        map.copy(&source, 0..cell.len());
                        text.push_str(&cell);
                    }
                    rows.push((Type::Prose, text, Some(Rc::new(map))));
                }
            }
            _ => {}
        }
    }
    let mut room = height;
    let mut rows = rows.into_iter().peekable();
    while let Some((ty, mut text, map)) = rows.next() {
        let fit = (room / ty.line_px()).floor() as usize;
        if fit == 0 {
            break;
        }
        let run = TextRun {
            len: text.len(),
            font: ty.font(),
            color: colors().text,
            ..Default::default()
        };
        let count = kit::measure::lines(&text, ty, &[run], width, window);
        room -= ty.line_px() * count as f32 + XS;
        let last = rows.peek().is_none_or(|(next, _, _)| room < next.line_px());
        if last && count <= fit && (rows.peek().is_some() || prefix.len() < words.len()) {
            text.push('…');
        }
        let line = div()
            .ty(ty)
            .text_color(colors().text)
            .flex_none()
            .line_clamp(fit)
            .text_ellipsis();
        #[cfg(test)]
        let line = kit::shown_text(line, &text);
        let label = StyledText::new(text);
        if let Some(map) = map {
            hits.0.push((label.layout().clone(), map));
        }
        column = column.child(line.child(label));
        if last {
            break;
        }
    }
    column.into_any_element()
}
