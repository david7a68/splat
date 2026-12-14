//! Settings: screenshots of the `settings` and `empty` scenarios' main states, and the
//! account tab's flows (Connect's reason, Edit details with Discard and its Undo, Remove with
//! its confirm, Add campaign).
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::theme::TypeFace;
use crate::settings::Account;
use crate::{Page, SettingsTab};
use gpui::{px, size};

fn settings(name: &str, seed: Seed) -> Shell {
    let mut shell = Shell::new(name, seed);
    shell.click("Settings");
    assert_eq!(shell.page(), Page::Settings);
    shell
}

fn add_from_switcher(shell: &mut Shell) {
    let switcher = crate::gui::kit::probe::first_name(|name| name.starts_with("Active campaign: "))
        .expect("the switcher");
    shell.click_through(&[&switcher, "Add campaign"]);
    assert_eq!(shell.page(), Page::Settings);
    assert!(shell.read_app(|app| app.campaigns.form_open()));
    assert!(
        shell.read_app(|app| app.campaigns.editing().is_none() && !app.campaigns.import_open())
    );
}

/// The state the `settings` scenario's campaign steps start from (after the account steps): the
/// paused run read, the cookie typed, and the account connected and then lost, so the party's sync
/// stopped and the rail says so.
fn after_the_account_steps(shell: &mut Shell) {
    shell.settle();
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    // Combat sync starts once the party's sheet is read (on a thread).
    shell.poll_until(200, |shell| {
        shell.read_app(|app| app.party.combat().is_some_and(|sync| sync.enabled))
    });
    shell.update_app(|app| {
        app.settings.simulate(Account::NotConnected);
        app.settings.set_cookie("synthetic-not-a-real-cookie");
    });
    assert!(
        shell.read_app(|app| app.party.sync_stopped),
        "the party's sync stopped with the account"
    );
}

/// Change the available width without moving the keyboard away from the field under test.
fn stack_account(shell: &mut Shell, campaign_field: &str, stacked: bool) {
    let width = stacked.then_some(f32::from(crate::gui::theme::RAIL_DRAG_MAX_WIDTH));
    shell.update(|_, _, cx| {
        crate::gui::kit::edge::set_column_width("navigation", width, cx);
        cx.notify();
    });
    let cookie = shell.expect_bounds("Paste sign-in cookie", "the open form survives a resize");
    let campaign = shell.expect_bounds(campaign_field, "campaign list");
    assert_eq!(
        cookie.left() < campaign.right(),
        stacked,
        "the layout changed"
    );
}

/// Tab back from the empty cookie field and use the same key to close and reopen the form.
fn reopen_sign_in(shell: &mut Shell) {
    for _ in 0..6 {
        shell.press("shift-tab");
        let cancel = shell.expect_bounds("Cancel", "the empty sign-in form can close");
        if crate::gui::kit::probe::focused()
            .is_some_and(|(focus, _)| cancel.contains(&focus.center()))
        {
            shell.press("enter");
            shell.expect_no_target("Paste sign-in cookie", "Cancel closed the empty form");
            shell.press("enter");
            shell.expect_bounds("Paste sign-in cookie", "Connect kept the keyboard");
            return;
        }
    }
    panic!("Shift+Tab did not reach Cancel");
}

/// The connect form: Connect waits for a cookie and says why; a typed cookie makes it the
/// primary action; each account state has its words.
#[test]
fn account_states() {
    let mut shell = settings("settings", Seed::Campaign);
    shell.update_app(|app| app.settings.simulate(Account::NotConnected));
    shell.expect_no_target("Paste sign-in cookie", "local campaigns need no sign-in");
    shell.capture("settings__00-account-idle__1200x800");
    shell.click("Connect…");
    shell.capture("settings__01-connect-form__1200x800");
    reopen_sign_in(&mut shell);
    shell.type_text("synthetic-not-a-real-cookie");
    shell.expect_no_target("Cancel", "a typed cookie cannot be hidden by Cancel");
    assert_eq!(
        shell.read_app(|app| app.settings.cookie().to_owned()),
        "synthetic-not-a-real-cookie"
    );
    shell.capture("settings__03-cookie-entered__1200x800");
    let connect = shell.expect_unclipped("Connect");
    // Changing the rail's width stacks the two panes and puts them back side by side.
    // Keep the open help, the partial cookie and the caret at the insertion point.
    shell.click_through(&["How to get your sign-in cookie", "Paste sign-in cookie"]);
    shell.press("home");
    for stacked in [true, false] {
        stack_account(&mut shell, "Add campaign", stacked);
        assert!(shell.shows_text("CobaltSession"));
        shell.type_text("x");
    }
    assert_eq!(
        shell.read_app(|app| app.settings.cookie().to_owned()),
        "xxsynthetic-not-a-real-cookie"
    );
    shell.click("How to get your sign-in cookie");
    for (state, step) in [
        (Account::Busy, "05-account-connecting"),
        (Account::Connected, "06-account-connected"),
        (Account::KeyringWarning, "07-account-keyring-warning"),
        (Account::Failed, "04-connect-failed"),
    ] {
        shell.update_app(|app| app.settings.simulate(state));
        shell.capture(&format!("settings__{step}__1200x800"));
    }
    assert_eq!(
        shell.expect_unclipped("Connect"),
        connect,
        "a failed connection keeps the retry target in place"
    );
    // Connected: Disconnect is there, and the sign-in form is not.
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    assert!(shell.has_target("Disconnect"));
    assert!(!shell.has_target("Paste sign-in cookie"));
    // The keyring warning names the sign-in; its Connect again opens the sign-in form, whose
    // cookie field asks for the keyboard.
    shell.update_app(|app| app.settings.simulate(Account::KeyringWarning));
    assert!(!shell.has_target("Paste sign-in cookie"));
    shell.click("Connect again");
    assert!(shell.read_app(|app| app.settings.signing_in_again()));
    assert!(shell.has_target("Paste sign-in cookie"));
    // The cookie's help, last in the scenario, after the account was lost.
    after_the_account_steps(&mut shell);
    shell.click("How to get your sign-in cookie");
    assert!(shell.read(|root| root.pages.settings.cookie_help_open));
    shell.capture("settings__14-cookie-help__1200x800");
    shell.click("How to get your sign-in cookie");
    assert!(!shell.read(|root| root.pages.settings.cookie_help_open));
    let mut shell = Shell::small("settings", Seed::Campaign);
    shell.click("Settings");
    shell.update_app(|app| app.settings.simulate(Account::NotConnected));
    shell.capture("settings__00-account-idle__960x640");
    // Narrow, the account is a compact line until the DM asks to connect.
    assert!(!shell.has_target("Paste sign-in cookie"));
    shell.click("Connect…");
    assert!(shell.has_target("Paste sign-in cookie"));
    shell.capture("settings__01-connect-form__960x640");
    reopen_sign_in(&mut shell);
    // Connected, the narrow account opens its sign-in and Disconnect as a caret section.
    shell.update(|root, _, _| {
        root.pages.settings.account_open = false;
        root.app.settings.simulate(Account::Connected);
    });
    assert!(!shell.has_target("Disconnect"));
    shell.click("Sign-in details");
    assert!(shell.read(|root| root.pages.settings.account_open));
    assert!(shell.has_target("Disconnect"));
    // The header has the keyboard after the press: Enter closes it and opens it again.
    shell.press("enter");
    assert!(
        !shell.read(|root| root.pages.settings.account_open),
        "Enter closes the section"
    );
    shell.press("enter");
    assert!(
        shell.read(|root| root.pages.settings.account_open),
        "Enter opens the section"
    );
    assert!(shell.has_target("Disconnect"));
    // An error or pending request needs its recovery even without an earlier Connect press.
    shell.press("enter");
    assert!(!shell.has_target("Disconnect"));
    shell.update_app(|app| app.settings.simulate(Account::Busy));
    assert!(shell.has_target("Cancel"));
    shell.update_app(|app| app.settings.simulate(Account::Failed));
    assert!(shell.has_target("Paste sign-in cookie"));
}

