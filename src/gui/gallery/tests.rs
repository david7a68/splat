use super::Gallery;
use crate::fixtures::Seed;
use crate::gui::harness;

#[test]
fn gallery_layouts() {
    let views = harness::layouts("gallery-controls", Seed::Campaign, |shell| {
        shell.update_and_notify(|root| root.gallery = Some(Gallery::default()));
        shell.capture_layout("gallery-controls");
        let header = shell.expect_unclipped("Page header");
        for part in [
            "Open dialog",
            "id:page-more-button-Kit gallery",
            "id:g-sort-button",
        ] {
            let part = shell.expect_unclipped(part);
            assert!(header.top() <= part.top() && part.bottom() <= header.bottom());
        }
        let row = shell.has_target("Quiet act");
        if !row {
            shell.click("id:page-more-button-Kit gallery");
            shell.click("Quiet act");
        }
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
}
