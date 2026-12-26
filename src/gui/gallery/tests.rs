use super::Gallery;
use crate::fixtures::Seed;
use crate::gui::{SplatRoot, harness};

fn samples(root: &mut SplatRoot) -> &mut super::layouts::Samples {
    &mut root.gallery.as_mut().unwrap().layouts
}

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
        // Each act of the header answers, from the row or from `⋯`.
        let more = "id:page-more-button-Kit gallery";
        for (act, way) in [
            ("Quiet act", more),
            ("Rare act", more),
            ("By name", "id:g-sort-button"),
            ("Ready", "id:g-state-trigger"),
            ("Files to fix", "2 files need fixing"),
        ] {
            if act == "Files to fix" || !shell.has_target(act) {
                shell.click(way);
            }
            if act != "Files to fix" {
                shell.click(act);
            }
            shell.expect_words(&format!("Last action · {act}"));
        }
        shell.press("ctrl-n");
        shell.click("id:g-go-back");
        shell.expect_unclipped("id:g-picker-rematch");
        shell.click("List and editor");
        shell.capture_layout("gallery-editor");
        let editor = shell.expect_unclipped("Session notes");
        let rows = shell.whole_rows("g-session-");
        shell.type_in("Find a session", "96");
        shell.repeat_key("enter");
        shell.expect_words("Session 1");
        shell.press("enter");
        shell.click("Session notes");
        shell.press("ctrl-a");
        shell.insert_text("Cross the ford.");
        shell.click("Clear search");
        // One press on the text closes the menu and puts the keyboard there.
        shell.click_through(&["id:g-scope", "Session notes"]);
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some("Cross the ford."));
        // Two copies of a file can have one key. The arrows pass both rows.
        shell.update_and_notify(|root| samples(root).matches = vec![3, 1, 1, 2]);
        shell.click("id:g-session-3");
        shell.press("down down down enter");
        shell.update_and_notify(|root| assert_eq!(samples(root).selected, 2));
        shell.click("Controls");
        shell.press("enter");
        shell.expect_words("Last action · Start fight");
        shell.click("Find “key”");
        shell.settle();
        shell.expect_words("2 of 2");
        shell.capture_layout("gallery-find");
        shell.press("enter");
        shell.expect_words("1 of 2");
        shell.press("escape");
        (editor.size, rows)
    });
    assert!(views.minimum.0.width < views.compact.0.width);
    assert!(views.compact.0.width < views.desktop.0.width);
    assert!(views.minimum.1 < views.compact.1 && views.compact.1 < views.desktop.1);
    assert!(views.desktop.1 < views.tall.1);
}