/// The campaign list: Edit details opens the form under its row; an edit says Unsaved; Discard
/// brings the saved words back with an Undo in the footer, whose press puts the edit back.
#[test]
fn edit_details_discard_and_undo() {
    let mut shell = settings("settings", Seed::Campaign);
    after_the_account_steps(&mut shell);
    shell.block_draft_writes(None);
    shell.capture("settings__08-campaign-list__1200x800");
    let first = shell.read_app(|app| app.campaigns.all()[0].clone());
    shell.click(&format!("id:campaign-edit-{}", first.id));
    assert_eq!(
        shell.read_app(|app| app.campaigns.editing()),
        Some(first.id)
    );
    assert!(shell.read_app(|app| app.campaigns.form_unchanged()));
    shell.capture("settings__09-edit-campaign__1200x800");
    add_from_switcher(&mut shell);
    shell.type_text("Local draft");
    assert!(shell.read_app(|app| app.campaigns.form_words() == ("Local draft", "")));
    shell.press("ctrl-a backspace");
    shell.click(&format!("id:campaign-edit-{}", first.id));
    assert!(shell.read_app(|app| app.campaigns.form_unchanged()));
    shell.click(&format!("id:campaign_name-{}", first.id));
    // A resize keeps the caret in the campaign field. Undo crosses the return trip.
    shell.press("home");
    stack_account(&mut shell, "Campaign name", true);
    shell.type_text("x");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
        format!("x{}", first.name)
    );
    stack_account(&mut shell, "Campaign name", false);
    shell.press("ctrl-z");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
        first.name
    );
    shell.press("end");
    shell.type_text(" Draft");
    assert!(!shell.read_app(|app| app.campaigns.form_unchanged()));
    // The details form is a registered form: the rail names its draft, and closing asks first.
    assert!(shell.shows_text("Campaign details draft"));
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    assert!(shell.shows_text("Campaign details have unsaved changes."));
    shell.click_through(&["Keep editing", "Discard"]);
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
        first.name
    );
    assert!(shell.has_target("Undo discard of Campaign details"));
    shell.capture("settings__11-campaign-details-discarded__1200x800");
    shell.click("Undo discard of Campaign details");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
        format!("{} Draft", first.name)
    );
    assert!(!shell.has_target("Undo discard of Campaign details"));
    // Cancel ends the edit (after Discard brings the saved words back).
    shell.click_through(&["Discard", "Cancel"]);
    assert_eq!(shell.read_app(|app| app.campaigns.editing()), None);
    // Review 2 P2: a form opened before a campaign change is blocked does not commit under the
    // block. B's details form is open; an unsaved NPC in Lookup blocks the change; Save details
    // (and Enter) refuse, and B neither becomes active nor takes the new name.
    let active = shell.read_app(|app| app.campaigns.active_id());
    let other = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|campaign| Some(campaign.id) != active)
            .cloned()
            .expect("a campaign that is not active")
    });
    shell.click(&format!("id:campaign-edit-{}", other.id));
    shell.click(&format!("id:campaign_name-{}", other.id));
    shell.type_text(" Renamed");
    shell.update_app(|app| app.lookup.generate());
    assert_eq!(
        shell.read_app(|app| app.blocked_switch()),
        Some("Save or discard your changes to change campaigns.")
    );
    shell.click("Save details");
    shell.press("enter");
    let stored = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.campaigns
                .all()
                .iter()
                .find(|campaign| campaign.id == other.id)
                .map(|campaign| campaign.name.clone())
        })
    };
    assert_eq!(
        shell.read_app(|app| app.campaigns.active_id()),
        active,
        "the blocked Save did not change the active campaign"
    );
    assert_eq!(stored(&mut shell), Some(other.name.clone()));
    assert_eq!(
        shell.read_app(|app| app.campaigns.editing()),
        Some(other.id),
        "the form and its draft stay"
    );
    // Without the block, Ctrl+S in the field presses Save details: B's details change, and the
    // open campaign stays open (a save of details opens nothing).
    shell.update_app(|app| app.lookup.discard_generated());
    // On another tab the form is not on screen: Ctrl+S there saves nothing of it.
    shell.click("Recording and processing");
    shell.press("ctrl-s");
    assert_eq!(
        stored(&mut shell),
        Some(other.name.clone()),
        "Ctrl+S does not save a form that is not on screen"
    );
    shell.click("Account and campaigns");
    shell.click("Paste sign-in cookie");
    shell.press("ctrl-s");
    assert_eq!(
        stored(&mut shell),
        Some(other.name.clone()),
        "the account form does not save details of a campaign"
    );
    shell.click(&format!("id:campaign_name-{}", other.id));
    shell.press("ctrl-s");
    assert_eq!(stored(&mut shell), Some(format!("{} Renamed", other.name)));
    assert_eq!(shell.read_app(|app| app.campaigns.active_id()), active);
}

