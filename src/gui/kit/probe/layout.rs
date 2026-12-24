use gpui::{Bounds, Pixels, TextAlign, TextLayout, Window, px};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::Mutex;

#[derive(serde::Serialize)]
pub(crate) struct Finding {
    kind: &'static str,
    pub(crate) name: String,
    bounds: [f32; 4],
    room: [f32; 4],
}

thread_local! {
    static REVIEW: RefCell<Option<Vec<Finding>>> = const { RefCell::new(None) };
    static MENU: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    static WORDS: RefCell<Option<Vec<Drawn>>> = const { RefCell::new(None) };
    /// The columns whose last row can scroll clear of the result bar.
    static ROOMY: RefCell<Vec<Bounds<Pixels>>> = const { RefCell::new(Vec::new()) };
    /// The raised surfaces, in the order that the frame draws them.
    static SURFACES: RefCell<Vec<Surface>> = const { RefCell::new(Vec::new()) };
}

type Drawn = (String, Bounds<Pixels>);

#[derive(Clone, Copy)]
struct Surface {
    whole: Bounds<Pixels>,
    /// The box that cuts it. A column that holds the surface has this box, or holds it too.
    view: Bounds<Pixels>,
}

impl Surface {
    /// The part that shows. The rest covers nothing.
    fn seen(&self) -> Bounds<Pixels> {
        self.whole.intersect(&self.view)
    }
}

/// The words of each label that `draw` paints in view, as they are drawn: cut words end with `…`.
pub(crate) fn drawn_words(draw: impl FnOnce()) -> Vec<Drawn> {
    WORDS.set(Some(Vec::new()));
    draw();
    WORDS.take().unwrap_or_default()
}

pub(crate) fn begin() {
    REVIEW.set(Some(Vec::new()));
}

#[track_caller]
pub(crate) fn reserve(name: &str) {
    static NAMES: std::sync::LazyLock<Mutex<std::collections::HashSet<String>>> =
        std::sync::LazyLock::new(Mutex::default);
    let first = NAMES.lock().unwrap().insert(name.to_owned());
    assert!(first, "duplicate capture {name:?}");
}

/// Under a `layer`, controls lie over each other by design.
pub(crate) fn take(layer: bool) -> Vec<Finding> {
    if !layer {
        super::TARGETS.with_borrow(|parts| overlaps(parts));
    }
    REVIEW.take().expect("capture started")
}

/// The kinds that fail a test. The others are only in the report.
const CHECKED: [&str; 4] = ["cut", "bar", "overlap", "result"];

/// Each case of `capture` that `known` does not have, and each case there that is gone.
pub(crate) fn faults(capture: &str, found: &[Finding], known: &str) -> Vec<String> {
    // The name of a capture can have a space.
    let own = known
        .lines()
        .filter_map(|line| line.strip_prefix(capture)?.strip_prefix(' '));
    let mut known: BTreeSet<_> = own.collect();
    let checked = found.iter().filter(|case| CHECKED.contains(&case.kind));
    let cases: BTreeSet<_> = checked
        .map(|case| format!("{} {}", case.kind, case.name))
        .collect();
    let new = cases.iter().filter(|case| !known.remove(case.as_str()));
    let mut faults: Vec<_> = new.map(|case| format!("new: {capture} {case}")).collect();
    let gone = known.iter();
    faults.extend(gone.map(|case| format!("gone, take its line out: {capture} {case}")));
    faults
}

fn note(kind: &'static str, name: &str, bounds: Bounds<Pixels>, room: Bounds<Pixels>) {
    REVIEW.with_borrow_mut(|review| {
        if let Some(issues) = review {
            let words = name.split_whitespace().collect::<Vec<_>>().join(" ");
            issues.push(Finding {
                kind,
                name: words.chars().take(80).collect(),
                bounds: rect(bounds),
                room: rect(room),
            });
        }
    });
}

/// Cut words with no hint.
pub(crate) fn cut(words: &str, at: Bounds<Pixels>, window: &Window) {
    let room = window.content_mask().bounds;
    if at.intersects(&room) {
        note("cut", &super::as_read(words.to_owned().into()), at, room);
    }
}

/// A scroll bar that hides this much of the content of `view`.
pub(crate) fn bar(id: &gpui::ElementId, hides: gpui::Size<Pixels>, view: Bounds<Pixels>) {
    let little = |hides: Pixels| hides > px(0.) && hides <= px(16.);
    if little(hides.width) || little(hides.height) {
        note(
            "bar",
            &id.to_string(),
            Bounds::new(view.origin, view.size + hides),
            view,
        );
    }
}

pub(crate) fn roomy(column: Bounds<Pixels>) {
    ROOMY.with_borrow_mut(|columns| columns.push(column));
}

