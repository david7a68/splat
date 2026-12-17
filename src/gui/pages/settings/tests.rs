//! Settings: screenshots of the `settings` and `empty` scenarios' main states, and the
//! account tab's flows (Connect, Disconnect, Edit details, Add and undoable removal).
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
    let switcher = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with("Active campaign: ") && !name.ends_with(" value")
    })
    .expect("the switcher");
    shell.click(&switcher);
    shell.click(crate::gui::harness::Query::menu("Add campaign"));
    assert_eq!(shell.page(), Page::Settings);
    assert!(shell.read_app(|app| app.campaigns.form_open()));
    assert!(
        shell.read_app(|app| app.campaigns.editing().is_none() && !app.campaigns.import_open())
    );
}

#[test]
fn switcher_and_folder_locks_name_the_available_exit() {
    use crate::gui::pages::run::test_open::{open_saved, start};
    let mut shell = Shell::new("settings-fight-lock", Seed::Groups);
    let check = |shell: &mut Shell, exit: &str| {
        shell.read_app(|app| {
            let reason = app.blocked_switch();
            let folder = crate::campaigns::Campaigns::link_lock(app.blocked_campaign_edit());
            assert!(
                reason.is_some_and(|words| words.starts_with(exit))
                    && folder.is_some_and(|words| words.starts_with(exit)),
                "expected {exit} in the switcher and folder lock, got {reason:?} and {folder:?}"
            );
        });
    };
    let original = shell.campaign().id;
    shell.update_app(|app| {
        let other = app
            .campaigns
            .all()
            .iter()
            .find(|c| c.name == crate::fixtures::QUIET_CAMPAIGN)
            .unwrap()
            .clone();
        app.campaigns.start_edit(&other, false);
        app.campaigns.set_form_name("Quiet Harbor renamed");
        app.campaigns.commit_form();
    });
    start(&mut shell, "Encounters/Shrine of Cinders.md");
    check(&mut shell, "Close the fight");
    open_saved(&mut shell, crate::fixtures::RUN);
    check(&mut shell, "Pause the fight");
    shell.click("Settings");
    remote_list(&mut shell);
    shell.click("Open Quiet Harbor renamed from D&D Beyond");
    assert_eq!(
        shell.campaign().id,
        original,
        "a linked route respects the fight lock"
    );
    shell.click("id:active-campaign");
    shell.click(crate::gui::harness::Query::menu("Back to fight"));
    assert_eq!(shell.page(), Page::Run);
    shell.click("End fight…");
    shell.type_text("Fled");
    shell.press("enter");
    check(&mut shell, "Close the fight");
}