/// Remove… opens the confirm dialog; Escape keeps the campaign; Remove from Splat forgets it.
#[test]
fn remove_asks_first() {
    let mut shell = settings("settings", Seed::Campaign);
    after_the_account_steps(&mut shell);
    // The version, as one quiet line.
    let version = format!("Splat {}", crate::commands::VERSION);
    assert!(shell.texts().iter().any(|(text, _)| *text == version));
    // The switcher's last item opens the add form, also while there are campaigns.
    shell.click("Library");
    add_from_switcher(&mut shell);
    let second = shell.read_app(|app| app.campaigns.all()[1].clone());
    let count = shell.read_app(|app| app.campaigns.all().len());
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.capture("settings__13-campaign-row-menu__1200x800");
    shell.click("Remove…");
    assert!(shell.has_target("Remove from Splat"));
    shell.capture("settings__10-confirm-remove-campaign__1200x800");
    shell.press("escape");
    assert!(!shell.has_target("Remove from Splat"));
    assert_eq!(shell.read_app(|app| app.campaigns.all().len()), count);
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.click_through(&["Remove…", "Remove from Splat"]);
    assert_eq!(shell.read_app(|app| app.campaigns.all().len()), count - 1);
    assert!(shell.read_app(|app| !app.campaigns.all().iter().any(|c| c.id == second.id)));
    let order = |shell: &mut Shell| {
        shell.read_app(|app| app.campaigns.all().iter().map(|c| c.id).collect::<Vec<_>>())
    };
    let active = |shell: &mut Shell| shell.read_app(|app| app.campaigns.active_id());
    // A: the open campaign's removal opens the first one left, and says so with Undo. The
    // earlier removal's result (B, unrelated) stays, with its own Undo: one result per campaign.
    let first = shell.read_app(|app| app.campaigns.active_campaign().expect("one is open"));
    let before = order(&mut shell);
    shell.click(&format!("id:campaign-more-{}", first.id));
    shell.click_through(&["Remove…", "Remove from Splat"]);
    assert!(
        active(&mut shell).is_some_and(|id| id != first.id),
        "another opens"
    );
    shell.expect_bounds(
        &format!("Undo remove {}", second.name),
        "B keeps its own Undo",
    );
    shell.capture("settings__15-campaign-removed__1200x800");
    // B's folder: an editor renames B in its Campaign.md after the removal.
    let manifest = second.path.join("Campaign.md");
    let renamed = std::fs::read_to_string(&manifest).unwrap().replacen(
        &format!("splat_name: {}", second.name),
        "splat_name: Renamed By Hand",
        1,
    );
    assert!(
        renamed.contains("Renamed By Hand"),
        "the fixture holds the name"
    );
    std::fs::write(&manifest, &renamed).unwrap();
    // Ctrl+Z that comes after a change of page, before a frame shows it: the Undo drawn is of
    // the page gone, so nothing is undone.
    // The key comes in the same turn as the change, before any frame draws it.
    let pressed = shell.update(|root, window, cx| {
        root.show_page(Page::World, cx);
        let keystroke = gpui::Keystroke::parse("ctrl-z").expect("a keystroke");
        let down = gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        };
        let view = root.undo_view(window, cx);
        let pressed = crate::gui::kit::undo_key::key_down(&down, &root.focus, view, window, cx);
        crate::gui::kit::undo_key::key_up(&gpui::KeyUpEvent { keystroke }, window, cx);
        pressed.flatten().is_some()
    });
    assert!(!pressed, "no Undo of a page gone");
    shell.show_page(Page::Settings);
    // Undo of A by Ctrl+Z, which presses the newest Undo of the campaigns pane (A's, the newer
    // of the two): its registration comes back at its place, open again; B stays removed. The
    // key is held down across a frame: it acts once.
    shell.key_down("ctrl-z");
    shell.key_down("ctrl-z");
    shell.key_up("ctrl-z");
    assert!(
        shell.read_app(|app| !app.campaigns.all().iter().any(|c| c.id == second.id)),
        "B stays removed"
    );
    assert_eq!(order(&mut shell), before);
    assert_eq!(active(&mut shell), Some(first.id));
    assert!(!shell.has_target(&format!("Undo remove {}", first.name)));
    // Undo of B: only the registration comes back; the editor's words stay in its file.
    shell.click(&format!("Undo remove {}", second.name));
    assert!(shell.read_app(|app| app.campaigns.all().iter().any(|c| c.id == second.id)));
    assert_eq!(
        std::fs::read_to_string(&manifest).unwrap(),
        renamed,
        "Undo writes no campaign file"
    );
    // After Splat's own later save, Undo puts back only that campaign's entry: the later save
    // stays (a third campaign opened since), and the removed one does not open over it.
    shell.click(&format!("id:campaign-more-{}", first.id));
    shell.click_through(&["Remove…", "Remove from Splat"]);
    let third = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.id != second.id && Some(c.id) != app.campaigns.active_id())
            .map(|c| c.id)
            .expect("a third campaign")
    });
    shell.update_app(|app| app.campaigns.open_campaign(third));
    assert_eq!(active(&mut shell), Some(third));
    shell.click(&format!("Undo remove {}", first.name));
    assert!(
        shell.read_app(|app| app.campaigns.all().iter().any(|c| c.id == first.id)),
        "the removed campaign is back"
    );
    assert_eq!(active(&mut shell), Some(third), "the later save stays");
    shell.update_app(|app| app.campaigns.open_campaign(first.id));
    // A Campaign.md gone since the removal: Undo refuses, and makes no file.
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.click_through(&["Remove…", "Remove from Splat"]);
    std::fs::remove_file(&manifest).unwrap();
    // Ctrl+Z does what the Undo does: it refuses, and says why.
    shell.press("ctrl-z");
    let why = format!("Undo cannot put {} back", second.name);
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name.starts_with(&why)),
        "the refusal says why: {:?}",
        crate::gui::kit::probe::names()
    );
    assert!(
        shell.read_app(|app| !app.campaigns.all().iter().any(|c| c.id == second.id)),
        "a removed campaign whose Campaign.md is gone stays removed"
    );
    assert!(!manifest.exists(), "Undo makes no Campaign.md");
    shell.expect_bounds(
        &format!("Undo remove {}", second.name),
        "a refused Undo stays",
    );
    // The window's title names the open campaign and the page.
    assert_eq!(
        shell.read(|root| root.title.clone()),
        format!("{} · Settings — Splat", first.name)
    );
}

/// With no campaign, the add form is open; Add waits for a name and a folder, then adds the
/// campaign and says so in the footer.
#[test]
fn add_the_first_campaign() {
    for (w, h) in [(960, 1080), (1920, 1080)] {
        let mut shell = Shell::sized("empty", Seed::Empty, w as f32, h as f32);
        shell.click("Add campaign");
        shell.expect_bounds("Campaign name", "local setup opens directly");
        assert!(shell.shows_text("Optional. Connect to import campaigns and read characters."));
        shell.expect_no_target("Paste sign-in cookie", "the cookie waits for Connect");
        shell.capture(&format!("empty__06-settings-no-campaigns__{w}x{h}"));
        shell.click("Connect…");
        shell.type_text("fixture");
        shell.click("How to get your sign-in cookie");
        shell.capture(&format!("empty__06a-cookie-help__{w}x{h}"));
    }
    let mut shell = settings("empty", Seed::Empty);
    assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Account));
    shell.capture("empty__06-settings-no-campaigns__1200x800");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_reason_words()),
        Some("Enter a campaign name and a folder first.")
    );
    let folder = tempfile::tempdir().expect("a folder");
    let future = folder.path().join("not-created");
    shell.update_app(|app| app.campaigns.set_form_path(future.to_str().unwrap()));
    assert!(
        !shell.has_text(|words| words.contains("Will create") && words.contains("not-created"))
    );
    shell.update_app(|app| app.campaigns.set_form_path(""));
    shell.type_in("Campaign name", "Salt Road");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_reason_words()),
        Some("Choose a folder first.")
    );
    // Lookup stacks the panes and takes focus. Returning to the folder still has its Undo.
    shell.type_in("Folder", "x");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().1.to_owned()),
        "x"
    );
    shell.press("ctrl-k");
    shell.click("Folder");
    shell.press("ctrl-z");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().1.to_owned()),
        ""
    );
    shell.click("Close Lookup");
    let path = folder.path().to_string_lossy().into_owned();
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    shell.click("Add campaign");
    assert_eq!(shell.read_app(|app| app.campaigns.all().len()), 1);
    assert_eq!(
        shell.read_app(|app| app.campaigns.active_campaign().map(|c| c.name)),
        Some("Salt Road".to_owned())
    );
    assert!(shell.has_target("Build an encounter"));
    shell.capture("empty__07-campaign-added__1200x800");

    let added = shell.campaign();
    // Register the same folder again. The name on disk wins and the DM can edit it afterward.
    let manifest = added.path.join("Campaign.md");
    let before = std::fs::read(&manifest).unwrap();
    shell.click(&format!("id:campaign-more-{}", added.id));
    shell.click_through(&["Remove…", "Remove from Splat"]);
    shell.type_in("Campaign name", "Another name");
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    assert!(shell.has_text(|text| text.contains("Campaign.md") && text.contains("Edit details")));
    shell.click("id:campaign-add");
    assert_eq!(shell.campaign(), added);
    assert_eq!(std::fs::read(manifest).unwrap(), before);
    shell.update_and_notify(|root| root.app.campaigns.choose(None));
    shell.expect_no_target("Build an encounter", "the added campaign is not active");
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(added.id)));
    assert!(shell.has_target("Build an encounter"));
    shell.click(&format!("id:campaign-edit-{}", added.id));
    assert!(shell.read_app(|app| app.campaigns.form_words().0 == "Salt Road"));
}

