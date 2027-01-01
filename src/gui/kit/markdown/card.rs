//! The start of a note on a canvas card. A press gives the source byte under the pointer.
use super::parse::{self, Block, Inputs, Source};
use super::source::Map;
use super::words::Line;
use crate::gui::kit;
use crate::gui::theme::{Type, TypeExt, TypeFace, XS, colors};
use gpui::{
    AnyElement, IntoElement, ParentElement, Pixels, Point, Styled, StyledText, TextLayout, TextRun,
    Window, div,
};
use std::rc::Rc;

#[derive(Default)]
pub struct CardHits {
    lines: Vec<(TextLayout, Rc<Map>)>,
    /// The height of the lines that the card shows.
    pub height: Pixels,
}

impl CardHits {
    pub fn at(&self, point: Point<Pixels>) -> usize {
        let hit = self
            .lines
            .iter()
            .find(|(layout, _)| layout.bounds().contains(&point));
        hit.and_then(|(layout, map)| {
            let (byte, left) = Line::closest(layout, &layout.text(), point);
            map.at(byte, left)
        })
        .unwrap_or_default()
    }
}

pub(super) fn prefix(words: &str, width: Pixels, height: Pixels) -> &str {
    let lines = (height / Type::Prose.line_px()).ceil() as usize;
    let columns = (width / XS).ceil() as usize;
    let end = words.char_indices().nth(lines * columns);
    &words[..end.map_or(words.len(), |(at, _)| at)]
}

pub fn card(
    words: &str,
    width: Pixels,
    height: Pixels,
    hits: &mut CardHits,
    window: &Window,
) -> AnyElement {
    let prefix = prefix(words, width, height);
    let mut rows = Vec::new();
    let inputs = Inputs {
        source: Source::Note,
        ..Inputs::default()
    };
    for block in parse::prepare(prefix, &inputs).blocks {
        match block {
            Block::Paragraph(p) if !p.words.text.is_empty() => {
                let heading = p.size > Type::Prose.size_px();
                let role = if heading { Type::Strong } else { Type::Prose };
                rows.push((role, p.words.text, p.words.source));
            }
            Block::Table(table) => {
                for row in table.rows {
                    let (mut text, mut map) = (String::new(), Map::default());
                    for cell in row {
                        if !text.is_empty() {
                            map.push(3, cell.words.source.range(0..0), false);
                            text.push_str(" | ");
                        }
                        map.append(&cell.words.source);
                        text.push_str(&cell.words.text);
                    }
                    rows.push((Type::Prose, text, Rc::new(map)));
                }
            }
            _ => {}
        }
    }
    let mut column = kit::v_flex().w(width).gap(XS);
    let mut room = height;
    let mut rows = rows.into_iter().peekable();
    while let Some((role, mut text, map)) = rows.next() {
        let fit = (room / role.line_px()).floor() as usize;
        if fit == 0 {
            break;
        }
        let (len, font, color) = (text.len(), role.font(), colors().text);
        let run = TextRun {
            len,
            font,
            color,
            ..TextRun::default()
        };
        let count = kit::measure::lines(&text, role, &[run], width, window);
        room -= role.line_px() * count as f32 + XS;
        hits.height = (height - room - XS).min(height);
        let last = rows.peek().is_none_or(|(next, ..)| room < next.line_px());
        if last && count <= fit && (rows.peek().is_some() || prefix.len() < words.len()) {
            text.truncate(text.trim_end_matches('.').len());
            text.push('…');
        }
        let line = div()
            .ty(role)
            .text_color(color)
            .flex_none()
            .line_clamp(fit)
            .text_ellipsis();
        #[cfg(feature = "test-support")]
        let line = kit::shown_text(line, &text);
        let label = StyledText::new(text);
        #[cfg(feature = "test-support")]
        let line = kit::drawn_text(line, &label);
        hits.lines.push((label.layout().clone(), map));
        column = column.child(line.child(label));
        if last {
            break;
        }
    }
    column.into_any_element()
}
