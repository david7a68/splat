//! The place of the text on screen. What stands above it can scroll with it as one page: then the
//! line that the DM types or reads keeps its place while something above it changes its height.
use super::state::{NoteState, Reveal, Target, target};
use crate::gui::kit::results;
use crate::gui::theme::Type;
use gpui::{App, Bounds, Pixels, Window, point, px};

/// What stays free below the caret when the DM writes past the last line in view.
pub(super) fn writing_room(view: Pixels) -> Pixels {
    view * 0.25
}

#[derive(Default)]
pub(super) struct Page {
    /// Where the page starts, from the top of the view. The line that the DM types can hold it at
    /// a place that the page cannot scroll to: past its top or its end it has empty room then.
    place: Pixels,
    /// Only now the page can have such room: the note has the keyboard, or the DM presses
    /// something above the text or has its menu open. Nothing moves away under a press.
    roomy: bool,
    pressed: bool,
    /// The view of the last frame. After a resize the page goes back to where it can scroll.
    view: gpui::Size<Pixels>,
    /// The scroll and the lowest place without room, as the last frame left them.
    left: Pixels,
    lowest: Pixels,
    /// The place that this frame draws, and where the text starts from there.
    drawn: Pixels,
    start: Pixels,
    /// Something above the text asks to be in view.
    asked: bool,
    held: Option<Held>,
}

impl Page {
    /// The empty room between the part above and the text.
    pub fn room(&self) -> Pixels {
        self.place.max(px(0.))
    }

    pub fn text_top(&self) -> Pixels {
        self.start + self.drawn
    }

    pub fn least_height(&self, view: Pixels) -> Pixels {
        match self.roomy {
            true => view - self.place.min(px(0.)),
            false => view,
        }
    }
}

/// The line that the DM types or reads, as the last frame drew it, from the start of the page.
struct Held {
    of: Target,
    start: Pixels,
    line: Option<(usize, Pixels)>,
    typed: bool,
    /// The start of the text was above the view.
    reads: bool,
}

impl NoteState {
    pub(super) fn keep_line(&self, at: usize, top: Pixels) -> Reveal {
        let from = self.scroll.offset().y + self.page.as_ref().map_or(px(0.), Page::room);
        Reveal::Keep { at, top, from }
    }

    /// Before a frame: the DM scrolls no farther than the page goes.
    pub(super) fn page_scrolled(&mut self, window: &Window, cx: &App) {
        let (keys, scroll) = (self.owns_keys(window, cx), self.scroll.offset().y);
        let menu = crate::gui::kit::menu::any_open(window, cx);
        let view = self.scroll.bounds().size;
        if let Some(page) = &mut self.page {
            let (lowest, highest) = (page.lowest.min(page.place), page.room());
            page.place = (page.place + scroll - page.left).clamp(lowest, highest);
            let resized = std::mem::replace(&mut page.view, view) != view;
            page.roomy = (keys || menu || page.pressed) && !resized;
            if !page.roomy {
                page.place = page.place.min(px(0.));
            }
        }
    }

    /// A press of something above the text starts or ends. `true`: it changed.
    pub(super) fn page_pressed(&mut self, down: bool) -> bool {
        let page = self.page.as_mut();
        page.is_some_and(|page| std::mem::replace(&mut page.pressed, down) != down)
    }

    /// Before the text is placed: what stands above it.
    pub(super) fn page_placed(&mut self, above: Bounds<Pixels>, window: &Window, cx: &App) {
        let scroll = self.scroll.offset().y;
        if let Some(page) = &mut self.page {
            page.drawn = scroll + page.room();
            page.start = above.bottom() - page.drawn;
            page.asked = crate::gui::kit::focus::page_asks_in(above, window, cx);
        }
    }