/// The state the `settings` scenario's campaign steps start from (after the account steps): the
/// paused run read, the cookie typed, and the account connected and then lost, so the party's sync
/// stopped and the rail says so.
fn after_the_account_steps(shell: &mut Shell) {
    shell.settle();
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    // Combat sync starts once the party's sheet is read (on a thread).
    shell.wait_until("combat sync", |root| {
        root.app.party.combat().is_some_and(|sync| sync.enabled)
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
    let field = shell.expect_unclipped("Paste sign-in cookie");
    shell.type_text("synthetic-not-a-real-cookie");
    shell.expect_unclipped("Cancel");
    assert_eq!(
        shell.expect_unclipped("Paste sign-in cookie"),
        field,
        "pasting keeps the field in place"
    );
    assert!(
        !shell.read_app(|app| app.settings.remember()),
        "first Enter signs in for this session only"
    );
    shell.press("enter");
    assert!(
        shell.poll_until(200, |shell| shell
            .read_app(|app| app.settings.account() == Account::Failed)),
        "Enter submits a sign-in"
    );
    shell.click("Cancel");
    assert!(
        shell.read_app(|app| app.settings.cookie().is_empty()
            && app.settings.account() == Account::NotConnected)
    );
    shell.expect_no_target("Paste sign-in cookie", "the failed attempt closed");
    shell.click("Connect…");
    shell.press("ctrl-z");
    assert!(shell.read_app(|app| app.settings.cookie().is_empty()));
    shell.type_text("synthetic-not-a-real-cookie");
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
    let lookup = shell.expect_unclipped("id:nav-lookup");
    let settings = shell.expect_unclipped("id:nav-settings");
    for (state, step) in [
        (Account::Busy, "05-account-connecting"),
        (Account::Connected, "06-account-connected"),
        (Account::KeyringWarning, "07-account-keyring-warning"),
        (Account::Failed, "04-connect-failed"),
    ] {
        shell.update_app(|app| app.settings.simulate(state));
        assert_eq!(shell.expect_unclipped("id:nav-lookup"), lookup, "{state:?}");
        assert_eq!(
            shell.expect_unclipped("id:nav-settings"),
            settings,
            "{state:?}"
        );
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
    assert_eq!(
        shell.read_app(|app| app.settings.rail_status().word),
        "Connected"
    );
    shell.click("Disconnect");
    shell.expect_unclipped("Keep the connection");
    shell.press("enter");
    assert_eq!(
        shell.read_app(|app| app.settings.account()),
        Account::Connected,
        "Enter cancels Disconnect"
    );
    shell.update_app(|app| app.settings.simulate(Account::RemovalFailed));
    shell.click("Recording and processing");
    shell.click("id:rail-account");
    assert!(shell.shows_text("Could not remove saved sign-in"));
    shell.expect_no_target(
        "Paste sign-in cookie",
        "failed removal never asks for a new cookie",
    );
    shell.expect_unclipped("Try again");
    shell.update_app(|app| app.settings.simulate(Account::RemovalWarning));
    shell.expect_unclipped("Try again");
    assert!(shell.has_text(|word| word.contains("earlier sign-in")));
    // The keyring warning names the sign-in; Try again opens the sign-in form, whose
    // cookie field asks for the keyboard.
    shell.update_app(|app| app.settings.simulate(Account::KeyringWarning));
    assert!(!shell.has_target("Paste sign-in cookie"));
    shell.click("Try again");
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
    // Narrow and wide accounts offer the same direct action and safe return.
    shell.update(|root, _, _| {
        root.pages.settings.account_open = false;
        root.app.settings.simulate(Account::Connected);
    });
    shell.click("Disconnect");
    shell.press("escape");
    assert!(shell.has_target("Disconnect"));
    shell.update_app(|app| app.settings.simulate(Account::Disconnecting));
    assert!(shell.shows_text("Disconnecting…"));
    shell.expect_no_target("Cancel", "a disconnect is already committed");
    shell.update_app(|app| app.settings.simulate(Account::Restoring));
    shell.click("Cancel");
    assert_eq!(
        shell.read_app(|app| app.settings.account()),
        Account::NotConnected
    );
    shell.click("Connect…");
    shell.type_text("fixture");
    shell.press("enter");
    assert!(
        shell.has_target("Remove and connect"),
        "Enter asks before removing an earlier sign-in"
    );
    shell.press("escape");
    shell.click("id:account-remember");
    shell.click("Connect");
    assert!(
        shell.has_target("Replace and connect"),
        "Connect asks before replacing a saved sign-in"
    );
    shell.click("Keep the sign-in");
    shell.update_app(|app| {
        app.settings.set_cookie("synthetic-not-a-real-cookie");
        app.settings.simulate(Account::Busy);
    });
    assert!(shell.has_target("Cancel"));
    assert!(
        shell.has_target("Paste sign-in cookie"),
        "the busy form stays in place"
    );
    shell.update_app(|app| app.settings.simulate(Account::Failed));
    assert!(shell.has_target("Paste sign-in cookie"));
    shell.click("Recording and processing");
    shell.click("id:rail-account");
    assert!(shell.read_app(|app| app.settings_tab == crate::SettingsTab::Account));
    shell.expect_unclipped("Paste sign-in cookie");
    assert!(shell.has_text(|words| words.contains("Could not reach D&D Beyond")));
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
    let name = shell.expect_unclipped("Campaign name");
    assert!(shell.expect_unclipped("Save details").bottom() <= name.top());
    assert!(
        crate::gui::kit::probe::focused().is_some_and(|(focus, _)| name.contains(&focus.center())),
        "Edit details focuses the campaign name"
    );
    assert_eq!(
        shell.read_app(|app| app.campaigns.editing()),
        Some(first.id)
    );
    assert!(shell.read_app(|app| app.campaigns.form_unchanged()));
    shell.capture("settings__09-edit-campaign__1200x800");
    add_from_switcher(&mut shell);
    shell.type_text("Local draft");
    assert!(
        shell.read_app(|app| app.campaigns.form_words().0 == "Local draft"
            && app.campaigns.form_words().1.ends_with("/Local draft"))
    );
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
    shell.click_through(&["Discard", "id:campaign-details-cancel"]);
    assert_eq!(shell.read_app(|app| app.campaigns.editing()), None);
    assert!(
        !shell.read_app(|app| app.settings.cookie().is_empty()),
        "the account form stays open"
    );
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
    shell.click("Campaigns and account");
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

/// Remove from Splat leaves the folder and offers Undo for that registration.
#[test]
fn remove_campaign_and_undo() {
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
    shell.click("Remove from Splat");
    assert!(second.path.is_dir(), "the removed campaign folder stays");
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
    shell.click("Remove from Splat");
    assert!(
        active(&mut shell).is_some_and(|id| id != first.id),
        "another opens"
    );
    shell.click("1 older result");
    shell.expect_bounds(
        &format!("Undo remove {}", second.name),
        "B keeps its own Undo",
    );
    let next = shell.campaign();
    assert!(
        shell.has_text(|line| line.contains(&format!("Opened “{}”.", next.name))),
        "removal names the newly opened campaign"
    );
    let words = shell
        .text_bounds(|line| line.starts_with("Removed “") && line.contains(&first.name))
        .unwrap();
    let undo = shell.expect_unclipped(&format!("Undo remove {}", first.name));
    assert!(
        undo.center().y < words.bottom(),
        "Undo stays beside the removal result"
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
    shell.click("Remove from Splat");
    let third = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.id != second.id && Some(c.id) != app.campaigns.active_id())
            .map(|c| c.id)
            .expect("a third campaign")
    });
    shell.update_app(|app| app.campaigns.open_campaign(third));
    assert!(
        !shell.has_text(|line| line.contains("Opened “")),
        "switch ends the removal’s opened line"
    );
    assert_eq!(active(&mut shell), Some(third));
    shell.click(&format!("Undo remove {}", first.name));
    assert!(
        shell.read_app(|app| app.campaigns.all().iter().any(|c| c.id == first.id)),
        "the removed campaign is back"
    );
    assert_eq!(active(&mut shell), Some(third), "the later save stays");
    shell.update_app(|app| app.campaigns.open_campaign(first.id));
    // Both the registration change and its exact-byte Undo can finish with a warning.
    let warnings = |shell: &mut Shell| {
        shell
            .visible_words()
            .filter(|line| line.contains("did not confirm"))
            .count()
    };
    shell.click(&format!("id:campaign-more-{}", second.id));
    splat_campaign::file_batch::fail_folder_sync(true);
    shell.click("Remove from Splat");
    splat_campaign::file_batch::fail_folder_sync(false);
    let removed = warnings(&mut shell);
    shell.click("Dismiss settings save warning");
    let dismissed = warnings(&mut shell);
    splat_campaign::file_batch::fail_folder_sync(true);
    shell.click(&format!("Undo remove {}", second.name));
    splat_campaign::file_batch::fail_folder_sync(false);
    assert_eq!(
        (
            removed,
            dismissed,
            warnings(&mut shell),
            order(&mut shell).contains(&second.id)
        ),
        (1, 0, 1, true),
        "Settings reports each completed save once, including Undo"
    );
    // A Campaign.md gone since the removal: Undo refuses, and makes no file.
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.click("Remove from Splat");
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
    let mut first = Shell::new("empty", Seed::Empty);
    assert!(first.shows_text("Type a name to start a campaign, or browse to open one."));
    first.type_text("North Road");
    assert!(first.read_app(|app| app.campaigns.form_words().0 == "North Road"));
    drop(first);
    for (w, h) in [(960, 1080), (1920, 1080)] {
        let mut shell = Shell::sized("empty", Seed::Empty, w as f32, h as f32);
        shell.click("Settings");
        shell.expect_bounds("Campaign name", "local setup opens directly");
        assert!(shell.shows_text("Optional. Connect to import campaigns and read characters."));
        shell.expect_no_target("Paste sign-in cookie", "the cookie waits for Connect");
        shell.capture(&format!("empty__06-settings-no-campaigns__{w}x{h}"));
        shell.click("Connect…");
        shell.type_text("fixture");
        shell.expect_primary("Connect");
        shell.click("How to get your sign-in cookie");
        shell.capture(&format!("empty__06a-cookie-help__{w}x{h}"));
    }
    let mut shell = settings("empty", Seed::Empty);
    assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Account));
    shell.capture("empty__06-settings-no-campaigns__1200x800");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_reason_words()),
        Some("Type a name to start a campaign, or browse to open one.")
    );
    let folder = tempfile::tempdir().expect("a folder");
    let future = folder.path().join("not-created");
    shell.update_app(|app| app.campaigns.set_form_path(future.to_str().unwrap()));
    assert!(
        !shell.shows_text("Will create")
            && !shell
                .has_text(|words| words.contains("Will create") && words.contains("not-created"))
    );
    shell.update_app(|app| app.campaigns.set_form_path(""));
    shell.type_in("Campaign name", "Salt Road");
    assert!(
        shell.read_app(|app| app.campaigns.form_words().1.ends_with("Splat/Salt Road")),
        "the first campaign gets a Documents folder"
    );
    shell.expect_unclipped("Clear");
    assert!(shell.shows_text("Will create"));
    shell.click_through(&["Clear", "Undo clear"]);
    shell.update_app(|app| app.campaigns.set_form_name("Salt Road North"));
    assert!(
        shell.read_app(|app| app.campaigns.form_words().1.ends_with("/Salt Road North")),
        "Undo restores a live folder suggestion"
    );
    shell.update_app(|app| {
        app.campaigns.set_form_name("Salt Road");
        app.campaigns.set_form_path(future.to_str().unwrap());
    });
    shell.click_through(&["Clear", "Undo clear"]);
    assert!(
        shell.read_app(|app| app.campaigns.form_words() == ("Salt Road", future.to_str().unwrap()))
            && !future.exists(),
        "Undo restores both fields without creating a manual folder"
    );
    shell.update_app(|app| app.campaigns.set_form_path(""));
    // Lookup stacks the panes and takes focus. Returning to the folder still has its Undo.
    shell.type_in("Folder", "x");
    assert!(shell.read_app(|app| {
        app.campaigns
            .form_reason_words()
            .is_some_and(|reason| reason.contains("full folder path"))
    }));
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
    std::fs::create_dir(folder.path().join("notes")).unwrap();
    shell.click("Folder");
    let walks = splat::content::work::folders_walked();
    shell.insert_text(&path);
    shell.type_text("/notes");
    assert_eq!(
        splat::content::work::folders_walked(),
        walks,
        "typing existing prefixes does not scan"
    );
    assert!(
        shell.has_target("Check folder"),
        "typing leaves the folder unchecked"
    );
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    shell.click("Folder");
    shell.press("enter");
    assert!(
        !folder.path().join("Campaign.md").exists(),
        "Enter checks without creating a campaign"
    );
    shell.click("Add campaign");
    assert_eq!(shell.read_app(|app| app.campaigns.all().len()), 1);
    assert_eq!(
        shell.read_app(|app| app.campaigns.active_campaign().map(|c| c.name)),
        Some("Salt Road".to_owned())
    );
    assert!(shell.has_target("Build an encounter"));
    shell.expect_unclipped("New session");
    shell.capture("empty__07-campaign-added__1200x800");

    let added = shell.campaign();
    // Register the same folder again. The name on disk wins and the DM can edit it afterward.
    let manifest = added.path.join("Campaign.md");
    let before = std::fs::read(&manifest).unwrap();
    shell.click(&format!("id:campaign-more-{}", added.id));
    shell.click("Remove from Splat");
    std::fs::write(&manifest, "---\nsplat_id: [\n---\n").unwrap();
    crate::hermetic::closed::next_folder(folder.path().to_owned());
    shell.click("id:campaign-browse-add");
    assert!(
        shell.has_text(|text| text.contains("Campaign.md")),
        "Browse shows the malformed file"
    );
    std::fs::write(&manifest, &before).unwrap();
    let duplicate = folder.path().join("Second.md");
    std::fs::write(&duplicate, &before).unwrap();
    shell.click("Check folder");
    assert!(
        shell.has_text(|text| text.contains("Second.md")),
        "duplicate manifest blocks Open"
    );
    std::fs::remove_file(duplicate).unwrap();
    shell.click("Check folder");
    assert!(shell.read_app(|app| app.campaigns.form_words().0.is_empty()));
    shell.click("id:campaign-browse-add");
    shell.expect_unclipped("Open campaign");
    assert!(shell.has_text(|text| text.contains("Campaign.md") && text.contains("Edit details")));
    shell.click("id:campaign-add");
    assert_eq!(shell.campaign(), added);
    shell.expect_no_target("1 older result", "the same campaign returned");
    shell.expect_no_target("Undo remove Salt Road", "the same campaign returned");
    assert_eq!(std::fs::read(manifest).unwrap(), before);
    shell.update_and_notify(|root| root.app.campaigns.choose(None));
    shell.expect_no_target("Build an encounter", "the added campaign is not active");
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(added.id)));
    assert!(
        shell.shows_text("Current campaign."),
        "reselecting keeps shortcuts without reviving Opened"
    );
    assert!(shell.has_target("Build an encounter"));
    shell.click(&format!("id:campaign-edit-{}", added.id));
    assert!(shell.read_app(|app| app.campaigns.form_words().0 == "Salt Road"));
    shell.click("id:campaign-details-cancel");
    crate::gui::pages::sessions::tests::new_session(&mut shell, "Winter court");
    let session = shell.read_app(|app| app.sessions.gv_selected().unwrap());
    shell.click_through(&["Settings", "Continue session"]);
    assert_eq!(
        shell.read_app(|app| (app.page, app.sessions.gv_selected())),
        (Page::Sessions, Some(session)),
        "Continue opens the same session"
    );
}

