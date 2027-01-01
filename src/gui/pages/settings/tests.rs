#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::design::acts::Redo;
use crate::fixtures::Seed;
use crate::gui::harness::{MouseInput, Shell};
use crate::settings::Account;
use crate::{Page, SettingsTab};
use gpui::px;

fn expect_show_button(shell: &mut Shell, field: &str, show: &str) {
    use crate::gui::theme::MIN_TARGET;
    let input = shell.expect_unclipped(field);
    let button = shell.expect_unclipped(show);
    assert!(button.size.width >= MIN_TARGET && button.size.height >= MIN_TARGET);
    assert!(input.right() < button.left() && input.center().y == button.center().y);
}

/// Called after any layout capture. A shown paste must stay out of pictures.
#[track_caller]
fn expect_long_paste(shell: &mut Shell, field: &str, hide: &str) -> String {
    shell.screen_reader();
    let long = "a3B8-Wx9".repeat(20);
    shell.click(field);
    shell.press("ctrl-a");
    shell.insert_text(&long);
    let masked = crate::gui::kit::field::field_mask();
    let visible = crate::gui::kit::field::visible_paste();
    assert!(shell.inspect(&masked));
    let caret_x = || {
        let (caret, room, _) = crate::gui::kit::probe::caret().expect("caret in the paste field");
        assert!(room.contains(&caret.center()));
        caret.left() - room.left()
    };
    let editing = caret_x();
    shell.press("tab space end");
    shell.expect_accessible_focus(hide);
    let last = shell.inspect(&visible);
    assert_eq!(last.end, long.len(), "End shows the last character");
    assert!(last.start > long.len() / 2);
    shell.press("home");
    let first = shell.inspect(&visible);
    assert_eq!(first.start, 0, "Home shows the first character");
    assert!(first.end < long.len() / 2);
    let mut view = first;
    while view.end < long.len() {
        shell.press("right");
        let next = shell.inspect(&visible);
        assert!(next.start > view.start && next.start < view.end && next.end > view.end);
        view = next;
    }
    assert_eq!(view, last);
    shell.press("left");
    let previous = shell.inspect(&visible);
    assert!(previous.start < view.start && previous.end > view.start);
    shell.expect_accessible_focus(hide);
    assert!(!shell.accessibility_tree().to_string().contains(&long));
    shell.press("enter");
    assert!(shell.inspect(&masked));
    shell.press("space");
    assert_eq!(
        shell.inspect(&visible).start,
        0,
        "Show starts at the beginning"
    );
    shell.press("shift-tab");
    shell.expect_accessible_focus(field);
    assert!(shell.inspect(&masked));
    assert_eq!(caret_x(), editing);
    long
}

#[track_caller]
fn expect_local_draft(shell: &mut Shell) {
    assert!(shell.read_app(|app| {
        let (name, folder) = app.campaigns.form_words();
        name == "Local draft" && folder.ends_with("/Local draft")
    }));
}

fn settings(name: &str, seed: Seed) -> Shell {
    let mut shell = Shell::new(name, seed);
    shell.click("Settings");
    assert_eq!(shell.page(), Page::Settings);
    shell
}

fn add_from_switcher(shell: &mut Shell) {
    shell.choose_menu("id:active-campaign", "Add campaign");
    assert_eq!(shell.page(), Page::Settings);
    assert!(shell.read_app(|app| app.campaigns.form_open));
}
#[test]
fn switcher_and_folder_locks_name_the_available_exit() {
    use crate::gui::pages::run::tests_open::{open_saved, start};
    let mut shell = Shell::new("settings-fight-lock", Seed::Groups);
    let original = shell.campaign().id;
    let day = shell.add_day_to_undo();
    let removed = shell.read_app(|app| app.campaigns.all()[2].clone());
    shell.update_app(|app| app.campaigns.remove_from_splat(removed.id));
    start(&mut shell, "Encounters/Shrine of Cinders.md");
    open_saved(&mut shell, crate::fixtures::RUN);
    let reason = shell.read_app(|app| app.blocked_switch().unwrap());
    shell.click("id:nav-Timeline");
    shell.press("ctrl-z");
    shell.expect_contains(&removed.name);
    shell.press("ctrl-z");
    shell.expect_contains(reason);
    shell.undo_day_after_refusal(&day);
    shell.click("Settings");
    shell.screen_reader();
    let undo = format!("Undo remove {}", removed.name);
    assert_eq!(shell.accessible("Button", &undo)["description"], reason);
    remote_list(&mut shell);
    shell.click(&format!(
        "Open {} from D&D Beyond",
        crate::fixtures::QUIET_CAMPAIGN
    ));
    assert_eq!(shell.campaign().id, original);
    shell.click("id:active-campaign");
    shell.click(crate::gui::harness::Query::menu("Back to fight"));
    assert_eq!(shell.page(), Page::Run);
    // The fight holds the list of campaigns.
    let other = shell.read_app(|app| app.campaigns.all()[1].clone());
    let manifest = other.path.join("Campaign.md");
    let words = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, words.replace(&other.name, "Renamed outside")).unwrap();
    let answer = shell.reload_from_disk();
    let held = format!("Splat did not read the list of campaigns. {reason} Then reload again.");
    assert_eq!(answer, held);
    shell.accessible("Status", &held);
    let name_and_link = |shell: &mut Shell| {
        let other = shell.read_app(|app| app.campaigns.all()[1].clone());
        (other.name, other.dndbeyond_campaign_name.unwrap())
    };
    let link = other.dndbeyond_campaign_name.unwrap();
    let renamed = "Renamed outside".to_owned();
    assert_eq!(name_and_link(&mut shell), (renamed.clone(), link.clone()));
    shell.update(|root, _, cx| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        root.app.close_shown_run(&campaign);
        cx.notify();
    });
    let free = "Splat did not read the list of campaigns. Reload again.";
    assert_eq!(shell.reload_line(), free, "the fight holds nothing now");
    shell.accessible("Status", free);
    let waits = name_and_link(&mut shell).1;
    assert_eq!(waits, link, "the link waits for the press");
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
    let new_link = link.replace(&other.name, &renamed);
    assert_eq!(name_and_link(&mut shell), (renamed, new_link));
    // The row says what the reload found. The line of the last press is gone with the page.
    const GONE: &str = "It was moved or deleted outside Splat.";
    std::fs::rename(&other.path, other.path.with_extension("away")).unwrap();
    shell.click_through(&["Campaign", "Settings"]);
    assert!(!shell.has_text(|words| words.ends_with(GONE)));
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
    assert!(shell.has_text(|words| words.ends_with(GONE)));
    // The open campaign: Lookup's fault stands in the line until Lookup has read the files.
    let open = shell.campaign().path;
    let away = open.with_extension("away");
    std::fs::rename(&open, &away).unwrap();
    let answer = shell.reload_from_disk();
    assert!(answer.ends_with(GONE), "{answer}");
    std::fs::rename(&away, &open).unwrap();
    shell.press("ctrl-k");
    shell.click("Try again");
    assert_eq!(shell.reload_line(), Shell::RELOADED);
}

#[test]
fn account_states() {
    let mut shell = settings("settings", Seed::Campaign);
    shell.update_app(|app| app.settings.simulate(Account::NotConnected));
    shell.expect_no_target("Paste sign-in cookie", "local campaigns need no sign-in");
    shell.expect_no_target("id:rail-account", "Splat works without an account");
    shell.capture("settings__00-account-idle__1200x800");
    shell.screen_reader();
    shell.click("Connect…");
    shell.expect_no_target("Connect…", "the form replaces its opener");
    shell.accessible("Button", "Cancel sign-in");
    shell.expect_accessible_focus("Paste sign-in cookie");
    shell.capture("settings__01-connect-form__1200x800");
    shell.press("escape");
    shell.expect_accessible_focus("Connect…");
    shell.press("enter");
    shell.expect_accessible_focus("Paste sign-in cookie");
    shell.type_text("synthetic-not-a-real-cookie");
    let masked = crate::gui::kit::field::field_mask();
    assert!(shell.inspect(&masked));
    shell.press("tab");
    shell.expect_accessible_focus("Show sign-in cookie");
    shell.press("enter");
    shell.expect_accessible_focus("Hide sign-in cookie");
    assert!(!shell.inspect(&masked));
    shell.accessible("PasswordInput", "Paste sign-in cookie");
    assert!(
        !shell
            .accessibility_tree()
            .to_string()
            .contains("synthetic-not-a-real-cookie")
    );
    shell.press("space");
    assert!(shell.inspect(&masked));
    shell.press("enter");
    assert!(!shell.inspect(&masked));
    shell.focus_window_again();
    assert!(shell.inspect(&masked));
    shell.press("shift-tab");
    shell.expect_accessible_focus("Paste sign-in cookie");
    shell.press("enter");
    assert!(shell.poll_until(200, |shell| {
        shell.read_app(|app| app.settings.account() == Account::Failed)
    }));
    shell.expect_no_target("id:rail-account", "the form on the page says it");
    shell.click("Session");
    shell.expect_unclipped("id:rail-account");
    shell.click("Settings");
    shell.accessible("Button", "Cancel sign-in");
    shell.click("Cancel sign-in");
    assert!(
        shell.read_app(|app| app.settings.cookie().is_empty()
            && app.settings.account() == Account::NotConnected)
    );
    shell.expect_no_target("Paste sign-in cookie", "the failed attempt closed");
    shell.update_app(|app| app.settings.simulate(Account::Connecting));
    shell.accessible("Button", "Cancel sign-in");
    shell.expect_no_target("Connect…", "sign-in is already in progress");
    shell.click("Cancel sign-in");
    shell.expect_no_target("Paste sign-in cookie", "the pending attempt closed");
    shell.click("Connect…");
    shell.press("ctrl-z");
    assert!(shell.read_app(|app| app.settings.cookie().is_empty()));
    shell.type_text("synthetic-not-a-real-cookie");
    // No sign-in is saved, so the steps to one are open.
    let steps = "3. Select dndbeyond.com and copy the value of CobaltSession.";
    shell.expect_words(steps);
    shell.click("How to get your sign-in cookie");
    assert!(!shell.shows_text(steps));
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    assert!(!shell.has_target("Paste sign-in cookie"));
    // The line in the rail names the account and leads to it.
    shell.show_page(Page::Timeline);
    let line = shell.expect_unclipped("id:rail-account");
    let account = shell.expect_text("D&D Beyond".into());
    assert!(account.bottom() <= line.top());
    shell.capture("settings__02-account-in-the-rail__1200x800");
    shell.click("id:rail-account");
    shell.click("Disconnect");
    shell.expect_unclipped("Keep the connection");
    shell.press("enter");
    shell.update_app(|app| app.settings.simulate(Account::RemovalFailed));
    shell.click_through(&["Recording and processing", "id:rail-account"]);
    shell.expect_words("Unlock your password manager and try again.");
    shell.expect_unclipped("Try again");
    shell.update_app(|app| app.settings.simulate(Account::KeyringRefused));
    shell.expect_contains("This computer did not save your sign-in.");
    assert!(!shell.has_text(|words| words == "Connected"));
    assert!(!shell.has_target("Paste sign-in cookie"));
    shell.click("Try again");
    assert!(shell.poll_until(200, |shell| {
        shell.read_app(|app| app.settings.remembered())
    }));
    shell.expect_no_target("Try again", "the keyring took the sign-in");
    shell.update_app(|app| app.settings.simulate(Account::Restoring));
    shell.click("Cancel");
    assert_eq!(
        shell.read_app(|app| app.settings.account()),
        Account::NotConnected
    );
    shell.type_in("Connect…", "fixture");
    shell.press("enter");
    shell.expect_target(
        "Remove and connect",
        "Enter asks before removing an earlier sign-in",
    );
    shell.press("escape");
    shell.click_through(&["id:account-remember", "Connect"]);
    shell.expect_target(
        "Replace and connect",
        "Connect asks before replacing a saved sign-in",
    );
    shell.click("Keep the sign-in");
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    shell.wait_until("combat sync", |root| {
        root.app.party.combat().is_some_and(|sync| sync.enabled)
    });
    shell.update_app(|app| app.settings.simulate(Account::NotConnected));
    assert!(shell.read_app(|app| app.party.sync_stopped));
}

