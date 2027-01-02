use crate::gui::theme::{
    HAIRLINE_WIDTH, L, RADIUS_LAYER, S, TOOLTIP_WIDTH, Type, TypeExt, TypeFace, XS, colors,
};
use gpui::{
    AnyElement, AnyView, App, AppContext, Bounds, Context, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};
use std::cell::Cell;
use std::rc::Rc;

type Visible = Rc<Cell<Bounds<Pixels>>>;

#[derive(Clone, Copy, Default)]
struct PickerAnchor {
    row: Bounds<Pixels>,
    frame: Option<Bounds<Pixels>>,
}

fn measure_choice(at: Rc<Cell<PickerAnchor>>) -> impl IntoElement {
    super::on_prepaint(move |bounds, window, cx| {
        at.set(PickerAnchor {
            row: bounds.intersect(&window.content_mask().bounds),
            frame: super::layer::of(window, cx).line_frame,
        });
    })
}

#[derive(Clone)]
enum Place {
    Pointer,
    Control(Visible),
    Picker(Rc<Cell<PickerAnchor>>, Option<Pixels>),
    Above(Visible),
    Line(Bounds<Pixels>),
}

impl Place {
    fn show(&self, words: SharedString, y: Pixels) -> gpui::Div {
        let tip = tip_box(words);
        let area = match self {
            Self::Pointer => return tip,
            Self::Control(at) => at.get(),
            Self::Picker(at, after) => {
                let PickerAnchor { row, frame } = at.get();
                let (room, after) = (beside(row), *after);
                if room.is_some() || after.is_some() || frame.is_some() {
                    // A hover can be on the cut label itself. Use the same place for its
                    // hint, the enclosing row's hint and the keyboard hint.
                    return div().child(
                        gpui::canvas(
                            move |_, window, cx| {
                                use gpui::AvailableSpace::MaxContent;
                                let mut tip = tip.into_any_element();
                                let size = tip.layout_as_root(
                                    gpui::size(MaxContent, MaxContent),
                                    window,
                                    cx,
                                );
                                let viewport = window.viewport_size();
                                let end = viewport.height - S - size.height;
                                let down = row.bottom() + XS;
                                let x = row.left().min(viewport.width - S - size.width).max(S);
                                let outside =
                                    frame.and_then(|frame| outside_picker(frame, size, x, window));
                                let position = if room.is_none()
                                    && let Some(point) = outside
                                {
                                    point
                                } else if let Some(after) = after
                                    && down + after <= end
                                {
                                    gpui::point(x, down + after)
                                } else if let Some(room) = room {
                                    room.position(size, window)
                                } else if down <= end {
                                    gpui::point(x, down)
                                } else {
                                    gpui::point(x, (row.top() - XS - size.height).max(S))
                                };
                                tip.prepaint_at(position, window, cx);
                                tip
                            },
                            |_, mut tip, window, cx| tip.paint(window, cx),
                        )
                        .absolute()
                        .size_0(),
                    );
                }
                row
            }
            Self::Line(line) => *line,
            Self::Above(at) => {
                let rise = y - at.get().top() + XS;
                let tip = div().absolute().left_0().bottom(rise).child(tip);
                return div().w(TOOLTIP_WIDTH).child(tip);
            }
        };
        // GPUI counts both gaps when it decides to flip above the pointer.
        // Keep the gap outside so the tip fits below a button or between paragraphs.
        div()
            .pt(area.bottom() - y + XS)
            .pb(y - area.top() + XS)
            .child(tip.py_0())
    }
}

/// The viewport can show only part of a long list. Clear its actual frame,
/// including any instructions that follow the last visible choice.
pub(super) fn outside_picker(
    frame: Bounds<Pixels>,
    size: gpui::Size<Pixels>,
    x: Pixels,
    window: &Window,
) -> Option<gpui::Point<Pixels>> {
    let down = frame.bottom() + XS;
    let up = frame.top() - XS - size.height;
    let view = window.viewport_size();
    if down + size.height <= view.height - S {
        Some(gpui::point(x.round(), down.round()))
    } else if up >= S {
        Some(gpui::point(x.round(), up.round()))
    } else if frame.right() + L + size.width <= view.width - S {
        Some(Beside::Right(frame).position(size, window))
    } else {
        None
    }
}

/// Put a hint on the left when it fits there. A pane can also have room on its right.
pub(super) enum Beside {
    Left(Bounds<Pixels>),
    Right(Bounds<Pixels>),
}

pub(super) fn beside(row: Bounds<Pixels>) -> Option<Beside> {
    (row.left() >= S + TOOLTIP_WIDTH + L).then_some(Beside::Left(row))
}

pub(super) fn beside_pane(
    mut row: Bounds<Pixels>,
    room: Bounds<Pixels>,
    window: &Window,
) -> Option<Beside> {
    row.origin.x = room.left();
    row.size.width = room.size.width;
    beside(row).or_else(|| {
        let space = window.viewport_size().width - row.right();
        (space >= S + TOOLTIP_WIDTH + L).then_some(Beside::Right(row))
    })
}

