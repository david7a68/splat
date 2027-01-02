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
        let label = shell.expect_unclipped("label:Enter room");
        shell.click("id:g-effect");
        shell.expect_focus("Enter room");
        shell.expect_text(crate::gui::harness::Query::under("g-effect", "10"));
        assert_eq!(shell.expect_unclipped("label:Enter room"), label);
        shell.capture_layout("gallery-key-slot");
        let connect = shell.expect_unclipped("id:g-blocked");
        let why = "Paste your sign-in cookie first.";
        shell.hint_at(connect.center(), why);
        shell.capture_layout("gallery-button-hint");
        let hint = shell.expect_text(why.into());
        for action in [connect, shell.expect_unclipped("id:g-effect")] {
            assert!(hint.top() >= action.bottom(), "{hint:?} over {action:?}");
        }
        shell.expect_contains(
            "Save or discard the open note first. Earlier result (Undo failed) · Removed “Rook”.",
        );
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
        shell.type_in("id:g-picker", "Over the ford");
        shell.settle();
        shell.expect_words("No existing note matches.");
        shell.expect_unclipped("Create “Over the ford” · Encounters/Over the ford.md");
        shell.capture_layout("gallery-picker-file");
        shell.press("escape escape");
        shell.click("id:g-add-fight-button");
        shell.expect_unclipped("Find a fight to copy");
        shell.capture_layout("gallery-hosted-picker");
        shell.type_text("Bridge");
        shell.expect_contains("A group is named Bridge copy. Type another name.");
        shell.expect_unclipped("Bridge Ambush · Encounters/North");
        shell.expect_unclipped("Bridge Ambush · Encounters/South");
        shell.capture_layout("gallery-hosted-picker-taken");
        shell.type_text(" Ambush");
        let create = "Create “Bridge Ambush copy” · Encounters/Bridge Ambush copy.md";
        shell.expect_unclipped(create);
        shell.click(create);
        shell.expect_no_target("Find a fight to copy", "the picker closes after a choice");
        shell.screen_reader();
        shell.click("Change next fight");
        shell.expect_accessible_focus("Find in Next fight");
        shell.press("tab up up");
        shell.expect_accessible_focus("Fight 39");
        let last = shell.expect_unclipped("Fight 39");
        shell.press("down");
        shell.expect_accessible_focus("Clear value");
        let clear = shell.expect_unclipped("Clear value");
        let list = shell.expect_unclipped("Next fight choices");
        assert!(last.bottom() <= list.bottom() && list.bottom() <= clear.top());
        shell.capture_layout("gallery-picker");
        shell.press("escape");
        shell.type_in("Change next fight", "toll house");
        shell.press("tab tab home");
        let name = shell.target_starting(
            "Toll House · Encounters/The Emberfall Marches/Roads and rivers/North bank",
        );
        let row = shell.expect_unclipped(&name);
        let shown = shell.drawn_in(row);
        assert!(shown.contains("Toll House") && shown.contains('…'));
        shell.expect_accessible_focus(&name);
        let hint = shell.expect_text(name.as_str().into());
        assert!(!hint.intersects(&row));
        shell.capture_layout("gallery-picker-detail");
        let (_, cut) = shell
            .drawn_words()
            .into_iter()
            .find(|(text, at)| row.contains(&at.center()) && text.contains('…'))
            .expect("a cut folder or roster");
        shell.hint_at(cut.center(), &name);
        let hovered = shell.expect_text(name.as_str().into());
        assert!(!hovered.intersects(&row));
        shell.press("escape escape");
        shell.click("List and editor");
        shell.capture_layout("gallery-editor");
        let editor = shell.expect_unclipped("Session notes");
        let rows = shell.whole_rows("g-session-");
        shell.tab_to_active_row("Find a session");
        shell.expect_accessible_focus("Session 1");
        shell.press("alt-up");
        shell.expect_words("Already first.");
        shell.capture_layout("gallery-blocked-move");
        shell.press("alt-down");
        let reason =
            shell.expect_text("The next session is locked. Finish editing it first.".into());
        assert!(reason.left() >= shell.expect_unclipped("Keyboard row").center().x);
        shell.capture_layout("gallery-blocked-move-long");
        shell.press("down");
        shell.expect_accessible_focus("Session 2");
        shell.capture_layout("gallery-active-row");
        for name in ["Session 1", "Session 2"] {
            shell.accessible("Button", &format!("More actions for {name}"));
        }
        shell.press("shift-f10");
        shell.expect_accessible_focus("Copy link");
        shell.press("escape");
        shell.expect_accessible_focus("Session 2");
        shell.press("pagedown pageup");
        shell.expect_accessible_focus("Session 2");
        shell.key_down("down");
        shell.repeat_key("down");
        shell.key_down("down");
        shell.key_up("down");
        shell.expect_accessible_focus("Session 5");
        shell.press("end");
        shell.expect_accessible_focus("Session 96");
        shell.expect_unclipped("id:g-session-95");
        shell.press("home");
        shell.expect_accessible_focus("Session 1");
        shell.expect_unclipped("id:g-session-0");
        shell.click("Find a session");
        let first = "id:g-session-0";
        let start = shell.expect_bounds(first, "the first session");
        shell.turn_wheel(start.center(), -6.);
        let place = shell.expect_bounds(first, "the list moved");
        assert!(place.top() < start.top());
        shell.type_in("Find a session", "73");
        shell.click("Clear search");
        shell.settle();
        assert_eq!(shell.bounds(first), Some(place));
        // Tab reveals the part cut by the wheel. Coming back a second time keeps the row still.
        shell.tab_to_active_row("Find a session");
        shell.expect_accessible_focus("Session 1");
        let whole = shell.expect_unclipped(first);
        shell.tab_to_active_row("Find a session");
        assert_eq!(shell.expect_unclipped(first), whole);
        shell.type_in("Find a session", "96");
        shell.expect_accessible_focus("Find a session");
        shell.press("tab");
        shell.expect_accessible_focus("Clear search");
        shell.press("ctrl-z");
        shell.expect_no_target("Clear search", "Undo removed the query");
        shell.expect_accessible_focus("Find a session");
        shell.press("ctrl-shift-z tab");
        shell.expect_accessible_focus("Clear search");
        shell.press("enter");
        shell.expect_accessible_focus("Find a session");
        shell.update_and_notify(|root| assert_eq!(samples(root).selected, 0));
        shell.type_text("96");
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
        // In the app window, Lookup borrows the keyboard from the editor.
        shell.press("end shift-left ctrl-k");
        shell.expect_focus(crate::lookup::SEARCH_NAME);
        shell.press("escape ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some("."));
        // Two copies of a file can have one key. The arrows pass both rows.
        shell.update_and_notify(|root| samples(root).show(vec![3, 1, 1, 2]));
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
        shell.key_down("enter");
        shell.repeat_key("enter");
        shell.key_up("enter");
        shell.expect_words("1 of 2");
        shell.press("enter");
        shell.expect_words("2 of 2");
        // The first Escape ends composition in a read-only reader, too.
        shell.update(|_, window, cx| {
            crate::gui::kit::field::compose_in_focused_field("s", window, cx)
        });
        shell.press("escape");
        shell.expect_target("Close find", "the Find field had a composition");
        shell.press("escape");
        shell.expect_no_target("Close find", "the next press closes Find");
        // Return from the Find example to the start of the folder question.
        shell.scroll_into_view("id:g-replace-fight");
        shell.click("id:g-create-folder");
        shell.expect_words("You cannot undo this.");
        shell.expect_focus(harness::Query::menu("Cancel"));
        shell.press("escape");
        shell.expect_focus("id:g-create-folder");
        shell.capture_layout("gallery-message-choices");
        let choose = shell.expect_unclipped("id:g-choose-folder");
        let create = shell.expect_unclipped("id:g-create-folder");
        assert!(create.top() >= choose.bottom());
        let message = shell
            .text_bounds(|s| s == "The campaign folder is missing.")
            .unwrap();
        let (_, label) = shell
            .drawn_words()
            .into_iter()
            .find(|(s, at)| s == "Create campaign folder" && create.contains(&at.center()))
            .expect("the menu trigger");
        assert_eq!(
            label.left(),
            message.left(),
            "wrapped menu at the text edge"
        );
        shell.scroll_into_view("Change the players");
        shell.scroll_into_view("Add Lina to the roster");
        shell.expect_unclipped("Add Lina to the roster");
        shell.capture_layout("gallery-roster");
        // Start above the example so the whole reason scrolls into view.
        shell.scroll_into_view("Change the players");
        let name = "Copy text · Redo failed · Added text card. Follow the river at dusk.";
        shell.scroll_into_view(name);
        shell.expect_unclipped("Redo failed · Added text card. Follow the river at dusk.");
        let copy = shell.expect_unclipped(name);
        shell.expect_unclipped("label:Copy text");
        shell.capture_layout("gallery-redo-copy");
        shell.click(name);
        shell.expect_clipboard("Follow the river at dusk.", "copy the saved card");
        shell.turn_wheel(copy.center(), -1e5);
        let short = shell.expect_unclipped("Directions");
        shell.replace_in("Directions", "North\nWest\nSouth\nEast\nUp\nDown");
        shell.settle();
        let long = shell.expect_unclipped("Directions");
        let help = shell.expect_text("Add a line for each turn.".into());
        assert!(long.size.height > short.size.height && long.bottom() <= help.top());
        shell.capture_layout("gallery-directions");
        (editor.size, rows, list.size.height)
    });
    assert!(views.minimum.0.width < views.compact.0.width);
    assert!(views.compact.0.width < views.desktop.0.width);
    assert!(views.minimum.1 < views.compact.1 && views.compact.1 < views.desktop.1);
    assert!(views.desktop.1 < views.tall.1);
    // The picker stops growing at one page of choices.
    assert!(views.minimum.2 <= views.compact.2 && views.compact.2 <= views.desktop.2);
    assert_eq!(views.desktop.2, views.full_4k.2);

    // Return to a whole control even when its edges fall between logical pixels.
    let mut shell = harness::Shell::new("gallery-controls", Seed::Campaign);
    shell.update_and_notify(|root| root.gallery = Some(Gallery::default()));
    shell.screen_reader();
    for scale in [1.25, 1.5] {
        shell.zoom(scale);
        shell.click_through(&["List and editor", "Controls"]);
        shell.expect_unclipped("id:g-primary");
        shell.expect_accessible_focus("Start fight");
        // A framed button must not cut its own ring at a fractional scale.
        shell.press("tab");
        shell.expect_accessible_focus("Save");
        for button in ["id:g-key", "id:g-blocked", "id:g-effect"] {
            shell.expect_unclipped(button);
        }
    }

    // The lower field stays in view when the page shrinks, unless the DM scrolled away.
    let mut shell = harness::Shell::sized("gallery-field", Seed::Campaign, 1200., 2160.);
    shell.update_and_notify(|root| root.gallery = Some(Gallery::default()));
    let level = "id:g-level";
    shell.type_in(level, "2");
    let before = shell.expect_unclipped(level);
    assert!(before.top() > gpui::px(800.));
    shell.resize(1200., 800.);
    shell.expect_focus(level);
    let shown = shell.expect_unclipped(level);
    shell.turn_wheel(shown.center(), 1e5);
    let away = shell.expect_bounds(level, "scrolled out of view");
    assert!(away.top() > gpui::px(800.));
    shell.display_frame(std::time::Duration::from_millis(16));
    assert_eq!(shell.expect_bounds(level, "still off screen"), away);
    shell.press("left");
    shell.expect_focus(level);
}