/// Settings → Recording and processing draws its groups.
#[test]
fn recording_tab() {
    let mut shell = settings("settings-recording", Seed::Campaign);
    shell.block_draft_writes(None);
    shell.click("Recording and processing");
    assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Recording));
    assert!(shell.has_target("Speech API key"));
    let save = shell.expect_bounds("Save settings", "the recording form's Save");
    shell.capture("settings-recording__01-tab__1200x800");
    // Reset puts Splat's own instructions back, and the DM's words wait in a result with Undo.
    // A: the first pass; an unrelated B: the second pass. Undo of A brings A's words back on
    // screen and in the settings, and B's reset stays.
    // Beside Lookup, both services share one narrow column: the keyboard has to scroll.
    use crate::processing::settings::view::Prompt;
    let prompt = |shell: &mut Shell, which: Prompt| {
        shell.read_app(move |app| app.processing.prompt(which).to_owned())
    };
    let defaults = (
        prompt(&mut shell, Prompt::Clean),
        prompt(&mut shell, Prompt::Review),
    );
    shell.click("Transcript and summary instructions");
    shell.press("ctrl-k");
    let stacked_save = shell.expect_bounds("Save settings", "Save beside Lookup");
    let hints_save = |shell: &mut Shell| {
        shell
            .texts()
            .iter()
            .any(|(text, bounds)| text == "Ctrl+S" && stacked_save.contains(&bounds.center()))
    };
    assert!(!hints_save(&mut shell), "Lookup owns the keyboard");
    // A control that gains the keyboard by Tab comes whole into view, and the DM's own wheel
    // is not pulled back: the wheel takes the speech model's field, which has the keyboard,
    // out of view; each Tab after it brings the next control whole into view.
    let beside = gpui::point(
        shell.expect_bounds("Speech model", "left column").left() + crate::gui::theme::XS,
        px(400.0),
    );
    let wheel = |by: f32| gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(by)));
    let whole = |shell: &mut Shell| {
        shell.settle();
        let (bounds, view) = crate::gui::kit::probe::focused().expect("a control has the keyboard");
        // In its clip, and in the window (a button's clip is its own box).
        let window = gpui::Bounds::new(gpui::Point::default(), shell.size());
        [view, window].iter().all(|room| {
            bounds.top() >= room.top()
                && bounds.bottom() <= room.bottom()
                && bounds.left() >= room.left()
                && bounds.right() <= room.right()
        })
    };
    shell.click("Speech model");
    assert!(hints_save(&mut shell), "the form owns Ctrl+S again");
    shell.scroll(beside, wheel(-2000.0), gpui::Modifiers::default());
    assert!(
        !whole(&mut shell),
        "the wheel took the field out of view, and it stays out"
    );
    assert_eq!(
        shell.expect_bounds("Save settings", "Save stays above the scroll"),
        stacked_save
    );
    assert!(shell.has_text(|words| words.contains("until you select Process")));
    // Before each Tab the wheel takes the view to the tab's top, so the next control, further
    // down, is out of view; the walk passes text fields (gpui-base asks) and kit controls (one
    // canvas).
    let mut canvases = 0;
    let mut moved = 0;
    for _ in 0..8 {
        shell.scroll(beside, wheel(2000.0), gpui::Modifiers::default());
        crate::gui::kit::probe::most_scroll_moves();
        let (_, before) = crate::gui::kit::probe::reveals();
        shell.press("tab");
        assert!(
            whole(&mut shell),
            "the control with the keyboard is whole in view: {:?}",
            crate::gui::kit::probe::focused()
        );
        // A reveal costs one canvas, in the one frame the keyboard moved, and none after (a
        // text field asks through gpui-base, with no canvas).
        let (last, all) = crate::gui::kit::probe::reveals();
        assert!(
            all - before <= 1,
            "at most one reveal for one Tab: {}",
            all - before
        );
        assert_eq!(
            last, 0,
            "a frame where the keyboard stayed builds no reveal"
        );
        canvases += all - before;
        moved += usize::from(all > before && crate::gui::kit::probe::most_scroll_moves() > 0);
    }
    assert!(
        canvases > 0 && moved > 0,
        "the walk reached a kit control out of view: {canvases} canvases, {moved} moved"
    );
    shell.click("Close Lookup");
    shell.type_in("First pass: clean and mark", " Keep the bard’s rhymes.");
    // The first editor's long text takes the wheel over it, as any text with room to scroll
    // does; beside the form, the wheel scrolls the tab.
    shell.scroll(beside, wheel(-2000.0), gpui::Modifiers::default());
    shell.type_in("Second pass: check and summarize", " Short.");
    // The keyboard is never caught in an editor of several lines: Tab leaves it and types no
    // indent, and Shift+Tab comes back to it.
    let typed = prompt(&mut shell, Prompt::Review);
    let in_editor = |shell: &mut Shell| {
        shell.settle();
        let editor = shell
            .bounds("Second pass: check and summarize")
            .expect("the editor");
        crate::gui::kit::probe::focused()
            .is_some_and(|(bounds, _)| editor.contains(&bounds.center()))
    };
    assert!(in_editor(&mut shell), "the editor has the keyboard");
    shell.press("tab");
    assert_eq!(
        prompt(&mut shell, Prompt::Review),
        typed,
        "Tab typed nothing"
    );
    assert!(!in_editor(&mut shell), "Tab left the editor");
    shell.press("shift-tab");
    assert!(in_editor(&mut shell), "Shift+Tab came back to it");
    assert_eq!(
        prompt(&mut shell, Prompt::Review),
        typed,
        "Shift+Tab typed nothing"
    );
    let mine = prompt(&mut shell, Prompt::Clean);
    assert!(mine.contains("Keep the bard’s rhymes."), "{mine}");
    shell.click_through(&[
        "Reset: First pass: clean and mark",
        "Reset: Second pass: check and summarize",
    ]);
    assert_eq!(prompt(&mut shell, Prompt::Clean), defaults.0);
    assert_eq!(prompt(&mut shell, Prompt::Review), defaults.1);
    shell.capture("settings-recording__02-instructions-reset__1200x800");
    shell.click("Undo change to first pass instructions");
    assert_eq!(prompt(&mut shell, Prompt::Clean), mine);
    assert_eq!(prompt(&mut shell, Prompt::Review), defaults.1, "B stays");
    // The editor follows the setting (`kit::field`'s `follow`): A's words are back on screen.
    shell.capture("settings-recording__03-reset-undone__1200x800");
    assert!(!shell.has_target("Undo change to first pass instructions"));
    // An edit of the second pass ends its Reset's Undo: the Undo would write over the edit.
    shell.type_in("Second pass: check and summarize", "!");
    assert!(!shell.has_target("Undo change to second pass instructions"));
    // One rule for the tab: every change above waits for Save settings. Nothing is in use yet,
    // the rail names the draft, and Ctrl+S saves it.
    let in_use =
        |shell: &mut Shell| shell.read_app(|app| app.processing.in_use().clean_prompt.clone());
    let rail = |shell: &mut Shell| shell.shows_text("Recording settings draft");
    assert_eq!(
        in_use(&mut shell),
        defaults.0,
        "an edit is not in use before Save"
    );
    assert!(rail(&mut shell), "the rail names the draft");
    // Save changes from outlined to filled. The probe measures inside the border.
    assert_eq!(
        shell
            .expect_bounds("Save settings", "Save above the editors")
            .center()
            .y,
        save.center().y
    );
    shell.capture("settings-recording__04-unsaved__1200x800");
    // Closing asks first, and Keep editing comes back to this tab, from another one.
    shell.click("Touchpad");
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    shell.click("Keep editing");
    assert!(
        shell.read_app(|app| app.settings_tab == SettingsTab::Recording),
        "Keep editing opens the tab that holds the draft"
    );
    shell.click("Second pass: check and summarize");
    shell.press("ctrl-s");
    assert_eq!(in_use(&mut shell), mine, "Ctrl+S saved the form");
    assert!(!rail(&mut shell), "no draft is left");
    // `Choose input` on a session's recording opens this tab with the keyboard on the input
    // drop-down: a key opens its list.
    shell.click("Account and campaigns");
    shell.update_app(|app| app.sessions.wants_recording_input = true);
    assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Recording));
    shell.expect_no_target("Table microphone", "the list is closed");
    shell.press("enter");
    // The drop-down shows the form's choice, also before Save; the input in use changes on
    // Save only.
    shell.click("Table microphone");
    let input = |shell: &mut Shell| shell.read_app(|app| app.processing.in_use().input.clone());
    let shown = |shell: &mut Shell| {
        shell.click("Recording input");
        let shown = shell.has_target("Table microphone (checked)");
        shell.press("escape");
        shown
    };
    assert!(shown(&mut shell), "the drop-down shows the chosen input");
    assert_eq!(input(&mut shell), None, "not in use before Save");
    shell.press("ctrl-s");
    assert!(shown(&mut shell), "and after Save");
    assert_eq!(
        input(&mut shell).as_deref(),
        Some("table.mic"),
        "in use after Save"
    );
    shell.click("Speech model");
    shell.press("ctrl-a backspace");
    shell.screen_reader();
    assert_eq!(
        shell.accessible("TextInput", "Speech model")["description"],
        "Enter the model’s name."
    );
}

