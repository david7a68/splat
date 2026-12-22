use super::Gallery;
use crate::fixtures::Seed;
use crate::gui::harness;

#[test]
fn gallery_layouts() {
    let views = harness::layouts("gallery-controls", Seed::Campaign, |shell| {
        shell.update_and_notify(|root| root.gallery = Some(Gallery::default()));
        shell.capture_layout("gallery-controls");
        shell.expect_unclipped("Open dialog");
        shell.expect_unclipped("id:g-picker-rematch");
        shell.click("List and editor");
        shell.capture_layout("gallery-editor");
        let editor = shell.expect_unclipped("Session notes");
        let rows = shell.whole_rows("g-session-");
        shell.type_in("Find a session", "96");
        shell.press("enter");
        shell.click("Session notes");
        shell.press("ctrl-a");
        shell.insert_text("Cross the ford.");
        shell.click("Clear search");
        shell.click("Session notes");
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some("Cross the ford."));
        (editor.size, rows)
    });
    assert!(views.minimum.0.width < views.compact.0.width);
    assert!(views.compact.0.width < views.desktop.0.width);
    assert!(views.minimum.1 < views.compact.1 && views.compact.1 < views.desktop.1);
    assert!(views.desktop.1 < views.tall.1);

    let mut shell = harness::Shell::new("picker-release", Seed::Campaign);
    let view = shell.update(|root, _, cx| {
        root.gallery = Some(Gallery::default());
        cx.notify();
        cx.entity()
    });
    shell.click("id:g-picker");
    let row = shell.expect_unclipped("Fight 2").center();
    let [down, up] = harness::pointer::click(row, gpui::MouseButton::Left, Default::default(), 1);
    shell.in_window(|window, cx| {
        window.dispatch_event(down, cx);
        view.update(cx, |root, _| {
            let gallery = root.gallery.as_mut().unwrap();
            gallery.gone = Some(2);
            gallery.revision += 1;
        });
        window.dispatch_event(up, cx);
    });
    assert!(shell.read(|root| root.gallery.as_ref().unwrap().picked.is_none()));
    shell.click("Fight 3");
    assert_eq!(
        shell.read(|root| root.gallery.as_ref().unwrap().fight),
        Some(3)
    );
}