impl Beside {
    pub(super) fn position(
        &self,
        size: gpui::Size<Pixels>,
        window: &Window,
    ) -> gpui::Point<Pixels> {
        let (x, top) = match self {
            Self::Left(row) => (row.left() - L - size.width, row.top()),
            Self::Right(row) => (row.right() + L, row.top()),
        };
        let last = window.viewport_size().height - S - size.height;
        let y = top.min(last).max(S);
        gpui::point(x.round(), y.round())
    }
}

struct Tip {
    hint: Around,
    y: Pixels,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.hint.place.show(self.hint.words.clone(), self.y)
    }
}

pub fn tip_box(words: SharedString) -> gpui::Div {
    let c = colors();
    let tip = div()
        .max_w(TOOLTIP_WIDTH)
        .px(S)
        .py(XS)
        .bg(c.raised)
        .border(HAIRLINE_WIDTH)
        .border_color(c.rule)
        .rounded(RADIUS_LAYER)
        .ty(Type::Small)
        .text_color(c.text);
    #[cfg(feature = "test-support")]
    let (tip, words) = {
        let tip = super::shown_text(tip, &words);
        let text = gpui::StyledText::new(words);
        (super::drawn_text(tip, &text), text)
    };
    tip.child(words)
}

/// A tip that shows without the pointer.
pub fn anchored(id: impl Into<gpui::ElementId>, words: SharedString) -> gpui::Div {
    anchored_named(id, words, "")
}

pub fn anchored_named(
    id: impl Into<gpui::ElementId>,
    words: impl Into<SharedString>,
    name: impl Into<SharedString>,
) -> gpui::Div {
    anchored_at(id, words, name, super::layer::Side::Below)
}

pub(super) fn anchored_at(
    id: impl Into<gpui::ElementId>,
    words: impl Into<SharedString>,
    name: impl Into<SharedString>,
    side: super::layer::Side,
) -> gpui::Div {
    let (words, name) = (words.into(), name.into());
    super::layer::passive_at(&id.into(), side, move |width, _| {
        let tip = wrapped(words, width);
        tip.when(!name.is_empty(), |tip| super::target(tip, name))
            .into_any_element()
    })
}

/// A tip that takes the press on itself. What it covers does not get it.
pub fn pressable(
    id: gpui::ElementId,
    words: SharedString,
    name: &'static str,
    press: impl Fn(&mut Window) + 'static,
) -> gpui::Div {
    super::layer::passive(&id, move |width, _| {
        let tip = wrapped(words, width).block_mouse_except_scroll();
        let tip = tip.on_any_mouse_down(move |_, window, _| press(window));
        super::target(tip, name).into_any_element()
    })
}

fn wrapped(words: SharedString, width: Pixels) -> gpui::Div {
    let tip = tip_box(words).max_w(width.min(TOOLTIP_WIDTH));
    tip.whitespace_normal()
}

fn title_lines(height: Pixels) -> usize {
    let room = height - (XS + HAIRLINE_WIDTH) * 2.;
    (room / Type::Small.line_px()).max(1.) as usize
}

/// The hint of the innermost control or row that heard the last move of the pointer. Cut words
/// share its place.
#[derive(Clone)]
pub(super) struct Around {
    words: SharedString,
    place: Place,
}

impl Around {
    fn build(self) -> impl Fn(&mut Window, &mut App) -> AnyView {
        move |window, cx| {
            let y = window.mouse_position().y;
            cx.new(|_| Tip {
                hint: self.clone(),
                y,
            })
            .into()
        }
    }
}

fn hinted<T: StatefulInteractiveElement>(element: T, words: SharedString, place: Place) -> T {
    let shown = Around { words, place };
    let around = shown.clone();
    element
        .on_mouse_move(move |_, window, cx| {
            // The innermost one hears the pointer first.
            let hint = &mut super::layer::of(window, cx).hint;
            hint.get_or_insert_with(|| around.clone());
        })
        .tooltip(shown.build())
}

/// Each move of the pointer starts with no hint, also a move to the same place.
pub fn forget_on_move() -> impl IntoElement {
    super::on_paint(|_, window, _| {
        window.on_mouse_event(|_: &gpui::MouseMoveEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Capture {
                super::layer::of(window, cx).hint = None;
            }
        });
    })
}

/// The rows of one list in this frame. A short list can leave room below
/// its last match. A long list contributes only the part in view.
#[derive(Default)]
pub struct ChoiceBounds(Rc<Cell<PickerAnchor>>);

impl ChoiceBounds {
    pub fn row(&self, row: gpui::Div) -> gpui::Div {
        let area = self.0.clone();
        row.relative()
            .child(super::on_prepaint(move |bounds, window, _| {
                let visible = bounds.intersect(&window.content_mask().bounds);
                if visible.size.height > Pixels::ZERO {
                    let previous = area.get().row;
                    let row = if previous.size.height > Pixels::ZERO {
                        previous.union(&visible)
                    } else {
                        visible
                    };
                    area.set(PickerAnchor { row, frame: None });
                }
            }))
    }

