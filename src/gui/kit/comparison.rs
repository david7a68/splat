//! Compare aligned text and copy one group of changed lines from either side.
//! Previous and Next wrap. The selected group owns the count, accent and clipboard actions.
//!
//! The alignment (`design::aligned`) is kept under the part's id and made
//! again only when either text changes; the rows are a measured virtual list, so a long note
//! costs a frame no more than a short one.
use super::WithTooltip as _;
use super::text::{label, text};
use super::{Button, Copied, IconButton};
use crate::design::{Aligned, aligned};
use crate::gui::icons;
use crate::gui::kit::{flex_row, v_flex};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, M, READER_MEASURE, S, SCROLL_BAR_WIDTH, Type, XS, colors,
};
use gpui::{
    App, Bounds, ElementId, IntoElement, ListAlignment, ListOffset, ListState, ParentElement,
    PathBuilder, Pixels, RenderOnce, SharedString, Styled, Window, div, point, prelude::*, px,
};
use splat_content_ui::note_editor::history::BodyRevision;
use std::rc::Rc;
use std::sync::Arc;

/// The snapshot requested in one editor. A new disk revision ends the comparison.
/// Typing keeps the snapshot in view without realigning two documents on every key.
#[derive(Default)]
pub struct Review(Option<Compared>);

pub struct Compared {
    seen_at: u64,
    shown_at: BodyRevision,
    pub draft: Arc<str>,
    pub max_height: Pixels,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    Show,
    Refresh,
    Hide,
}

impl Review {
    pub fn shown(&self, seen_at: u64) -> Option<&Compared> {
        self.0.as_ref().filter(|view| view.seen_at == seen_at)
    }

    pub fn action(&self, seen_at: u64, revision: BodyRevision) -> Compare {
        match self.shown(seen_at) {
            None => Compare::Show,
            Some(view) if view.shown_at != revision => Compare::Refresh,
            Some(_) => Compare::Hide,
        }
    }
}

impl Compare {
    pub fn button(self, id: impl Into<ElementId>) -> Button {
        let words = match self {
            Self::Show => "Compare changes",
            Self::Refresh => "Refresh comparison",
            Self::Hide => "Hide comparison",
        };
        Button::quiet(id, words).density(Density::Read)
    }

    /// Leave enough context around a short change without taking half the screen.
    pub fn apply(
        self,
        seen_at: u64,
        shown_at: BodyRevision,
        draft: Arc<str>,
        disk: &str,
    ) -> Review {
        if self == Self::Hide {
            return Review::default();
        }
        let lines = draft.lines().count().max(disk.lines().count());
        let first = draft
            .lines()
            .zip(disk.lines())
            .take_while(|(a, b)| a == b)
            .count();
        let last = draft
            .lines()
            .rev()
            .zip(disk.lines().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let changed = lines.saturating_sub(first + last);
        Review(Some(Compared {
            seen_at,
            shown_at,
            draft,
            max_height: Type::Prose.line_px() * (changed + 8) as f32,
        }))
    }
}

/// The draft and the file now, side by side.
///
/// ```ignore
/// kit::DraftComparison::new(("note-conflict", note.id), &draft, &disk)
/// ```
#[derive(IntoElement)]
pub struct DraftComparison {
    id: ElementId,
    texts: [SharedString; 2],
    headings: [SharedString; 2],
    source: bool,
    compare: fn([&str; 2]) -> Aligned,
}

impl DraftComparison {
    /// `draft` is the DM's words, `disk` the file's now. Its state is kept under `id`: give it
    /// the identity of what it compares.
    pub fn new(
        id: impl Into<ElementId>,
        draft: impl Into<SharedString>,
        disk: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            texts: [draft.into(), disk.into()],
            headings: ["Your draft".into(), "In the file now".into()],
            source: false,
            compare: aligned,
        }
    }

    /// A domain comparison may recognise alternate spellings of one reference.
    pub fn compare_with(mut self, compare: fn([&str; 2]) -> Aligned) -> Self {
        self.compare = compare;
        self
    }

    /// Markdown source in `Mono` (a repair, an entry's source), not the note's prose.
    pub fn source(mut self) -> Self {
        self.source = true;
        self
    }

    /// The two columns' headings (default `Your draft`, `In the file now`).
    pub fn headings(
        mut self,
        draft: impl Into<SharedString>,
        disk: impl Into<SharedString>,
    ) -> Self {
        self.headings = [draft.into(), disk.into()];
        self
    }
}

/// What the part keeps between frames.
struct Kept {
    compare: fn([&str; 2]) -> Aligned,
    /// The texts the alignment was made for.
    texts: [SharedString; 2],
    aligned: Rc<Aligned>,
    list: ListState,
    /// The change shown (a row), and whether the list still has to scroll to it.
    current: Option<usize>,
    summary: SharedString,
    copied: Option<Copied<(usize, usize)>>,
    scroll: bool,
    /// The list's room in the last frame: a new room shows the change again.
    room: Option<gpui::Size<Pixels>>,
}

