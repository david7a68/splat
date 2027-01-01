use super::Pager;

#[test]
fn repeated_enter_follows_the_next_page() {
    use crate::gui::{harness::Shell, kit};
    use gpui::IntoElement;
    use std::{cell::Cell, rc::Rc};
    let mut shell = Shell::new("kit-pager", crate::fixtures::Seed::Empty);
    let page = Rc::new(Cell::new(9));
    let shown = page.clone();
    shell.show_preview(Rc::new(move |_, _, cx| {
        let n = shown.get();
        let next = shown.clone();
        Pager::new("chapter", Some(n - 1), (n < 12).then_some(n + 1))
            .count(format!("Page {n}"))
            .on_turn(kit::on_edit(cx, move |_, &at| next.set(at)))
            .into_any_element()
    }));
    shell.click("id:chapter-next");
    shell.press("enter enter enter");
    assert_eq!(page.get(), 12);
}