pub(super) fn surface(whole: Bounds<Pixels>, view: Bounds<Pixels>) {
    SURFACES.with_borrow_mut(|surfaces| surfaces.push(Surface { whole, view }));
}

pub(super) fn surfaces() -> usize {
    SURFACES.with_borrow(Vec::len)
}

/// Also when both end at the same edge. GPUI leaves the last edge out.
fn within(a: &Bounds<Pixels>, b: &Bounds<Pixels>) -> bool {
    let ends = a.right() <= b.right() && a.bottom() <= b.bottom();
    ends && a.left() >= b.left() && a.top() >= b.top()
}

/// A raised surface lies between the two controls and hides the lower one there.
fn hidden_below(a: &super::Target, b: &super::Target, both: Bounds<Pixels>) -> bool {
    let between = a.above.min(b.above)..a.above.max(b.above);
    SURFACES.with_borrow(|surfaces| {
        let mut between = surfaces[between].iter();
        between.any(|surface| within(&both, &surface.seen()))
    })
}

/// The raised surface that a control stands on.
fn surface_of(part: &super::Target, at: Bounds<Pixels>) -> Option<Surface> {
    SURFACES.with_borrow(|surfaces| {
        let mut before = surfaces[..part.above].iter().rev();
        before
            .find(|surface| surface.seen().contains(&at.center()))
            .copied()
    })
}

fn covers(both: Bounds<Pixels>) -> bool {
    both.size.width > px(1.) && both.size.height > px(1.)
}

/// The controls in view, each with the part that shows.
fn controls(parts: &[super::Target]) -> impl Iterator<Item = (&super::Target, Bounds<Pixels>)> {
    use gpui::Role::*;
    let controls = parts.iter().filter(|part| {
        part.role.is_some_and(|role| {
            matches!(
                role,
                Button
                    | Link
                    | CheckBox
                    | Switch
                    | ComboBox
                    | Tab
                    | TextInput
                    | ListBoxOption
                    | TreeItem
            )
        })
    });
    let shown = controls.map(|part| (part, part.bounds.intersect(&part.view)));
    shown.filter(|(_, shown)| covers(*shown))
}

/// A link or a button that a box cuts at the text edge. Its words are whole, and its ring is not.
/// The harness looks after each step, and not only at a capture.
pub(crate) fn cut_ring() -> Option<String> {
    use crate::gui::theme::{S, XS};
    super::TARGETS.with_borrow(|parts| {
        let (cut, _) = controls(parts).find(|(part, _)| {
            let past = part.view.left() - part.bounds.left();
            // A link starts `XS` before its words, and a quiet button `S`.
            matches!(part.role, Some(gpui::Role::Link | gpui::Role::Button))
                && [XS, S].iter().any(|room| (past - *room).abs() < px(0.5))
        })?;
        Some(format!(
            "{} at {:?} in {:?}",
            cut.name, cut.bounds, cut.view
        ))
    })
}

/// The controls that lie over each other in part, and the ones under the result bar that cannot
/// scroll clear of it. A control wholly over another one is not found: the kit builds some
/// controls from two.
fn overlaps(parts: &[super::Target]) {
    fn own(part: &super::Target) -> &[gpui::ElementId] {
        &part.path[..part.path.len() - 1]
    }
    let results = parts.iter().find(|part| part.name == "Window results");
    let in_results =
        |part: &super::Target| results.is_some_and(|bar| own(part).starts_with(own(bar)));
    // The DM puts the cards of a canvas where they want them, and can move it under the bar.
    let placed = gpui::ElementId::from("canvas-area");
    let controls: Vec<_> = controls(parts)
        .filter(|(part, _)| !in_results(part) && !own(part).contains(&placed))
        .collect();
    if let Some(bar) = results {
        ROOMY.with_borrow(|columns| {
            for (part, at) in &controls {
                // A surface does not move when the column behind it scrolls. One in the column does.
                // A surface that cuts its own content has its own box as `view`.
                let surface = surface_of(part, *at);
                let clear = columns.iter().any(|column| {
                    let moves = surface.is_none_or(|surface| {
                        let own_cut = within(&surface.view, &surface.whole);
                        within(column, &surface.whole) || !own_cut && within(&surface.view, column)
                    });
                    moves && column.contains(&at.center())
                });
                if !clear && covers(at.intersect(&bar.bounds)) {
                    note("result", &part.name, *at, *at);
                }
            }
        });
    }
    for (n, (a, at)) in controls.iter().enumerate() {
        for (b, beside) in &controls[n + 1..] {
            let both = at.intersect(beside);
            // A control at the text edge reaches `XS` out of its words, for its ring.
            let beside_words = both.size.width <= crate::gui::theme::XS;
            if !covers(both) || beside_words || both == *at || both == *beside {
                continue;
            }
            let (x, y) = (own(a), own(b));
            let nested = x.starts_with(y) || y.starts_with(x);
            if !nested && !hidden_below(a, b, both) {
                note(
                    "overlap",
                    &format!("{} over {}", a.name, b.name),
                    both,
                    both,
                );
            }
        }
    }
}

