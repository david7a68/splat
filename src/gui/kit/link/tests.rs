use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::kit;
use crate::gui::theme::MIN_TARGET;
use gpui::{IntoElement as _, ParentElement as _, Styled as _, px};
use std::rc::Rc;

/// A column that cuts at its right edge, as one beside a scroll bar does. A link beside words that
/// take the whole line keeps the size of a target.
#[test]
fn the_ring_of_a_long_link_stays_in_its_column() {
    const WHOLE: &str = "The lantern keeper of the northern harbour";
    let beside = |link: kit::Link| {
        let words = gpui::div().flex_none().w(px(150.));
        gpui::div().flex().w(px(160.)).child(words).child(link)
    };
    let mut shell = Shell::new("link-ring", Seed::Empty);
    shell.show_preview(Rc::new(move |_, _, _| {
        kit::focus::cut_past_ring(kit::v_flex())
            .w(px(160.))
            .child(kit::Link::new("cut", WHOLE).cut().name("cut"))
            .child(kit::Link::new("wrap", WHOLE).wrap().name("wrap"))
            .child(beside(kit::Link::new("a", "Hill").cut().name("short cut")))
            .child(beside(
                kit::Link::new("b", "Hill").wrap().name("short wrap"),
            ))
            .into_any_element()
    }));
    for name in ["cut", "wrap"] {
        shell.press("tab");
        shell.capture(&format!("link-ring__{name}"));
    }
    for name in ["cut", "wrap"] {
        shell.expect_unclipped(name);
    }
    for name in ["short cut", "short wrap"] {
        let target = shell.expect_bounds(name, "a link beside long words");
        assert!(target.size.width >= MIN_TARGET, "{name}: {target:?}");
    }
}
