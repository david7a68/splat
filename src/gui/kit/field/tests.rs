use super::{EditorHandle, TextEditor};
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use gpui::{IntoElement, Modifiers, point, px};
use std::cell::RefCell;
use std::rc::Rc;

const MARK: &str = "<!-- splat:check journey=j-1 at=12 sum=9f3a -->";

#[test]
fn edit_markdown_and_follow_links() {
    let mut shell = Shell::new("gpui-source-links", Seed::World);
    shell.expect_index();
    shell.inspect(|cx| {
        let at = |text: &str| crate::gui::kit::markdown_source::link_at(text, 3, None, cx);
        assert_eq!(at("[[Guide.pdf|the guide]]"), None);
        assert!(at("[[Guide.pdf.md|the notes]]").is_some());
    });
    let text = format!("Ride to [[Verori|The home country]]\n{MARK}\n");
    let model = Rc::new(RefCell::new(text.clone()));
    let handle = shell.update(|_, window, cx| EditorHandle::new(window, cx));
    let shown = handle.clone();
    let words = model.clone();
    shell.show_preview(Rc::new(move |_, _, _| {
        let typed = words.clone();
        TextEditor::new("source-editor", words.borrow().clone())
            .on_change(move |now, _, _| *typed.borrow_mut() = now.to_owned())
            .handle(&shown)
            .name("Source editor")
            .rows(8)
            .follow_links(None)
            .into_any_element()
    }));
    shell.click("Source editor");
    let start = text.find(MARK).unwrap();
    shell.update(|_, _, cx| handle.select(start..start + MARK.len(), cx));
    let act = crate::design::ResultOrder::issue();
    shell.press("backspace");
    assert_eq!(*model.borrow(), text.replace(MARK, ""));
    let typed = shell.read_window(super::typed);
    assert!(typed > Some(act), "the words are newer than the act");
    shell.press("secondary-z");
    assert_eq!(*model.borrow(), text);
    shell.update(|_, window, cx| {
        handle.set_caret(start, cx);
        handle.compose("a", window, cx);
    });
    shell.update(|_, window, cx| handle.commit("雨", window, cx));
    assert_eq!(*model.borrow(), text.replace(MARK, &format!("雨{MARK}")));
    shell.press("secondary-z");
    assert_eq!(shell.inspect(|cx| handle.words(cx)), text);
    let home = shell
        .inspect(|cx| handle.bounds_at(text.find("home").unwrap() + 2, cx))
        .unwrap();
    let home = point(home.left() + px(1.), home.center().y);
    let key = shell.update(|_, _, cx| Modifiers::secondary_key(cx));
    shell.click_at(home);
    assert!(!shell.read_app(|app| app.lookup.open));
    shell.click_at_with(home, key);
    assert!(shell.read_app(|app| app.lookup.open));
    assert_eq!(*model.borrow(), text);
}