/// Both services need a key. With room for two columns their controls align. Beside Lookup
/// they stack, with the same two drafts and the same open instructions.
#[test]
fn recording_services_fit_the_page() {
    use crate::credentials::KeySlot;
    for (w, h) in [
        (960, 640),
        (960, 1080),
        (1200, 800),
        (1920, 1080),
        (1920, 2160),
        (3840, 2160),
    ] {
        let mut shell = Shell::sized("settings-recording", Seed::Campaign, w as f32, h as f32);
        shell.click_through(&["Settings", "Recording and processing"]);
        shell.capture(&format!("settings-recording__05-services__{w}x{h}"));
        shell.click_through(&[
            "Speech service",
            "whisper.cpp on this computer",
            "Transcript and summary service",
            "Ollama on this computer",
        ]);
        let local_keys = shell
            .visible_words()
            .filter(|words| words == "API key (optional)")
            .count();
        assert!(!shell.shows_text("Paste a key first."));
        shell.capture(&format!("settings-recording__11-local-services__{w}x{h}"));
        shell.click("Discard");
        assert!(!shell.shows_text("API key (optional)"));
        assert!(shell.has_text(|words| words.contains("For OpenAI,")));
        shell.click_through(&["Transcript and summary service", "Anthropic"]);
        let speech = shell.expect_bounds("Speech service", "speech choices");
        let summary = shell.expect_bounds("Transcript and summary service", "text choices");
        assert_eq!(speech.top(), summary.top());
        assert!(speech.right() < summary.left());
        for (service, key) in [
            (speech, "Speech API key"),
            (summary, "Transcript and summary API key"),
        ] {
            shell.expect_no_target(&format!("Save key: {key}"), "the form saves both keys");
            let input = shell.expect_bounds(key, "each key uses the service column");
            assert_eq!(service.right(), input.right());
            assert!(input.bottom() < px(h as f32), "{key}: {input:?}");
        }
        shell.type_in("Speech API key", "speech-fixture");
        shell.type_in("Transcript and summary API key", "text-fixture");
        shell.capture(&format!("settings-recording__06-keys__{w}x{h}"));
        if w == 960 && h == 1080 {
            shell.click("Transcript and summary instructions");
            shell.press("ctrl-k");
            let summary = shell.expect_bounds("Transcript and summary service", "stacked choice");
            assert!(
                summary.top()
                    > shell
                        .expect_bounds("Speech API key", "stacked key")
                        .bottom()
            );
            shell.capture("settings-recording__07-beside-lookup__960x1080");
            shell.press("escape");
            shell.expect_bounds("First pass: clean and mark", "the instructions stayed open");
            assert_eq!(
                shell.update_app(|app| [KeySlot::Speech, KeySlot::Llm]
                    .map(|slot| app.processing.key_view(slot).typing)),
                ["speech-fixture", "text-fixture"]
            );
        }
        let typing = |shell: &mut Shell| {
            shell.read_app(|app| {
                [KeySlot::Speech, KeySlot::Llm].map(|slot| app.processing.key_view(slot).typing)
            })
        };
        shell.click_through(&["Speech service", "Groq"]);
        assert_eq!(
            (
                local_keys,
                shell.has_text(|words| words.contains("For OpenAI,"))
            ),
            (2, false),
            "both local keys are optional and Groq has no OpenAI model hint"
        );
        assert_eq!(
            typing(&mut shell),
            ["", "text-fixture"],
            "only speech changed"
        );
        shell.click("Speech API key");
        shell.press("ctrl-z");
        assert_eq!(
            typing(&mut shell),
            ["", "text-fixture"],
            "the new input has no old Undo"
        );
        shell.type_in("Speech API key", "replacement");
        shell.click_through(&[
            "Discard",
            "Discard changes",
            "Undo discard of recording and processing changes",
        ]);
        assert_eq!(typing(&mut shell), ["", ""], "Undo cannot restore secrets");
        shell.press("ctrl-s");
        shell.type_in("Transcript and summary API key", "text-fixture");
        shell.press("ctrl-q");
        // The pasted key is outside recovery, so closing asks first.
        shell.click("Keep editing");
        shell.click("Save settings");
        let remove =
            "Remove transcript and summary key (Anthropic): Transcript and summary API key";
        assert!(shell.poll_until(200, |shell| shell.has_target(remove)));
        assert!(shell.read_app(|app| app.processing.has_key(KeySlot::Llm)));
        shell.click("Transcript and summary API key");
        shell.press("tab");
        shell.expect_unclipped(remove);
        shell.capture(&format!("settings-recording__08-saved-key__{w}x{h}"));
        shell.type_in("Transcript and summary API key", "second");
        let unsaved = shell.shows_text("Replacement key not saved.")
            && !shell.shows_text("Saved on this computer.");
        assert!(unsaved, "distinguish a replacement from the saved key");
        shell.press("ctrl-s");
        shell.expect_unclipped("Replace and save");
        shell.expect_unclipped("Cancel");
        assert!(
            !shell.has_text(|words| words.contains("text-fixture") || words.contains("second"))
        );
        shell.capture(&format!("settings-recording__12-replace__{w}x{h}"));
        shell.press("enter");
        assert_eq!(typing(&mut shell), ["", "second"], "Cancel keeps the paste");
        shell.click_through(&["Save settings", "Replace and save"]);
        assert!(shell.poll_until(200, |shell| shell.has_target(remove)));
        assert_eq!(typing(&mut shell), ["", ""]);
        shell.click(remove);
        let confirm = "Remove key";
        assert!(shell.shows_text("Remove transcript and summary key (Anthropic)?"));
        shell.expect_unclipped(confirm);
        shell.expect_unclipped("Cancel");
        shell.capture(&format!("settings-recording__09-remove-key__{w}x{h}"));
        for key in ["enter", "escape"] {
            shell.press(key);
            shell.expect_no_target(confirm, "the safe action keeps the key");
            assert!(shell.read_app(|app| app.processing.has_key(KeySlot::Llm)));
            shell.click(remove);
        }
        shell.click(confirm);
        assert!(shell.poll_until(200, |shell| shell.read_app(|app| {
            let key = app.processing.key_view(KeySlot::Llm);
            key.pending.is_none() && key.remove.is_none()
        })));
        assert!(!shell.read_app(|app| app.processing.has_key(KeySlot::Llm)));

        // Both versions start alike. Read the last line of each before choosing.
        use crate::processing::settings::view::Prompt;
        let shared = "Preserve the speaker's name and the scene.\n".repeat(20);
        let mine = format!("{shared}Leave pauses in.");
        let theirs = format!("{shared}Remove pauses.");
        shell
            .update_and_notify(|root| root.app.processing.simulate_prompt_conflict(&mine, &theirs));
        let use_file = "Use the file\u{2019}s words";
        for choice in ["Compare changes", "Keep mine", use_file] {
            shell.expect_unclipped(choice);
        }
        shell.click("Compare changes");
        shell.expect_unclipped("Your draft");
        shell.expect_unclipped("In the file");
        shell.capture(&format!("settings-recording__10-compare__{w}x{h}"));
        for words in [&mine, &theirs] {
            shell.press("tab ctrl-a ctrl-c");
            assert_eq!(shell.clipboard_text().as_deref(), Some(words.as_str()));
        }
        shell.press("escape");
        assert!(shell.read_app(|app| app.processing.prompt(Prompt::Clean) == mine));
        shell.click(use_file);
        assert!(shell.read_app(|app| app.processing.prompt(Prompt::Clean) == theirs));
    }
}