#[test]
fn a_previous_sign_in_is_never_in_the_paste_field() {
    let mut shell = settings("settings-expired", Seed::Campaign);
    shell.update_app(|app| app.settings.simulate_expiry());
    assert!(
        shell.read_app(|app| app.settings.connect_ready() && app.settings.saved_change().is_none())
    );
    shell.expect_no_target("Show sign-in cookie", "only a fresh paste can be shown");
    shell.expect_unclipped("Hint for Paste sign-in cookie: Paste a new cookie to replace it");
    shell.capture("settings__03-expired-sign-in__1200x800");
    shell.type_in("Paste sign-in cookie", "replacement");
    shell.expect_unclipped("Show sign-in cookie");
    assert!(
        shell.read_app(|app| app.settings.cookie() == "replacement"
            && app.settings.saved_change() == Some(true))
    );
    shell.press("ctrl-z");
    assert!(shell.read_app(|app| app.settings.pasted_cookie().unwrap_or_default().is_empty()));
    assert!(
        shell.read_app(|app| app.settings.connect_ready() && app.settings.saved_change().is_none())
    );
    shell.expect_no_target("Show sign-in cookie", "Undo restores only the retry");
    shell.expect_unclipped("Hint for Paste sign-in cookie: Paste a new cookie to replace it");
    shell.press("ctrl-shift-z");
    assert!(shell.read_app(|app| app.settings.saved_change() == Some(true)));
    shell.expect_unclipped("Show sign-in cookie");
    shell.press("ctrl-a backspace");
    shell.expect_no_target(
        "Show sign-in cookie",
        "clearing the replacement restores the retry",
    );
    shell.expect_unclipped("Hint for Paste sign-in cookie: Paste a new cookie to replace it");
    assert!(
        shell.read_app(|app| app.settings.connect_ready() && app.settings.saved_change().is_none())
    );
    shell.click("id:account-remember");
    shell.click("Connect");
    shell.expect_unclipped("Remove and connect");
    shell.click("Keep the sign-in");
    shell.click("Cancel sign-in");
    shell.click("Connect…");
    shell.press("ctrl-z");
    assert!(
        shell.read_app(|app| !app.settings.connect_ready() && app.settings.cookie().is_empty())
    );
    shell.expect_no_target(
        "Show sign-in cookie",
        "Cancel clears the paste and the retry",
    );
}

#[test]
fn a_campaign_gets_its_name_in_its_row() {
    let mut shell = settings("settings", Seed::Campaign);
    shell.capture("settings__08-campaign-list__1200x800");
    let (first, other) = shell.read_app(|app| {
        let all = app.campaigns.all();
        (all[0].clone(), all[1].clone())
    });
    assert_eq!(shell.campaign(), first);
    let [more, more_other] = [&first, &other].map(|c| format!("id:campaign-more-{}", c.id));
    let name = |shell: &mut Shell| shell.read_app(|app| app.campaigns.all()[1].name.clone());
    // Escape keeps the name, and nothing beside the field moves.
    let open = format!("id:campaign-open-{}", other.id);
    let left = shell.expect_unclipped(&open).left();
    shell.choose_menu(&more_other, "Rename…");
    shell.type_text(&first.name);
    shell.expect_words(&format!("You already have a “{}”.", first.name));
    assert_eq!(shell.expect_unclipped(&open).left(), left);
    shell.capture("settings__11-rename__1200x800");
    shell.press("escape");
    assert_eq!(name(&mut shell), other.name);
    // The keyboard is on the menu's button again. Enter saves, with Undo.
    shell.expect_focus(&more_other);
    shell.choose_menu(&more_other, "Rename…");
    shell.type_text("Gull Road");
    shell.press("enter");
    assert_eq!(name(&mut shell), "Gull Road");
    shell.click(&format!("Undo rename {}", other.name));
    assert_eq!(name(&mut shell), other.name);
    // So does a press outside. An empty field keeps the name.
    for (typed, saved) in [("Gull Road", "Gull Road"), ("", "Gull Road")] {
        shell.choose_menu(&more_other, "Rename…");
        shell.press("backspace");
        shell.type_text(typed);
        shell.click(&more);
        assert_eq!(name(&mut shell), saved);
        shell.press("escape");
    }
    shell.choose_menu(&more, "Rename…");
    shell.type_text("Mine");
    // Another program gives the open campaign a name. The rail and a new session use it.
    let file = first.path.join("Campaign.md");
    let words = std::fs::read_to_string(&file).unwrap();
    // Change only the campaign name. A changed link label would block even a confirmed save.
    let words = words.replace(
        &format!("splat_name: {}", first.name),
        "splat_name: Ash Coast",
    );
    shell.outside_change_of("Campaign.md", words.as_bytes(), |root| {
        root.app.campaigns.switcher_label() == "Ash Coast"
    });
    shell.press("enter");
    shell.expect_words("Another program gave this campaign the name “Ash Coast”.");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), words);
    shell.press("tab");
    shell.settle();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        words,
        "Tab cannot confirm a replacement"
    );
    shell.expect_words("Press Enter to replace that name or Escape to keep it.");
    shell.click("Campaign name");
    shell.press("escape");
    shell.expect_unclipped("Active campaign: Ash Coast");
    shell.capture("settings__14-renamed-outside__1200x800");
    shell.click_through(&["Session", "New session"]);
    shell.type_text("The Ford");
    shell.press("ctrl-s");
    let notes = shell.read_app(|app| app.sessions.gv_notes()[0].path.clone());
    let note = std::fs::read_to_string(notes).unwrap();
    assert!(note.contains(", Ash Coast\n"), "{note}");

    // Keep the folder search in flight while Settings draws the old path.
    shell.click("Settings");
    std::fs::rename(&file, file.with_file_name("Quiet Harbor.md")).unwrap();
    let release = shell.read(|root| root.ctx.hold_next_answer());
    shell.draw_before_delivery(|root, _| {
        root.app.campaigns.check_names();
        root.app.campaigns.poll_names(&root.ctx);
    });
    let checking = shell.shows_text("Checking folder…");
    let missing = shell.shows_text("Campaign.md missing");
    let choose = shell.has_target("Choose the new folder…");
    assert!(release());
    shell.settle();
    assert!(
        checking && !missing && !choose,
        "checking={checking}, missing={missing}, choose={choose}"
    );
    assert!(!shell.shows_text("Checking folder…"));
    assert!(!shell.shows_text("Campaign.md missing"));
    shell.expect_no_target(
        "Choose the new folder…",
        "the renamed file still belongs here",
    );

    // Damage the file after a good read. Stay in this window for the next rename.
    let healthy = shell.campaign();
    let before = file.with_file_name("Quiet Harbor.md");
    let after = file.with_file_name("Grey Cove.md");
    let bad = words.replace("splat_schema:", "splat_schema: [");
    assert_ne!(words, bad);
    assert!(healthy.dndbeyond_campaign_id.is_some());
    assert!(shell.read_app(|app| app.campaigns.manifest_error(first.id).is_none()));
    let advice = |shell: &mut Shell, path: &str| {
        assert!(!shell.read_app(|app| app.campaigns.reading_names()));
        shell.expect_contains(path);
        assert!(!shell.shows_text("Campaign.md missing"));
        shell.expect_no_target("Choose the new folder…", "repair the current file");
    };
    std::fs::write(&before, &bad).unwrap();
    shell.focus_window_again();
    advice(&mut shell, "Quiet Harbor.md");
    shell.capture_step("folder-after-read__01-damaged");
    std::fs::rename(&before, &after).unwrap();
    shell.focus_window_again();
    advice(&mut shell, "Grey Cove.md");
    shell.capture_step("folder-after-read__02-renamed");
    assert_eq!(shell.campaign(), healthy);
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.expect_unclipped("Repair Grey Cove.md in Library");
    shell.capture_step("folder-after-read__03-packages");
    shell.click("Link and folder");
    advice(&mut shell, "Grey Cove.md");
    shell.capture_step("folder-after-read__04-link");
    assert_eq!(std::fs::read_to_string(&after).unwrap(), bad);
    // Repair makes the file available. Another app's link still waits for a full reload.
    let corrected = words.replace(crate::fixtures::REMOTE_CAMPAIGN, "7700998");
    assert_ne!(words, corrected);
    std::fs::write(&after, &corrected).unwrap();
    shell.focus_window_again();
    shell.expect_words("Folder available");
    assert_eq!(shell.campaign(), healthy);
    assert_eq!(std::fs::read_to_string(&after).unwrap(), corrected);

    // A rename and a typo can arrive together, before Splat has seen this path.
    shell.click("id:nav-settings");
    let new = file.with_file_name("Willow Bay.md");
    let typo = corrected.replace("splat_kind: campaign", "splat_kind: Campaign");
    std::fs::rename(&after, &new).unwrap();
    std::fs::write(&new, &typo).unwrap();
    shell.focus_window_again();
    let correction = "Willow Bay.md: Change splat_kind from “Campaign” to “campaign”.";
    shell.expect_contains(correction);
    shell.expect_no_target("Choose the new folder…", "the ID still matches");
    shell.capture_step("folder-after-read__05-kind");
    shell.click_through(&["Campaign", "Link and folder"]);
    shell.expect_words("Check campaign file");
    shell.expect_no_target("Choose the new folder…", "the file needs a correction");
    shell.capture_step("folder-after-read__05b-link");
    shell.click("Packages");
    shell.expect_campaign_content();
    shell.expect_contains(correction);
    shell.expect_no_target("id:content-repair", "no earlier claim on this file");
    shell.expect_no_target("Choose the new folder…", "the file is here");
    shell.expect_no_target("id:content-write-campaign", "the file is here");
    shell.expect_unclipped("Try again");
    shell.capture_step("folder-after-read__06-packages");
    assert_eq!(std::fs::read_to_string(&new).unwrap(), typo);
}

#[test]
fn settings_recognizes_a_plain_note_before_opening_packages() {
    use std::fs;
    for (name, other_error) in [
        ("Quiet Harbor.md", false),
        ("Campaign.md", false),
        ("Quiet Harbor.md", true),
        ("Campaign.md", true),
    ] {
        let mut shell = settings("folder-plain", Seed::Campaign);
        let active = shell.campaign();
        let file = active.path.join("Campaign.md");
        let held = active.path.join(name);
        let renamed = file != held;
        if renamed {
            fs::rename(&file, &held).unwrap();
            shell.focus_window_again();
            shell.expect_no_target("Choose the new folder…", "a renamed file is still here");
        }
        let kept = fs::read(&held).unwrap();
        let case = if renamed { "renamed" } else { "default" };
        let broken = active.path.join("Broken.md");
        let bad = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
        if other_error {
            fs::write(&broken, bad).unwrap();
        }
        let away = active.path.with_file_name("Outside.md");
        fs::rename(&held, &away).unwrap();
        let plain = "Words from another editor.\n";
        if other_error {
            fs::write(&held, plain).unwrap();
            shell.focus_window_again();
            let occupied = format!("Another note uses {name}");
            shell.expect_words(&occupied);
            shell.expect_unclipped("Choose the new folder…");
            shell.capture_step(&format!("folder-plain-{case}__occupied-settings"));
            shell.click("Campaign");
            shell.expect_campaign_content();
            shell.expect_contains(&occupied);
            shell.expect_contains("Move or rename that note");
            shell.expect_contains("Broken.md: Line 3 opens a list");
            shell.expect_unclipped("Choose the new folder…");
            shell.expect_unclipped("Try again");
            shell.expect_no_target("id:content-write-campaign", "both notes need attention");
            shell.capture_step(&format!("folder-plain-{case}__occupied-packages"));
            assert_eq!(fs::read_to_string(&held).unwrap(), plain);
            assert_eq!(fs::read_to_string(&broken).unwrap(), bad);

            fs::remove_file(&broken).unwrap();
            shell.click("Try again");
            shell.expect_campaign_content();
            shell.expect_contains(&occupied);
            shell.expect_no_target(
                "id:content-write-campaign",
                "the plain note still owns the path",
            );
            assert_eq!(fs::read_to_string(&held).unwrap(), plain);
            assert_eq!(fs::read(&away).unwrap(), kept);
            continue;
        }
        fs::write(&file, plain).unwrap();
        shell.focus_window_again();
        let (status, why) = if renamed {
            (
                "Quiet Harbor.md missing",
                "Choose the new folder or restore Quiet Harbor.md first.",
            )
        } else {
            (
                "Another note uses Campaign.md",
                "Choose the new folder or move the note at Campaign.md before restoring the campaign file.",
            )
        };
        shell.expect_words(status);
        assert!(!shell.shows_text("Campaign.md missing"));
        shell.expect_unclipped("Choose the new folder…");
        shell.capture_step(&format!("folder-plain-{case}__01-settings"));
        shell.click(&format!("id:campaign-more-{}", active.id));
        shell.expect_words(why);
        shell.capture_step(&format!("folder-plain-{case}__01a-rename"));
        shell.press("escape");
        shell.click("Campaign");
        shell.expect_campaign_content();
        shell.expect_unclipped("Choose the new folder…");
        shell.click("Link and folder");
        shell.screen_reader();
        shell.expect_words(status);
        assert!(!shell.has_text(|words| words.contains("Campaign.md is missing")));
        assert_eq!(shell.accessible("Button", "Rename")["description"], why);
        shell.capture_step(&format!("folder-plain-{case}__01b-link"));
        shell.click("Packages");
        shell.expect_campaign_content();
        let mut note = file.clone();
        if !renamed {
            shell.expect_contains("Move or rename that note");
            shell.expect_no_target("id:content-write-campaign", "the note needs its own path");
            shell.expect_unclipped("Try again");
            shell.capture_step("folder-plain-default__02-occupied");
            note = file.with_file_name("Weather.md");
            fs::rename(&file, &note).unwrap();
            shell.click("Try again");
            shell.expect_campaign_content();
        }
        let write = format!("Write {name} again");
        shell.expect_unclipped(&write);
        shell.expect_contains(&format!("{name} is missing. Choose the campaign folder"));
        shell.capture_step(&format!("folder-plain-{case}__03-ready"));
        shell.click("id:content-write-campaign");
        shell.expect_campaign_content();
        shell.expect_words(&format!("Restored {name} from the last copy."));
        shell.capture_step(&format!("folder-plain-{case}__04-restored"));
        let result = shell.expect_unclipped("Window results");
        let divider = shell.expect_unclipped("Resize campaign packages column");
        assert!(result.right() <= divider.left());
        assert_eq!(fs::read(&held).unwrap(), kept);
        shell.click(&format!("Undo restore {name}"));
        shell.expect_campaign_content();
        assert!(!held.exists());
        assert_eq!(fs::read_to_string(&note).unwrap(), plain);
        assert_eq!(fs::read(&away).unwrap(), kept);
    }
}