/// A local Add on a work page cannot inherit an unfinished remote link.
#[test]
fn local_add_stays_on_the_page_and_keeps_the_import_separate() {
    let mut shell = Shell::small("local-first", Seed::Empty);
    shell.click("Settings");
    remote_list(&mut shell);
    shell.click("Add Salt Road from D&D Beyond");
    shell.replace_in("Campaign name", "Later import");
    shell.replace_in("Folder", "Sea cliffs");
    shell.update_app(|app| app.dndbeyond.reply_for_test(&[("91", "Salt Road")]));
    assert!(
        shell.has_target("Add campaign"),
        "local Add survives a missing remote"
    );
    shell.type_in("Campaign name", "Local work");
    let mut shell = shell.reopen("local-first");
    shell.click("id:rail-saved-drafts-trigger");
    shell.press("end");
    shell.capture("local-first__offline-imports__960x640");
    shell.click("Review Import Salt Road · #9002");
    shell.capture("local-first__review-import__960x640");
    shell.click("Copy draft");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Later import\nSea cliffs"),
        "offline import keeps both fields"
    );
    shell.click("Discard draft");
    shell.click("Close");
    shell.click_through(&["id:rail-saved-drafts-trigger", "New campaign · Settings"]);
    shell.replace_in("Campaign name", "Local work revised");
    shell.click_through(&[
        "id:rail-saved-drafts-trigger",
        "Discarded drafts",
        "Undo discard of Import Salt Road · #9002",
    ]);
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
        "Local work revised",
        "import undo leaves local Add alone"
    );
    assert!(
        shell.read_app(|app| app.campaigns.all().is_empty()),
        "recovery never submits"
    );
    shell.click("Clear");
    remote_list(&mut shell);
    shell.click_through(&["id:rail-saved-drafts-trigger", "Import Salt Road · #9002"]);
    assert!(
        shell.read_app(|app| app.campaigns.form_words() == ("Later import", "Sea cliffs")),
        "matching remote resumes both words"
    );
    shell.show_page(Page::World);
    assert!(
        shell.read_app(|app| !app.campaigns.import_open()),
        "local Add has its own fields"
    );
    assert!(shell.read_app(|app| app.campaigns.form_words() == ("", "")));
    let folder = tempfile::tempdir().unwrap();
    shell.type_in("Campaign name", "This table");
    shell.update_app(|app| {
        app.campaigns
            .set_form_path(&folder.path().to_string_lossy())
    });
    shell.click("Check folder");
    shell.click("Add campaign");
    assert_eq!(shell.page(), Page::World);
    assert!(shell.campaign().dndbeyond_campaign_id.is_none());
    shell.show_page(Page::Settings);
    if !shell.has_target("Campaign name") {
        open_import_list(&mut shell);
        if shell.has_target("Add Salt Road from D&D Beyond") {
            shell.click("Add Salt Road from D&D Beyond");
        }
    }
    assert!(shell.read_app(
        |app| app.campaigns.import_open() && app.campaigns.form_words().0 == "Later import"
    ));
}