/// The saved list is independent of the current service selections. Each extra
/// row in view allows inspection or removal without moving away from the form.
#[test]
fn saved_recording_services_layout() {
    use crate::credentials::KeySlot::{Llm, Speech};
    use crate::processing::settings::view::Setting;
    let sizes = crate::gui::harness::layout(
        "settings-recording-services",
        Seed::Campaign,
        |shell| {
            shell.click_through(&["Settings", "Recording and processing"]);
            shell.update_app(|app| {
                let settings = &mut app.processing;
                settings.choose_service(Llm, "Anthropic");
                for at in 0..18 {
                    settings.set_setting(
                        Setting::SpeechUrl,
                        &format!("https://speech.example.test/v1/{at}"),
                    );
                    settings.save_settings();
                    settings.simulate_keys();
                }
                settings.choose_service(Speech, "OpenAI");
                settings.save_settings();
                settings.simulate_keys();
            });
            shell.click("Saved services");
        },
        |shell| {
            let width = shell
                .expect_bounds("Speech API key", "service field")
                .size
                .width;
            let rows = shell.whole_rows("saved-service-remove-");
            assert_eq!(
                shell.read_app(|app| app.processing.saved_services().len()),
                20
            );
            assert!(!shell.has_text(|text| text.contains("fixture")));
            (width, rows)
        },
    );
    assert!(
        sizes.narrow.0 < sizes.desktop.0,
        "wider fields show longer addresses"
    );
    assert!(sizes.compact.0 < sizes.desktop.0);
    assert!(sizes.minimum.1 < sizes.narrow.1, "{sizes:?}");
    assert!(sizes.desktop.1 < sizes.tall.1, "{sizes:?}");
    assert_eq!(
        sizes.tall, sizes.full_4k,
        "the form columns stop at the reading width"
    );
}

/// Read and remove an inactive service without losing a draft for another one.
#[test]
fn saved_recording_services_remove_one_inactive_key() {
    use crate::credentials::KeySlot::{Llm, Speech};
    let mut shell = settings("settings-recording-inactive", Seed::Campaign);
    shell.click_through(&[
        "Recording and processing",
        "Transcript and summary service",
        "Anthropic",
    ]);
    shell.type_in("Speech API key", "first-speech-fixture");
    shell.type_in("Transcript and summary API key", "text-fixture");
    shell.press("ctrl-s");
    assert!(shell.poll_until(200, |shell| shell.read_app(|app| {
        [Speech, Llm]
            .into_iter()
            .all(|slot| app.processing.key_view(slot).saved)
    })));
    shell.click_through(&["Speech service", "Groq"]);
    shell.type_in("Speech API key", "second-speech-fixture");
    shell.click("Save settings");
    assert!(shell.poll_until(200, |shell| {
        shell.read_app(|app| app.processing.key_view(Speech).saved)
    }));
    shell.type_in("Speech API key", "pending-fixture");
    shell.click("Saved services");
    let remove = "Remove speech key (OpenAI): Saved services";
    shell.click(remove);
    shell.expect_unclipped("Remove key");
    assert!(shell.shows_text("Remove speech key (OpenAI)?"));
    shell.click("Remove key");
    assert!(shell.poll_until(200, |shell| !shell.has_target(remove)));
    assert!(shell.read_app(|app| {
        let settings = &app.processing;
        settings.saved_services().len() == 2
            && settings.has_key(Speech)
            && settings.has_key(Llm)
            && settings.key_view(Speech).typing == "pending-fixture"
    }));
    shell.click_through(&["Discard", "Discard changes"]);
    assert!(shell.read_app(|app| {
        let settings = &app.processing;
        settings.key_view(Speech).typing.is_empty()
            && settings.has_key(Speech)
            && settings.has_key(Llm)
    }));
}

/// Signed in, with Add from D&D Beyond's list of the account's campaigns read.
fn remote_list(shell: &mut Shell) {
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    if !shell.has_target("Add Salt Road from D&D Beyond") {
        shell.click("Add from D&D Beyond");
    }
    shell.poll_until(200, |shell| shell.read_app(|app| app.dndbeyond.loaded()));
    shell.settle();
    assert!(shell.has_target("Add Salt Road from D&D Beyond"));
}