#[test]
fn remove_campaign_and_undo() {
    let mut shell = settings("settings", Seed::Campaign);
    let version = format!("Splat {}", crate::commands::VERSION);
    shell.scroll_into_view("id:settings-report-problem");
    shell.expect_words(&version);
    shell.click("Library");
    add_from_switcher(&mut shell);
    let second = shell.read_app(|app| app.campaigns.all()[1].clone());
    let count = shell.read_app(|app| app.campaigns.all().len());
    shell.right_click(&format!("id:campaign-more-{}", second.id));
    shell.expect_unclipped("Rename…");
    shell.expect_unclipped("Open folder");
    shell.click("Copy path");
    let path = second.path.display().to_string();
    assert_eq!(shell.clipboard_text(), Some(path));
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.capture("settings__13-campaign-row-menu__1200x800");
    shell.click("Remove from Splat");
    assert!(second.path.is_dir());
    assert_eq!(shell.read_app(|app| app.campaigns.all().len()), count - 1);
    assert!(shell.read_app(|app| !app.campaigns.all().iter().any(|c| c.id == second.id)));
    let manifest = second.path.join("Campaign.md");
    let renamed = std::fs::read_to_string(&manifest).unwrap().replacen(
        &format!("splat_name: {}", second.name),
        "splat_name: Renamed By Hand",
        1,
    );
    assert!(renamed.contains("Renamed By Hand"));
    std::fs::write(&manifest, &renamed).unwrap();
    shell.click(&format!("Undo remove {}", second.name));
    assert!(shell.read_app(|app| app.campaigns.all().iter().any(|c| c.id == second.id)));
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), renamed);
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.click("Remove from Splat");
    std::fs::remove_file(&manifest).unwrap();
    shell.press("ctrl-z");
    let why = "Undo cannot put Renamed By Hand back";
    assert!(shell.has_text(|message| message.starts_with(why)));
    assert!(shell.read_app(|app| !app.campaigns.all().iter().any(|c| c.id == second.id)));
    assert!(!manifest.exists());
    shell.expect_bounds("Undo remove Renamed By Hand", "a refused Undo stays");
    // With nothing older left the key tries it again, as its button does.
    let back = |app: &crate::Splat| app.campaigns.all().iter().any(|c| c.id == second.id);
    let refused = shell.read_root_window(|root, _, _| root.undo.answered);
    shell.press("ctrl-z ctrl-z");
    let again = shell.read_root_window(|root, _, _| root.undo.answered);
    assert!(
        refused.is_some() && again == refused,
        "the refused act again"
    );
    assert!(shell.has_text(|message| message.starts_with(why)) && !shell.read_app(back));
    std::fs::write(&manifest, &renamed).unwrap();
    shell.press("ctrl-z");
    if !shell.read_app(back) {
        shell.press("ctrl-z");
    }
    assert!(shell.read_app(back), "the key puts it back");
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.click("Remove from Splat");
    std::fs::remove_file(&manifest).unwrap();
    shell.press("ctrl-z");
    let order = |shell: &mut Shell| {
        shell.read_app(|app| app.campaigns.all().iter().map(|c| c.id).collect::<Vec<_>>())
    };
    let active = |shell: &mut Shell| shell.read_app(|app| app.campaigns.active_id());
    let first = shell.campaign();
    let before = order(&mut shell);
    shell.click(&format!("id:campaign-more-{}", first.id));
    shell.click("Remove from Splat");
    assert!(active(&mut shell).is_some_and(|id| id != first.id));
    let next = shell.campaign();
    assert!(shell.has_text(|line| line.contains(&format!("Opened “{}”.", next.name))));
    shell.press("ctrl-z");
    assert!(shell.read_app(|app| !app.campaigns.all().iter().any(|c| c.id == second.id)));
    assert_eq!(order(&mut shell), before);
    assert_eq!(active(&mut shell), Some(first.id));
    assert!(!shell.has_target(&format!("Undo remove {}", first.name)));
    // A running fight locks the list of campaigns. That is no refusal, and it ends with the fight.
    let gone = next;
    let taken = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    shell.update_app(|app| {
        for name in ["oldest", "first", "second", "third"] {
            let taken = taken.clone();
            let words = format!("Made the {name}.");
            let label = format!("Undo the {name}");
            // The settings that Splat cannot read close the campaign, and the Library with it.
            match name {
                "oldest" | "first" => app.campaigns.links.done(name, words, label, move |_| {
                    taken.borrow_mut().push(name);
                    Ok(())
                }),
                _ => app.library.acts.done(name, words, label, move |_| {
                    taken.borrow_mut().push(name);
                    Ok(())
                }),
            };
        }
    });
    shell.click(&format!("id:campaign-more-{}", gone.id));
    shell.click("Remove from Splat");
    crate::gui::pages::run::tests_open::open_saved(&mut shell, crate::fixtures::RUN);
    shell.show_page(Page::Library);
    let lock = "Pause the fight to change campaigns.";
    shell.press("ctrl-z ctrl-z");
    assert!(shell.has_text(|words| words == lock), "the key says why");
    // The key remembers the lock: it names the next act once, and then each press takes one.
    shell.press("ctrl-z");
    assert!(taken.borrow().is_empty(), "the key names it first");
    for count in 1..=2 {
        shell.press("ctrl-z");
        assert_eq!(*taken.borrow(), ["third", "second"][..count]);
    }
    // In a field the last letters go first. A save of Splat would take their place with all of them.
    let fields = "splat_type: npc\nsplat_occupation: Boat";
    let reed = shell.flat_note("NPCs/Reed.md", fields, "");
    shell.show_page(Page::World);
    shell.open_note(reed);
    shell.click("Change Occupation");
    shell.press("end");
    shell.type_text("s");
    shell.press("left right");
    shell.type_text("man");
    shell.click("Occupation");
    shell.press("ctrl-z");
    let words = shell.read_app(|app| {
        let field = crate::world::InlineField::Occupation;
        let words = app.world_page.reader.field_words(field);
        words.map(str::to_owned)
    });
    assert_eq!(words.as_deref(), Some("Boats"), "only the last letters go");
    shell.press("ctrl-z escape");
    // The check of the lock can save words. The act of that save answers no question about the
    // letters in another field.
    shell.press("ctrl-k");
    shell.type_text("z");
    shell.update_app(|app| {
        let reader = &mut app.world_page.reader;
        reader.press_change("occupation");
        reader.focus_field = None;
        reader.set_field_text(crate::world::InlineField::Occupation, "Boatman");
    });
    shell.click("Search the world");
    shell.press("ctrl-z");
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    shell.show_page(Page::Run);
    shell.click_through(&["Fight menu", "Pause fight"]);
    shell.show_page(Page::Settings);
    shell.click("Recent actions");
    shell.expect_target(
        &format!("Undo remove {}", gone.name),
        "it still has its Undo",
    );
    assert!(
        !shell.has_text(|words| words.contains(lock)),
        "the lock is gone"
    );
    // Each other reason to keep the list as it is lets the key go on too.
    let answered = |shell: &mut Shell| shell.read_root_window(|root, _, _| root.undo.answered);
    let removal = shell.read_app(|app| app.campaigns.acts.newest_first().next().unwrap().id);
    shell.show_page(Page::Library);
    shell.press("ctrl-z");
    assert_eq!(answered(&mut shell), Some(removal), "the key is back at it");
    shell.update_app(|app| app.campaigns.writable = false);
    shell.press("ctrl-z");
    shell.expect_contains("Reload valid campaign settings in Settings first.");
    // A newer step of the list still says why it stays, also with no key between.
    let before = shell.update_app(|app| {
        let acts = &mut app.campaigns.acts;
        acts.swap(
            "before",
            "Removed one before.",
            "Undo that",
            Redo::NoWords,
            |_| Ok(()),
        );
        let before = acts.newest_first().next().unwrap().id;
        let (words, label) = ("Removed the last.", "Undo remove the last");
        acts.done("last", words, label, |_| Ok(()));
        before
    });
    // Its button takes the older one back, so it has a Redo.
    shell.update_and_notify(|root| crate::gui::kit::undo_key::press(root, before));
    shell.press("ctrl-z");
    shell.expect_contains("Removed the last. Press again to undo.");
    shell.press("ctrl-z ctrl-z ctrl-z");
    assert_eq!(*taken.borrow(), ["third", "second", "first"]);
    // A Redo that meets the lock at an older step does not bring the newer one back.
    shell.press("ctrl-shift-z");
    shell.expect_contains("Removed one before. Press again to redo.");
    shell.press("ctrl-shift-z");
    shell.expect_contains("Reload valid campaign settings in Settings first.");
    shell.press("ctrl-z ctrl-z");
    assert_eq!(*taken.borrow(), ["third", "second", "first", "oldest"]);
}
#[test]
fn add_the_first_campaign() {
    let mut shell = settings("empty", Seed::Empty);
    assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Account));
    shell.capture("empty__06-settings-no-campaigns__1200x800");
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_reason_words()),
        Some("Type a name to start a campaign, or open an existing folder.")
    );
    let folder = shell.external_folder("Table");
    let future = folder.path().join("not-created");
    shell.update_app(|app| app.campaigns.set_form_path(future.to_str().unwrap()));
    shell.update_app(|app| app.campaigns.set_form_path(""));
    shell.type_in("Campaign name", "Salt Road");
    assert!(shell.read_app(|app| app.campaigns.form_words().1.ends_with("Splat/Salt Road")));
    shell.expect_words("Splat will make this folder.");
    shell.update_app(|app| app.campaigns.set_form_name("Salt Road North"));
    assert!(shell.read_app(|app| app.campaigns.form_words().1.ends_with("/Salt Road North")));
    shell.update_app(|app| {
        app.campaigns.set_form_name("Salt Road");
        app.campaigns.set_form_path(future.to_str().unwrap());
    });
    assert!(!future.exists());
    let path = folder.path().to_string_lossy().into_owned();
    std::fs::create_dir(folder.path().join("notes")).unwrap();
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    // One press of Enter reads the folder and makes the campaign in it.
    shell.click("Folder");
    shell.press("enter");
    assert_eq!(shell.read_app(|app| app.campaigns.all().len()), 1);
    assert_eq!(
        shell.read_app(|app| app.campaigns.active_campaign().map(|c| c.name)),
        Some("Salt Road".to_owned())
    );
    assert_eq!(shell.page(), Page::Screen);
    shell.expect_words("“Salt Road” is ready");
    shell.show_page(Page::Settings);
    shell.capture("empty__07-campaign-added__1200x800");
    let added = shell.campaign();
    let manifest = added.path.join("Campaign.md");
    let before = std::fs::read(&manifest).unwrap();
    shell.click(&format!("id:campaign-more-{}", added.id));
    shell.click("Remove from Splat");
    std::fs::write(&manifest, "---\nsplat_id: [\n---\n").unwrap();
    crate::hermetic::closed::next_folder(folder.path().to_owned());
    shell.click("id:campaign-browse-add");
    assert!(shell.has_text(|text| text.contains("Campaign.md")));
    std::fs::write(&manifest, &before).unwrap();
    let duplicate = folder.path().join("Second.md");
    std::fs::write(&duplicate, &before).unwrap();
    shell.click("id:campaign-add");
    assert!(shell.has_text(|text| text.contains("Second.md")));
    std::fs::remove_file(duplicate).unwrap();
    shell.click("id:campaign-add");
    // The DM asked to make a campaign. The folder has one, so Splat says so and waits.
    assert!(shell.read_app(|app| app.campaigns.all().is_empty()));
    assert!(shell.read_app(|app| app.campaigns.form_words().0.is_empty()));
    shell.click("id:campaign-browse-add");
    shell.expect_unclipped("Open campaign");
    shell.expect_words("This folder has a campaign: Salt Road.");
    shell.click("id:campaign-add");
    assert_eq!(shell.campaign(), added);
    shell.expect_no_target("1 older result", "the same campaign returned");
    shell.expect_no_target("Undo remove Salt Road", "the same campaign returned");
    assert_eq!(std::fs::read(manifest).unwrap(), before);
    // Another campaign with the name: a warning, and no lock.
    shell.click("Add campaign");
    shell.type_in("Campaign name", "salt road");
    shell.expect_words("You already have a “Salt Road”.");
    shell.capture("empty__08-name-in-use__1200x800");
    let words = |shell: &mut Shell| {
        shell.read_app(|app| {
            let (name, folder) = app.campaigns.form_words();
            (name.to_owned(), folder.to_owned())
        })
    };
    let typed = words(&mut shell);
    assert!(typed.0 == "salt road" && typed.1.ends_with("/salt road"));
    // The page names the form that the DM left, as for the other new things.
    shell.press("escape");
    shell.expect_unclipped("Unsaved campaign salt road");
    shell.capture("empty__09-held-form__1200x800");
    shell.click_starting("Unsaved campaign");
    shell.expect_no_target("Unsaved campaign salt road", "the form is open");
    assert_eq!(words(&mut shell), typed);
    shell.click_through(&["Discard", "Undo clear"]);
    assert_eq!(words(&mut shell), typed);
}

