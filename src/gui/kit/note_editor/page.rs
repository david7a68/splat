//! The place of the text on screen. What stands above it can scroll with it as one page: then the
//! line that the DM types or reads keeps its place while something above it changes its height.
use super::state::{NoteState, Reveal, Target, target};
use crate::gui::theme::{Type, TypeFace as _};
use gpui::{App, Bounds, Pixels, Window, point, px};

#[derive(Default)]
pub(super) struct Page {
    /// The scroll that the DM left. A page that got shorter draws less of it.
    pub left: Pixels,
    /// The scroll of this frame, and where the text starts without it.
    drawn: Pixels,
    start: Pixels,
    /// Something above the text asks to be in view.
    asked: bool,
    held: Option<Held>,
    /// Empty room above the text and at the end of the page. The line that the DM types keeps its
    /// place with it where the page cannot scroll.
    pub gap: Pixels,
    pub end: Pixels,
}

/// The line that the DM types or reads, as the last frame drew it, without the scroll.
struct Held {
    of: Target,
    start: Pixels,
    line: Option<(usize, Pixels)>,
    typed: bool,
    /// The start of the text was above the view.
    reads: bool,
}

impl NoteState {
    /// Before the text is placed: what stands above it.
    pub(super) fn page_placed(&mut self, above: Bounds<Pixels>, window: &Window, cx: &App) {
        let drawn = self.scroll.offset().y;
        if let Some(page) = &mut self.page {
            (page.drawn, page.start) = (drawn, above.bottom() - drawn);
            page.asked = crate::gui::kit::focus::page_asks_in(above, window, cx);
        }
    }

    /// How far a change above it moved the line of the last frame. With the top of the text in view
    /// and the keyboard elsewhere there is no such line: the top of the page stays.
    fn moved(&self, typing: bool, cx: &App) -> Pixels {
        let page = self.page.as_ref();
        let Some((page, held)) = page.and_then(|page| Some((page, page.held.as_ref()?))) else {
            return px(0.);
        };
        if !held.reads && !(typing && held.typed) {
            return px(0.);
        }
        // An edit or a move of the caret changes the line itself, so only the start counts.
        let line = held.line.filter(|_| held.of == target(&self.model));
        let line = line.and_then(|(at, y)| Some(self.top_of(at, cx)? - page.drawn - y));
        let by = line.unwrap_or(page.start - held.start);
        if by.abs() > px(0.5) { by } else { px(0.) }
    }

    /// The caret's line while the DM types, else the first line in view. `by`: how far the next
    /// frame draws the text from here.
    fn line_in_use(&self, typing: bool, by: Pixels, cx: &App) -> (Option<(usize, Pixels)>, bool) {
        let column = self.scroll.bounds();
        let caret = self.caret_line(cx).filter(|caret| {
            typing && caret.bottom() + by > column.top() && caret.top() + by < column.bottom()
        });
        let caret = caret.and_then(|_| Some(self.model.selection()?.head.get()));
        match caret {
            Some(at) => (self.top_of(at, cx).map(|y| (at, y)), true),
            None => {
                let line = self.line_in_view(|line| line, cx);
                (line.map(|(at, below)| (at, column.top() + below)), false)
            }
        }
    }

    /// After a paint, scrolls the column to the place that was asked for, or so that the line that
    /// the DM types or reads stays where it is. `true`: draw again.
    pub(super) fn after_paint(&mut self, smaller: bool, window: &Window, cx: &App) -> bool {
        let typing = self.page.is_some() && self.owns_keys(window, cx) && !self.selecting();
        let page = self.page.as_ref();
        // On a page the DM can look at the plan with the caret out of view.
        let smaller = smaller && page.is_none_or(|page| typing && !page.asked);
        let reveal = self.reveal.take();
        let reveal = reveal.or(smaller.then_some(Reveal::Nearest));
        if self.refit {
            self.reveal = reveal;
        }
        let (column, offset) = (self.scroll.bounds(), self.scroll.offset());
        let page = self.page.as_ref();
        let (drawn, asked) = page.map_or((offset.y, false), |page| (page.drawn, page.asked));
        let (mut y, mut lower, mut lowest) = (offset.y, px(0.), -self.scroll.max_offset().y);
        match reveal {
            // In this frame the page is at a place that the DM asked for.
            _ if asked || y != drawn => {}
            Some(Reveal::Keep(at, top)) => {
                y += (self.top_of(at, cx)).map_or(px(0.), |now| column.top() + top - now);
            }
            _ => {
                y = self.page.as_ref().map_or(y, |page| page.left) - self.moved(typing, cx);
                if let Some(page) = &mut self.page {
                    let gap = if typing { y + page.gap } else { px(0.) };
                    (y, lower) = ((y + page.gap).min(px(0.)), -page.gap);
                    page.gap = gap.max(px(0.));
                    lower += page.gap;
                    if typing && y < lowest {
                        page.end = -y;
                    }
                }
            }
        }
        if let Some(page) = &self.page {
            lowest = lowest.min(-page.end);
        }
        let caret = self.caret_line(cx).filter(|_| !self.model.holding());
        if let (Some(Reveal::Nearest), Some(caret)) = (reveal, caret) {
            let (line, by) = (Type::Prose.line_px(), y - drawn + lower);
            let over = column.top() - (caret.top() - line + by);
            let under = caret.bottom() + line + by - column.bottom();
            y += if over > px(0.) {
                over
            } else {
                -under.max(px(0.))
            };
        }
        let y = y.clamp(lowest, px(0.));
        self.scroll.set_offset(point(offset.x, y));
        if self.page.is_some() {
            let (line, typed) = self.line_in_use(typing, y - drawn + lower, cx);
            let (line, of) = (
                line.map(|(at, y)| (at, y - drawn + lower)),
                target(&self.model),
            );
            if let Some(page) = &mut self.page {
                let start = page.start + lower;
                page.held = Some(Held {
                    of,
                    start,
                    line,
                    typed,
                    reads: start + y < column.top(),
                });
            }
        }
        y != offset.y || lower != px(0.)
    }
}