impl Kept {
    fn of(texts: [SharedString; 2], compare: fn([&str; 2]) -> Aligned) -> Self {
        let aligned = Rc::new(compare([texts[0].as_ref(), texts[1].as_ref()]));
        // One row more than the texts: the room after them (`row`), so the last change can come
        // to the top's third as the first does.
        let list =
            ListState::new(aligned.rows.len() + 1, ListAlignment::Top, px(200.0)).measure_all();
        let current = aligned.groups.first().copied();
        Self {
            texts,
            compare,
            current,
            summary: summary(&aligned, current).into(),
            copied: None,
            aligned,
            list,
            scroll: true,
            room: None,
        }
    }

    fn show_change(&mut self, current: Option<usize>) {
        self.current = current;
        self.summary = summary(&self.aligned, current).into();
        self.scroll = true;
    }
}

/// Navigation uses the same group boundaries as the counter and the copy buttons.
fn next_change(groups: &[usize], current: Option<usize>, back: bool) -> Option<usize> {
    let at = groups.binary_search(&current?).ok()?;
    let step = if back { groups.len() - 1 } else { 1 };
    Some(groups[(at + step) % groups.len()])
}

fn change_text(aligned: &Aligned, start: usize, side: usize) -> String {
    aligned.rows[start..]
        .iter()
        .take_while(|row| row.differs)
        .filter_map(|row| row.sides[side].as_deref())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The count, and the heading the change is under (the last `#` line of the draft's side at or
/// above it), in one sentence.
fn summary(aligned: &Aligned, current: Option<usize>) -> String {
    aligned.summary_at(current.unwrap_or(0))
}

impl RenderOnce for DraftComparison {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let texts = self.texts.clone();
        let state =
            window.use_keyed_state(self.id.clone(), cx, |_, _| Kept::of(texts, self.compare));
        state.update(cx, |kept, _| {
            if kept.texts != self.texts || !std::ptr::fn_addr_eq(kept.compare, self.compare) {
                let current = kept.current;
                *kept = Kept::of(self.texts.clone(), self.compare);
                // The same change stays shown while it still is one.
                if current.is_some_and(|line| kept.aligned.groups.binary_search(&line).is_ok()) {
                    kept.show_change(current);
                }
            }
        });
        let (aligned, list, summary) = {
            let kept = state.read(cx);
            (
                kept.aligned.clone(),
                kept.list.clone(),
                kept.summary.clone(),
            )
        };
        // Keep two rows of context only when there is room for the change below them.
        let ty = if self.source { Type::Mono } else { Type::Prose };
        let room = list.viewport_bounds().size;
        state.update(cx, |kept, _| {
            if kept.room != Some(room) {
                kept.room = Some(room);
                kept.scroll = true;
            }
            if std::mem::take(&mut kept.scroll) {
                let context = if room.height < ty.line_px() * 5.0 {
                    0
                } else {
                    2
                };
                let item_ix = kept.current.map_or(0, |line| line.saturating_sub(context));
                kept.list.scroll_to(ListOffset {
                    item_ix,
                    offset_in_item: px(0.0),
                });
            }
        });
        let kept = state.read(cx);
        let current = kept.current;
        let copied = kept.copied.as_ref().and_then(Copied::owner).copied();
        let child = |name: &'static str| {
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), name.into())
        };
        let mut line = flex_row().gap(S).min_h(Density::Read.control());
        if let Some(start) = current
            && aligned.groups.len() > 1
            && let Ok(at) = aligned.groups.binary_search(&start)
        {
            let step = |back| {
                let state = state.clone();
                let (id, icon, name) = if back {
                    ("previous", icons::PREVIOUS, "Previous difference")
                } else {
                    ("next", icons::NEXT, "Next difference")
                };
                IconButton::new(child(id), icon, name).on_click(move |_, _, cx| {
                    state.update(cx, |kept, cx| {
                        kept.show_change(next_change(&kept.aligned.groups, kept.current, back));
                        cx.notify();
                    });
                })
            };
            line = line
                .child(step(true))
                .child(super::secondary_text(format!(
                    "Change {} of {}",
                    at + 1,
                    aligned.groups.len()
                )))
                .child(step(false));
        }
        let line = line.child(super::target(
            super::secondary_text(summary.clone())
                .truncate()
                .flex_1()
                .min_w_0()
                .id(child("summary"))
                .with_tooltip(summary.clone()),
            summary,
        ));
        let mut headings = flex_row().gap(S).pr(SCROLL_BAR_WIDTH);
        for (side, heading) in self.headings.into_iter().enumerate() {
            let mut column = flex_row().flex_1().min_w_0().gap(XS).child(super::target(
                label(heading.clone(), 0).flex_1().min_w_0(),
                heading.clone(),
            ));
            if let Some(start) = current
                && aligned.rows[start].sides[side].is_some()
            {
                let rows = aligned.clone();
                let state = state.clone();
                let done = copied == Some((start, side));
                column = column.child(
                    IconButton::new(
                        child(if side == 0 { "copy-draft" } else { "copy-disk" }),
                        if done { icons::OK } else { icons::COPY },
                        format!("Copy change · {heading}"),
                    )
                    .on_click(move |_, window, cx| {
                        let receipt = Copied::write(
                            (start, side),
                            change_text(&rows, start, side),
                            window,
                            cx,
                        );
                        state.update(cx, |kept, _| kept.copied = Some(receipt));
                    }),
                );
            }
            headings = headings.child(column);
        }
        let rows = aligned.clone();
        // The room after the rows: prose keeps three lines of the texts in view at the end;
        // source, one line.
        let after = if self.source {
            ty.line_px()
        } else {
            (room.height - ty.line_px() * 3.0).max(px(0.0))
        };
        let body = super::virtual_list::measured_column(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "rows".into()),
            &list,
            move |at, _, _| row(&rows, at, current, ty, after),
        );
        v_flex()
            .size_full()
            // Keep matching prose lines close enough to compare. Each side
            // gets one reading width plus its cell padding. Source uses the pane.
            .when(!self.source, |view| {
                let column = READER_MEASURE + M + XS;
                view.max_w(column * 2.0 + S + SCROLL_BAR_WIDTH)
            })
            .gap(XS)
            .child(line)
            .child(headings)
            .child(div().flex_1().min_h_0().child(body))
    }
}