pub(crate) fn clear() {
    MENU.set(None);
    ROOMY.with_borrow_mut(Vec::clear);
    SURFACES.with_borrow_mut(Vec::clear);
    REVIEW.with_borrow_mut(|review| review.iter_mut().for_each(Vec::clear));
}

fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()].map(f32::from)
}

pub(crate) fn overflow(bounds: Bounds<Pixels>, room: Bounds<Pixels>) -> [f32; 4] {
    [
        room.left() - bounds.left(),
        room.top() - bounds.top(),
        bounds.right() - room.right(),
        bounds.bottom() - room.bottom(),
    ]
    .map(|n| f32::from(n).max(0.))
}

pub(crate) fn unclipped(bounds: Bounds<Pixels>, room: Bounds<Pixels>) -> bool {
    !bounds.is_empty() && overflow(bounds, room) == [0.; 4]
}

pub(crate) fn menu_bounds() -> Option<Bounds<Pixels>> {
    MENU.get()
}

pub(crate) fn menu(id: &gpui::ElementId, bounds: Bounds<Pixels>, room: Bounds<Pixels>) {
    MENU.set(Some(bounds));
    REVIEW.with_borrow_mut(|review| {
        if let Some(issues) = review
            && overflow(bounds, room).into_iter().any(|n| n > 1.)
        {
            issues.push(Finding {
                kind: "menu",
                name: format!("{id:?}"),
                bounds: rect(bounds),
                room: rect(room),
            });
        }
    });
}