/// Signed in (scenario `signed-in` 02, 03): Add from D&D Beyond lists the account's campaigns, an
/// added one as Added and the others with Add…, which opens the import form under its row.
/// On Link and folder, a D&D Beyond campaign linked to another campaign is a blocked choice
/// with its reason: choosing it changes nothing.
#[test]
fn signed_in_remote_list_and_link() {
    let mut shell = settings("signed-in", Seed::Campaign);
    remote_list(&mut shell);
    // The added campaign is listed, as Added, with no Add….
    assert!(
        shell.read_app(|app| app
            .dndbeyond
            .remotes()
            .find(|remote| remote.name == "The Emberfall Marches")
            .is_some_and(|remote| app.campaigns.is_added(remote.id))),
        "The Emberfall Marches is listed and added"
    );
    assert!(!shell.has_target("Add The Emberfall Marches from D&D Beyond"));
    // Refresh stands at its words' width, not the section's.
    let refresh = shell.expect_bounds("Refresh from D&D Beyond", "Refresh");
    let add = shell.expect_bounds("Add Salt Road from D&D Beyond", "Add…");
    assert!(
        refresh.right() < add.right() + crate::gui::theme::L,
        "Refresh is not stretched to the section: {refresh:?}"
    );
    shell.capture("signed-in__02-remote-campaign-list__1200x800");
    shell.click("Add Salt Road from D&D Beyond");
    assert!(
        shell.read_app(|app| app
            .dndbeyond
            .remotes()
            .any(|remote| remote.name == "Salt Road" && app.campaigns.importing(remote.id))),
        "Add… opens the import form of that campaign"
    );
    shell.capture("signed-in__03-import-remote-campaign__1200x800");
    shell.replace_in("Campaign name", "Partial import");
    add_from_switcher(&mut shell);
    assert!(shell.read_app(|app| app.campaigns.form_words() == ("", "")));
    shell.type_text("Local draft");
    shell.click("Add Salt Road from D&D Beyond");
    assert!(shell.read_app(|app| app.campaigns.form_words().0 == "Partial import"));
    add_from_switcher(&mut shell);
    assert!(shell.read_app(|app| app.campaigns.form_words() == ("Local draft", "")));
    shell.click("Add Salt Road from D&D Beyond");
    // Folding a partial import leaves the local Add command and both drafts available.
    shell.click("Add from D&D Beyond");
    shell.expect_unclipped("Add campaign");
    shell.click("Add campaign");
    assert!(shell.read_app(|app| !app.campaigns.import_open()));
    assert!(shell.read_app(|app| app.campaigns.form_words() == ("Local draft", "")));
    shell.click_through(&["Add from D&D Beyond", "Add Salt Road from D&D Beyond"]);
    assert!(shell.read_app(|app| app.campaigns.form_words().0 == "Partial import"));
    // The link picker: a campaign another local campaign links is blocked, with its reason.
    shell.click_through(&["Campaign", "Link and folder"]);
    let (choices, current) = shell.read_app(|app| {
        (
            app.dndbeyond.link_choices(&app.campaigns),
            app.campaigns
                .active_campaign()
                .and_then(|campaign| campaign.dndbeyond_campaign_id),
        )
    });
    let (_, name, _) = choices
        .iter()
        .find(|(_, _, lock)| lock.is_some())
        .expect("a campaign linked elsewhere")
        .clone();
    shell.click("D&D Beyond campaign link");
    shell.expect_bounds(&name, "the blocked choice is listed");
    shell.capture("campaign-link__03-link-blocked-choice__1200x800");
    shell.click(&name);
    assert_eq!(
        shell.read_app(|app| app
            .campaigns
            .active_campaign()
            .and_then(|campaign| campaign.dndbeyond_campaign_id)),
        current,
        "a blocked choice changes nothing"
    );
    // An open campaign with no link: each remote campaign is offered to it as a link (not only
    // as a second, new campaign), and the press leads to the link's result on Link and folder.
    let open = shell.read_app(|app| app.campaigns.active_campaign().expect("one is open"));
    shell.update_app(|app| {
        app.campaigns.cancel_import();
        app.campaigns.link(None).unwrap();
    });
    // The picker stays open after a blocked choice; a press outside it would only close it.
    shell.press("escape");
    shell.click("Settings");
    let salt = shell.read_app(|app| {
        app.dndbeyond
            .remotes()
            .find(|remote| remote.name == "Salt Road")
            .map(|remote| remote.id.to_owned())
            .expect("Salt Road")
    });
    shell.click(&format!("Link Salt Road to {}", open.name));
    assert_eq!(
        shell.read_app(|app| app
            .campaigns
            .active_campaign()
            .and_then(|campaign| campaign.dndbeyond_campaign_id)),
        Some(salt)
    );
    assert!(shell.read_app(
        |app| app.page == Page::Campaign && app.campaign_tab() == crate::CampaignTab::Link
    ));
    // The link's result there has Undo: the campaign has no link again.
    assert!(shell.has_target("Campaign link saved."));
    shell.click("Undo link campaign");
    assert_eq!(
        shell.read_app(|app| app
            .campaigns
            .active_campaign()
            .and_then(|campaign| campaign.dndbeyond_campaign_id)),
        None,
        "Undo puts back no link"
    );
    assert!(!shell.has_target("Undo link campaign"));
    // In a short window the import form opens below the fold: Add… brings it into view whole,
    // down to its Cancel, once (R30).
    let height = px(560.0);
    let mut shell = Shell::with_size("signed-in", Seed::Campaign, size(px(1200.0), height));
    shell.click("Settings");
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    if !shell.has_target("Add Salt Road from D&D Beyond") {
        shell.click("Add from D&D Beyond");
    }
    shell.poll_until(200, |shell| shell.read_app(|app| app.dndbeyond.loaded()));
    shell.settle();
    shell.click("Add Salt Road from D&D Beyond");
    let cancel = shell.expect_bounds("Cancel", "the import form's Cancel");
    assert!(
        cancel.bottom() <= height,
        "the import form came into view: Cancel at {cancel:?}"
    );
    // The reveal is once: the DM's own scroll afterwards stays.
    let top = cancel.top();
    shell.scroll(
        gpui::point(px(400.0), px(300.0)),
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(120.0))),
        gpui::Modifiers::default(),
    );
    let after = shell.expect_bounds("Cancel", "the import form's Cancel");
    assert!(
        after.top() > top,
        "the page scrolls back up and stays: {after:?}"
    );

    // Add… opened by a key with its row at the column's bottom edge, in a window short enough
    // that the list scrolls: the form comes into view in one move of the column, its reveal in
    // place of its name field's own ask.
    let mut shell = Shell::sized("signed-in-short", Seed::Campaign, 960.0, 480.0);
    // Shorter than the smallest Splat is built for: the page opens as a link opens it.
    shell.show_page(Page::Settings);
    remote_list(&mut shell);
    // The last campaign with Add…, its row at the column's bottom edge.
    let last = shell.read_app(|app| {
        app.dndbeyond
            .remotes()
            .filter(|remote| !app.campaigns.is_added(remote.id))
            .last()
            .map(|remote| remote.name.to_string())
            .expect("a campaign to add")
    });
    let add = format!("Add {last} from D&D Beyond");
    let add = add.as_str();
    let on_add = |shell: &mut Shell| {
        shell.settle();
        let row = shell.bounds(add);
        crate::gui::kit::probe::focused()
            .zip(row)
            .is_some_and(|((focused, _), row)| row.contains(&focused.center()))
    };
    for _ in 0..80 {
        if on_add(&mut shell) {
            break;
        }
        shell.press("tab");
    }
    assert!(on_add(&mut shell), "Tab reaches Add…");
    let view = shell.read(|root| root.pages.settings.scroll.bounds());
    let row = shell.bounds(add).expect("Add…");
    assert!(
        row.bottom() <= view.bottom() && view.bottom() - row.bottom() < row.size.height * 2.0,
        "the row is in view at the bottom edge, with no room for the form under it: {row:?} in \
         {view:?}"
    );
    crate::gui::kit::probe::most_scroll_moves();
    shell.press("enter");
    let name = shell.bounds("Campaign name").expect("the import form");
    assert_eq!(
        crate::gui::kit::probe::most_scroll_moves(),
        1,
        "the column moved once in a frame: {name:?} in {view:?}, row {row:?}"
    );
    assert!(
        view.contains(&name.origin) && view.contains(&name.bottom_right()),
        "the form's name field is in view: {name:?} in {view:?}"
    );
}

/// Not connected, in the narrow tab: the add form's `connect your account` opens the account's
/// sign-in form below the campaigns and brings it into view, with the cookie field ready.
#[test]
fn connect_from_the_add_form_comes_into_view() {
    let height = px(480.0);
    let mut shell = Shell::with_size("settings", Seed::Campaign, size(px(960.0), height));
    // The window is shorter than the smallest Splat is built for (960 x 1080), so the rail's
    // lower targets do not fit in it: the page opens as a link opens it.
    shell.show_page(Page::Settings);
    if !shell.has_target("connect your account") {
        shell.click("Add campaign");
    }
    shell.click("connect your account");
    let field = shell.expect_bounds("Paste sign-in cookie", "the sign-in form");
    assert!(
        field.top() >= px(0.0) && field.bottom() <= height,
        "the cookie field came into view: {field:?}"
    );
}

