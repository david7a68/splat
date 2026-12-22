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
        let (mine, theirs) = (draft.lines(), disk.lines());
        let lines = mine.clone().count().max(theirs.clone().count());
        let first = mine.clone().zip(theirs.clone());
        let first = first.take_while(|(a, b)| a == b).count();
        let last = mine.rev().zip(theirs.rev());
        let last = last.take_while(|(a, b)| a == b).count();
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
            source: false,
            compare: aligned,
        }
    }

    properties! { source, compare(fn([&str; 2]) -> Aligned), }
}

struct Kept {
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
        let mut kept = Self {
            texts,
            list,
            current: None,
            summary: SharedString::default(),
            copied: None,
            room: None,
            aligned,
        };
        kept.show_change(kept.aligned.groups.first().copied());
        kept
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
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            Kept::of(self.texts.clone(), self.compare)
        });
        state.update(cx, |kept, _| {
            if kept.texts != self.texts {
                let current = kept.current;
                *kept = Kept::of(self.texts, self.compare);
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
            let count = aligned.groups.len();
            let step = |id, icon, name, by| {
                let state = state.clone();
                IconButton::new(child(id), icon, name).on_click(move |_, _, cx| {
                    state.update(cx, |kept, cx| {
                        kept.show_change(Some(kept.aligned.groups[(at + by) % count]));
                        cx.notify();
                    });
                })
            };
            let (previous, next) = (icons::PREVIOUS, icons::NEXT);
            line = line
                .child(step("previous", previous, "Previous difference", count - 1))
                .child(super::secondary_text(format!(
                    "Change {} of {count}",
                    at + 1
                )))
                .child(step("next", next, "Next difference", 1));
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
        for (side, heading) in ["Your draft", "In the file now"].into_iter().enumerate() {
            let words = label(heading, 0).flex_1().min_w_0();
            let mut column = flex_row().flex_1().min_w_0().gap(XS);
            column = column.child(super::target(words, heading));
            if let Some(start) = current
                && aligned.rows[start].sides[side].is_some()
            {
                let state = state.clone();
                let id = child(["copy-draft", "copy-disk"][side]);
                let done = copied == Some((start, side));
                let icon = if done { icons::OK } else { icons::COPY };
                let copy = IconButton::new(id, icon, format!("Copy change · {heading}"));
                column = column.child(copy.on_click(move |_, window, cx| {
                    let text = change_text(&state.read(cx).aligned, start, side);
                    let receipt = Copied::write((start, side), text, window, cx);
                    state.update(cx, |kept, _| kept.copied = Some(receipt));
                }));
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
        let Some(words) = &row.sides[side] else {
            let slashes = gpui::pattern_slash(c.rule, HAIRLINE_WIDTH.into(), S.into());
            let cell = cell
                .id(("comparison-no-line", (at * 2 + side) as u64))
                .relative()
                .with_tooltip("No line")
                .child(div().absolute().inset_0().bg(slashes));
            let cell = super::named_target(cell, gpui::Role::Label, "No line");
            return cell.into_any_element();
        };
        cell.child(text(ty, c.text, words.clone()))
            .into_any_element()
    };
    super::flex_row()
        .w_full()
        .items_stretch()
        .gap(S)
        .child(cell(0))
        .child(cell(1))
        .into_any_element()
}