/// The steps come from what the campaign has, so they stay through other pages until a session is
/// there.
#[test]
fn the_first_campaign_from_its_page() {
    const PARTY: &str = "Add the party";
    const BUILD: &str = "Build an encounter";
    let steps = |shell: &mut Shell, at: &str, next: &str| {
        for name in [PARTY, BUILD, "New session"] {
            shell.expect_unclipped(name);
        }
        let keyboard = crate::gui::kit::probe::focused().unwrap().0;
        let first = shell.expect_unclipped(next);
        assert!(first.contains(&keyboard.center()), "{at}: {next}");
        [PARTY, BUILD, "New session"].map(|name| shell.expect_unclipped(name).center().y)
    };
    let sizes = crate::gui::harness::layouts("first-campaign", Seed::Empty, |shell| {
        shell.expect_no_target("Folder", "a name comes first");
        shell.expect_unclipped("Connect to D&D Beyond…");
        shell.capture_layout("first-campaign__01-welcome");
        shell.type_in("Campaign name", "Salt Road");
        let create = shell.expect_unclipped("Create campaign");
        assert!(shell.expect_unclipped("Folder").bottom() < create.top());
        shell.expect_unclipped("Connect to D&D Beyond…");
        shell.capture_layout("first-campaign__02-named");
        shell.press("enter");
        assert_eq!(shell.page(), Page::Screen);
        let [party, build, session] = steps(shell, "a new campaign", PARTY);
        assert_eq!(build - party, session - build, "the rows are even");
        shell.capture_layout("first-campaign__03-steps");
        let new = shell.expect_unclipped("New session");
        shell.click("New session");
        shell.type_in("Session title", "Over the pass");
        shell.press("escape");
        let resume = "Continue session draft";
        let reopen = |shell: &mut Shell, view: &str| {
            shell.expect_unclipped(resume);
            shell.capture_layout(&format!("first-campaign__draft-{view}"));
            shell.click(resume);
            shell.expect_unclipped("Session title");
            let form = shell.read_app(|app| app.sessions.form.clone()).unwrap();
            assert_eq!(form.title, "Over the pass");
            shell.press("escape");
        };
        shell.click("DM screen");
        let step = shell.expect_unclipped(resume);
        assert_eq!(step.center().y, new.center().y);
        assert_eq!(shell.drawn_in(step), "Continue session draft…");
        reopen(shell, "step");
        shell.click("Timeline");
        reopen(shell, "timeline");
        shell.click("Party");
        shell.press("ctrl-j");
        reopen(shell, "notes");
        new
    });
    // The page has three steps and no more, so they keep their place under the title.
    assert_eq!(sizes.minimum.top(), sizes.full_4k.top());
    let mut shell = Shell::new("first-steps", Seed::Empty);
    shell.type_in("Campaign name", "Salt Road");
    shell.press("enter enter");
    assert_eq!(shell.page(), Page::Party);
    shell.click("DM screen");
    let before = steps(&mut shell, "before the party", PARTY);
    shell.click("Party");
    shell.click_through(&["New character", "Name"]);
    shell.type_text("Kara");
    shell.type_in("Armor class", "15");
    shell.type_in("Maximum HP", "11");
    shell.press("enter");
    shell.click("DM screen");
    shell.expect_words("1 character");
    assert_eq!(
        steps(&mut shell, "after the party", BUILD),
        before,
        "no row moves"
    );
    shell.capture("first-campaign__04-party-done__1200x800");
    shell.click(BUILD);
    assert_eq!(shell.page(), Page::Encounters);
    assert!(shell.read_app(|app| app.encounters.draft_name().is_some()));
    shell.click("id:encounter-cancel");
    shell.click("DM screen");
    // Lookup opens in its panel: no tile stands behind the steps.
    shell.press("ctrl-k");
    assert!(shell.lookup_open());
    shell.press("escape");
    shell.press("ctrl-n");
    shell.click("DM screen");
    shell.click_through(&["New session", "Create session", "DM screen"]);
    shell.expect_no_target(PARTY, "the grid has the session");
    shell.expect_unclipped("tile Party");
    let added = shell.campaign();

    // The press takes the keyboard out of Folder, so Splat reads the folder before the release. The
    // button stays in its place, and the click does not do the act that it says now.
    let mut shell = Shell::new("first-folder", Seed::Empty);
    shell.show_page(Page::Party);
    shell.type_in("Campaign name", "Second");
    shell.replace_in("Folder", &added.path.to_string_lossy());
    let create = shell.expect_unclipped("Create campaign");
    let low = gpui::point(create.center().x, create.bottom() - px(3.));
    shell.mouse(MouseInput::Down, low, gpui::Modifiers::default());
    shell.expect_words("This folder has a campaign: Salt Road.");
    assert_eq!(shell.expect_unclipped("Open campaign").top(), create.top());
    shell.release(low);
    assert!(shell.read_app(|app| app.campaigns.all().is_empty()));
    // A folder with a campaign opens after one choice, also when Splat has not read it.
    shell.update_app(|app| app.campaigns.set_form_path(""));
    crate::hermetic::closed::next_folder(added.path.clone());
    shell.click("Open an existing folder");
    assert_eq!(shell.campaign().id, added.id);
    assert_eq!(shell.page(), Page::Party);

    // An Obsidian vault has no campaign yet. Its folder gives the name, and one Enter makes it.
    let mut shell = Shell::new("first-vault", Seed::Empty);
    let vaults = shell.external_folder("Vaults");
    let [first, second] = ["Barovia", "Salt Road"].map(|name| vaults.path().join(name));
    for vault in [&first, &second] {
        std::fs::create_dir(vault).unwrap();
        std::fs::write(vault.join("Inn.md"), "An inn.\n").unwrap();
    }
    for vault in [&first, &second] {
        crate::hermetic::closed::next_folder(vault.clone());
        shell.click("Open an existing folder");
        let name = vault.file_name().unwrap().to_str().unwrap();
        assert!(shell.read_app(|app| app.campaigns.form_words().0 == name));
        shell.expect_words("Splat will use this folder and add Campaign.md.");
    }
    shell.capture("first-campaign__05-vault__1200x800");
    // The name is selected, so the first letter takes its place.
    shell.type_text("Curse");
    shell.press("enter");
    let made = shell.campaign();
    assert_eq!(
        (&*made.name, made.path.file_name()),
        ("Curse", second.file_name())
    );
    assert_eq!(std::fs::read(second.join("Inn.md")).unwrap(), b"An inn.\n");
}
#[test]
fn a_local_campaign_opens_its_steps_and_keeps_the_import_separate() {
    let mut shell = Shell::small("local-first", Seed::Empty);
    shell.click("Settings");
    remote_list(&mut shell);
    shell.click("Add Salt Road from D&D Beyond");
    shell.replace_in("Campaign name", "Later import");
    shell.replace_in("Folder", "Sea cliffs");
    shell.click("Discard");
    assert!(shell.read_app(|app| !app.campaigns.import_open()));
    shell.click("Undo clear import");
    shell.settle();
    assert!(shell.read_app(|app| {
        app.campaigns.import_id() == Some("9002")
            && app.campaigns.form_words() == ("Later import", "Sea cliffs")
            && app.campaigns.all().is_empty()
    }));
    shell.update_app(|app| app.dndbeyond.reply_for_test(&[("91", "Salt Road")]));
    shell.expect_target("Create campaign", "local Add survives a missing remote");
    shell.type_in("Campaign name", "Local work");
    shell.update_app(|app| app.campaigns.cancel_form());
    shell.update_app(|app| app.dndbeyond.reply_for_test(&[("9002", "Salt Road")]));
    open_import_list(&mut shell);
    shell.click("Resume Salt Road from D&D Beyond");
    assert!(shell.read_app(|app| app.campaigns.form_words() == ("Later import", "Sea cliffs")));
    shell.show_page(Page::World);
    assert!(shell.read_app(|app| !app.campaigns.import_open()));
    assert!(shell.read_app(|app| app.campaigns.form_words() == ("", "")));
    let folder = shell.external_folder("Local");
    shell.type_in("Campaign name", "This table");
    shell.replace_in("Folder", &folder.path().to_string_lossy());
    shell.click("Create campaign");
    assert_eq!(shell.page(), Page::Screen);
    assert!(shell.campaign().dndbeyond_campaign_id.is_none());
    shell.show_page(Page::Settings);
    open_import_list(&mut shell);
    shell.click("Resume Salt Road from D&D Beyond");
    assert!(shell.read_app(
        |app| app.campaigns.import_open() && app.campaigns.form_words().0 == "Later import"
    ));
}

fn expect_settings_controls_clear(shell: &mut Shell) {
    shell.settle();
    let result = shell.expect_unclipped("Window results");
    for button in [
        "id:settings-keys",
        "id:settings-report-problem",
        "id:settings-report-problem-copy",
        "id:settings-reload",
        "Less motion",
    ] {
        let control = shell.expect_unclipped(button);
        assert!(
            !result.intersects(&control),
            "the rename result {result:?} covers {button} at {control:?}"
        );
    }
}