/// An earlier Add and a remote import shared the global draft file with Library
/// before their tuples gained the path origin and remote display name.
#[test]
fn older_campaign_drafts_keep_their_neighbours_without_an_open_campaign() {
    const NAME: &str = "earlier-campaign-drafts";
    let mut shell = Shell::small(NAME, Seed::Empty);
    let size = shell.size();
    let path = shell.read_app(|app| app.ui_store.draft_path(None).unwrap());
    shell.update_app(|app| app.library.set_package_name("My maps"));
    assert!(shell.close_window());
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file["entries"]["campaign-add"] = serde_json::json!(["The ford", "My local folder"]);
    file["entries"]["campaign-import"] =
        serde_json::json!({"9002": ["Salt Road", "Sea cliffs"], "42": ["", "Private path"]});
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();

    let mut shell = shell.restart_after_close(NAME, size);
    shell.click("id:rail-saved-drafts-trigger");
    shell.expect_unclipped("Review Import #42");
    shell.click("Review Import Salt Road · #9002");
    shell.click("Copy draft");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Salt Road\nSea cliffs"),
        "the earlier import keeps its name and folder"
    );
    shell.click_through(&[
        "Discard draft",
        "Close",
        "id:rail-saved-drafts-trigger",
        "Resume Package draft",
    ]);
    shell.click("id:library-package-name");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("My maps"),
        "import discard preserves the Library form"
    );
    shell.replace_in("id:library-package-name", "My maps revised");
    shell.click_through(&["id:rail-saved-drafts-trigger", "New campaign · Settings"]);
    shell.replace_in("Campaign name", "The west ford");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().1.to_owned()),
        "My local folder",
        "a folder with no recorded origin stays fixed"
    );
    shell.click_through(&[
        "id:rail-saved-drafts-trigger",
        "Discarded drafts",
        "Undo discard of Import Salt Road · #9002",
    ]);
    let mut shell = shell.reopen(NAME);
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
        "The west ford",
        "import Undo preserves the local edit through restart"
    );
    assert_eq!(
        shell.update_app(|app| app.library.package_form_view(&app.campaigns).name),
        "My maps revised",
        "import Undo preserves the new package name through restart"
    );
    shell.click_through(&[
        "id:rail-saved-drafts-trigger",
        "Review Import Salt Road · #9002",
        "Copy draft",
    ]);
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("Salt Road\nSea cliffs"),
        "the restored import can still be reviewed after a restart"
    );
    shell.click_through(&[
        "Close",
        "id:rail-saved-drafts-trigger",
        "Review Import #42",
        "Copy draft",
    ]);
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("\nPrivate path"),
        "the other import keeps its empty name and original folder"
    );
}

#[test]
fn checked_folder_layout() {
    let folder = tempfile::tempdir().unwrap();
    let sizes = crate::gui::harness::layouts("checked-folder", Seed::Empty, |shell| {
        shell.type_in("Campaign name", "Northern coast");
        shell.update_app(|app| {
            app.campaigns
                .set_form_path(&folder.path().to_string_lossy())
        });
        shell.capture_layout("first-folder");
        let first = shell.expect_unclipped("Check folder");
        shell.click("Settings");
        shell.capture_layout("settings-folder");
        let check = shell.expect_unclipped("Check folder");
        shell.update_app(|app| app.settings.simulate(Account::Restoring));
        shell.click_through(&["Cancel sign-in", "Connect…"]);
        shell.type_text("fixture");
        shell.press("enter");
        shell.capture_layout("remove-sign-in");
        let remove = shell.expect_unclipped("Remove and connect");
        (first, check, remove)
    });
    assert!(
        sizes.desktop.1.right() > sizes.compact.1.right(),
        "more room for the folder at desktop width"
    );
    assert_eq!(
        sizes.desktop.0.size, sizes.full_4k.0.size,
        "first launch keeps the action compact"
    );
    assert_eq!(
        sizes.desktop.2.size, sizes.tall.2.size,
        "the sign-in question needs no more height"
    );
}

#[test]
fn campaign_and_account_layout() {
    let sizes = crate::gui::harness::layout_resized(
        "settings-account",
        Seed::Empty,
        |shell| {
            shell.click("Settings");
            shell.type_in("Campaign name", "Salt Road");
            shell.click("Connect…");
            shell.type_text("fixture");
        },
        |shell| {
            shell.expect_primary("Connect");
            let cookie = shell.expect_unclipped("Paste sign-in cookie");
            let name = shell.expect_bounds("Campaign name", "the local campaign form");
            let folder = shell.expect_bounds("Folder", "the folder field");
            let add = shell.expect_bounds("Add campaign", "the campaign action");
            let clear = shell.expect_bounds("Clear", "the campaign form can clear");
            assert!(
                clear.bottom() <= name.top()
                    && add.bottom() <= name.top()
                    && name.bottom() <= folder.top(),
                "Add and Clear precede the campaign fields"
            );
            assert!(clear.right() < add.left(), "Clear starts the line");
            (cookie.left() >= name.right(), name.size.width)
        },
    );
    assert!(
        !sizes.minimum.0 && !sizes.narrow.0,
        "campaigns above account"
    );
    assert!(
        sizes.desktop.0 && sizes.tall.0 && sizes.full_4k.0,
        "wide panes sit side by side"
    );
    assert!(sizes.compact.1 <= crate::gui::theme::FORM_WIDTH);
    assert_eq!(
        sizes.desktop.1, sizes.full_4k.1,
        "the form stops at a readable width"
    );
}

#[test]
fn a_save_warning_leaves_room_for_the_page() {
    let sizes = crate::gui::harness::layout(
        "settings-save-warning",
        Seed::Campaign,
        |shell| {
            shell.click("Settings");
            splat_campaign::file_batch::fail_folder_sync(true);
            shell.update_app(|app| app.campaigns.choose(None));
            splat_campaign::file_batch::fail_folder_sync(false);
        },
        |shell| {
            let top = shell
                .expect_unclipped("Dismiss settings save warning")
                .top();
            shell.click("Retry save");
            shell.expect_no_target(
                "Dismiss settings save warning",
                "retry confirmed this write",
            );
            top
        },
    );
    assert!(
        sizes.minimum < sizes.narrow
            && sizes.compact < sizes.desktop
            && sizes.desktop < sizes.tall
            && sizes.tall <= sizes.full_4k,
        "the page gains height above the save warning"
    );
}

#[test]
fn settings_disconnect_layout() {
    let sizes = crate::gui::harness::layout(
        "settings-disconnect",
        Seed::Campaign,
        |shell| {
            shell.click("Settings");
            shell.update_app(|app| app.settings.simulate(Account::Connected));
            shell.click("Disconnect");
        },
        |shell| {
            // Probes sit inside the hairlines. The focus ring draws over Keep the connection.
            let safe = shell
                .expect_unclipped("Keep the connection")
                .dilate(crate::gui::theme::HAIRLINE_WIDTH);
            let disconnect = shell
                .expect_unclipped("id:disconnect-confirm")
                .dilate(crate::gui::theme::HAIRLINE_WIDTH);
            assert_eq!(
                disconnect.left() - safe.right(),
                crate::gui::theme::L,
                "a gap before Disconnect"
            );
            safe.size
        },
    );
    assert_eq!(
        sizes.minimum, sizes.full_4k,
        "the complete safe choice fits at every size"
    );
}

#[test]
fn touchpad_sample_layout() {
    let sizes = crate::gui::harness::layout(
        "settings-touchpad",
        Seed::Campaign,
        |shell| {
            shell.click_through(&["Settings", "App preferences"]);
        },
        |shell| {
            let reload = shell.expect_unclipped("Reload from disk");
            assert!(
                reload.bottom() <= shell.expect_unclipped("Campaigns and account").top(),
                "Settings keeps Reload above the tabs when the campaign list scrolls"
            );
            let speed = shell.expect_unclipped("Scrolling speed");
            let sample = shell.expect_unclipped("Touchpad sample");
            assert!(
                speed.bottom() <= sample.top(),
                "sample follows the speed control"
            );
            assert!(shell.shows_text("Sample row 1"));
            sample.size.height
        },
    );
    assert_eq!(
        sizes.minimum, sizes.full_4k,
        "the sample stays short enough to scroll"
    );
}