/// Scenario `campaign-copy-registered`, step 01: a copy of the campaign's folder, added as a
/// campaign, is registered as a new campaign with a result that says so.
#[test]
fn campaign_copy_registered() {
    const NAME: &str = "Emberfall Again";
    let mut shell = settings("campaign-copy-registered", Seed::Campaign);
    let active = shell.campaign();
    let copy = active.path.with_file_name("emberfall-copy");
    std::fs::create_dir_all(&copy).unwrap();
    std::fs::copy(active.path.join("Campaign.md"), copy.join("Campaign.md")).unwrap();
    let original_manifest = std::fs::read(copy.join("Campaign.md")).unwrap();
    if !shell.has_target("Campaign name") {
        shell.click("Add campaign");
    }
    shell.click("Campaign name");
    shell.type_text(NAME);
    let path = copy.to_string_lossy().into_owned();
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    shell.click("id:campaign-add");
    shell.click("Register as a new campaign");
    assert!(
        shell.read_app(|app| app.campaigns.all().iter().any(|c| c.name == NAME)),
        "the copy is registered"
    );
    shell.expect_no_target("Campaign name", "registering a copy closes Add");
    // The rail's status link wraps at the rail's edge ("Session folder not / found"), and is never
    // cut there.
    let status = shell.expect_bounds("Session folder not found", "the rail's status link");
    assert!(
        status.size.height > crate::gui::theme::Type::Small.line_px() * 1.5,
        "the status's word wraps onto a second line: {status:?}"
    );
    shell.capture("campaign-copy-registered__01-copy-registered__1200x800");
    let registered = shell.campaign();
    // Editing one campaign and removing another leave the copy's own Undo intact.
    let edit = format!("id:campaign-edit-{}", active.id);
    shell.click(&edit);
    shell.replace_in("Campaign name", "Emberfall revised");
    shell.click("Save details");
    assert!(shell.has_target("Undo register campaign"));
    let other = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|campaign| campaign.id != active.id && campaign.id != registered.id)
            .unwrap()
            .clone()
    });
    shell.click(&format!("id:campaign-more-{}", other.id));
    shell.click_through(&["Remove…", "Remove from Splat"]);
    assert!(shell.has_target("Undo register campaign"));
    for current in [Some(active.id), None, Some(registered.id)] {
        shell.update_and_notify(|root| root.app.campaigns.choose(current));
        assert_eq!(
            shell.has_target("Build an encounter"),
            current == Some(registered.id)
        );
        assert!(shell.has_target("Undo register campaign"));
    }
    shell.click("Build an encounter");
    assert_eq!(shell.page(), Page::Encounters);
    assert_eq!(shell.campaign().id, registered.id);
    // Undo register returns to the previous campaign, so the details Undo ends here too.
    shell.click_through(&["Settings", &edit]);
    shell.replace_in("Campaign name", "Discarded name");
    shell.click("Discard");
    assert!(shell.has_target("Undo discard of Campaign details"));
    shell.click("Undo register campaign");
    assert_eq!(shell.campaign().id, active.id);
    assert_eq!(shell.campaign().name, "Emberfall revised");
    assert_eq!(
        std::fs::read(copy.join("Campaign.md")).unwrap(),
        original_manifest
    );
    assert!(shell.read_app(|app| app.campaigns.all().iter().all(|c| c.id != other.id)));
    assert!(shell.has_target(&format!("Undo remove {}", other.name)));
    shell.expect_no_target("Undo discard of Campaign details", "Undo changed campaigns");
}

/// The menu belongs to the chosen row. Preview is a question, with Cancel on Enter.
#[test]
fn archive_cleanup_in_the_campaign_menu() {
    use std::time::{Duration, SystemTime};
    for (width, height) in [(1200, 800), (1200, 560), (960, 640), (960, 480)] {
        let mut shell = Shell::sized("archives", Seed::Campaign, width as f32, height as f32);
        let campaign = shell.read_app(|app| app.campaigns.all()[1].clone());
        let active = shell.read_app(|app| app.campaigns.active_campaign().unwrap());
        let more = format!("id:campaign-more-{}", campaign.id);
        let capture = |shell: &mut Shell, stage: &str| {
            shell.capture(&format!("settings-archives__{stage}__{width}x{height}"));
        };
        let make = |root: &std::path::Path, file: &str| {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let old = SystemTime::now() - Duration::from_secs(40 * 86400);
            splat_campaign::file_batch::create_dated(&path, b"old", Some(old)).unwrap();
            path
        };
        let file = "Characters/D&D Beyond/Bard.md.splat-archive";
        let other = make(&active.path, file);
        let edited = make(&campaign.path, file);
        let items = ["Boots", "Cloak", "Dagger", "Ring", "Wand"].map(|name| {
            make(
                &campaign.path,
                &format!("Campaign Package/Items/{name}.md.splat-archive.1"),
            )
        });
        shell.press("ctrl-,");
        let shortcut = format!("id:campaign-archives-{}", campaign.id);
        assert!(
            shell.poll_until(150, |shell| shell.has_target(&shortcut)),
            "Settings shows a clean-up action before opening the menu"
        );
        assert!(shell.shows_text("6 archives older than 30 days"));
        assert!(shell.shows_text("1 archive older than 30 days"));
        let linked = shell
            .text_bounds(|s| s == "Linked to Quiet Harbor (D&D Beyond)")
            .unwrap();
        let notice = shell
            .text_bounds(|s| s == "6 archives older than 30 days")
            .unwrap();
        assert_eq!(notice.origin.x, linked.origin.x, "align the two statuses");
        capture(&mut shell, "campaigns");
        let matches = |shell: &mut Shell| {
            assert!(
                shell.poll_until(200, |shell| {
                    shell.has_target("Delete for good")
                        && shell.shows_text("6 archives older than 30 days.")
                }),
                "the chosen campaign and age open directly in the preview"
            );
        };
        shell.click(&shortcut);
        matches(&mut shell);
        capture(&mut shell, "preview");
        shell.press("enter");
        assert!(
            !shell.has_target("Delete for good")
                && edited.exists()
                && items.iter().all(|p| p.exists())
        );
        shell.click(&more);
        capture(&mut shell, "menu");
        shell.click("Clean up archives…");
        assert!(shell.poll_until(200, |shell| {
            shell.shows_text("0 archives older than 90 days.")
        }));
        capture(&mut shell, "age");
        shell.expect_no_target("Delete for good", "no files at the default age");
        shell.click("30 days");
        matches(&mut shell);
        shell.press("enter");
        assert!(
            !shell.has_target("Delete for good")
                && edited.exists()
                && items.iter().all(|p| p.exists())
        );
        shell.click(&shortcut);
        matches(&mut shell);
        let paths = |shell: &mut Shell| {
            let mut folder = String::new();
            let mut paths = Vec::new();
            for word in shell.visible_words() {
                if word.contains(".splat-archive") {
                    paths.push(format!("{folder}/{word}"));
                } else if word.contains('/') {
                    folder = word;
                }
            }
            paths
        };
        let delete = shell.bounds("Delete for good").unwrap();
        shell.click("Next");
        capture(&mut shell, "last");
        assert_eq!(
            shell.bounds("Delete for good").unwrap(),
            delete,
            "the delete action stays in place on a short last page"
        );
        assert_eq!(paths(&mut shell), [file]);
        shell.click("Previous");
        let expected = items.each_ref().map(|path| {
            path.strip_prefix(&campaign.path)
                .unwrap()
                .display()
                .to_string()
        });
        assert_eq!(paths(&mut shell), expected);
        std::fs::write(&edited, "new words").unwrap();
        shell.click("Delete for good");
        assert!(shell.poll_until(200, |shell| shell.shows_text("Deleted 5 archives.")));
        capture(&mut shell, "result");
        assert!(shell.has_text(|words| words.contains("Bard.md.splat-archive")));
        assert!(items.iter().all(|path| !path.exists()));
        assert_eq!(std::fs::read_to_string(&edited).unwrap(), "new words");
        assert!(other.exists());
        shell.press("escape");
        assert!(shell.read(|root| root.pages.settings.archives.is_none()));
        assert!(
            shell.poll_until(150, |shell| {
                !shell.has_target(&shortcut) && shell.shows_text("1 archive older than 30 days")
            }),
            "only the campaign with an old archive keeps its clean-up action"
        );
        assert_eq!(
            shell.read_app(|app| app.campaigns.active_id()),
            Some(active.id)
        );
    }
}