#[test]
fn campaign_rename_result_layout() {
    let sizes = crate::gui::harness::layout(
        "settings-campaign-rename",
        Seed::Campaign,
        |shell| {
            shell.click("Settings");
            let more = format!("id:campaign-more-{}", shell.campaign().id);
            shell.choose_menu(&more, "Rename…");
            shell.type_text("Emberfall revised");
            shell.press("enter");
        },
        |shell| {
            assert_eq!(shell.campaign().name, "Emberfall revised");
            let more = format!("id:campaign-more-{}", shell.campaign().id);
            let edge = shell.expect_unclipped(&more).right();
            let beside = shell.expect_unclipped("Connect…").left() > edge;
            let width = edge - shell.expect_unclipped("Add campaign").left();
            let visible = shell.whole_rows("settings-keys");
            if visible == 0 {
                shell.scroll_into_view("id:settings-keys");
                shell.capture_step("settings-campaign-rename__about");
            }
            expect_settings_controls_clear(shell);
            shell.choose_menu(&more, "Rename…");
            shell.type_text("Mine");
            let file = shell.campaign().path.join("Campaign.md");
            let changed = std::fs::read_to_string(&file)
                .unwrap()
                .replace("Emberfall revised", "Ash Coast");
            shell.outside_change_of("Campaign.md", changed.as_bytes(), |root| {
                root.app.campaigns.switcher_label() == "Ash Coast"
            });
            shell.press("enter");
            shell.expect_unclipped("Campaign name");
            shell.expect_words("Press Enter to replace that name or Escape to keep it.");
            shell.capture_layout("settings-campaign-rename-conflict");
            shell.press("tab");
            shell.settle();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), changed);
            shell.expect_words("Press Enter to replace that name or Escape to keep it.");
            shell.click("Campaign name");
            shell.press("enter");
            assert_eq!(shell.campaign().name, "Mine");
            (visible, beside, width)
        },
    );
    assert!(sizes.minimum.0 < sizes.narrow.0, "About comes into view");
    assert!(!sizes.narrow.1 && sizes.compact.1 && sizes.desktop.1);
    assert!(sizes.compact.2 < sizes.desktop.2, "more room for paths");
    assert_eq!(sizes.desktop, sizes.tall);
    assert_eq!(sizes.tall, sizes.full_4k);
}

#[test]
fn campaign_and_account_layout() {
    let sizes = crate::gui::harness::layout(
        "settings-account",
        Seed::Empty,
        |shell| {
            shell.click("Settings");
            shell.type_in("Campaign name", "Salt Road");
            shell.type_in("Connect…", "fixture");
        },
        |shell| {
            shell.expect_primary("Connect");
            let cookie = shell.expect_unclipped("Paste sign-in cookie");
            expect_show_button(shell, "Paste sign-in cookie", "Show sign-in cookie");
            let cancel = shell.expect_unclipped("Cancel sign-in");
            let connect = shell.expect_unclipped("Connect");
            assert!(cancel.right() < connect.left() && connect.right() < cookie.right());
            assert!(
                cancel.top() > cookie.bottom(),
                "the buttons follow the field"
            );
            let name = shell.expect_bounds("Campaign name", "the local campaign form");
            let folder = shell.expect_unclipped("Folder");
            let add = shell.expect_unclipped("id:campaign-add");
            assert!(name.bottom() < folder.top() && folder.bottom() < add.top());
            let long = expect_long_paste(shell, "Paste sign-in cookie", "Hide sign-in cookie");
            assert!(
                shell.read_app(|app| app.settings.pasted_cookie() == Some(long.as_str())
                    && app.settings.account() == Account::NotConnected)
            );
            (cookie.left() >= name.right(), name.size.width)
        },
    );
    assert!(!sizes.minimum.0 && !sizes.narrow.0);
    assert!(sizes.desktop.0 && sizes.tall.0 && sizes.full_4k.0);
}

#[test]
fn pasted_keys_layout() {
    let widths = crate::gui::harness::layout(
        "settings-pasted-keys",
        Seed::Campaign,
        |shell| {
            shell.click_through(&[
                "Settings",
                "Recording and processing",
                "Transcript and summary service",
                "Anthropic",
            ]);
            shell.type_in("Speech API key", "speech-fixture");
            shell.type_in("Transcript and summary API key", "text-fixture");
        },
        |shell| {
            expect_show_button(
                shell,
                "Transcript and summary API key",
                "Show Transcript and summary API key",
            );
            shell.click("Speech API key");
            shell.press("tab");
            expect_show_button(shell, "Speech API key", "Show Speech API key");
            let width = shell.expect_unclipped("Speech API key").size.width;
            let long = expect_long_paste(shell, "Speech API key", "Hide Speech API key");
            assert!(shell.read_app(|app| {
                app.processing
                    .key_view(crate::credentials::KeySlot::Speech)
                    .typing
                    == long
            }));
            width
        },
    );
    assert!(widths.minimum < widths.compact);
    assert!(widths.desktop <= widths.full_4k);
}

#[test]
fn recording_tab() {
    let mut shell = settings("settings-recording", Seed::Campaign);
    shell.block_draft_writes(None);
    shell.click("Recording and processing");
    shell.click_starting("Model · ");
    shell.expect_unclipped("Transcript and summary model");
    shell.expect_no_target("Transcript and summary address", "Codex needs no address");
    shell.click("id:llm_service-other");
    shell.update_app(|app| app.processing.simulate_no_recorder());
    shell.expect_no_target("Recording input", "no input before the rescan");
    shell.update_app(|app| app.processing.simulate_recorder_plugged_in());
    shell.click("id:recording-refresh");
    shell.expect_unclipped("Recording input");
    shell.update_app(|app| app.processing.set_input(Some("missing.mic".into())));
    shell.click("Check input");
    assert!(shell.read_app(
        |app| app.processing.sound_lock().is_some() && app.processing.sound_status().is_none()
    ));
    shell.click_through(&["Recording input", "Table microphone", "Check input"]);
    assert!(
        shell.poll_until(200, |shell| shell.shows_text("Heard sound."))
            && shell.read_app(
                |app| app.processing.in_use().input.is_none() && !app.processing.recording_now
            )
    );
    shell.click("Discard");
    assert!(!shell.shows_text("Heard sound."));
    shell.click("Campaigns and account");
    shell.update_app(|app| {
        let slot = crate::credentials::KeySlot::Speech;
        app.processing.choose_service(slot, "Groq");
        let problem = app.processing.problem(crate::processing::AudioPlan::All);
        app.open_recording_settings(Some(problem.expect("missing OpenAI key")));
    });
    shell.expect_no_target(
        "Speech API key",
        "the OpenAI link must not invite a Groq key",
    );
    shell.expect_contains("The recording needs a key for OpenAI");
    shell.click_through(&["Speech service", "OpenAI"]);
    // One line says that the key is missing, and the values that Splat knows stay closed.
    let needed = |shell: &mut Shell| {
        let words = shell.visible_words();
        words
            .filter(|words| words.contains("Needed before you can process"))
            .count()
    };
    assert_eq!(needed(&mut shell), 1);
    shell.type_text("temporary");
    assert_eq!(needed(&mut shell), 0);
    assert!(!shell.has_target("Speech model"));
    shell.click_starting("Address and model · api.openai.com · ");
    shell.expect_unclipped("Speech model");
    shell.expect_unclipped("Speech address");
    shell.capture("settings-recording__14-other-service__1200x800");
    shell.click_through(&["Discard", "Discard changes"]);
    use crate::processing::settings::Prompt;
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
    let beside = gpui::point(
        shell.expect_bounds("Speech service", "left column").left() + crate::gui::theme::XS,
        px(400.0),
    );
    let wheel = |by: f32| gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(by)));
    shell.type_in("First pass: clean and mark", " Keep the bard’s rhymes.");
    let show_second = |shell: &mut Shell| {
        shell.scroll(beside, wheel(-2000.0), gpui::Modifiers::default());
        shell.expect_unclipped("Second pass: check and summarize");
    };
    show_second(&mut shell);
    shell.type_in("Second pass: check and summarize", " Short.");
    let mine = prompt(&mut shell, Prompt::Clean);
    assert!(mine.contains("Keep the bard’s rhymes."));
    shell.click("Use Splat’s own instructions: First pass: clean and mark");
    // The page scrolls its last button clear of the first result.
    show_second(&mut shell);
    shell.click("Use Splat’s own instructions: Second pass: check and summarize");
    assert_eq!(prompt(&mut shell, Prompt::Clean), defaults.0);
    assert_eq!(prompt(&mut shell, Prompt::Review), defaults.1);
    shell.capture("settings-recording__02-instructions-reset__1200x800");
    shell.expect_unclipped("Undo change to second pass instructions");
    shell.click_through(&["1 older result", "Undo change to first pass instructions"]);
    assert_eq!(prompt(&mut shell, Prompt::Clean), mine);
    assert_eq!(prompt(&mut shell, Prompt::Review), defaults.1);
    shell.capture("settings-recording__03-reset-undone__1200x800");
    assert!(!shell.has_target("Undo change to first pass instructions"));
    shell.expect_unclipped("Undo change to second pass instructions");
    show_second(&mut shell);
    shell.type_in("Second pass: check and summarize", "!");
    assert!(!shell.has_target("Undo change to second pass instructions"));
    let in_use =
        |shell: &mut Shell| shell.read_app(|app| app.processing.in_use().clean_prompt.clone());
    let rail = |shell: &mut Shell| shell.has_target("1 draft");
    assert_eq!(in_use(&mut shell), defaults.0);
    assert!(rail(&mut shell));
    shell.click("Campaigns and account");
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    shell.click("id:close-stay");
    assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Recording));
    show_second(&mut shell);
    shell.click("Second pass: check and summarize");
    shell.press("ctrl-s");
    assert_eq!(in_use(&mut shell), mine);
    assert!(!rail(&mut shell));
    shell.click("Campaigns and account");
    shell.update_app(|app| app.open_recording_settings(None));
    assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Recording));
    shell.expect_no_target("Table microphone", "the list is closed");
    shell.press("enter");
    shell.click("Table microphone");
    let input = |shell: &mut Shell| shell.read_app(|app| app.processing.in_use().input.clone());
    shell.press("ctrl-s");
    assert_eq!(input(&mut shell).as_deref(), Some("table.mic"));
}

#[test]
fn recording_repair_shows_the_warning_with_the_model() {
    let widths = crate::gui::harness::layout(
        "recording-repair-model",
        Seed::Campaign,
        |shell| {
            shell.update_and_notify(|root| {
                let app = &mut root.app;
                app.processing
                    .choose_service(crate::credentials::KeySlot::Speech, "Groq");
                app.processing.save_settings();
                let missing = app.processing.problem(crate::processing::AudioPlan::All);
                app.open_recording_settings(Some(missing.expect("Groq needs a model")));
            });
            shell.expect_focus("Speech model");
        },
        |shell| {
            shell.expect_words("Enter the model’s name.");
            assert!(!shell.shows_text("Enter the speech model’s name."));
            let width = shell.expect_unclipped("Speech model").size.width;
            if shell.size().height >= px(1080.) {
                shell.expect_unclipped("Recording input");
            }
            width
        },
    );
    assert!(widths.minimum < widths.compact && widths.compact < widths.desktop);
    assert_eq!(
        widths.desktop, widths.full_4k,
        "the service fields stop at the form measure"
    );
}

#[test]
fn process_opens_the_missing_service_field() {
    let mut shell = Shell::small("recording-repair", Seed::Campaign);
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The ferry");
    shell.click_through(&["Record", "Start recording", "Stop recording"]);
    shell.choose_menu("Left panel view", "Recordings");
    shell.click("Save an OpenAI key in Settings");
    shell.expect_focus("Speech API key");
    // Closing a section must not hide the field that the repair link names.
    shell.click_through(&["Speech service", "Groq", "Address and model"]);
    shell.expect_no_target("Speech model", "the DM closed the section");
    shell.press("ctrl-s");
    let speech = "Enter the speech model’s name.";
    shell.expect_words(speech);
    shell.click_through(&["Session", "Enter the speech model’s name in Settings."]);
    shell.expect_focus("Speech model");
    shell.expect_words("Enter the model’s name.");
    assert!(
        !shell.shows_text(speech),
        "the field already explains the repair"
    );
    shell.capture("recording-repair__01-speech__960x640");
    shell.type_text("example");
    shell.click_through(&["Transcript and summary service", "Another service"]);
    shell.click("id:llm_service-other");
    shell.press("ctrl-s");
    shell.click_through(&[
        "Session",
        "Enter the transcript and summary service’s address in Settings.",
    ]);
    shell.expect_focus("Transcript and summary address");
    shell.expect_words("Enter the address.");
    assert!(!shell.shows_text("Enter the transcript and summary service’s address."));
    shell.capture("recording-repair__02-address__960x640");
    // A draft can hide the saved service's field. Keep the draft and let the DM decide.
    shell.click("Transcript and summary service");
    shell.click_starting("Codex CLI");
    shell.click_through(&[
        "Session",
        "Enter the transcript and summary service’s address in Settings.",
    ]);
    shell.expect_focus("Transcript and summary service");
    shell.expect_contains("Your draft uses a different service.");
    assert!(shell.read_app(|app| app.processing.uses_codex()));
    shell.capture("recording-repair__03-draft__960x640");
    shell.click_through(&["Transcript and summary service", "Another service"]);
    shell.expect_focus("Transcript and summary address");
    shell.type_text("https://example.test");
    shell.click("id:llm_service-other");
    shell.press("ctrl-s");
    shell.click_through(&[
        "Session",
        "Enter the transcript and summary model’s name in Settings.",
    ]);
    shell.expect_focus("Transcript and summary model");
}