#[test]
fn recording_instructions_layout() {
    let views = crate::gui::harness::layout(
        "settings-recording-instructions",
        Seed::Campaign,
        |shell| {
            shell.click_through(&[
                "Settings",
                "Recording and processing",
                "Transcript and summary instructions",
            ]);
        },
        |shell| {
            let input = shell.expect_bounds("Recording input", "input chooser");
            let speech = shell.expect_bounds("Speech service", "speech service");
            let summary = shell.expect_bounds("Transcript and summary service", "text service");
            let first = shell.expect_unclipped("First pass: clean and mark");
            let second = shell.expect_bounds("Second pass: check and summarize", "second editor");
            assert_eq!(first.size, second.size);
            assert_eq!(input.left(), speech.left());
            assert!(input.bottom() < speech.top());
            (
                first.size.height,
                first.size.width > speech.size.width,
                first.left() > summary.right(),
            )
        },
    );
    assert!(views.minimum.0 < views.narrow.0 && views.compact.0 < views.desktop.0);
    assert!(views.desktop.0 < views.tall.0 && views.tall.0 == views.full_4k.0);
    assert!(
        views.minimum.1 && views.compact.1,
        "editors span both service columns"
    );
    assert!(
        views.desktop.2 && views.full_4k.2,
        "editors have a third column"
    );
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
    shell.update_app(|app| app.processing.simulate_no_recorder());
    shell.expect_no_target("Recording input", "no input before the rescan");
    shell.update_app(|app| app.processing.simulate_recorder_plugged_in());
    shell.click("id:recording-refresh");
    shell.expect_unclipped("Recording input");
    shell.update_app(|app| app.processing.set_input(Some("missing.mic".into())));
    shell.click("Check input");
    assert!(
        shell
            .read_app(|app| app.processing.sound_lock().is_some()
                && app.processing.sound_status().is_none()),
        "a missing choice never checks the default microphone"
    );
    shell.click_through(&["Recording input", "Table microphone", "Check input"]);
    assert!(
        shell.poll_until(200, |shell| shell.shows_text("Heard sound."))
            && shell.read_app(
                |app| app.processing.in_use().input.is_none() && !app.processing.recording_now
            ),
        "the check hears the selected fixture without saving or recording a session"
    );
    shell.click("Discard");
    assert!(
        !shell.shows_text("Heard sound."),
        "the check belonged to the discarded input"
    );
    shell.click("Campaigns and account");
    shell.update_app(|app| {
        let slot = crate::credentials::KeySlot::Speech;
        app.processing.choose_service(slot, "Groq");
        app.sessions.gv_open_processing_settings(
            app.processing
                .problem(crate::processing::AudioPlan::All)
                .expect("missing OpenAI key"),
        );
    });
    shell.expect_no_target(
        "Speech API key",
        "the OpenAI link must not invite a Groq key",
    );
    assert!(shell.has_text(|words| words.contains("The recording needs a key for OpenAI")));
    assert_eq!(
        shell.read_app(|app| app
            .processing
            .selected_service(crate::credentials::KeySlot::Speech)
            .name()),
        "Groq"
    );
    shell.click_through(&["Speech service", "OpenAI"]);
    shell.type_text("temporary");
    assert!(shell.read_app(|app| {
        app.processing
            .key_view(crate::credentials::KeySlot::Speech)
            .typing
            == "temporary"
    }));
    shell.click_through(&["Discard", "Discard changes"]);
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
    let instructions = "Transcript and summary instructions";
    shell.screen_reader();
    shell.click(instructions);
    assert_eq!(shell.accessible("Button", instructions)["expanded"], true);
    shell.press("space");
    assert_eq!(shell.accessible("Button", instructions)["expanded"], false);
    shell.press("enter");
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
    assert!(shell.has_text(|words| words.contains("until you choose Process")));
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
    let distance = |shell: &mut Shell| {
        shell
            .expect_bounds("Second pass: check and summarize", "second pass")
            .top()
            - shell
                .expect_bounds("First pass: clean and mark", "first pass")
                .top()
    };
    let before = distance(&mut shell);
    shell.type_in("First pass: clean and mark", " Keep the bard’s rhymes.");
    assert_eq!(
        distance(&mut shell),
        before,
        "typing leaves both instruction editors in place"
    );
    // The first editor scrolls its own text. Use the gutter to scroll the whole form.
    let show_second = |shell: &mut Shell| {
        shell.scroll(beside, wheel(-2000.0), gpui::Modifiers::default());
        shell.expect_unclipped("Second pass: check and summarize");
    };
    show_second(&mut shell);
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
        "Use Splat’s own instructions: First pass: clean and mark",
        "Use Splat’s own instructions: Second pass: check and summarize",
    ]);
    assert_eq!(prompt(&mut shell, Prompt::Clean), defaults.0);
    assert_eq!(prompt(&mut shell, Prompt::Review), defaults.1);
    shell.capture("settings-recording__02-instructions-reset__1200x800");
    shell.expect_unclipped("Undo change to second pass instructions");
    shell.click("1 older result");
    shell.click("Undo change to first pass instructions");
    assert_eq!(prompt(&mut shell, Prompt::Clean), mine);
    assert_eq!(prompt(&mut shell, Prompt::Review), defaults.1, "B stays");
    // The editor follows the setting (`kit::field`'s `follow`): A's words are back on screen.
    shell.capture("settings-recording__03-reset-undone__1200x800");
    assert!(!shell.has_target("Undo change to first pass instructions"));
    shell.expect_unclipped("Undo change to second pass instructions");
    // An edit of the second pass ends its Reset's Undo: the Undo would write over the edit.
    show_second(&mut shell);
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
    shell.click("Campaigns and account");
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    shell.click("Keep editing");
    assert!(
        shell.read_app(|app| app.settings_tab == SettingsTab::Recording),
        "Keep editing opens the tab that holds the draft"
    );
    show_second(&mut shell);
    shell.click("Second pass: check and summarize");
    shell.press("ctrl-s");
    assert_eq!(in_use(&mut shell), mine, "Ctrl+S saved the form");
    assert!(!rail(&mut shell), "no draft is left");
    // `Choose input` on a session's recording opens this tab with the keyboard on the input
    // drop-down: a key opens its list.
    shell.click("Campaigns and account");
    shell.update_app(|app| app.sessions.gv_choose_recording_input());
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
    use crate::processing::settings::view::Setting;
    let mut comparisons = Vec::new();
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
        let input = shell.expect_unclipped("Recording input");
        let help = shell
            .text_bounds(|text| text.starts_with("Records with "))
            .expect("input help");
        let privacy = shell
            .text_bounds(|text| text.starts_with("Splat sends nothing"))
            .expect("privacy reminder");
        assert!(shell.expect_unclipped("Save settings").bottom() <= privacy.top());
        assert!(privacy.bottom() <= input.top());
        assert_eq!(
            help.left(),
            privacy.left(),
            "help and header use the same page edge"
        );
        assert!(help.top() >= input.bottom() && help.left() < input.center().x);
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
        let key_width = shell
            .expect_bounds("Transcript and summary API key", "empty field")
            .size
            .width;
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
        shell.expect_unclipped("Transcript and summary API key");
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
        shell.click("Speech address");
        shell.press("end");
        shell.type_text("x");
        shell.press("escape");
        assert_eq!(
            typing(&mut shell),
            ["speech-fixture", "text-fixture"],
            "Cancel keeps both pastes"
        );
        shell.click_through(&["Speech service", "Groq"]);
        shell.capture(&format!("settings-recording__13-change-service__{w}x{h}"));
        shell.click("Discard key and change");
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
        // The pasted key is outside recovery. It has exactly one owner,
        // even though the same save row commits both keys and settings.
        assert!(
            shell.read_app(|app| matches!(
                app.unsaved_items().as_slice(),
                [(_, work)] if work.credential()
            )),
            "a key alone must not create a second settings warning"
        );
        shell.click("Keep editing");
        shell.expect_unclipped("Transcript and summary API key");
        shell.click("Save settings");
        let remove =
            "Remove transcript and summary key (Anthropic): Transcript and summary API key";
        assert!(shell.poll_until(200, |shell| shell.has_target(remove)));
        assert!(shell.read_app(|app| app.processing.has_key(KeySlot::Llm)));
        shell.click("Transcript and summary API key");
        shell.press("tab");
        let remove_bounds = shell.expect_unclipped(remove);
        assert_eq!(
            shell
                .expect_bounds("Transcript and summary API key", "saved field")
                .size
                .width,
            key_width
        );
        assert!(remove_bounds.size.width < key_width);
        shell.capture(&format!("settings-recording__08-saved-key__{w}x{h}"));
        shell.click("Speech model needed");
        shell.expect_unclipped("Speech model");
        shell.insert_text("whisper");
        assert!(
            shell.read_app(|app| app.processing.setting(Setting::SpeechModel) == "whisper"),
            "Speech model needed gives the model field the keyboard"
        );
        shell.press("ctrl-z");
        shell.type_in("Transcript and summary API key", "second");
        let unsaved = shell.shows_text("Replacement key not saved.")
            && !shell.shows_text("Saved on this computer.");
        assert!(unsaved, "distinguish a replacement from the saved key");
        shell.press("ctrl-s");
        shell.expect_unclipped("Replace and save");
        assert!(shell.shows_text("Replace this key?"));
        shell.expect_unclipped("Keep the key");
        assert!(
            !shell.has_text(|words| words.contains("text-fixture") || words.contains("second"))
        );
        shell.capture(&format!("settings-recording__12-replace__{w}x{h}"));
        shell.press("enter");
        assert_eq!(typing(&mut shell), ["", "second"], "Cancel keeps the paste");
        shell.click("Transcript and summary API key");
        shell.press("enter");
        assert!(
            shell.has_target("Replace and save"),
            "Enter in the key field runs the same replacement check"
        );
        shell.press("escape");
        assert_eq!(typing(&mut shell), ["", "second"]);
        shell.click_through(&["Save settings", "Replace and save"]);
        assert!(shell.poll_until(200, |shell| shell.has_target(remove)));
        assert_eq!(typing(&mut shell), ["", ""]);
        shell.click(remove);
        let confirm = "id:remove-key-confirm";
        assert!(shell.shows_text("Remove transcript and summary key (Anthropic)?"));
        shell.expect_unclipped(confirm);
        shell.expect_unclipped("Keep the key");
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
        shell.expect_unclipped("id:comparison-keep");
        shell.expect_unclipped("id:comparison-use");
        assert!(
            shell.shows_text("Leave pauses in.") && shell.shows_text("Remove pauses."),
            "the dialog opens on the first change"
        );
        if w == 3840 {
            let lines = shell
                .texts()
                .iter()
                .filter(|(text, _)| text == shared.lines().next().unwrap())
                .count();
            assert_eq!(lines, 40, "both columns show all twenty unchanged lines");
        }
        comparisons.push(shell.expect_unclipped("Recording comparison").size);
        shell.capture(&format!("settings-recording__10-compare__{w}x{h}"));
        shell.click("Select text");
        for words in [&mine, &theirs] {
            shell.press("tab ctrl-a ctrl-c");
            assert_eq!(shell.clipboard_text().as_deref(), Some(words.as_str()));
        }
        shell.press("escape");
        assert!(shell.read_app(|app| app.processing.prompt(Prompt::Clean) == mine));
        shell.click("Compare changes");
        shell.click("id:comparison-use");
        assert!(shell.read_app(|app| app.processing.prompt(Prompt::Clean) == theirs));
        shell.update_and_notify(|root| {
            root.app
                .processing
                .simulate_prompt_conflict(&mine, "Omit pauses.")
        });
        shell.click_through(&["Compare changes", "id:comparison-keep"]);
        assert!(
            shell.read_app(|app| app.processing.prompt(Prompt::Clean) == mine
                && app.processing.comparison().is_none())
        );
    }
    let [minimum, narrow, compact, desktop, tall, full] = comparisons.as_slice() else {
        unreachable!()
    };
    assert!(
        minimum.height < narrow.height
            && compact.height < desktop.height
            && desktop.height < tall.height
    );
    assert!(
        narrow.width < compact.width && compact.width <= desktop.width && tall.width == full.width,
        "each column grows to one reading width: {comparisons:?}"
    );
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
            shell.click("Saved keys");
        },
        |shell| {
            let width = shell
                .expect_bounds("Speech API key", "service field")
                .size
                .width;
            let rows = shell.whole_rows("saved-service-remove-");
            assert!(rows > 0, "opening Saved keys reveals the first row");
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
    shell.click("Saved keys");
    shell.expect_no_target(
        "Remove speech key (Groq): Saved keys",
        "the selected key has its own action",
    );
    let remove = "Remove speech key (OpenAI): Saved keys";
    shell.click(remove);
    shell.expect_unclipped("id:remove-key-confirm");
    shell.expect_unclipped("Keep the key");
    assert!(shell.shows_text("Remove speech key (OpenAI)?"));
    shell.click("id:remove-key-confirm");
    assert!(shell.poll_until(200, |shell| !shell.has_target(remove)));
    assert!(shell.read_app(|app| {
        let settings = &app.processing;
        settings.saved_services().len() == 2
            && settings.has_key(Speech)
            && settings.has_key(Llm)
            && settings.key_view(Speech).typing == "pending-fixture"
    }));
    shell.type_in("Transcript and summary API key", "second-text-fixture");
    shell.click("Save settings");
    assert!(shell.shows_text("Replace these keys?"));
    shell.expect_unclipped("Keep the saved keys");
    shell.press("enter");
    assert!(shell.read_app(|app| {
        let settings = &app.processing;
        settings.key_view(Speech).typing == "pending-fixture"
            && settings.key_view(Llm).typing == "second-text-fixture"
    }));
    shell.click_through(&["Discard", "Discard changes"]);
    assert!(shell.read_app(|app| {
        let settings = &app.processing;
        settings.key_view(Speech).typing.is_empty()
            && settings.key_view(Llm).typing.is_empty()
            && settings.has_key(Speech)
            && settings.has_key(Llm)
    }));
    shell.click("Saved keys");
    shell.update_app(|app| app.processing.simulate_failed_key_save(Speech));
    shell.click_through(&["Speech service", "OpenAI", "Campaigns and account"]);
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    assert!(shell.has_text(|words| words.contains("Speech key (Groq)")));
    assert!(!shell.has_text(|words| words.contains("failed-key-fixture")));
    shell.click("Keep editing");
    let retry = "Try again: Speech key (Groq)";
    shell.expect_unclipped(retry);
    shell.expect_unclipped("Remove speech key (Groq): Saved keys");
    shell.click(retry);
    assert!(shell.poll_until(200, |shell| shell.read_app(|app| {
        app.processing.key_close_warning().is_none()
            && app.processing.selected_service(Speech).name() == "OpenAI"
            && !app.processing.key_view(Speech).saved
    })));
}