pub(crate) fn label(layout: &TextLayout, window: &Window) {
    WORDS.with_borrow_mut(|words| {
        let seen = layout.bounds().intersects(&window.content_mask().bounds);
        if let Some(words) = words.as_mut().filter(|_| seen) {
            let read = super::as_read(layout.text().into());
            words.push((read.into(), layout.bounds()));
        }
    });
    REVIEW.with_borrow_mut(|review| {
        let Some(issues) = review else { return };
        let room = window.content_mask().bounds;
        let mut bounds = layout.bounds();
        if !bounds.intersects(&room) {
            return;
        }
        let lines = layout.line_layouts();
        let [line] = &lines[..] else { return };
        if !line.wrap_boundaries.is_empty() {
            return;
        }
        let width = line.unwrapped_layout.width;
        let spare = bounds.size.width - width;
        bounds.origin.x += match window.text_style().text_align {
            TextAlign::Left => px(0.),
            TextAlign::Center => spare / 2.,
            TextAlign::Right => spare,
        };
        bounds.size.width = width;
        let [left, _, right, _] = overflow(bounds, room);
        if bounds.intersects(&room) && left.max(right) > 1. {
            issues.push(Finding {
                kind: "label",
                name: super::as_read(layout.text().into())
                    .chars()
                    .take(80)
                    .collect(),
                bounds: rect(bounds),
                room: rect(room),
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{begin, faults, take};
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;
    use crate::gui::kit::{self, Message, Tone, results};
    use crate::gui::theme::{S, Type, colors};
    use gpui::{ParentElement as _, Pixels, Styled as _, div, prelude::*, px};
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn the_layout_check_finds_each_fault_and_no_more() {
        const LONG: &str = "Words that are longer than their box";
        let fault = Rc::new(Cell::new(""));
        let order = Rc::new(Cell::new(crate::design::ResultOrder::issue()));
        let (now, result) = (fault.clone(), order.clone());
        let mut shell = Shell::new("layout-check", Seed::Empty);
        shell.show_preview(Rc::new(move |_, window, cx| {
            let is = |name| now.get() == name;
            let words = match is("cut") {
                true => kit::text::still_line(Type::Body, colors().text, LONG),
                // These words have a hint.
                false => kit::text::one_line(Type::Body, colors().text, LONG),
            };
            let button = |id: &'static str, at: Pixels, down: Pixels| {
                let button = kit::Button::quiet(id, id).on_click(|_, _, _| {});
                div().absolute().left(at).top(down).child(button)
            };
            let beside = if is("overlap") { px(10.) } else { px(200.) };
            // 40 px is a real scroll, and 10 px is a bar for almost nothing.
            let hidden = if is("bar") { px(10.) } else { px(40.) };
            // Its empty end hides nothing.
            let column = kit::scroll_column("list", div().h(px(100.) + hidden)).foot(px(16.));
            results::addition(window, cx, result.get(), || {
                Message::new(Tone::Info, "Done")
            });
            let field = kit::TextField::new("field", "").name("Field");
            let field_at = if is("field") { px(700.) } else { px(500.) };
            let field = div().absolute().left(px(20.)).top(field_at).child(field);
            let field = field.w(px(90.));
            let over = if is("field over") { px(100.) } else { px(140.) };
            // `First` lies over a part of `Below`, with the surface between them.
            let second = if is("on a surface") { px(20.) } else { px(80.) };
            let surface = kit::menu::raised().absolute().left(px(400.)).top(px(200.));
            let surface = surface.size(px(200.));
            let surface = surface
                .child(button("First", px(10.), px(20.)))
                .child(button("Second", second, px(30.)));
            let raised = is("surface") || is("on a surface");
            // A row that can scroll clear of the result, and then a surface over that row.
            let rows = div().relative().h(px(150.));
            let rows = rows.child(button("Row", px(20.), px(55.)));
            let rows = kit::scroll_column("rows", rows);
            let rows = div()
                .absolute()
                .left_0()
                .top(px(650.))
                .size(px(150.))
                .child(rows);
            let on_rows = kit::menu::raised().absolute().left(px(10.)).top(px(690.));
            let on_rows = on_rows.w(px(130.)).h(px(60.));
            let on_rows = on_rows.when(is("cuts its own"), |rows| rows.overflow_hidden());
            let on_rows = on_rows.child(button("Mark", px(10.), px(15.)));
            let mark_on = is("over a column") || is("cuts its own");
            // A surface with a column of its own, one in a column, and one that its box cuts.
            let low_box = |top: f32, height: f32| {
                let place = div().absolute().left_0().top(px(top));
                place.w(px(150.)).h(px(height))
            };
            let mark = div().relative().h(px(150.));
            let mark = mark.child(button("Mark", px(20.), px(55.)));
            let own = kit::scroll_column("own-rows", mark);
            let own = kit::menu::raised().size_full().px(S).child(own);
            let inner = kit::menu::raised().relative().h(px(150.));
            let inner = inner.child(button("Mark", px(20.), px(55.)));
            let inner = kit::scroll_column("inner-rows", inner);
            let cut = kit::menu::raised().w(px(140.)).h(px(200.));
            let cut = low_box(600., 40.).overflow_hidden().child(cut);
            let low = if is("result") { px(655.) } else { px(200.) };
            div()
                .relative()
                .size_full()
                .child(div().w(px(80.)).child(words))
                .child(div().w(px(80.)).h(px(100.)).child(column))
                .child(button("One", px(0.), px(200.)))
                .child(button("Two", beside, px(210.)))
                .child(field)
                .child(button("Beside", over, px(505.)))
                .child(button("Low", px(20.), low + px(50.)))
                .child(button("Below", px(380.), px(210.)))
                .when(raised, |page| page.child(surface))
                .when(is("a cut surface"), |page| page.child(cut))
                .when(is("a surface with a column"), |page| {
                    page.child(low_box(650., 150.).child(own))
                })
                .when(is("a surface in a column"), |page| {
                    page.child(low_box(650., 150.).child(inner))
                })
                .when(mark_on || is("a column") || is("a cut surface"), |page| {
                    page.child(rows)
                })
                .when(mark_on, |page| page.child(on_rows))
                .into_any_element()
        }));
        let mut found = |name| {
            fault.set(name);
            order.set(crate::design::ResultOrder::issue());
            shell.update_and_notify(|_| {});
            shell.settle();
            begin();
            shell.update_and_notify(|_| {});
            faults("here", &take(false), "")
        };
        let cases = [
            ("", ""),
            ("cut", "cut Words that are longer than their box"),
            ("bar", "bar list"),
            ("overlap", "overlap One over Two"),
            ("result", "result Low"),
            ("field", "result Field"),
            ("field over", "overlap Field over Beside"),
            ("surface", ""),
            ("on a surface", "overlap First over Second"),
            ("a column", ""),
            ("over a column", "result Mark"),
            ("cuts its own", "result Mark"),
            ("a surface with a column", ""),
            ("a surface in a column", ""),
            ("a cut surface", ""),
        ];
        for (name, case) in cases {
            let expected = match case {
                "" => Vec::new(),
                case => vec![format!("new: here {case}")],
            };
            assert_eq!(found(name), expected, "with the fault {name:?}");
        }
        begin();
        super::note("bar", "a", Default::default(), Default::default());
        let bar = take(true);
        let known = "# Why it is right.\nhere bar a\nover there bar b\n";
        assert!(faults("here", &bar, known).is_empty(), "a known case");
        let gone = "gone, take its line out: over there bar b";
        assert_eq!(
            faults("over there", &bar, known),
            ["new: over there bar a", gone]
        );
    }
}
