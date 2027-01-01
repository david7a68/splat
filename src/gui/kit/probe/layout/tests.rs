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
    super::bar(&"a".into(), gpui::size(px(1.), px(0.)), Default::default());
    let bar = take(true);
    let known = "# Why it is right.\nhere bar a\nover there bar b\n";
    assert!(faults("here", &bar, known).is_empty(), "a known case");
    let gone = "gone, take its line out: over there bar b";
    assert_eq!(
        faults("over there", &bar, known),
        ["new: over there bar a", gone]
    );
}