/// Signed in, with Add from D&D Beyond's list of the account's campaigns read.
fn remote_list(shell: &mut Shell) {
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    open_import_list(shell);
    assert!(shell.has_target("Add Salt Road from D&D Beyond"));
}

fn open_import_list(shell: &mut Shell) {
    // Refresh is present even during the first read. A missing remote row
    // can mean the list is still loading, so toggling then would close it.
    if !shell.has_target("Refresh from D&D Beyond") {
        shell.click("Add from D&D Beyond");
    }
    shell.wait_until("the account's campaigns", |root| {
        root.app.dndbeyond.loaded()
    });
    shell.settle();
}

#[test]
fn link_labels_follow_the_list() {
    let mut shell = settings("link-labels", Seed::Campaign);
    remote_list(&mut shell);
    let current = shell.campaign();
    shell.update_app(|app| {
        app.dndbeyond
            .reply_for_test(&[("7700001", "North"), ("9002", "North")]);
    });
    assert!(
        shell.shows_text("Linked to North · #7700001"),
        "link status distinguishes matching remotes"
    );
    shell.update_app(|app| {
        app.campaigns.link(None).unwrap();
        let other = app.campaigns.all()[1].clone();
        app.campaigns.start_edit(&current, false);
        app.campaigns.set_form_name(&other.name);
        app.campaigns.commit_form();
    });
    let label = shell.read_app(|app| app.campaigns.campaign_label(current.id).unwrap());
    assert!(
        shell.has_target(&format!("Link North · #9002 to {label}")),
        "link action follows duplicate local names after rename"
    );
}