    /// How far a change above it moved the line of the last frame. With the top of the text in view
    /// and the keyboard elsewhere there is no such line: the top of the page stays.
    fn moved(&self, page: &Page, typing: bool, cx: &App) -> Pixels {
        let line = page.held.as_ref();
        let Some(held) = line.filter(|held| held.reads || typing && held.typed) else {
            return px(0.);
        };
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
        let (column, offset) = (self.scroll.bounds(), self.scroll.offset());
        let page = self.page.as_ref();
        // Keep a visible caret when the other editor takes space. If the DM is
        // reading the plan above the note, leave that in view instead.
        let reading_plan = !typing && page.is_some_and(|page| page.text_top() > column.top());
        let reveal = self
            .reveal
            .take()
            .or((smaller && !reading_plan).then_some(Reveal::Nearest));
        let room = page.map_or(px(0.), Page::room);
        let drawn = page.map_or(offset.y, |page| page.drawn);
        let asked = page.is_some_and(|page| page.asked);
        // One act shows one thing: the part above, before the note.
        let mut reveal = reveal.filter(|_| !asked);
        let scrolls_to = (room - self.scroll.max_offset().y).min(px(0.));
        let (mut lowest, mut highest) = (scrolls_to, px(0.));
        if let Some(Reveal::Keep { .. } | Reveal::Passage(_)) = reveal {
            lowest = (lowest + self.below.free).min(px(0.));
        }
        let mut place = offset.y + room;
        match (reveal, page) {
            // In this frame the page is at a place that the DM asked for.
            _ if asked || place != drawn => {}
            (Some(Reveal::Keep { at, top, .. }), _) => {
                place += (self.top_of(at, cx)).map_or(px(0.), |now| column.top() + top - now);
            }
            (Some(Reveal::Passage(at)), page) => {
                if let Some(now) = self.top_of(at, cx) {
                    let below = now - column.top() - offset.y;
                    let first =
                        page.is_none() && below + self.size.line(Type::Prose) < column.size.height;
                    place = if first {
                        px(0.)
                    } else {
                        place + column.top() - now
                    };
                }
            }
            (_, Some(page)) => {
                place = page.place - self.moved(page, typing, cx);
                if page.roomy {
                    (lowest, highest) = (lowest.min(place), highest.max(place));
                }
            }
            _ => {}
        }
        let caret = self.caret_line(cx).filter(|_| !self.model.dragging());
        if let (Some(ask @ (Reveal::Nearest | Reveal::Written | Reveal::Start)), Some(caret)) =
            (reveal, caret)
        {
            let (line, by) = (self.size.line(Type::Prose), place - drawn);
            let over = column.top() - (caret.top() - line + by);
            // The words that an act wrote stand clear of the result that says so.
            let bar = results::over(column, window, cx);
            let mut under = caret.bottom() + line + by - column.bottom() + bar;
            // A smaller view can still show the caret. Keep the first row in view
            // if only the spare line below the caret would have to scroll.
            if smaller && matches!(ask, Reveal::Nearest) && under <= line {
                under = px(0.);
            }
            if under > px(0.) && matches!(ask, Reveal::Written) {
                under += (writing_room(column.size.height) - line).max(px(0.));
            }
            let fits = self.origin.y - drawn + line * 2. < column.bottom();
            place += if fits && matches!(ask, Reveal::Start) {
                (-place).max(px(0.))
            } else if over > px(0.) {
                over
            } else {
                // In a low column the line itself stays in view.
                -under.clamp(px(0.), -over)
            };
        }
        let place = place.clamp(lowest, highest);
        // The layout rounds, so a rest of less than a pixel is no move.
        let far = |a: Pixels, b: Pixels| (a - b).abs() >= px(1.);
        let scroll = place.min(px(0.));
        let moves = far(scroll, offset.y) || far(place.max(px(0.)), room);
        if moves {
            self.scroll.set_offset(point(offset.x, scroll));
        }
        // Count both the scroll that layout clamped and the part we moved ourselves.
        if let Some(Reveal::Keep { from, .. }) = &mut reveal {
            let now = if moves { place } else { offset.y + room };
            if let Some((point, _)) = &mut self.last_click {
                point.y -= now - *from;
            }
            *from = now;
        }
        if self.refit {
            self.reveal = reveal;
        }
        let (line, typed) = self.line_in_use(typing, place - drawn, cx);
        let (of, left) = (target(&self.model), self.scroll.offset().y);
        if let Some(page) = &mut self.page {
            (page.place, page.left, page.lowest) = (place, left, scrolls_to);
            page.held = Some(Held {
                of,
                start: page.start,
                line: line.map(|(at, y)| (at, y - drawn)),
                typed,
                reads: page.start + place < column.top(),
            });
            return moves || page.view != column.size;
        }
        moves
    }
}