/// One aligned row: the two sides, each on the selection fill with an accent edge when they
/// differ, a missing line hatched.
fn row(
    aligned: &Aligned,
    at: usize,
    current: Option<usize>,
    ty: Type,
    after: Pixels,
) -> gpui::AnyElement {
    let c = colors();
    let Some(row) = aligned.rows.get(at) else {
        return div().h(after).into_any_element();
    };
    let differs = row.differs;
    let cell = |side: usize| {
        let cell = div()
            .flex_1()
            .min_w_0()
            .min_h(ty.line_px())
            .bg(if differs { c.selected } else { c.page })
            .when(current == Some(at), |cell| {
                cell.border_l(HAIRLINE_WIDTH).border_color(c.accent)
            })
            .pl(M)
            .pr(XS);
        match &row.sides[side] {
            Some(words) => cell
                .child(text(ty, c.text, words.clone()))
                .into_any_element(),
            None => super::target(
                cell.id(("comparison-no-line", (at * 2 + side) as u64))
                    .relative()
                    .role(gpui::Role::Label)
                    .aria_label("No line")
                    .with_tooltip("No line")
                    .child(hatch()),
                "No line",
            )
            .into_any_element(),
        }
    };
    super::flex_row()
        .w_full()
        .items_stretch()
        .gap(S)
        .child(cell(0))
        .child(cell(1))
        .into_any_element()
}

/// A missing line's hatch: rule-coloured diagonals `S` apart across the cell.
fn hatch() -> impl IntoElement {
    super::on_paint(|bounds: Bounds<Pixels>, window, _| {
        let height = bounds.size.height;
        let mut x = bounds.left() - height;
        while x < bounds.right() {
            let mut path = PathBuilder::stroke(HAIRLINE_WIDTH);
            path.move_to(point(x, bounds.bottom()));
            path.line_to(point(x + height, bounds.top()));
            if let Ok(path) = path.build() {
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    window.paint_path(path, colors().rule);
                });
            }
            x += S;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_change_moves_through_the_groups_and_wraps() {
        let groups = [1, 4, 9];
        assert_eq!(next_change(&groups, Some(1), false), Some(4));
        assert_eq!(next_change(&groups, Some(4), false), Some(9));
        assert_eq!(
            next_change(&groups, Some(9), false),
            Some(1),
            "after the last, the first"
        );
        assert_eq!(next_change(&[], None, false), None);
        assert_eq!(next_change(&groups, Some(1), true), Some(9));
        assert_eq!(next_change(&groups, Some(9), true), Some(4));
        let changes = aligned([
            "# Watch
one
two
# Watch
three",
            "# Watch
first
second
# Watch
last",
        ]);
        assert_eq!(changes.groups, [1, 4]);
        assert_eq!(
            change_text(&changes, 1, 0),
            "one
two"
        );
        assert_eq!(change_text(&changes, 4, 1), "last");
    }

    #[test]
    fn the_summary_names_the_heading_above_the_change() {
        let aligned = aligned([
            "# Rook\nold\n## Tonight\nsame\nmine",
            "# Rook\nnew\n## Tonight\nsame\ntheirs",
        ]);
        assert_eq!(aligned.groups, vec![1, 4]);
        assert_eq!(
            summary(&aligned, Some(1)),
            "2 lines differ · Under the heading “Rook”"
        );
        assert_eq!(
            summary(&aligned, Some(4)),
            "2 lines differ · Under the heading “Tonight”"
        );
        assert_eq!(
            summary(&crate::design::aligned(["a", "a"]), None),
            "No lines differ"
        );
    }
}