    pub(super) fn hint(&self, words: SharedString) -> Rc<ChoiceHint> {
        Rc::new(ChoiceHint {
            words,
            row: self.0.clone(),
            after: Some(Pixels::ZERO),
            cut: Cell::new(false),
        })
    }
}

/// All labels of one choice report to the same hint during prepaint. The passive
/// layer runs after the labels, when we know whether any of them lost words.
pub(super) struct ChoiceHint {
    words: SharedString,
    row: Rc<Cell<PickerAnchor>>,
    /// For a title above or beside facts, leave these other rows in view too.
    after: Option<Pixels>,
    cut: Cell<bool>,
}

impl ChoiceHint {
    pub(super) fn new(words: SharedString, after: Option<Pixels>) -> Rc<Self> {
        Rc::new(Self {
            words,
            row: Rc::default(),
            after,
            cut: Cell::new(false),
        })
    }

    pub(super) fn anchor(
        self: Rc<Self>,
        keyboard: Option<(gpui::ElementId, super::layer::Side)>,
    ) -> gpui::Div {
        let measure = measure_choice(self.row.clone());
        let hint = keyboard.map(|(id, side)| {
            super::layer::passive_at(&id, side, move |width, height| {
                if self.cut.get() {
                    wrapped(self.words.clone(), width)
                        .when(self.after.is_some(), |tip| {
                            tip.line_clamp(title_lines(height))
                        })
                        .into_any_element()
                } else {
                    div().into_any_element()
                }
            })
        });
        div().absolute().inset_0().child(measure).children(hint)
    }
}

/// The whole of words that were drawn with `…`. `Label` puts it over them, so no page has to.
pub(super) fn whole_words(
    words: SharedString,
    at: Bounds<Pixels>,
    choice: Option<&ChoiceHint>,
) -> AnyElement {
    // Equal words can be cut twice in one row, so the place is the name.
    let id = format!("whole-words-{:?}", at.origin);
    let place = div().id(SharedString::from(id)).size_full();
    let picker = choice.map(|choice| {
        choice.cut.set(true);
        Place::Picker(choice.row.clone(), choice.after)
    });
    let words = choice.map_or(words, |choice| choice.words.clone());
    place
        .tooltip(move |window, cx| {
            let words = words.clone();
            let whole = |_: &mut Context<Whole>| Whole {
                words,
                picker: picker.clone(),
                y: window.mouse_position().y,
                selects: false,
            };
            cx.new(whole).into()
        })
        .into_any_element()
}

struct Whole {
    words: SharedString,
    picker: Option<Place>,
    y: Pixels,
    /// It came during a selection, which it would cover. It stays away until the pointer comes back.
    selects: bool,
}

impl Render for Whole {
    /// GPUI shows the innermost hint alone, and the outer one can come a moment later.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.selects |= super::markdown::select::held(window, cx);
        if self.selects || super::link_card::is_shown(window, cx) {
            return div();
        }
        if let Some(place) = &self.picker {
            return place.show(self.words.clone(), self.y);
        }
        let Some(around) = &super::layer::of(window, cx).hint else {
            return tip_box(self.words.clone());
        };
        // An icon can stand before a note, and `…` before the part of a line that a search found.
        let bare = self.words.trim_matches(|c: char| !c.is_alphanumeric());
        let words = if around.words.contains(bare) {
            around.words.clone()
        } else {
            format!("{}\n{}", self.words, around.words).into()
        };
        around.place.show(words, self.y)
    }
}

type Control = gpui::Stateful<gpui::Div>;

fn visible_part(element: Control) -> (Control, Visible) {
    let at = Visible::default();
    let drawn = at.clone();
    let shown = super::on_prepaint(move |bounds, window, _| {
        drawn.set(bounds.intersect(&window.content_mask().bounds));
    });
    (element.relative().child(shown), at)
}

/// Keep the visible part of the button clear on either side of the pointer.
pub(super) fn on_control(element: Control, words: SharedString) -> Control {
    let (element, at) = visible_part(element);
    hinted(element, words, Place::Control(at))
}

pub(super) fn picker_row(element: Control, words: SharedString) -> Control {
    let at = Rc::<Cell<PickerAnchor>>::default();
    let element = element.relative().child(measure_choice(at.clone()));
    hinted(element, words, Place::Picker(at, None))
}

/// Keep both the element and the words below it in view.
pub fn above(element: Control, words: impl Into<SharedString>) -> Control {
    let (element, at) = visible_part(element);
    hinted(element, words.into(), Place::Above(at))
}

pub fn line_tip(
    words: SharedString,
    line: Bounds<Pixels>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    Around {
        words,
        place: Place::Line(line),
    }
    .build()
}

pub trait WithTooltip: StatefulInteractiveElement + Sized {
    fn with_tooltip(self, words: impl Into<SharedString>) -> Self {
        hinted(self, words.into(), Place::Pointer)
    }
}

impl<T: StatefulInteractiveElement> WithTooltip for T {}
