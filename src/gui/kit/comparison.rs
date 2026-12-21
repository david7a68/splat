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
    App, ElementId, IntoElement, ListAlignment, ListOffset, ListState, ParentElement, Pixels,
    RenderOnce, SharedString, Styled, Window, div, prelude::*, px,
};
use splat_content_ui::note_editor::history::BodyRevision;
use std::rc::Rc;
use std::sync::Arc;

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

#[derive(IntoElement)]
pub struct DraftComparison {
    id: ElementId,
    texts: [SharedString; 2],
    headings: [SharedString; 2],
    source: bool,
    compare: fn([&str; 2]) -> Aligned,
}

impl DraftComparison {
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

    pub fn compare_with(mut self, compare: fn([&str; 2]) -> Aligned) -> Self {
        self.compare = compare;
        self
    }

    properties! { source, }

    pub fn headings(
        mut self,
        draft: impl Into<SharedString>,
        disk: impl Into<SharedString>,
    ) -> Self {
        self.headings = [draft.into(), disk.into()];
        self
    }
}

struct Kept {
    compare: fn([&str; 2]) -> Aligned,
    texts: [SharedString; 2],
    aligned: Rc<Aligned>,
    list: ListState,
    current: Option<usize>,
    summary: SharedString,
    copied: Option<Copied<(usize, usize)>>,
    room: Option<gpui::Size<Pixels>>,
}

impl Kept {
    fn of(texts: [SharedString; 2], compare: fn([&str; 2]) -> Aligned) -> Self {
        let aligned = Rc::new(compare([texts[0].as_ref(), texts[1].as_ref()]));
        let list = ListState::new(aligned.rows.len(), ListAlignment::Top, px(200.0)).measure_all();
        let current = aligned.groups.first().copied();
        Self {
            texts,
            compare,
            current,
            summary: aligned.summary_at(current.unwrap_or_default()).into(),
            copied: None,
            aligned,
            list,
            room: None,
        }
    }

    fn show_change(&mut self, current: Option<usize>) {
        self.current = current;
        self.summary = self.aligned.summary_at(current.unwrap_or_default()).into();
        self.room = None;
    }
}

fn change_text(aligned: &Aligned, start: usize, side: usize) -> String {
    aligned.rows[start..]
        .iter()
        .take_while(|row| row.differs)
        .filter_map(|row| row.sides[side].as_deref())
        .collect::<Vec<_>>()
        .join("\n")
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
            let room = kept.list.viewport_bounds().size;
            if kept.room.replace(room) != Some(room) {
                kept.list.scroll_to(ListOffset {
                    item_ix: kept.current.unwrap_or(0),
                    offset_in_item: Pixels::ZERO,
                });
            }
        });
        let ty = if self.source { Type::Mono } else { Type::Prose };
        let kept = state.read(cx);
        let aligned = &kept.aligned;
        let summary = kept.summary.clone();
        let current = kept.current;
        let copied = kept.copied.as_ref().and_then(Copied::owner).copied();
        let child = |name: &'static str| ElementId::from((self.id.clone(), name));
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
                        let groups = &kept.aligned.groups;
                        let step = if back { groups.len() - 1 } else { 1 };
                        kept.show_change(groups.get((at + step) % groups.len()).copied());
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
        let body =
            super::virtual_list::measured_column(child("rows"), &kept.list, move |at, _, _| {
                row(&rows, at, current, ty)
            });
        v_flex()
            .size_full()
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

fn row(aligned: &Aligned, at: usize, current: Option<usize>, ty: Type) -> gpui::AnyElement {
    let c = colors();
    let row = &aligned.rows[at];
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
                    .child(div().absolute().inset_0().bg(gpui::pattern_slash(
                        c.rule,
                        HAIRLINE_WIDTH.into(),
                        S.into(),
                    ))),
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