/// Signed in (scenario `signed-in` 02, 03): Add from D&D Beyond lists the account's campaigns, an
/// added one with its destination and the others with Add…, which opens the import form under its row.
/// On Link and folder, a D&D Beyond campaign linked to another campaign is a blocked choice
/// with its reason: choosing it changes nothing.
#[test]
fn signed_in_remote_list_and_link() {
    // Start with the Campaign picker before opening Settings or refreshing the list.
    let mut local = Shell::new("unlinked-campaign", Seed::Campaign);
    local.update_app(|app| {
        app.campaigns.link(None).unwrap();
        app.settings.simulate(Account::Connected);
    });
    local.click_through(&["Campaign", "Link and folder"]);
    assert!(local.poll_until(200, |shell| shell.read_app(|app| app.dndbeyond.loaded())));
    assert!(local.read_app(|app| app.dndbeyond.link_choices(&app.campaigns).len() > 1));
    drop(local);
    let mut shell = settings("signed-in", Seed::Campaign);
    remote_list(&mut shell);
    // A linked campaign names its local destination instead of offering Add….
    assert!(
        shell.read_app(|app| app
            .dndbeyond
            .remotes()
            .find(|remote| remote.name == "The Emberfall Marches")
            .is_some_and(|remote| app.campaigns.linked_campaign(remote.id).is_some())),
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
    let current = shell.campaign();
    let destination = format!("Link and folder for {}", current.name);
    assert!(
        (0..80).any(|_| {
            shell.press("tab");
            crate::gui::kit::probe::focused()
                .zip(shell.bounds(destination.as_str()))
                .is_some_and(|((focus, _), row)| row.contains(&focus.center()))
        }),
        "Tab reaches Link and folder for the current campaign"
    );
    shell.press("enter");
    assert_eq!(shell.page(), Page::Campaign, "Enter opens Link and folder");
    assert_eq!(
        shell.campaign().id,
        current.id,
        "Link and folder keeps the current campaign"
    );
    shell.click("Settings");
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
    assert!(
        shell.read_app(|app| app.campaigns.form_words().0 == "Local draft"
            && app.campaigns.form_words().1.ends_with("/Local draft"))
    );
    shell.click("Add Salt Road from D&D Beyond");
    // Folding a partial import leaves the local Add command and both drafts available.
    shell.click("Add from D&D Beyond");
    shell.expect_unclipped("Add campaign");
    shell.click("Add campaign");
    assert!(shell.read_app(|app| !app.campaigns.import_open()));
    assert!(
        shell.read_app(|app| app.campaigns.form_words().0 == "Local draft"
            && app.campaigns.form_words().1.ends_with("/Local draft"))
    );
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
        Some(salt.clone())
    );
    assert!(shell.read_app(
        |app| app.page == Page::Campaign && app.campaign_tab() == crate::CampaignTab::Link
    ));
    // The link's result there has Undo: the campaign has no link again.
    assert!(shell.has_target("Campaign link saved."));
    assert!(shell.poll_until(200, |shell| {
        shell.read_app(|app| !app.dndbeyond.refreshing())
    }));
    shell.click("Refresh list");
    shell.expect_unclipped("Undo link campaign");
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
    // Opening the same folder locally never links it. The import must announce both
    // operations, even if the current campaign changed before the folder was picked.
    let folder = open.path.to_string_lossy().into_owned();
    add_from_switcher(&mut shell);
    shell.update_app(|app| app.campaigns.set_form_path(&folder));
    shell.click_through(&["Check folder", "Open campaign"]);
    assert_eq!(shell.campaign().dndbeyond_campaign_id, None);
    let other = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.id != open.id)
            .unwrap()
            .id
    });
    shell.update_app(|app| app.campaigns.choose(Some(other)));
    open_import_list(&mut shell);
    shell.click("Add Salt Road from D&D Beyond");
    crate::hermetic::closed::next_folder(open.path.clone());
    shell.click("id:campaign-browse-add");
    assert!(
        shell.has_target("Saved campaign name"),
        "Open shows a separate read-only name"
    );
    assert!(
        !shell.shows_text("Current campaign."),
        "the pending import has no stale success"
    );
    shell.capture("signed-in__04-open-link__1200x800");
    shell.update_app(|app| app.campaigns.set_form_path(""));
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
        "Salt Road",
        "another path restores the creation name"
    );
    shell.update_app(|app| app.campaigns.set_form_path(&folder));
    shell.click("Check folder");
    shell.click("Folder");
    shell.press("enter");
    assert_eq!(shell.campaign().id, open.id);
    assert_eq!(
        shell.campaign().dndbeyond_campaign_id.as_deref(),
        Some(salt.as_str())
    );
    shell.click("Undo link campaign");
    assert_eq!(
        shell.campaign().dndbeyond_campaign_id,
        None,
        "Open and link has the link picker’s Undo"
    );
    // In a short window the import form opens below the fold: Add… brings it into view whole,
    // down to its Cancel, once (R30).
    let height = px(560.0);
    let mut shell = Shell::with_size("signed-in", Seed::Campaign, size(px(1200.0), height));
    shell.click("Settings");
    remote_list(&mut shell);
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
            .filter(|remote| app.campaigns.linked_campaign(remote.id).is_none())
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
    let path = copy.to_string_lossy().into_owned();
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    shell.click_through(&["Check folder", "id:campaign-add"]);
    shell.expect_bounds("Add as a new campaign", "a copy has a recovery action");
    shell.type_in("Campaign name", NAME);
    shell.expect_bounds("Add as a new campaign", "entering the name keeps the offer");
    shell.update_app(|app| app.campaigns.set_form_path(""));
    shell.expect_no_target(
        "Add as a new campaign",
        "another folder must pass its own copy check",
    );
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    shell.click_through(&["Check folder", "id:campaign-add"]);
    shell.click("Add as a new campaign");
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
    assert!(shell.has_target("Undo add campaign"));
    let other = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|campaign| campaign.id != active.id && campaign.id != registered.id)
            .unwrap()
            .clone()
    });
    shell.click(&format!("id:campaign-more-{}", other.id));
    shell.click("Remove from Splat");
    shell.click("1 older result");
    assert!(shell.has_target("Undo add campaign"));
    for current in [Some(active.id), None, Some(registered.id)] {
        shell.update_and_notify(|root| root.app.campaigns.choose(current));
        assert_eq!(
            shell.has_target("Build an encounter"),
            current == Some(registered.id)
        );
        assert!(shell.has_target("Undo add campaign"));
    }
    shell.click("Build an encounter");
    assert_eq!(shell.page(), Page::Encounters);
    assert_eq!(shell.campaign().id, registered.id);
    assert!(
        shell.read_app(|app| app.encounters.draft_name().is_some()),
        "Build opens the editor"
    );
    shell.click("id:encounter-discard");
    assert!(
        shell.read_app(|app| app.encounters.draft_name().is_none()),
        "a pending encounter blocks campaign edits"
    );
    // Undo register returns to the previous campaign without spending its details Undo.
    shell.click_through(&["Settings", &edit]);
    shell.replace_in("Campaign name", "Discarded name");
    shell.click("Discard");
    assert!(shell.has_target("Undo discard of Campaign details"));
    if !shell.has_target("Undo add campaign") {
        shell.click("id:settings-campaign-footer-older");
    }
    shell.click("Undo add campaign");
    assert_eq!(shell.campaign().id, active.id);
    assert_eq!(shell.campaign().name, "Emberfall revised");
    assert_eq!(
        std::fs::read(copy.join("Campaign.md")).unwrap(),
        original_manifest
    );
    assert!(shell.read_app(|app| app.campaigns.all().iter().all(|c| c.id != other.id)));
    assert!(shell.has_target(&format!("Undo remove {}", other.name)));
    shell.click("Undo discard of Campaign details");
    assert!(
        shell.read_app(|app| app.campaigns.form_words().0 == "Discarded name"),
        "undoing a different registration kept this draft"
    );
    shell.click("Discard");

    // Register again. Saving the copy's own details spends only the file Undo.
    add_from_switcher(&mut shell);
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    shell.click_through(&["Check folder", "id:campaign-add"]);
    shell.type_in("Campaign name", NAME);
    shell.click("Add as a new campaign");
    let copy_id = shell.campaign().id;
    shell.click(&format!("id:campaign-edit-{copy_id}"));
    shell.replace_in("Campaign name", "Emberfall at dusk");
    shell.click("Save details");
    assert!(
        shell.has_target("Build an encounter")
            && shell.has_target("Undo add campaign")
            && shell.has_text(|text| text == crate::content_workspace::UNDO_ENDED_REASON.as_str()),
        "editing the registered copy keeps Build and blocks only Undo"
    );
}