#[test]
fn recording_keys_and_conflicts() {
    use crate::credentials::KeySlot;
    let mut shell = settings("settings-recording", Seed::Campaign);
    shell.click("Recording and processing");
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
    assert_eq!(local_keys, 2);
    shell.click("Discard");
    shell.click_through(&["Transcript and summary service", "Anthropic"]);
    shell.click_starting("Address and model · api.anthropic.com · ");
    shell.expect_unclipped("Transcript and summary address");
    shell.expect_unclipped("Transcript and summary model");
    shell.capture("settings-recording__15-anthropic__1200x800");
    shell.click("id:llm_service-other");
    let long = expect_long_paste(
        &mut shell,
        "Transcript and summary API key",
        "Hide Transcript and summary API key",
    );
    assert!(shell.read_app(|app| {
        let key = app.processing.key_view(KeySlot::Llm);
        key.typing == long && key.pending.is_none() && !key.saved
    }));
    shell.press("ctrl-a backspace");
    shell.type_in("Speech API key", "speech-fixture");
    let speech = crate::gui::kit::field::field_mask();
    shell.type_in("Transcript and summary API key", "text-fixture");
    let text = crate::gui::kit::field::field_mask();
    assert!(shell.inspect(&speech) && shell.inspect(&text));
    shell.press("tab");
    shell.expect_accessible_focus("Show Transcript and summary API key");
    shell.press("space");
    let hide = "Hide Transcript and summary API key";
    shell.expect_accessible_focus(hide);
    assert_eq!(shell.accessible("Button", hide)["toggled"], "True");
    shell.accessible("Button", "Show Speech API key");
    shell.accessible("PasswordInput", "Transcript and summary API key");
    assert!(shell.inspect(&speech) && !shell.inspect(&text));
    assert!(
        !shell
            .accessibility_tree()
            .to_string()
            .contains("text-fixture")
    );
    shell.press("enter");
    assert!(shell.inspect(&text));
    shell.click("Speech API key");
    shell.press("tab");
    shell.expect_accessible_focus("Show Speech API key");
    let show = shell.expect_unclipped("Show Speech API key");
    shell.press("enter");
    assert_eq!(shell.expect_unclipped("Hide Speech API key"), show);
    assert!(!shell.inspect(&speech) && shell.inspect(&text));
    shell.click("Show Transcript and summary API key");
    assert!(shell.inspect(&speech) && !shell.inspect(&text));
    shell.press("shift-tab");
    shell.expect_accessible_focus("Transcript and summary API key");
    assert!(shell.inspect(&text));
    let typing = |shell: &mut Shell| {
        shell.read_app(|app| {
            [KeySlot::Speech, KeySlot::Llm].map(|slot| app.processing.key_view(slot).typing)
        })
    };
    shell.click_through(&["Speech service", "Groq"]);
    shell.capture("settings-recording__13-change-service__1200x800");
    shell.click("Discard key and change");
    assert_eq!(typing(&mut shell), ["", "text-fixture"]);
    shell.click("Speech API key");
    shell.press("ctrl-z");
    assert_eq!(typing(&mut shell), ["", "text-fixture"]);
    shell.type_in("Speech API key", "replacement");
    shell.click_through(&[
        "Discard",
        "Discard changes",
        "Undo discard of recording and processing changes",
    ]);
    assert_eq!(typing(&mut shell), ["", ""]);
    shell.press("ctrl-s");
    shell.type_in("Transcript and summary API key", "text-fixture");
    shell.press("ctrl-q");
    let left = shell.update(|root, _, _| root.unsaved_items());
    assert!(matches!(left.as_slice(), [work] if work.key == "api-key"));
    shell.click("id:close-stay");
    shell.expect_unclipped("Transcript and summary API key");
    shell.click("Save settings");
    let remove = "Remove transcript and summary key (Anthropic): Transcript and summary API key";
    assert!(shell.poll_until(200, |shell| shell.has_target(remove)));
    shell.expect_no_target(
        "Show Transcript and summary API key",
        "a saved key stays private",
    );
    shell.type_in("Transcript and summary API key", "second");
    shell.press("ctrl-s");
    shell.expect_unclipped("Replace and save");
    assert!(!shell.has_text(|words| words.contains("text-fixture") || words.contains("second")));
    shell.press("enter");
    assert_eq!(typing(&mut shell), ["", "second"]);
    shell.click_through(&["Save settings", "Replace and save"]);
    assert!(shell.poll_until(200, |shell| shell.has_target(remove)));
    assert_eq!(typing(&mut shell), ["", ""]);
    shell.click(remove);
    shell.click("id:recording-question-confirm");
    assert!(shell.poll_until(200, |shell| shell.read_app(|app| {
        let key = app.processing.key_view(KeySlot::Llm);
        key.pending.is_none() && key.remove.is_none()
    })));
    assert!(!shell.read_app(|app| app.processing.has_key(KeySlot::Llm)));
    use crate::processing::settings::Prompt;
    let shared = "Preserve the speaker's name and the scene.\n".repeat(20);
    let mine = format!("{shared}Leave pauses in.");
    let theirs = format!("{shared}Remove pauses.");
    shell.update_and_notify(|root| root.app.processing.simulate_prompt_conflict(&mine, &theirs));
    shell.click("Compare changes");
    shell.expect_unclipped("Your draft");
    shell.expect_unclipped("In the file now");
    shell.expect_unclipped("id:comparison-keep");
    shell.expect_unclipped("id:comparison-use");
    assert!(shell.shows_text("Leave pauses in.") && shell.shows_text("Remove pauses."));
    shell.press("escape");
    assert!(shell.read_app(|app| app.processing.prompt(Prompt::Clean) == mine));
    shell.click_through(&["Compare changes", "id:comparison-use"]);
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
/// Save and close takes a pasted key too. The window waits for the password manager, and stays open
/// with the prompt when it refuses.
#[test]
fn a_pasted_key_is_saved_on_close() {
    use crate::CloseState;
    use crate::credentials::KeySlot::Llm;
    for refused in [true, false] {
        let mut shell = settings("settings-key-close", Seed::Campaign);
        shell.click_through(&[
            "Recording and processing",
            "Transcript and summary service",
            "Anthropic",
        ]);
        shell.type_in("Transcript and summary API key", "text-fixture");
        shell.update_app(|app| app.processing.lock_keyring(refused.then_some(Llm)));
        let keys = shell.read_app(|app| app.processing.key_count(Llm));
        if refused {
            // A question holds the save, so the prompt offers none.
            shell.click("Discard");
            assert!(!shell.close_window());
            shell.expect_no_target("Save and close", "the DM has not answered");
            shell.click("id:close-stay");
            shell.click("Keep the changes");
            // The way back leads to the field, from any page.
            shell.type_in("Speech API key", "speech-fixture");
            shell.show_page(Page::Timeline);
            shell.press("ctrl-q");
            shell.click("id:close-stay");
            shell.expect_focus("Speech API key");
        }
        shell.press("ctrl-q");
        if refused {
            shell.capture("settings-key-close__01-prompt__1200x800");
            shell.click("Save and close");
            assert!(shell.poll_until(200, |shell| {
                shell.read_app(|app| matches!(app.close_state, CloseState::Prompt(_)))
            }));
            // It says what the password manager took, and what it did not.
            shell.expect_words("Transcript and summary key (Anthropic) will be lost on close.");
            shell.expect_words("Saved “Speech key (OpenAI)”.");
            shell.expect_no_target("Save and close", "the form has nothing more to save");
            shell.show_page(Page::Timeline);
            shell.click("id:close-stay");
            shell.expect_focus("Transcript and summary API key");
            assert_eq!(keys(), 0);
            continue;
        }
        let mut closed = shell.click_to_close("Save and close");
        for _ in 0..200 {
            if closed {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            closed = shell.idle_until_closed(std::time::Duration::from_millis(50));
        }
        assert!(closed, "the window closes when the key is saved");
        assert_eq!(keys(), 1);
    }
}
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
    let remove = "Remove speech key (OpenAI): Saved keys";
    shell.click(remove);
    shell.click("id:recording-question-confirm");
    assert!(shell.poll_until(200, |shell| !shell.has_target(remove)));
    assert!(shell.read_app(|app| {
        let settings = &app.processing;
        settings.other_keys().is_empty()
            && settings.has_key(Speech)
            && settings.has_key(Llm)
            && settings.key_view(Speech).typing == "pending-fixture"
    }));
    shell.type_in("Transcript and summary API key", "second-text-fixture");
    shell.click_through(&["Discard", "Discard changes"]);
    shell.click("Saved keys");
    shell.update_app(|app| app.processing.simulate_failed_key_save(Speech));
    shell.click_through(&["Speech service", "OpenAI", "Campaigns and account"]);
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    shell.expect_contains("Speech key (Groq)");
    assert!(!shell.has_text(|words| words.contains("failed-key-fixture")));
    shell.click("id:close-stay");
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

fn remote_list(shell: &mut Shell) {
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    open_import_list(shell);
    assert!(shell.has_target("Add Salt Road from D&D Beyond"));
}

fn open_import_list(shell: &mut Shell) {
    if !shell.has_target("Refresh from D&D Beyond") {
        shell.click("Add from D&D Beyond");
    }
    shell.wait_until("the account's campaigns", |root| {
        root.app.dndbeyond.listed()
    });
    shell.settle();
}

#[test]
fn a_held_import_names_its_row_and_returns_from_the_header() {
    let sizes = crate::gui::harness::layouts("held-import", Seed::Campaign, |shell| {
        shell.click("Settings");
        remote_list(shell);
        shell.click("Add Salt Road from D&D Beyond");
        shell.replace_in("Campaign name", "Sea Road");
        shell.press("escape");
        shell.settle();
        shell.expect_words("Unsaved Sea Road");
        let resume = shell.expect_unclipped("Resume Salt Road from D&D Beyond");
        shell.capture_layout("settings-held-import");
        let account = shell.expect_bounds("Reload from disk", "the account column");
        shell.click("Add from D&D Beyond");
        shell.expect_unclipped("Unsaved import Sea Road");
        shell.capture_layout("settings-held-import-folded");
        shell.click("Unsaved import Sea Road");
        shell.scroll_into_view("Discard");
        shell.expect_unclipped("Discard");
        assert!(
            shell.read_app(|app| app.campaigns.import_id() == Some("9002")
                && app.campaigns.form_words().0 == "Sea Road")
        );
        account.left() >= resume.right()
    });
    assert!(!sizes.minimum && !sizes.narrow);
    assert!(sizes.compact && sizes.desktop && sizes.tall && sizes.full_4k);
}

#[test]
fn a_saved_link_missing_from_the_account_keeps_its_identity() {
    use crate::fixtures::{CAMPAIGN, QUIET_CAMPAIGN, REMOTE_CAMPAIGN};
    use crate::gui::harness::Query;

    let sizes = crate::gui::harness::layouts("missing-link", Seed::Campaign, |shell| {
        shell.click("Settings");
        remote_list(shell);
        let file = shell.campaign().path.join("Campaign.md");
        let before = std::fs::read(&file).unwrap();
        let saved = format!("Not in list · #{REMOTE_CAMPAIGN} · {CAMPAIGN}");
        let live = format!("#9002 · {CAMPAIGN}");
        shell.update_app(|app| {
            app.dndbeyond
                .reply_for_test(&[("7700002", QUIET_CAMPAIGN), ("9002", CAMPAIGN)]);
        });
        shell.settle();
        shell.expect_words(&saved);
        shell.expect_words(&live);
        shell.expect_unclipped(&format!("Add {live} from D&D Beyond"));
        shell.expect_unclipped(&format!("Open {QUIET_CAMPAIGN} from D&D Beyond"));
        shell.capture_layout("settings-missing-link");
        let refresh = shell.expect_unclipped("Refresh from D&D Beyond");
        let account = shell.expect_bounds("Reload from disk", "the computer settings");
        shell.click_through(&["Campaign", "Link and folder"]);
        shell.screen_reader();
        shell.expect_words(&saved);
        assert_eq!(
            shell.accessible("ComboBox", "D&D Beyond campaign link")["value"],
            saved
        );
        shell.expect_unclipped(&format!("Open D&D Beyond campaign #{REMOTE_CAMPAIGN}"));
        let picker = shell.expect_unclipped("D&D Beyond campaign link");
        let runs = shell.expect_bounds("Run folder", "the first combat folder");
        shell.capture_layout("campaign-missing-link");
        shell.click("D&D Beyond campaign link");
        shell.expect_unclipped(Query::menu(&saved));
        shell.expect_unclipped(Query::menu(&live));
        shell.capture_layout("campaign-missing-link-choices");
        assert_eq!(std::fs::read(&file).unwrap(), before);
        shell.click(Query::menu(&live));
        assert_eq!(
            shell.campaign().dndbeyond_campaign_id.as_deref(),
            Some("9002")
        );
        shell.click("Undo link campaign");
        assert_eq!(std::fs::read(&file).unwrap(), before);
        shell.expect_words(&saved);

        // A renewal can outlast the old sign-in. Keep the account and its last list.
        shell.update_app(|app| app.settings.expire_during_renewal());
        shell.settle();
        assert!(shell.read_app(|app| app.dndbeyond.listed()));
        shell.expect_words("Showing the saved name. Connect in");
        shell.capture_layout("campaign-expired-link");
        let offline = shell.visible_words().filter(|text| text == "Not connected");
        assert_eq!(offline.count(), 2, "the campaign and the rail agree");
        assert!(!shell.shows_text("Check link"));
        shell.expect_words("Not connected");
        shell.expect_words(&saved);
        assert_eq!(std::fs::read(&file).unwrap(), before);
        shell.click("id:nav-settings");
        shell.capture_layout("settings-expired-link");
        shell.expect_words("Splat is waiting for D&D Beyond to renew your sign-in.");
        assert!(!shell.shows_text("Connected"));
        (
            account.left() >= refresh.right(),
            runs.left() >= picker.right(),
            picker.size.width,
        )
    });
    for (split, beside, _) in [sizes.minimum, sizes.narrow] {
        assert!(!split && !beside);
    }
    for (split, beside, _) in [sizes.compact, sizes.desktop, sizes.tall, sizes.full_4k] {
        assert!(split && beside);
    }
    assert!(sizes.compact.2 < sizes.desktop.2);
    assert_eq!(sizes.full_4k.2, sizes.desktop.2);
}

#[test]
fn signed_in_remote_list_and_link() {
    let mut shell = settings("signed-in", Seed::Campaign);
    remote_list(&mut shell);
    let current = shell.campaign();
    let list = shell.read_app(|app| app.dndbeyond.remotes.clone());
    let linked = format!("Linked to {}", current.name);
    shell.update_app(|app| app.settings.simulate(Account::NotConnected));
    shell.expect_words(&linked);
    // Start another sign-in away from the list, so the first reply can wait.
    shell.click("World");
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    let first = shell.update_app(|app| app.dndbeyond.request_for_test());
    shell.click("Settings");
    assert!(shell.read_app(|app| app.dndbeyond.refreshing() && app.dndbeyond.remotes.is_empty()));
    shell.capture_step("settings-link-first-read");
    shell.expect_words(&linked);
    shell.click_through(&["Campaign", "Link and folder"]);
    shell.screen_reader();
    shell.expect_words("Refreshing…");
    let selected = |shell: &mut Shell| {
        shell.accessible("ComboBox", "D&D Beyond campaign link")["value"].clone()
    };
    assert_eq!(selected(&mut shell), current.name);
    first.send(Ok(list)).unwrap();
    shell.settle();
    assert_eq!(selected(&mut shell), current.name);
    shell.click("Settings");
    shell.expect_words(&linked);
    let destination = format!("Link and folder for {}", current.name);
    shell.tab_into(&destination, 80);
    shell.press("enter");
    assert_eq!(shell.page(), Page::Campaign);
    assert_eq!(shell.campaign().id, current.id);
    let request = shell.update_app(|app| app.dndbeyond.request_for_test());
    shell.settle();
    shell.expect_words("Refreshing…");
    shell.expect_words(&current.name);
    request.send(Err("Check the connection.".into())).unwrap();
    shell.settle();
    shell.expect_words("Refresh failed");
    shell.expect_words("Check the connection.");
    shell.capture_step("campaign-link-refresh-failed");
    assert_eq!(
        shell.campaign().dndbeyond_campaign_id,
        current.dndbeyond_campaign_id
    );
    shell.click("D&D Beyond campaign link");
    shell.expect_unclipped(crate::gui::harness::Query::menu("Salt Road"));
    shell.press("escape");
    shell.click("Settings");
    shell.expect_words("Refresh failed. Showing the last list.");
    shell.expect_unclipped("Add Salt Road from D&D Beyond");
    shell.capture_step("settings-refresh-failed");
    shell.click(&destination);
    shell.click("Refresh list");
    shell.wait_until("the retry", |root| !root.app.dndbeyond.refreshing());
    // A campaign that the DM left on World opens at its link too.
    let others = shell.read_app(|app| app.campaigns.all().to_vec());
    let other = others
        .iter()
        .find(|other| other.id != current.id)
        .unwrap()
        .id;
    shell.click("World");
    shell.update_app(|app| app.campaigns.choose(Some(other)));
    let open = format!("Open {} from D&D Beyond", current.name);
    shell.click_through(&["Settings", &open]);
    let at = shell.read_app(|app| (app.page, app.campaign_tab()));
    assert_eq!(at, (Page::Campaign, crate::CampaignTab::Link));
    assert_eq!(shell.campaign().id, current.id);
    shell.click_through(&["Settings", "Add Salt Road from D&D Beyond"]);
    assert!(shell.read_app(|app| {
        app.dndbeyond.remotes.iter().any(|remote| {
            remote.name == "Salt Road" && app.campaigns.import_id() == Some(&remote.id)
        })
    }));
    shell.capture("signed-in__03-import-remote-campaign__1200x800");
    shell.replace_in("Campaign name", "Partial import");
    add_from_switcher(&mut shell);
    assert!(shell.read_app(|app| app.campaigns.form_words() == ("", "")));
    shell.type_text("Local draft");
    shell.press("escape");
    assert!(!shell.read_app(|app| app.campaigns.form_open));
    add_from_switcher(&mut shell);
    expect_local_draft(&mut shell);
    shell.click("Resume Salt Road from D&D Beyond");
    assert!(shell.read_app(|app| app.campaigns.form_words().0 == "Partial import"));
    add_from_switcher(&mut shell);
    expect_local_draft(&mut shell);
    shell.click_through(&["Resume Salt Road from D&D Beyond", "Add from D&D Beyond"]);
    shell.expect_unclipped("Add campaign");
    shell.click("Add campaign");
    assert!(shell.read_app(|app| !app.campaigns.import_open()));
    expect_local_draft(&mut shell);
    shell.click_through(&["Add from D&D Beyond", "Resume Salt Road from D&D Beyond"]);
    assert!(shell.read_app(|app| app.campaigns.form_words().0 == "Partial import"));
    shell.click_through(&["Campaign", "Link and folder"]);
    let current = shell.campaign().dndbeyond_campaign_id;
    let choices = shell.read_app(|a| a.dndbeyond.link_choices(&a.campaigns));
    let (_, name, _) = choices
        .iter()
        .find(|(_, _, lock)| lock.is_some())
        .expect("a campaign linked elsewhere")
        .clone();
    shell.click("D&D Beyond campaign link");
    shell.expect_bounds(&name, "the blocked choice is listed");
    shell.capture("campaign-link__03-link-blocked-choice__1200x800");
    shell.click(&name);
    assert_eq!(shell.campaign().dndbeyond_campaign_id, current);
    let open = shell.campaign();
    shell.update_app(|app| {
        app.campaigns.cancel_form();
        app.campaigns.link(None).unwrap();
    });
    shell.press("escape");
    shell.click("Settings");
    let salt = shell.read_app(|app| {
        app.dndbeyond
            .remotes
            .iter()
            .find(|remote| remote.name == "Salt Road")
            .map(|remote| remote.id.clone())
            .expect("Salt Road")
    });
    shell.click(&format!("Link Salt Road to {}", open.name));
    assert_eq!(shell.campaign().dndbeyond_campaign_id, Some(salt.clone()));
    assert!(shell.has_target("Campaign link saved."));
    assert!(shell.poll_until(200, |shell| {
        shell.read_app(|app| !app.dndbeyond.refreshing())
    }));
    shell.click("Refresh list");
    shell.expect_unclipped("Undo link campaign");
    shell.click("Undo link campaign");
    assert_eq!(shell.campaign().dndbeyond_campaign_id, None);
    let file = open.path.join("Campaign.md");
    let compact = std::fs::read_to_string(&file)
        .unwrap()
        .replace("splat_dndbeyond_campaign_id: null\n", "")
        .replace("splat_dndbeyond_campaign_name: null\n", "");
    assert!(!compact.contains("splat_dndbeyond_campaign_"));
    std::fs::write(&file, &compact).unwrap();
    let folder = open.path.to_string_lossy().into_owned();
    add_from_switcher(&mut shell);
    shell.update_app(|app| app.campaigns.set_form_path(&folder));
    // The folder gives the name, so the form gives the keyboard to the folder.
    shell.click_through(&["Folder", "Campaign name", "Fold caret: Add campaign"]);
    assert!(!shell.has_target("Folder"), "the form is closed");
    shell.press("ctrl-n");
    let field = shell.expect_bounds("Folder", "the form is open");
    let keyboard = crate::gui::kit::probe::focused();
    assert!(keyboard.is_some_and(|(at, _)| field.contains(&at.center())));
    shell.click("Open campaign");
    assert_eq!(shell.campaign().dndbeyond_campaign_id, None);
    shell.update_app(|app| app.campaigns.choose(Some(other)));
    open_import_list(&mut shell);
    shell.click("Add Salt Road from D&D Beyond");
    crate::hermetic::closed::next_folder(open.path.clone());
    shell.click("id:campaign-browse-add");
    shell.expect_target(
        "Saved campaign name",
        "Open shows a separate read-only name",
    );
    shell.capture("signed-in__04-open-link__1200x800");
    shell.update_app(|app| app.dndbeyond.reply_for_test(&[("9002", "Salt Coast")]));
    shell.settle();
    shell.expect_contains("Splat links it to “Salt Coast” on D&D Beyond.");
    assert!(shell.read_app(|app| app.campaigns.form_words() == ("Salt Road", folder.as_str())));
    shell.update_app(|app| app.campaigns.set_form_path(""));
    assert!(shell.read_app(|app| app.campaigns.form_words().0 == "Salt Road"));
    shell.update_app(|app| app.campaigns.set_form_path(&folder));
    shell.click("id:campaign-add");
    shell.click("id:campaign-add");
    assert_eq!(shell.campaign().id, open.id);
    assert_eq!(
        shell.campaign().dndbeyond_campaign_id.as_deref(),
        Some(salt.as_str())
    );
    assert_eq!(
        shell.campaign().dndbeyond_campaign_name.as_deref(),
        Some("Salt Coast")
    );
    shell.click("Undo link campaign");
    assert_eq!(shell.campaign().dndbeyond_campaign_id, None);

    assert_eq!(std::fs::read_to_string(&file).unwrap(), compact);
    // This refresh was already in flight when the sign-in expired.
    shell.click_through(&["Campaign", "Link and folder"]);
    let reply = shell.update_app(|app| app.dndbeyond.request_for_test());
    shell.expect_words("Refreshing…");
    shell.update_app(|app| app.settings.expire_during_renewal());
    shell.expect_words("Not connected");
    assert!(!shell.shows_text("Refreshing…"));
    reply.send(Err("Check the connection.".into())).unwrap();
    shell.settle();
    assert!(shell.read_app(|app| app.dndbeyond.refresh_error().is_some()));
    assert!(!shell.shows_text("Refresh failed"));
    shell.expect_words("Not connected");
}
#[test]
fn campaign_copy_registered() {
    use crate::content_workspace::{note_id, patch_fields};
    use crate::library::note_text;
    use std::fs;
    const NAME: &str = "Emberfall Again";
    let mut shell = settings("campaign-copy-registered", Seed::Campaign);
    let active = shell.campaign();
    let vault = active.path.with_file_name("Vault");
    let copy = vault.join("Again");
    fs::create_dir_all(&copy).unwrap();
    let manifest = copy.join("Campaign.md");
    let original = active.path.join("Campaign.md");
    fs::copy(&original, &manifest).unwrap();
    let original_manifest = fs::read_to_string(&manifest).unwrap();
    shell.click("Add campaign");
    let path = copy.to_string_lossy().into_owned();
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    shell.click_through(&["id:campaign-add", "id:campaign-add"]);
    shell.expect_bounds("Add as a new campaign", "a copy has a recovery action");
    shell.type_in("Campaign name", NAME);
    shell.expect_bounds("Add as a new campaign", "entering the name keeps the offer");
    shell.update_app(|app| app.campaigns.set_form_path(""));
    shell.expect_no_target(
        "Add as a new campaign",
        "another folder must pass its own copy check",
    );
    shell.update_app(|app| app.campaigns.set_form_path(&path));
    shell.click_through(&["id:campaign-add", "id:campaign-add"]);
    // A copied setting can still lead back to the original, even through a relative path.
    let alias = copy.join("Original");
    std::os::unix::fs::symlink(&active.path, &alias).unwrap();
    for (field, folder) in [
        ("splat_session_folder", active.path.join("Sessions")),
        ("splat_run_folder", active.path.join("Encounter Runs")),
        ("splat_run_folder", "Original/Other fights".into()),
    ] {
        let setting = (field, Some(folder.to_str().unwrap().into()));
        let text = crate::content_workspace::patch_fields(&original_manifest, &[setting]).unwrap();
        fs::write(&manifest, &text).unwrap();
        shell.click("Add as a new campaign");
        assert_eq!(
            shell.campaign().id,
            active.id,
            "{field} points to the original"
        );
        shell.expect_contains(field);
        shell.expect_unclipped("Add as a new campaign");
        if field == "splat_session_folder" {
            shell.capture_step("campaign-copy__outside-storage");
        }
        assert_eq!(fs::read_to_string(&manifest).unwrap(), text);
        assert_eq!(fs::read_to_string(&original).unwrap(), original_manifest);
    }
    fs::remove_file(alias).unwrap();
    // The DM points both folders inside the copy, one absolute, one relative.
    let journal = copy.join("Journal");
    fs::create_dir(&journal).unwrap();
    let sessions = journal.to_str().unwrap();
    let repaired = crate::content_workspace::patch_fields(
        &original_manifest,
        &[
            ("splat_session_folder", Some(sessions.into())),
            ("splat_run_folder", Some("Combat/Runs".into())),
        ],
    )
    .unwrap();
    fs::write(&manifest, &repaired).unwrap();
    let note = copy.join("Lore/Guard.md");
    let words = patch_fields(
        &note_text("Guard", "rule", None),
        &[("splat_key", Some("other:rules/night_watch".into()))],
    )
    .unwrap();
    splat_campaign::file_batch::outside::create(&note, &words).unwrap();
    let ward = note.with_file_name("Ward.md");
    let needs = vec![note_id(&words).unwrap().to_string()].into();
    let link = patch_fields(
        &note_text("Ward", "rule", None),
        &[("splat_requires", Some(needs))],
    )
    .unwrap();
    fs::write(&ward, &link).unwrap();
    let game = note.with_file_name("Game.md");
    let other = note_text("Other", "campaign", Some("other"));
    let list = |shell: &mut Shell| shell.read_app(|app| app.campaigns.all().to_vec());
    let before = list(&mut shell);
    let kept = |shell: &mut Shell, file: &str, current: &str| {
        let read = |file: &std::path::Path| fs::read_to_string(file).unwrap();
        assert_eq!(
            [read(&note), read(&ward)],
            [words.clone(), link.clone()],
            "adding the copy changed another campaign’s notes"
        );
        assert_eq!(read(&copy.join(file)), current);
        assert_eq!(read(&manifest), repaired);
        assert_eq!(read(&original), original_manifest);
        assert_eq!(shell.campaign(), active);
        assert_eq!(list(shell), before);
        shell.expect_contains(file);
    };
    // Sync adds a campaign between the copy offer and the write, then empties its file.
    fs::write(&game, &other).unwrap();
    shell.click("Add as a new campaign");
    kept(&mut shell, "Lore/Game.md", &other);
    fs::write(&game, "").unwrap();
    shell.click_through(&[
        "id:campaign-add",
        "id:campaign-add",
        "Add as a new campaign",
    ]);
    kept(&mut shell, "Lore/Game.md", "");
    shell.expect_unclipped("Add as a new campaign");
    shell.capture_step("campaign-copy__empty-manifest");
    fs::remove_file(&game).unwrap();
    // Only the parent check sees this file before sync empties it.
    let book = copy.join("Lore/Book.md");
    fs::write(&book, &other).unwrap();
    crate::hermetic::closed::next_folder(vault);
    shell.click("id:campaign-browse-add");
    shell.expect_contains("Again/Lore/Book.md");
    shell.click_through(&["Discard", "Add campaign"]);
    shell.type_in("Campaign name", NAME);
    fs::write(&book, "").unwrap();
    crate::hermetic::closed::next_folder(copy.clone());
    shell.click_through(&[
        "id:campaign-browse-add",
        "Open campaign",
        "Add as a new campaign",
    ]);
    kept(&mut shell, "Lore/Book.md", "");
    shell.expect_unclipped("Add as a new campaign");
    shell.capture_step("campaign-copy__after-discard");
    fs::remove_file(&book).unwrap();
    fs::write(copy.join("Lore/Blank.md"), "").unwrap();
    shell.click("Add as a new campaign");
    assert!(shell.read_app(|app| app.campaigns.all().iter().any(|c| c.name == NAME)));
    shell.expect_no_target("Campaign name", "registering a copy closes Add");
    let registered = shell.campaign();
    assert_eq!(crate::sessions::folder(&registered).unwrap(), journal);
    let more = format!("id:campaign-more-{}", active.id);
    shell.choose_menu(&more, "Rename…");
    shell.type_text("Emberfall revised");
    shell.press("enter");
    assert_eq!(shell.campaign().id, registered.id);
    shell.choose_menu(&more, "Rename…");
    shell.type_text("Escaped name");
    shell.press("escape");
    // Sync added a campaign under Lore after the copy got its new IDs.
    let changed = fs::read_to_string(&note).unwrap();
    assert_ne!(changed, words);
    let new_id = note_id(&changed).unwrap();
    assert_ne!(Some(new_id), note_id(&words));
    assert!(
        fs::read_to_string(&ward)
            .unwrap()
            .contains(&new_id.to_string())
    );
    let saved = fs::read(&manifest).unwrap();
    fs::write(&game, &other).unwrap();
    let added = list(&mut shell);
    if !shell.has_target("Undo add campaign") {
        shell.click("Recent actions");
    }
    shell.click("Undo add campaign");
    assert_eq!(
        fs::read_to_string(&note).unwrap(),
        changed,
        "Undo changed another campaign’s note"
    );
    assert_eq!(fs::read(&manifest).unwrap(), saved);
    assert_eq!(shell.campaign(), registered);
    assert_eq!(list(&mut shell), added);
    assert_eq!(fs::read_to_string(&game).unwrap(), other);
    shell.expect_contains("Lore/Guard.md");
    shell.capture_step("campaign-copy__other-campaign");
    expect_settings_controls_clear(&mut shell);
    // Lorebook belongs to the same parent but has no files in this Undo.
    let safe = copy.join("Lorebook");
    fs::create_dir(&safe).unwrap();
    let away = safe.join("Game.md");
    fs::rename(&game, &away).unwrap();
    let undo = |shell: &mut Shell| {
        if !shell.has_target("Undo add campaign") {
            shell.click("Recent actions");
        }
        shell.click("Undo add campaign");
    };
    #[cfg(unix)]
    {
        // Settings can still be read. Refuse the write without restoring any of the old IDs.
        use std::os::unix::fs::PermissionsExt;
        let folder = shell.home().join("campaign-copy-registered/settings");
        let settings = folder.join("settings.json");
        let disk = || {
            crate::persistence::Store::at(settings.clone())
                .load()
                .unwrap()
        };
        let registration = disk();
        assert_eq!(registration.active_campaign_id, Some(registered.id));
        assert!(
            registration
                .campaigns
                .iter()
                .any(|c| c.id == registered.id && c.path == registered.path)
        );
        let linked = fs::read(&ward).unwrap();
        let permissions = fs::metadata(&folder).unwrap().permissions();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        undo(&mut shell);
        fs::set_permissions(&folder, permissions).unwrap();
        shell.expect_contains("settings.json");
        assert_eq!(
            fs::read(&manifest).unwrap(),
            saved,
            "Undo changed the registered campaign ID"
        );
        assert_eq!(fs::read_to_string(&note).unwrap(), changed);
        assert_eq!(fs::read(&ward).unwrap(), linked);
        assert_eq!(disk(), registration);
        assert_eq!(shell.campaign(), registered);
        assert_eq!(list(&mut shell), added);
        undo(&mut shell);
        let restored = disk();
        assert_eq!(restored.active_campaign_id, Some(active.id));
        assert!(!restored.campaigns.iter().any(|c| c.id == registered.id));
    }
    #[cfg(not(unix))]
    undo(&mut shell);
    assert_eq!(shell.campaign().id, active.id);
    assert_eq!(shell.campaign().name, "Emberfall revised");
    assert_eq!(fs::read(&manifest).unwrap(), repaired.as_bytes());
    assert_eq!(fs::read(&note).unwrap(), words.as_bytes());
    assert_eq!(fs::read(&ward).unwrap(), link.as_bytes());
    assert_eq!(fs::read_to_string(away).unwrap(), other);
    assert!(!list(&mut shell).iter().any(|c| c.id == registered.id));
}
#[test]
fn archive_cleanup_in_the_campaign_menu() {
    use std::time::{Duration, SystemTime};
    let (width, height) = (960, 480);
    let mut shell = Shell::sized("archives", Seed::Campaign, width as f32, height as f32);
    let campaign = shell.read_app(|app| app.campaigns.all()[1].clone());
    let active = shell.campaign();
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
    assert!(shell.poll_until(150, |shell| shell.has_target(&shortcut)));
    shell.expect_words("6 archives older than 30 days");
    shell.expect_words("1 archive older than 30 days");
    let matches = |shell: &mut Shell| {
        assert!(shell.poll_until(200, |shell| {
            shell.has_target("Delete for good")
                && shell.shows_text("6 archives older than 30 days.")
        }));
    };
    shell.click(&shortcut);
    matches(&mut shell);
    capture(&mut shell, "preview");
    shell.press("enter");
    assert!(
        !shell.has_target("Delete for good") && edited.exists() && items.iter().all(|p| p.exists())
    );
    shell.click(&shortcut);
    matches(&mut shell);
    assert!(shell.has_text(|s| s == campaign.path.display().to_string()));
    shell.click("90 days");
    assert!(shell.poll_until(200, |shell| {
        shell.shows_text("0 archives older than 90 days.")
    }));
    capture(&mut shell, "age");
    shell.expect_no_target("Delete for good", "no files at the default age");
    shell.click("30 days");
    matches(&mut shell);
    shell.expect_contains("Bard.md.splat-archive");
    std::fs::write(&edited, "new words").unwrap();
    shell.click("Delete for good");
    assert!(shell.poll_until(200, |shell| {
        shell.shows_text("Deleted 5 archives for good.")
    }));
    capture(&mut shell, "result");
    shell.expect_contains("Bard.md.splat-archive");
    assert!(items.iter().all(|path| !path.exists()));
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), "new words");
    assert!(other.exists());
    shell.press("escape");
    assert!(shell.read(|root| root.pages.settings.archives.is_none()));
    assert!(shell.poll_until(150, |shell| {
        !shell.has_target(&shortcut) && shell.shows_text("1 archive older than 30 days")
    }));
    shell.click(&more);
    shell.expect_unclipped("Clean up archives…");
    shell.click("Clean up archives…");
    assert!(shell.poll_until(200, |shell| {
        shell.shows_text("0 archives older than 90 days.")
    }));
    assert!(shell.has_text(|s| s == campaign.path.display().to_string()));
    shell.press("escape");
    assert_eq!(
        shell.read_app(|app| app.campaigns.active_id()),
        Some(active.id)
    );
}