/// Use extra height for more files in the same preview.
#[test]
fn archive_preview_layout() {
    let sizes = crate::gui::harness::layout(
        "settings-archive-preview",
        Seed::Campaign,
        |shell| {
            let campaign = shell.campaign();
            shell.click("Settings");
            let next =
                shell.read_app(|app| format!("id:campaign-more-{}", app.campaigns.all()[1].id));
            let before = shell.expect_unclipped(&next);
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86400);
            for n in 0..80 {
                let path = campaign
                    .path
                    .join(format!("Record {n:02}.md.splat-archive"));
                splat_campaign::file_batch::create_dated(&path, b"old", Some(old)).unwrap();
            }
            shell.update_and_notify(super::archives::rescan);
            let action = format!("id:campaign-archives-{}", campaign.id);
            assert!(shell.poll_until(200, |shell| shell.has_target(&action)));
            assert_eq!(
                shell.expect_unclipped(&next),
                before,
                "archive counts must not move the next campaign"
            );
            let size = shell.size();
            shell.capture(&format!(
                "settings-archive-notice__layout__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.click(&action);
            assert!(shell.poll_until(200, |shell| shell.has_target("Delete for good")));
        },
        |shell| {
            let safe = shell.expect_unclipped("Keep the archives");
            shell.expect_unclipped("Delete for good");
            let visible = shell
                .visible_words()
                .filter(|word| word.ends_with(".md.splat-archive"))
                .count();
            shell.click("90 days");
            assert!(shell.poll_until(200, |shell| {
                shell.shows_text("0 archives older than 90 days.")
            }));
            assert_eq!(
                shell.expect_unclipped("Keep the archives"),
                safe,
                "the safe action stays fixed when the result is empty"
            );
            shell.expect_no_target("Delete for good", "an empty result cannot delete");
            let size = shell.size();
            shell.capture(&format!(
                "settings-archive-empty__layout__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.click("Show 30 days");
            assert!(
                shell.poll_until(200, |shell| shell.has_target("Delete for good")),
                "the younger archives are shown without deleting them"
            );
            visible
        },
    );
    assert!(
        sizes.minimum > 5 && sizes.minimum < sizes.compact && sizes.compact < sizes.narrow,
        "extra height shows more archives even below the default height"
    );
    assert!(
        sizes.compact < sizes.desktop && sizes.desktop < sizes.tall,
        "{sizes:?}"
    );
    assert_eq!(sizes.tall, sizes.full_4k);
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
        assert!(
            notice.left() >= linked.right() && notice.center().y == linked.center().y,
            "the archive count shares the link line without overlap"
        );
        capture(&mut shell, "campaigns");
        shell.show_page(Page::World);
        assert!(
            shell.read(|root| super::archives::notice(root, campaign.id).is_some()),
            "the last archive count stays for the next visit"
        );
        shell.show_page(Page::Settings);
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
        shell.expect_no_target(
            "Clean up archives…",
            "a visible cleanup shortcut owns the only action",
        );
        shell.press("escape");
        shell.click(&shortcut);
        matches(&mut shell);
        assert!(shell.has_text(|s| s == campaign.path.display().to_string()));
        let age_control = shell.expect_unclipped("90 days");
        let safe = shell.expect_unclipped("Keep the archives");
        shell.click("90 days");
        assert!(shell.poll_until(200, |shell| {
            shell.shows_text("0 archives older than 90 days.")
        }));
        capture(&mut shell, "age");
        assert_eq!(
            shell.expect_unclipped("90 days"),
            age_control,
            "the age selector stays in place"
        );
        assert_eq!(
            shell.expect_unclipped("Keep the archives"),
            safe,
            "age changes keep the safe action in place"
        );
        shell.expect_no_target("Delete for good", "no files at the default age");
        shell.click("30 days");
        matches(&mut shell);
        shell.press("escape");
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
        let mut expected = items
            .iter()
            .map(|path| {
                path.strip_prefix(&campaign.path)
                    .unwrap()
                    .display()
                    .to_string()
            })
            .collect::<Vec<_>>();
        if height == 480 {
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
        } else {
            shell.expect_no_target("Next", "all six files fit in this window");
            expected.push(file.to_owned());
        }
        assert_eq!(paths(&mut shell), expected);
        std::fs::write(&edited, "new words").unwrap();
        shell.click("Delete for good");
        assert!(shell.poll_until(200, |shell| {
            shell.shows_text("Deleted 5 archives for good.")
        }));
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
        shell.click(&more);
        shell.expect_unclipped("Clean up archives…");
        shell.click("Clean up archives…");
        assert!(
            shell.poll_until(200, |shell| shell
                .shows_text("0 archives older than 90 days.")),
            "without a notice the menu still opens at the default age"
        );
        assert!(shell.has_text(|s| s == campaign.path.display().to_string()));
        shell.press("escape");
        assert_eq!(
            shell.read_app(|app| app.campaigns.active_id()),
            Some(active.id)
        );
    }
}
