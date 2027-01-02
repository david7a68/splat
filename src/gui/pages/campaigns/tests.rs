#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::CombatFolder;
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell};
use crate::{CampaignTab, Page};

fn campaign(name: &str) -> Shell {
    let mut shell = Shell::new(name, Seed::Campaign);
    shell.click("Campaign");
    assert_eq!(shell.page(), Page::Campaign);
    shell
}
#[test]
fn link_and_folder() {
    let mut shell = campaign("campaign-link");
    shell.click("Link and folder");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Link));
    run_settings_read(&mut shell);
    shell.capture("campaign-link__01-link-and-folder__1200x800");
    shell.press("f1");
    shell.capture_step("campaign-keys__from-link");
    shell.expect_words("In a list on the Packages tab");
    shell.expect_words("Save an entry choice now. On other rows, do what Enter does.");
    shell.press("escape");
    let first = shell.campaign().id;
    let other = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.id != first)
            .unwrap()
            .id
    });
    let open = |shell: &mut Shell, id: uuid::Uuid| {
        shell.update_and_notify(|root| root.app.campaigns.choose(Some(id)));
        shell.read_app(|app| app.campaign_tab())
    };
    assert_eq!(open(&mut shell, other), CampaignTab::Packages);
    shell.click("Rules and runs");
    assert_eq!(open(&mut shell, first), CampaignTab::Link);
    assert_eq!(open(&mut shell, other), CampaignTab::RunSettings);
    assert_eq!(open(&mut shell, first), CampaignTab::Link);
    let active = shell.campaign();
    shell.click("id:nav-settings");
    // The name that the DM types is saved when another page opens.
    shell.choose_menu(&format!("id:campaign-more-{other}"), "Rename…");
    shell.type_text("Left for a page");
    shell.click("Campaign");
    let name = |shell: &mut Shell| {
        shell.read_app(|app| app.campaigns.campaign(other).unwrap().name.clone())
    };
    assert_eq!(name(&mut shell), "Left for a page");
    shell.click_through(&["id:link-open-folder", "id:link-copy-path"]);
    let opened = shell.read(|root| root.opened_files.last().cloned());
    assert_eq!(opened, crate::gui::kit::file::file_url(&active.path));
    let path = active.path.display().to_string();
    assert_eq!(shell.clipboard_text(), Some(path));
    shell.click(&format!("id:campaign-rename-{first}"));
    shell.type_text("Half a na");
    shell.capture("campaign-link__02-rename__1200x800");
    shell.press("escape");
    assert_eq!(shell.campaign().name, active.name);
    let saved = shell.read_app(|app| app.sessions.typed_folder().to_owned());
    shell.block_campaign_drafts();
    shell.type_in("id:session_folder", " more");
    assert!(shell.read(|root| root.app.blocked_switch().is_some()));
    assert_eq!(
        shell.read_app(|app| app.sessions.typed_folder().to_owned()),
        format!("{saved} more")
    );
    shell.click("Discard");
    assert!(shell.read(|root| root.app.blocked_switch().is_none()));
    assert_eq!(
        shell.read_app(|app| app.sessions.typed_folder().to_owned()),
        saved
    );
    shell.type_in("id:session_folder", " more");
    shell.click("Packages");
    shell.open_draft("Session folder · Campaign");
    assert!(shell.read_app(|app| app.campaign_tab() == crate::CampaignTab::Link));
    use crate::gui::pages::settings::campaign_list::campaign_save;
    assert!(shell.read(|root| campaign_save(root) == Some(crate::SettingsForm::SessionFolder)));
    shell.press("ctrl-s");
    shell.expect_no_target("id:session-folder-discard", "Ctrl+S saved the folder");
    assert_eq!(
        shell.read_app(|app| app.sessions.typed_folder().to_owned()),
        format!("{saved} more")
    );
    let moved = active.path.with_file_name(format!("{} moved", active.name));
    std::fs::rename(&active.path, &moved).unwrap();
    shell.click("Packages");
    shell.expect_campaign_content();
    shell.expect_words("The campaign folder is missing.");
    assert!(shell.shows_text(&active.path.display().to_string()));
    assert!(!shell.has_text(|text| text.contains("moved or deleted outside Splat")));
    shell.capture("campaign-link__03-folder-missing__1200x800");
    let empty = moved.with_file_name("Empty");
    std::fs::create_dir(&empty).unwrap();
    crate::hermetic::closed::next_folder(empty.clone());
    shell.click("Choose the new folder…");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Link));
    shell.expect_words("This folder has no campaign.");
    shell.capture("campaign-link__04-folder-refused__1200x800");
    shell.expect_contains(&empty.display().to_string());
    shell.expect_words("Choose the folder with this campaign’s file, usually Campaign.md.");
    crate::hermetic::closed::next_folder(moved.clone());
    shell.click("Choose the new folder…");
    shell.expect_no_target("Choose the new folder…", "the campaign has its folder");
    assert!(!shell.has_text(|words| words.contains(&empty.display().to_string())));
    assert_eq!(
        shell.read_app(|app| app.campaigns.active_campaign().map(|c| c.path)),
        Some(moved.canonicalize().unwrap())
    );
    shell.click("id:link-open-settings");
    assert_eq!(shell.page(), Page::Settings);
    std::fs::write(moved.join("Campaign.md"), "---\nsplat_id: [\n---\n").unwrap();
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
    let fault = shell.read_app(|app| app.campaigns.manifest_error(first).unwrap().to_owned());
    assert!(shell.shows_text(&fault), "in the row of the campaign");
    shell.click("Campaign");
    assert!(shell.shows_text(&fault));
}

#[test]
fn a_folder_choice_while_the_campaign_file_is_missing() {
    use std::fs;

    const CHOOSE: &str = "Choose the new folder…";
    let mut shell = campaign("folder-choice");
    let active = shell.campaign();
    let file = active.path.join("Campaign.md");
    let moved = active.path.with_file_name("New home");
    let original = fs::read(&file).unwrap();
    fs::create_dir(&moved).unwrap();
    fs::rename(&file, moved.join("Campaign.md")).unwrap();
    shell.focus_window_again();
    shell.expect_campaign_content();
    shell.expect_unclipped(CHOOSE);

    // The name check has yet to answer when the native picker returns.
    let hold = |shell: &mut Shell| {
        let release = shell.read(|root| root.ctx.hold_next_answer());
        shell.draw_before_delivery(|root, _| {
            root.app.campaigns.check_names();
            root.app.campaigns.poll_names(&root.ctx);
        });
        assert!(shell.read_app(|app| app.campaigns.checking_name(active.id)));
        release
    };
    let choose_while_checking = |shell: &mut Shell, path: &std::path::Path| {
        crate::hermetic::closed::next_folder(path.to_owned());
        let release = hold(shell);
        shell.hurry(|shell| {
            shell.click(CHOOSE);
            assert!(release());
        });
    };
    let empty = moved.with_file_name("Empty");
    fs::create_dir(&empty).unwrap();
    choose_while_checking(&mut shell, &empty);
    assert_eq!(shell.read_app(|app| app.campaign_tab()), CampaignTab::Link);
    shell.expect_words("This folder has no campaign.");
    shell.expect_contains(&empty.display().to_string());
    shell.click("Link and folder");
    let release = hold(&mut shell);
    let retry = shell.has_target(CHOOSE);
    let refused = shell.shows_text("This folder has no campaign.");
    assert!(release());
    shell.settle();
    assert!(retry && refused, "the last check already found no campaign");
    shell.capture_step("folder-choice__01-retry");
    shell.click("Packages");
    shell.click(CHOOSE); // Cancel leaves the current tab in place.
    assert_eq!(
        shell.read_app(|app| app.campaign_tab()),
        CampaignTab::Packages
    );

    // A late failure at the old place cannot mark the new one missing.
    shell.click("Packages");
    choose_while_checking(&mut shell, &moved);
    assert_eq!(shell.campaign().path, moved.canonicalize().unwrap());
    shell.click("Link and folder");
    shell.expect_words("Folder available");
    shell.expect_no_target(CHOOSE, "a successful choice ends the refusal");
    assert!(!shell.has_text(|words| words.contains(&empty.display().to_string())));

    // A plain note can keep the old name. The wrong folder is still a refusal.
    let moved_file = moved.join("Campaign.md");
    assert_eq!(fs::read(&moved_file).unwrap(), original);
    fs::rename(&moved_file, &file).unwrap();
    let plain = "Words from another editor.\n";
    fs::write(&moved_file, plain).unwrap();
    shell.click("Packages");
    shell.focus_window_again();
    shell.expect_campaign_content();
    let other = shell.read_app(|app| app.campaigns.all()[1].clone());
    crate::hermetic::closed::next_folder(other.path.clone());
    shell.click(CHOOSE);
    assert_eq!(shell.campaign().path, moved.canonicalize().unwrap());
    assert_eq!(shell.read_app(|app| app.campaign_tab()), CampaignTab::Link);
    shell.expect_contains(&other.path.display().to_string());
    shell.expect_contains("This folder has another campaign");
    shell.expect_words("Another note uses Campaign.md");
    shell.expect_unclipped(CHOOSE);
    shell.capture_step("folder-choice__02-wrong-campaign");
    shell.click("id:nav-settings");
    shell.expect_contains("This folder has another campaign");
    shell.expect_unclipped(CHOOSE);

    // A repair from another editor ends that choice, even if the file moves again.
    let note = moved.join("Weather.md");
    fs::rename(&moved_file, &note).unwrap();
    fs::rename(&file, &moved_file).unwrap();
    shell.focus_window_again();
    shell.expect_no_target(CHOOSE, "the file came back");
    fs::rename(&moved_file, &file).unwrap();
    fs::rename(&note, &moved_file).unwrap();
    shell.focus_window_again();
    shell.expect_unclipped(CHOOSE);
    let old = "This folder has another campaign";
    assert!(
        !shell.has_text(|words| words.contains(old)),
        "an earlier choice"
    );
    shell.capture_step("folder-choice__03-moved-again");
    shell.click_through(&["Campaign", "Packages"]);
    crate::hermetic::closed::next_folder(active.path.clone());
    shell.click(CHOOSE);
    assert_eq!(shell.campaign(), active);
    assert_eq!(fs::read_to_string(moved_file).unwrap(), plain);
    assert_eq!(fs::read(file).unwrap(), original);
    shell.expect_no_target(CHOOSE, "the campaign is available");
    assert!(!shell.has_text(|text| text.contains("This folder has another campaign")));

    // A failed save of this link must not direct the DM to repair the next campaign.
    fs::remove_file(active.path.join("Campaign.md")).unwrap();
    shell.click_through(&["Link and folder", "D&D Beyond campaign link", "Not linked"]);
    let problem = "Campaign.md is missing. Use Campaign → Packages";
    shell.expect_contains(problem);
    assert_eq!(shell.campaign(), active);
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(other.id)));
    shell.click_through(&["Campaign", "Link and folder"]);
    shell.settle();
    assert_eq!(shell.campaign().id, other.id);
    shell.expect_unclipped("D&D Beyond campaign link");
    assert!(!shell.has_text(|words| words.contains(problem)));
}

#[test]
fn a_damaged_campaign_id_in_a_subfolder_is_not_a_missing_file() {
    use std::fs;

    let mut shell = Shell::new("campaign-admin", Seed::Campaign);
    let active = shell.campaign();
    let file = active.path.join("Campaign.md");
    let admin = active.path.join("Admin/Campaign.md");
    let original = fs::read_to_string(&file).unwrap();
    fs::create_dir(admin.parent().unwrap()).unwrap();
    fs::write(
        &admin,
        original.replacen(&active.id.to_string(), "broken", 1),
    )
    .unwrap();
    fs::remove_file(&file).unwrap();

    let mut shell = shell.reopen("campaign-admin");
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.capture("campaign-admin__01-packages__1200x800");
    let write = shell.has_target("id:content-write-campaign");
    shell.click("Link and folder");
    shell.wait_until("the first settings read", |root| {
        !root.app.encounters.busy()
    });
    shell.expect_unclipped("Check Packages");
    assert!(!shell.shows_text("Loading…"));
    assert_eq!(
        shell
            .visible_words()
            .filter(|words| words.contains("Admin/Campaign.md"))
            .count(),
        1,
        "the folder sections share one campaign file error"
    );
    shell.capture("campaign-admin__02-link__1200x800");
    let missing = shell.shows_text("Campaign.md missing");
    shell.click("Rename");
    shell.expect_no_target(
        &format!("id:campaign-name-{}", active.id),
        "a rename needs a readable campaign ID",
    );
    shell.click("id:nav-settings");
    shell.capture("campaign-admin__03-settings__1200x800");
    assert!(!write, "Packages offered to write a second manifest");
    assert!(!missing, "Link and folder called the file missing");
    shell.expect_contains("Admin/Campaign.md");
    assert!(!shell.shows_text("Campaign.md missing"));
    shell.click_through(&["Campaign", "Rules and runs"]);
    shell.expect_contains("Admin/Campaign.md");
    assert!(!shell.shows_text("Loading…"));
    shell.capture_step("campaign-admin__03a-rules");
    shell.click("Check Packages");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Packages));
    shell.expect_campaign_content();
    shell.expect_contains("Admin/Campaign.md");
    shell.expect_unclipped("Try again");
    shell.expect_no_target("id:content-repair", "this file has no campaign ID");
    fs::write(&admin, original).unwrap();
    shell.click("Try again");
    shell.expect_campaign_content();
    shell.expect_no_target("Try again", "the repaired manifest now loads");
    assert!(!file.exists());
    shell.wait_until("the campaign file check", |root| {
        !root.app.campaigns.reading_names()
    });
    let retried = shell.read_app(|app| app.sessions.folder_fault());
    let retained = shell.read_app(|app| app.campaigns.manifest_error(active.id).map(str::to_owned));
    shell.capture_step("campaign-admin__03b-retried");
    shell.click("Rules and runs");
    run_settings_read(&mut shell);
    shell.expect_unclipped("Use a fallback party");
    shell.click("Link and folder");
    shell.expect_unclipped("Save run folder");
    shell.expect_no_target("Check Packages", "the repaired settings are current");
    shell.click("Packages");

    // A damaged file at the root stays visible for repair, even on a first read.
    let renamed = active.path.join("Quiet Harbor.md");
    fs::rename(admin, &renamed).unwrap();
    let valid = fs::read_to_string(&renamed).unwrap();
    fs::write(&renamed, valid.replace("splat_schema:", "splat_schema: [")).unwrap();
    let mut shell = shell.reopen("campaign-admin");
    shell.click("Settings");
    shell.capture_step("campaign-admin__04-renamed-file");
    shell.expect_words("Link unknown");
    assert!(shell.read_app(|app| app.dndbeyond.link_choices(&app.campaigns).is_empty()));
    shell.expect_contains("Quiet Harbor.md");
    assert!(!shell.shows_text("Campaign.md missing"));
    shell.expect_no_target("Choose the new folder…", "the file needs repair");
    shell.click("Campaign");
    shell.click("Packages");
    shell.expect_campaign_content();
    shell.expect_unclipped("Repair Quiet Harbor.md in Library");
    shell.capture_step("campaign-admin__04b-renamed-repair");
    shell.click("Link and folder");
    shell.capture_step("campaign-admin__05-renamed-link");
    shell.expect_words("Link unknown. Check the campaign file in Packages.");
    shell.expect_no_target(
        "D&D Beyond campaign link",
        "a first failed read has no choices",
    );
    shell.expect_contains("Quiet Harbor.md");
    assert!(!shell.shows_text("Campaign.md missing"));
    shell.expect_no_target("Choose the new folder…", "the file needs repair");
    let moved = active.path.join("Grey Cove.md");
    fs::rename(&renamed, &moved).unwrap();
    shell.focus_window_again();
    shell.expect_contains("Grey Cove.md");
    assert!(!shell.has_text(|words| words.contains("Quiet Harbor.md")));
    shell.expect_no_target("Choose the new folder…", "the same file needs repair");
    shell.click("id:nav-settings");
    shell.expect_contains("Grey Cove.md");
    assert!(!shell.has_text(|words| words.contains("Quiet Harbor.md")));
    shell.capture_step("campaign-admin__05b-still-damaged");
    shell.click("Campaign");
    fs::rename(moved, &renamed).unwrap();
    fs::write(&renamed, &valid).unwrap();
    shell.focus_window_again();
    shell.expect_words("Folder available");
    shell.expect_unclipped("D&D Beyond campaign link");
    assert_eq!(
        shell.campaign().dndbeyond_campaign_id,
        active.dndbeyond_campaign_id
    );
    shell.click("id:nav-settings");
    assert!(!shell.has_text(|words| words.contains("Quiet Harbor.md")));

    // The Session folder has its own reader. A successful campaign read must let it open too.
    shell.advance_clock(std::time::Duration::from_secs(6));
    shell.settle();
    let scanned = shell.read_app(|app| app.sessions.folder_fault());
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
    shell.click("Campaign");
    shell.capture_step("campaign-admin__06-repaired-link");
    let reloaded = shell.read_app(|app| app.sessions.folder_fault());
    assert_eq!(
        (retried, scanned, reloaded),
        (None, None, None),
        "after Try again, a scan and Reload from disk"
    );
    assert_eq!(retained, None, "the campaign error after Try again");
    assert!(!shell.has_text(|words| words.contains("Quiet Harbor.md")));
    assert!(shell.read_app(|app| app.sessions.note_folder().is_some()));

    repair_renamed_campaign(shell, &valid);
}

fn repair_renamed_campaign(mut shell: Shell, valid: &str) {
    use std::fs;

    let root = shell.campaign().path;
    let renamed = root.join("Quiet Harbor.md");
    let unrelated = root.join("Campaign.md");
    let item = crate::library::note_text("A lantern", "item", None);
    fs::write(&unrelated, &item).unwrap();
    shell.click("Packages");

    let copy = root.join("Copy.md");
    fs::write(&copy, valid).unwrap();
    let no_repair = |shell: &mut Shell, reason: &str| {
        shell.focus_window_again();
        shell.expect_campaign_content();
        shell.expect_contains(reason);
        shell.expect_no_target("id:content-repair", reason);
        shell.expect_unclipped("Try again");
    };
    no_repair(&mut shell, "two copies of one campaign");
    fs::remove_file(&copy).unwrap();
    fs::write(&renamed, [0xff, 0xfe]).unwrap();
    no_repair(&mut shell, "not UTF-8 text");

    // A backup inside a different campaign cannot supply the missing original.
    fs::remove_file(&renamed).unwrap();
    fs::create_dir_all(root.join("Archive/Backup")).unwrap();
    let other = valid.replace(
        &shell.campaign().id.to_string(),
        &crate::hermetic::new_uuid().to_string(),
    );
    fs::write(root.join("Archive/Game.md"), other).unwrap();
    fs::write(root.join("Archive/Backup/Copy.md"), valid).unwrap();
    fs::write(root.join("Broken.md"), "---\nsplat_id: [\n---\n").unwrap();
    no_repair(&mut shell, "Broken.md");
    fs::remove_file(root.join("Broken.md")).unwrap();

    // A sync can reuse the path while the repair button is on screen.
    fs::write(&renamed, valid.replace("splat_schema:", "splat_schema: [")).unwrap();
    shell.focus_window_again();
    shell.expect_campaign_content();
    shell.expect_unclipped("Repair Quiet Harbor.md in Library");
    let replacement = crate::library::note_text("A compass", "item", None);
    fs::write(&renamed, &replacement).unwrap();
    shell.click("id:content-repair");
    crate::gui::pages::library::tests::loaded(&mut shell);
    shell.expect_contains("Splat cannot confirm that Quiet Harbor.md is the campaign file.");
    shell.expect_contains("Check Campaign → Packages again.");
    shell.capture_step("campaign-admin__06b-replaced-file");
    assert_eq!(shell.read_app(|app| app.library.open_file()), None);
    assert_eq!(fs::read_to_string(&renamed).unwrap(), replacement);
    shell.click("Campaign");

    // Both parser errors and a setting that fails after parsing need the same repair.
    for (name, field, wrong) in [
        ("yaml", "splat_schema:", "["),
        ("type", "splat_namespace:", "[]"),
        ("settings", "splat_dndbeyond_campaign_id:", "bad"),
        ("kind", "splat_kind:", "Campaign"),
        ("spelling", "splat_kind:", "campain"),
    ] {
        let check_kind = |shell: &mut Shell| {
            if field == "splat_kind:" {
                shell.expect_contains(&format!("Change splat_kind from “{wrong}” to “campaign”."));
            }
        };
        let damaged = valid.replace(field, &format!("{field} {wrong} #"));
        fs::write(&renamed, &damaged).unwrap();
        shell.focus_window_again();
        shell.expect_campaign_content();
        check_kind(&mut shell);
        shell.expect_no_target("Repair Campaign.md in Library", "Campaign.md is an item");
        shell.expect_unclipped("Repair Quiet Harbor.md in Library");
        shell.capture_step(&format!("campaign-admin__07-{name}-repair"));
        if name == "spelling" {
            shell.click("World");
            shell.reload_index(None);
            shell.type_in("Search the world", "Quiet Harbor");
            let row = shell.target_starting("Quiet Harbor.md · ");
            let advice = "Change splat_kind from “campain” to “campaign”.";
            assert_eq!(row, format!("Quiet Harbor.md · {advice}"));
            shell.click(&row);
            let editor = shell.expect_bounds("Repair text", "the World repair editor");
            assert!(
                shell
                    .texts()
                    .iter()
                    .any(|(words, at)| words == advice && at.center().x >= editor.left()),
                "the correction in the World editor"
            );
            shell.capture_step("campaign-admin__07-spelling-world");
            shell.click("Campaign");
            shell.expect_campaign_content();
        }
        shell.click("id:content-repair");
        crate::gui::pages::library::tests::loaded(&mut shell);
        shell.expect_unclipped("1 file needs fixing");
        assert_eq!(
            shell.read_app(|app| app.library.open_file()),
            Some(renamed.clone())
        );
        assert_eq!(shell.library_draft(), damaged);
        check_kind(&mut shell);
        if name == "yaml" {
            shell.expect_contains("Use splat_schema: 2.");
            assert!(!shell.has_text(|line| line.contains("Add ] at its end.")));
            shell.expect_no_target("Copy campaign ID", "this file has its registered ID");
        }
        shell.capture_step(&format!("campaign-admin__07-{name}-source"));
        shell.update_and_notify(|root| root.app.library.edit_draft(valid));
        let outside = format!("{damaged}\nThe keep is empty.\n");
        fs::write(&renamed, &outside).unwrap();
        shell.press("ctrl-s");
        assert_eq!(fs::read_to_string(&renamed).unwrap(), outside);
        assert_eq!(shell.library_draft(), valid);
        shell.expect_unclipped("Use disk version");
        shell.click("Use disk version");
        assert_eq!(shell.library_draft(), outside);
        let repaired = format!("{valid}\nThe keep is empty.\n");
        shell.update_and_notify(|root| root.app.library.edit_draft(&repaired));
        shell.press("ctrl-s");
        assert_eq!(fs::read_to_string(&renamed).unwrap(), repaired);
        assert_eq!(fs::read_to_string(&unrelated).unwrap(), item);
        shell.click("Campaign");
        shell.focus_window_again();
        shell.expect_campaign_content();
        assert!(shell.read_app(|app| app.campaign_content.ready()));
    }

    // Campaign.md was an item. Even a reader kept across a restart has no
    // earlier campaign ID for that path. The backup is in another campaign.
    let file = unrelated;
    fs::rename(renamed, &file).unwrap();
    let valid = fs::read_to_string(&file).unwrap();
    let damaged = valid.replacen(&shell.campaign().id.to_string(), "broken", 1);
    let reopen = |shell: Shell| {
        fs::write(&file, &damaged).unwrap();
        let mut shell = shell.reopen("campaign-admin");
        shell.click("Campaign");
        shell.expect_campaign_content();
        let folder = shell.campaign().read_folder().unwrap();
        assert!(folder.other_campaigns.unidentified("Campaign.md"));
        shell.expect_contains("Campaign.md: splat_id is damaged");
        shell.expect_unclipped("Repair Campaign.md in Library");
        shell
    };
    let mut shell = reopen(shell);
    shell.capture_step("campaign-admin__08-root-id");
    fs::write(&file, "A different note.").unwrap();
    shell.click("id:content-repair");
    crate::gui::pages::library::tests::loaded(&mut shell);
    shell.expect_contains("Splat cannot confirm that Campaign.md is the campaign file.");
    shell.expect_contains("Check Campaign → Packages again.");
    assert_eq!(shell.read_app(|app| app.library.open_file()), None);
    assert_eq!(fs::read_to_string(&file).unwrap(), "A different note.");
    shell.capture_step("campaign-admin__08b-root-replaced");

    let mut shell = reopen(shell);
    shell.click("Repair Campaign.md in Library");
    crate::gui::pages::library::tests::loaded(&mut shell);
    assert_eq!(shell.read_app(|app| app.library.open_file()), Some(file));
    assert_eq!(shell.library_draft(), damaged);
    shell.capture_step("campaign-admin__09-root-id-source");
    let id = shell.campaign().id.to_string();
    let sizes = [
        crate::gui::WINDOW_MIN_SIZE,
        (960., 1080.),
        crate::gui::WINDOW_SIZE,
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ];
    let editors = sizes.map(|(width, height)| {
        shell.resize(width, height);
        shell.capture_layout("campaign-repair-id");
        shell.expect_contains(&format!("The registered ID is {id}."));
        shell.expect_unclipped("Copy campaign ID");
        shell
            .expect_bounds("Markdown editor", "the damaged campaign file")
            .size
    });
    assert!(editors[1].height > editors[0].height);
    assert!(editors[3].height > editors[2].height);
    assert!(editors[5].height > editors[3].height);
    shell.click("Copy campaign ID");
    shell.expect_clipboard(&id, "only the ID goes into the property");
    assert_eq!(shell.library_draft(), damaged);
}

#[test]
fn preparing_the_session_folder_keeps_undo_for_a_new_campaign_file() {
    use std::fs;
    const NAME: &str = "new-campaign-file";
    let mut shell = Shell::new(NAME, Seed::Campaign);
    let campaign = shell.campaign();
    let file = campaign.path.join("Campaign.md");
    let folder = campaign.path.join("Sessions");
    fs::rename(&folder, campaign.path.join("Old sessions")).unwrap();
    fs::remove_file(&file).unwrap();
    let mut shell = shell.reopen(NAME);
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.expect_contains("The campaign file is missing. Choose the campaign folder");
    shell.click("Link and folder");
    shell.expect_words("Campaign file missing");
    assert!(!shell.has_text(|words| words.contains("Campaign.md is missing")));
    for (width, height) in [
        (960., 640.),
        (960., 1080.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
        (1200., 800.),
    ] {
        shell.resize(width, height);
        shell.expect_words("Link unknown. Check the campaign file in Packages.");
        shell.expect_no_target("D&D Beyond campaign link", "no link read yet");
        shell.capture_layout("campaign-link-unread");
    }
    shell.click("Packages");
    shell.expect_campaign_content();
    shell.click("Write a new Campaign.md");
    shell.focus_window_again();
    shell.expect_campaign_content();
    assert!(folder.is_dir(), "Sessions can now open the default");
    assert!(shell.read_app(|app| app.sessions.note_folder() == Some(folder.as_path())));
    assert!(
        !fs::read_to_string(&file)
            .unwrap()
            .contains("splat_session_folder")
    );
    shell.expect_words("Created Campaign.md with the default packages.");
    shell.expect_unclipped("Undo create Campaign.md");
    let mut measure = |width, height| {
        shell.resize(width, height);
        shell.capture_step("new-campaign-file__01-undo");
        let result = shell.expect_unclipped("Window results");
        let divider = shell.expect_unclipped("Resize campaign packages column");
        let undo = shell.expect_unclipped("Undo create Campaign.md");
        assert!(result.contains(&undo.center()));
        assert!(
            result.right() <= divider.left(),
            "repair covers the entries: {result:?}"
        );
        shell.expect_unclipped("Entries in this package").size
    };
    let minimum = measure(960., 640.);
    let narrow = measure(960., 1080.);
    let desktop = measure(1920., 1080.);
    let tall = measure(1920., 2160.);
    let full = measure(3840., 2160.);
    let compact = measure(1200., 800.);
    assert!(minimum.height < narrow.height && desktop.height < tall.height);
    assert!(compact.width < desktop.width && desktop.width < full.width);
    shell.click("Undo create Campaign.md");
    shell.expect_campaign_content();
    assert!(!file.exists(), "Undo still recognizes the file Splat wrote");
    assert!(campaign.path.join("Old sessions").is_dir());
}

#[test]
fn review_the_new_session_folder_before_moving_its_files() {
    use std::fs;

    let mut shell = Shell::sized("session-folder-review", Seed::Campaign, 960., 640.);
    let campaign = shell.campaign();
    shell.click_through(&["Campaign", "Link and folder"]);
    run_settings_read(&mut shell);
    shell.replace_in("id:session_folder", "Nights");
    let archive = crate::sessions::save_folder(&campaign, "Archive").unwrap();
    let mine = archive.join("Templates/Mine.md");
    fs::create_dir(archive.join("Templates")).unwrap();
    fs::write(&mine, "My words").unwrap();
    shell.press("ctrl-s");
    assert_eq!(crate::sessions::folder(&campaign).unwrap(), archive);
    assert!(shell.read_app(|app| app.sessions.typed_folder() == "Nights"));
    shell.scroll_into_view("Review saved folder");
    shell.expect_unclipped("Review saved folder");
    shell.expect_unclipped("id:session-folder-discard");
    shell.expect_contains("It now says “Archive”");
    shell.capture_step("session-folder-review__01-choice");
    // The review names one choice. A later sync must be shown before we adopt it.
    let changed = crate::sessions::save_folder(&campaign, "Earlier").unwrap();
    shell.click("Review saved folder");
    shell.expect_contains("It now says “Earlier”");
    assert_eq!(crate::sessions::folder(&campaign).unwrap(), changed);
    assert!(shell.read_app(|app| app.sessions.saved_folder() == "Sessions"));
    crate::sessions::save_folder(&campaign, "Archive").unwrap();
    shell.click("Review saved folder");
    shell.expect_contains("It now says “Archive”");
    shell.click("Review saved folder");
    assert!(shell.read_app(|app| app.sessions.note_folder() == Some(archive.as_path())));
    assert!(shell.read_app(
        |app| app.timeline.path().and_then(std::path::Path::parent) == Some(archive.as_path())
    ));
    assert!(shell.read_app(|app| app.sessions.typed_folder() == "Nights"));
    assert!(mine.exists() && !campaign.path.join("Nights").exists());
    shell.scroll_into_view("Move files and save");
    shell.expect_contains("The folder “Archive” keeps 1 file.");
    shell.expect_unclipped("Save without moving");
    shell.capture_step("session-folder-review__02-files");
    shell.click("Move files and save");
    shell.expect_contains("Moved 1 file to Nights.");
    let moved = campaign.path.join("Nights/Templates/Mine.md");
    assert_eq!(fs::read(&moved).unwrap(), b"My words");
    assert!(!mine.exists());

    // The saved location has not arrived. Discard still releases the campaign switch.
    shell.scroll_into_view("id:session_folder");
    shell.replace_in("id:session_folder", "Elsewhere");
    let pending = crate::sessions::save_folder(&campaign, "Pending").unwrap();
    fs::remove_dir(&pending).unwrap();
    let file = campaign.path.join("Campaign.md");
    let saved = fs::read(&file).unwrap();
    let unchanged = || {
        assert_eq!(fs::read(&file).unwrap(), saved);
        assert_eq!(fs::read(&moved).unwrap(), b"My words");
        assert!(!campaign.path.join("Elsewhere").exists());
        assert!(!pending.join("Templates").exists());
    };
    let using = |shell: &mut Shell, name: &str| {
        let folder = campaign.path.join(name);
        shell.read_app(|app| {
            assert_eq!(app.sessions.typed_folder(), name);
            assert_eq!(app.sessions.saved_folder(), name);
            assert_eq!(app.sessions.note_folder(), Some(folder.as_path()));
            assert_eq!(
                app.timeline.path(),
                Some(folder.join("Timeline.md").as_path())
            );
        });
    };
    // Keep the typed choice while the saved folder is still on its way.
    shell.scroll_into_view("Save without moving");
    shell.click("Save without moving");
    shell.scroll_into_view("Review saved folder");
    shell.click("Review saved folder");
    shell.expect_contains("Cannot switch to Pending.");
    shell.expect_target("Review saved folder", "retry without dropping Elsewhere");
    shell.expect_no_target(
        "Move files and save",
        "Nights is no longer the saved folder",
    );
    shell.expect_no_target("Save without moving", "review Pending first");
    assert!(shell.read_app(|app| app.sessions.typed_folder() == "Elsewhere"));
    unchanged();
    shell.scroll_into_view("id:session-folder-discard");
    shell.click("id:session-folder-discard");
    assert!(shell.read_app(|app| app.blocked_switch().is_none()));
    assert!(shell.read_app(|app| app.sessions.typed_folder() == "Nights"));
    shell.expect_no_target("id:session-folder-discard", "the edit was discarded");
    let advice = shell.target_starting("Folder edit discarded. Still using Nights.");
    assert!(advice.contains("Pending"), "{advice}");
    const RETRY: &str = "Retry saved folder";
    shell.expect_target(RETRY, "Discard must leave a way to open the saved folder");
    let middle = shell.scroll_into_view(RETRY);
    let (button, view) = Query::from(RETRY).control();
    if button.bottom() > view.bottom() {
        let down = gpui::ScrollDelta::Lines(gpui::point(0., -6.));
        shell.scroll(middle, down, Default::default());
    }
    shell.expect_unclipped(&advice);
    shell.expect_unclipped(RETRY);
    shell.expect_unclipped("label:Retry saved folder");
    shell.capture_step("session-folder-review__03-unavailable");
    shell.click(RETRY);
    shell.expect_unclipped(&advice);
    shell.expect_unclipped(RETRY);
    assert!(!pending.exists());
    unchanged();
    using(&mut shell, "Nights");

    fs::create_dir(&pending).unwrap();
    let note = crate::sessions::create_note(
        &pending,
        &crate::sessions::NewNote {
            number: 1,
            title: "At the ford",
            date: "2026-11-01",
            campaign: &campaign.name,
            template: "The ferry has gone.",
        },
    )
    .unwrap();
    let words = fs::read(&note.path).unwrap();
    shell.focus_window_again();
    shell.press("f5");
    using(&mut shell, "Nights");

    // A new Session form can hold the switch even after the folder arrives.
    shell.update_and_notify(|root| {
        let sessions = &mut root.app.sessions;
        sessions.gv_open_form();
        sessions.gv_form_set(crate::sessions::page::FormField::Title, "Unsent");
    });
    shell.click(RETRY);
    shell.expect_contains("Finish or cancel the form");
    assert!(shell.read_app(|app| app.sessions.form.as_ref().unwrap().title == "Unsent"));
    using(&mut shell, "Nights");
    shell.update_and_notify(|root| root.app.sessions.gv_form_cancel());
    shell.click("id:session_folder");
    shell.tab_into(RETRY, 5);
    shell.expect_focus(RETRY);
    shell.press("enter");
    using(&mut shell, "Pending");
    shell.read_app(|app| {
        assert_eq!(app.sessions.gv_notes(), std::slice::from_ref(&note));
        assert_eq!(app.sessions.gv_selected_note(), Some(&note));
    });
    shell.expect_no_target(RETRY, "the saved folder is open");
    assert!(shell.read_app(|app| app.sessions.folder_problem().is_none()));
    unchanged();
    assert_eq!(fs::read(&note.path).unwrap(), words);
    shell.scroll_into_view("id:session_folder");
    shell.capture_step("session-folder-review__04-retried");
}

#[test]
fn a_linked_session_folder_needs_a_choice() {
    let mut shell = Shell::sized("session-folder-link", Seed::Campaign, 960., 640.);
    let campaign = shell.campaign();
    let old = crate::sessions::folder(&campaign).unwrap();
    let archive = campaign.path.join("Older sessions");
    std::fs::create_dir(&archive).unwrap();
    let link = old.join("Archive");
    std::os::unix::fs::symlink(&archive, &link).unwrap();
    shell.refresh_sessions();
    shell.click_through(&["Campaign", "Link and folder"]);
    run_settings_read(&mut shell);
    shell.replace_in("id:session_folder", "Nights");
    shell.press("ctrl-s");
    assert_eq!(crate::sessions::folder(&campaign).unwrap(), old);
    let question = "The folder “Sessions” keeps 1 symbolic link. If you save without moving, Splat only shows files from “Nights”. The session list skips linked files and folders. Archive is a link to another file or folder. Move it by hand first.";
    shell.scroll_into_view("Save without moving");
    shell.expect_words(question);
    for name in [
        question,
        "Save session folder",
        "Move files and save",
        "Save without moving",
    ] {
        shell.expect_unclipped(name);
    }
    shell.expect_contains("Archive is a link");
    shell.capture_step("session-folder-link__01-question");
    let at = shell.expect_unclipped("Move files and save").center();
    shell.hint_at(at, "Move the links by hand first.");

    // A template appears while the question is open. The longer question must fit too.
    let templates = old.join("Templates");
    std::fs::create_dir_all(&templates).unwrap();
    let file = templates.join("Mine.md");
    std::fs::write(&file, "Tonight").unwrap();
    shell.click("Save without moving");
    shell.expect_contains("choose again");
    assert_eq!(crate::sessions::folder(&campaign).unwrap(), old);
    shell.scroll_into_view("Save without moving");
    shell.expect_unclipped("The folder “Sessions” keeps 1 file and 1 symbolic link. If you save without moving, Splat only shows files from “Nights”. The session list skips linked files and folders. Archive is a link to another file or folder. Move it by hand first.");
    shell.expect_unclipped("Move files and save");
    shell.expect_unclipped("Save without moving");
    shell.capture_step("session-folder-link__mixed");
    std::fs::remove_file(file).unwrap();
    shell.refresh_sessions();
    shell.expect_words(question);
    let before = shell.read_app(|app| app.sessions.folder_problem());
    shell.click("Move files and save");
    assert_eq!(shell.read_app(|app| app.sessions.folder_problem()), before);
    shell.scroll_into_view("Run folder");
    shell.expect_contains("Archive is a link");
    assert_eq!(crate::sessions::folder(&campaign).unwrap(), old);
    shell.capture_step("session-folder-link__02-refused");
    shell.click("Save without moving");
    assert_eq!(
        crate::sessions::folder(&campaign).unwrap(),
        campaign.path.join("Nights")
    );
    assert!(link.is_symlink() && archive.is_dir());
}

#[test]
fn a_replacement_folder_needs_consent_and_keeps_the_way_back() {
    let sizes = crate::gui::harness::layouts("create-folder", Seed::Campaign, |shell| {
        const CREATE: &str = "Create campaign folder";
        const CHOOSE: &str = "Choose the new folder…";
        let active = shell.campaign();
        let moved = active.path.with_file_name("Moved campaign");
        let original = std::fs::read(active.path.join("Campaign.md")).unwrap();
        std::fs::rename(&active.path, &moved).unwrap();
        shell.click("Campaign");
        shell.screen_reader();
        shell.expect_unclipped(CHOOSE);
        shell.click(CREATE);
        assert!(
            !active.path.exists(),
            "creating an empty folder must ask first"
        );
        shell.capture_layout("campaign-confirm-empty-folder");
        shell.expect_words("You cannot undo this.");
        shell.expect_words("This will not restore your notes.");
        shell.expect_focus(Query::menu("Cancel"));
        shell.expect_accessible_focus("Cancel");
        shell.accessible(
            "MenuItem",
            "Create empty folder. This will not restore your notes.",
        );
        shell.expect_unclipped(Query::menu("Create empty folder"));
        shell.press("enter");
        shell.expect_focus(CREATE);
        assert!(!active.path.exists());
        shell.press("enter down enter");
        shell.expect_campaign_content();
        assert_eq!(std::fs::read_dir(&active.path).unwrap().count(), 0);
        shell.expect_unclipped(CHOOSE);
        shell.expect_unclipped("Write Campaign.md again");
        shell.capture_layout("campaign-empty-folder");
        shell.click("Link and folder");
        shell.expect_words("Campaign.md missing");
        let choose = shell.expect_unclipped(CHOOSE);
        shell.capture_layout("campaign-link-empty-folder");
        let runs = shell.expect_bounds(&format!("id:run_folder-{}", active.id), "run folder");
        shell.click("id:nav-settings");
        shell.expect_words("Campaign.md missing");
        let find = shell.expect_unclipped(CHOOSE);
        shell.capture_layout("settings-empty-folder");
        let reload = shell.expect_bounds("Reload from disk", "the computer settings");
        let empty = moved.with_file_name("An empty folder");
        std::fs::create_dir(&empty).unwrap();
        crate::hermetic::closed::next_folder(empty.clone());
        shell.click(CHOOSE);
        shell.capture_layout("settings-folder-refused");
        shell.expect_contains(&empty.display().to_string());
        shell.expect_unclipped(CHOOSE);
        crate::hermetic::closed::next_folder(moved.clone());
        shell.click(CHOOSE);
        assert_eq!(shell.campaign().path, moved.canonicalize().unwrap());
        assert_eq!(std::fs::read(moved.join("Campaign.md")).unwrap(), original);
        shell.expect_no_target(CHOOSE, "Splat has the original folder again");

        // An unrelated broken note cannot keep the DM from following a moved file.
        let broken = moved.join("Weather.md");
        let bad = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
        std::fs::write(&broken, bad).unwrap();
        let file = moved.join("Campaign.md");
        std::fs::rename(&file, empty.join("Campaign.md")).unwrap();
        shell.focus_window_again();
        shell.expect_words("Campaign.md missing");
        shell.expect_unclipped(CHOOSE);
        shell.capture_layout("settings-folder-broken-note");
        shell.click_through(&["Campaign", "Link and folder"]);
        shell.expect_words("Campaign.md missing");
        shell.expect_unclipped(CHOOSE);
        shell.capture_layout("campaign-link-broken-note");
        shell.click("Packages");
        shell.expect_campaign_content();
        shell.expect_contains("Campaign.md is missing. Choose the new folder");
        shell.expect_contains("Weather.md: Line 3 opens a list");
        shell.expect_unclipped(CHOOSE);
        shell.expect_unclipped("Try again");
        shell.expect_no_target("id:content-repair", "the note is not a campaign");
        shell.expect_no_target("id:content-write-campaign", "check the note first");
        shell.capture_layout("campaign-packages-broken-note");
        let owner = shell.campaign();
        let write = shell.update_app(|app| app.campaigns.write_campaign_again(&owner));
        assert!(write.err().unwrap().contains("Weather.md"));
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(broken).unwrap(), bad);
        crate::hermetic::closed::next_folder(empty.clone());
        shell.click(CHOOSE);
        assert_eq!(shell.campaign().path, empty.canonicalize().unwrap());
        assert_eq!(std::fs::read(empty.join("Campaign.md")).unwrap(), original);
        (
            runs.left() > choose.right(),
            reload.left() > find.right(),
            runs.size.width,
        )
    });
    for (beside, split, _) in [sizes.minimum, sizes.narrow] {
        assert!(!beside && !split);
    }
    for (beside, split, _) in [sizes.compact, sizes.desktop, sizes.tall, sizes.full_4k] {
        assert!(beside && split);
    }
    assert!(sizes.compact.2 < sizes.desktop.2);
    assert_eq!(sizes.full_4k.2, sizes.desktop.2);
}

fn expect_mixed_package(shell: &mut Shell) {
    shell.screen_reader();
    let choice = shell.accessible("CheckBox", "Use Ashen Marches");
    assert_eq!(choice["toggled"], "Mixed");
}

fn list_help(shell: &mut Shell, capture: &str, actions: &[(&str, &str)]) {
    shell.press("f1");
    shell.capture_step(capture);
    assert!(!shell.shows_text("Open the row"));
    let lines = shell.texts();
    for &(key, action) in actions {
        assert!(
            lines.iter().any(|(words, at)| {
                words == action
                    && lines
                        .iter()
                        .any(|(keys, key_at)| keys == key && key_at.top() == at.top())
            }),
            "{key} leads to {action}"
        );
    }
    shell.press("escape");
}

/// Each entry of the open package that no other entry needs, and its box. The list keeps its
/// search and kind.
fn free_boxes(shell: &mut Shell) -> std::collections::BTreeMap<uuid::Uuid, bool> {
    shell.update_app(|app| {
        let page = &mut app.campaign_content;
        let (search, kind) = (std::mem::take(&mut page.search), page.kind);
        page.kind = Default::default();
        let ids = page.found().ids.clone();
        (page.search, page.kind) = (search, kind);
        let rows = ids.iter().map(|id| (*id, page.entry_row(*id).unwrap()));
        let free = rows.filter(|(_, row)| row.needed.is_none());
        free.map(|(id, row)| (id, row.checked)).collect()
    })
}

#[test]
fn returning_to_packages_shows_the_open_package() {
    let mut shell = Shell::sized("package-return", Seed::Campaign, 1200., 640.);
    for n in 0..14 {
        let name = format!("Extra {n}");
        let book =
            crate::library::create_module(&shell.home().join(&name), &name, &format!("extra{n}"))
                .unwrap();
        shell.update_app(|app| app.campaigns.register_module(book).unwrap());
    }
    shell.click("Campaign");
    let first = shell.read_app(|app| app.campaign_content.package_rows()[0].id);
    let name = format!("id:content-package-{first}");
    shell.click(&name);
    let inside = shell.expect_unclipped(&name).center();
    shell.screen_reader();
    let [one, two] = shell.read_app(|app| {
        let rows = app.campaign_content.package_rows();
        [0, 1].map(|at| format!("{} · {}", rows[at].name, rows[at].detail()))
    });
    for row in [&one, &two] {
        shell.accessible("Button", &format!("More actions for {row}"));
    }
    shell.expect_accessible_focus(&one);
    list_help(
        &mut shell,
        "campaign-keys__package",
        &[("Enter or Space", "Show the entries in this package")],
    );
    shell.press("down");
    shell.expect_accessible_focus(&two);
    shell.press("end");
    let down = gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-800.)));
    shell.scroll(inside, down, Default::default());
    shell.press("tab shift-tab");
    shell.expect_accessible_focus(&one);
    let ring = shell.expect_unclipped("Keyboard row");
    assert!(ring.contains(&shell.expect_unclipped(&name).center()));
}

fn expect_package_counts(shell: &mut Shell, row: &crate::campaign_content::PackageRow) {
    use crate::gui::theme::{Type, TypeFace as _};
    assert!(row.mixed() && row.required > 0);
    let detail = row.detail();
    let at = shell.expect_unclipped(&format!("id:content-package-{}", row.id));
    let shown = shell.expect_text(detail.as_str().into());
    let width = shell
        .read_window(|window, _| crate::gui::kit::measure::width(window, Type::Small, &detail));
    assert!(at.contains(&shown.center()) && shown.bottom() <= at.bottom());
    assert!(
        shown.size.width >= width || shown.size.height >= Type::Small.line_px() * 2.,
        "the required count must fit or wrap: {detail} in {shown:?}"
    );
}

#[test]
fn packages_save_each_choice_at_once() {
    let mut shell = campaign("campaign-content");
    shell.expect_campaign_content();
    let file = shell.campaign().path.join("Campaign.md");
    let read = || std::fs::read_to_string(&file).unwrap();
    let rows = |shell: &mut Shell| shell.read_app(|app| app.campaign_content.package_rows());
    let first = rows(&mut shell)[0].id;
    let original = read();
    // The page opens a package.
    let open = shell.read_app(|app| app.campaign_content.module);
    assert_eq!(open, Some(first));
    shell.expect_contains("Choose which packages this campaign can use.");
    shell.capture("campaign-content__01-packages-tab__1200x800");
    list_help(
        &mut shell,
        "campaign-keys__overview",
        &[
            ("Enter", "Open a row. In review, tick or untick a change."),
            (
                "Space",
                "Save an entry choice now. On other rows, do what Enter does.",
            ),
        ],
    );
    shell.click(&format!("id:content-use-{first}"));
    let cleared = read();
    assert_ne!(cleared, original);
    shell.expect_contains("Cleared “D&D 2024 · SRD");
    shell.press("ctrl-z");
    assert_eq!(read(), original);
    shell.press("ctrl-shift-z");
    assert_eq!(read(), cleared);
    shell.press("ctrl-z");
    shell.click("Find an entry in this package");
    crate::gui::kit::key_list::take_visits();
    shell.type_text("e");
    shell.settle();
    let visits = crate::gui::kit::key_list::take_visits();
    let matches = shell.update_app(|app| app.campaign_content.found().ids.len());
    let total = rows(&mut shell)[0].total;
    shell.expect_words(&format!(
        "{} of {} match",
        crate::design::grouped_number(matches),
        crate::design::grouped_number(total)
    ));
    eprintln!("{visits} keyboard visits for {matches} package matches");
    assert!(
        (500..total).contains(&matches) && (1..500).contains(&visits),
        "{visits} keyboard visits for {matches} package matches"
    );
    shell.replace_in("Find an entry in this package", "zzzznotfound");
    assert!(shell.shows_text(&crate::design::none_match("entries", "zzzznotfound")));
    shell.click_starting("Included automatically");
    assert!(shell.read_app(|app| app.campaign_content.module.is_none()));
    assert!(shell.shows_text(&crate::design::none_match("entries", "zzzznotfound")));
    shell.click("Find a needed entry");
    shell.press("ctrl-a backspace");
    shell.capture("campaign-content__02-required-dependencies__1200x800");
    let last = shell.update_app(|app| *app.campaign_content.found().ids.last().unwrap());
    shell.click("Find a needed entry");
    shell.press("down tab end");
    shell.expect_index();
    list_help(
        &mut shell,
        "campaign-keys__needed",
        &[("Enter or Space", "Open this entry in Lookup")],
    );
    shell.press("enter");
    shell.expect_index();
    assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(last));
    shell.press("escape");

    // A kind or a search: the buttons act on the entries of the list.
    shell.click(&format!("id:content-package-{first}"));
    shell.click_starting("Creatures ");
    let found = shell.update_app(|app| app.campaign_content.found().ids.clone());
    shell.click(&format!("Clear {}", found.len()));
    let boxes = free_boxes(&mut shell);
    assert!(boxes.keys().any(|id| found.contains(id)));
    assert!(boxes.values().any(|checked| *checked));
    for (id, checked) in boxes {
        assert_eq!(checked, !found.contains(&id), "{id}: only the creatures go");
    }
    shell.press("ctrl-z");
    assert_eq!(read(), original);
    shell.click_starting("Spells ");
    let spells = shell.update_app(|app| app.campaign_content.found().ids.len());
    // Other entries need each spell, so the act changes nothing and says why.
    shell.click(&format!("Clear {spells}"));
    let stay = format!("{spells} entries stay, because other entries need them.");
    shell.expect_contains(&stay);
    assert_eq!(read(), original);
    let total = crate::design::grouped_number(rows(&mut shell)[0].total);
    shell.expect_words(&format!("{spells} of {total} match"));
    shell.capture("campaign-content__04-spells-stay__1200x800");
    // The refusal ends when the page opens another package.
    shell.click_starting("Included automatically");
    assert!(!shell.has_text(|words| words.contains(&stay)));
    shell.click(&format!("id:content-package-{first}"));
    shell.click_starting("Items ");
    let items = shell.update_app(|app| app.campaign_content.found().ids.len());
    shell.click(&format!("Clear {items}"));
    shell.expect_contains(
        "now uses individual choices. Entries that you add later are not included.",
    );
    shell.expect_contains("because other entries need them.");
    shell.capture("campaign-content__04b-items-cleared__1200x800");
    let row = rows(&mut shell).remove(0);
    assert!(row.mixed() && row.required > 0);
    expect_package_counts(&mut shell, &row);
    // What the campaign's own entries need has a lock. A press on it says why.
    let locked = shell.update_app(|app| {
        let page = &mut app.campaign_content;
        let ids = page.found().ids.clone();
        let mut locked = ids.iter().filter(|id| {
            let row = page.entry_row(**id).unwrap();
            row.needed.is_some()
        });
        *locked.next().expect("an item that an entry needs")
    });
    let name = shell.read_app(|app| app.campaign_content.entry_row(locked).unwrap().name);
    shell.type_in("Find an entry in this package", &name);
    let before = read();
    shell.click(&format!("{name} stays"));
    shell.expect_contains(&format!("{name} stays: "));
    assert!(read() == before && !shell.lookup_open());
    shell.click_starting("All kinds ");
    shell.press("ctrl-z");
    assert_eq!(read(), original);
    assert!(!shell.has_text(|words| words.contains(&format!("{name} stays: "))));

    let marches = rows(&mut shell)
        .into_iter()
        .position(|r| r.name == "Ashen Marches");
    let marches = marches.unwrap();
    let id = rows(&mut shell)[marches].id;
    shell.click(&format!("id:content-package-{id}"));
    shell.click("Find an entry in this package");
    shell.press("ctrl-a backspace");
    shell.expect_bounds("Use Ash Wraith", "Ashen Marches lists its entries");
    expect_mixed_package(&mut shell);
    shell.capture("campaign-content__03-packages-partial-selection__1200x800");
    shell.click("Choose whole package");
    shell.expect_words("Whole package");
    shell.click("Use Ash Wraith");
    shell.expect_words("5 of 6 chosen");
    shell.click("Undo clear Ash Wraith");
    shell.expect_words("Whole package");
    shell.click("Clear whole package");
    shell.expect_words("0 of 6 chosen");
    let row = rows(&mut shell).remove(marches);
    assert_eq!(row.detail(), "0 of 6 chosen · 3 required");
    shell.press("ctrl-z ctrl-z");
    assert_eq!(read(), original);
    expect_mixed_package(&mut shell);
    // By key: Space changes the entry, Enter opens it.
    shell.type_in("Find an entry in this package", "Wraith");
    shell.expect_unclipped("Choose 1");
    let ash = crate::fixtures::module_entry_id("ash_wraith");
    // On first Tab there is a focused row, even before an arrow selects it.
    shell.press("tab tab enter");
    shell.expect_index();
    assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(ash));
    assert_eq!(read(), original, "Enter only opens Lookup");
    shell.press("escape");
    shell.replace_in("Find an entry in this package", "Wrai");
    shell.press("tab tab");
    shell.expect_accessible_focus("Ash Wraith");
    shell.press("space");
    assert!(
        !shell.lookup_open(),
        "Space on the Tab stop changes the box"
    );
    assert!(read().contains("Ash Wraith"));
    shell.click("Undo use Ash Wraith");
    assert_eq!(read(), original);
    shell.replace_in("Find an entry in this package", "Wraith");
    shell.press("down tab tab space");
    shell.expect_contains("Using “Ash Wraith”.");
    assert!(read().contains("Ash Wraith"));
    list_help(
        &mut shell,
        "campaign-keys__entry",
        &[
            ("Enter", "Open this entry in Lookup"),
            ("Space", "Tick or untick an unlocked entry and save it now"),
        ],
    );
    shell.click("Ash Wraith");
    shell.expect_index();
    assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(ash));
    shell.press("escape");
    shell.click("Undo use Ash Wraith");
    assert_eq!(read(), original);

    shell.click(&format!("id:content-package-{id}"));
    shell.press("shift-f10");
    shell.click(Query::menu("Use Ashen Marches"));
    assert!(rows(&mut shell)[marches].checked);

    // The Undo of one package leaves the later choice of another.
    let use_first = format!("id:content-use-{first}");
    let label = rows(&mut shell)[0].name.clone();
    shell.click(&use_first);
    shell.click(&format!("id:content-use-{id}"));
    let cleared = read();
    shell.click(&use_first);
    shell.click(&format!("id:content-use-{id}"));
    assert!(rows(&mut shell)[0].checked && rows(&mut shell)[marches].checked);
    shell.click_through(&["1 older result", &format!("Undo use {label}")]);
    let now = rows(&mut shell);
    assert!(!now[0].chosen && now[marches].checked);
    assert_ne!(read(), cleared);
    shell.click("Undo use Ashen Marches");
    assert_eq!(read(), cleared);

    shell.click("Find an entry in this package");
    shell.press("ctrl-a backspace");
    shell.type_in("Find an entry in this package", "Wraith");
    // The buttons leave the entries that do not match as they are.
    let before = free_boxes(&mut shell);
    assert!(before.iter().any(|(id, checked)| *id != ash && !checked));
    for (button, on) in [("Choose 1", true), ("Clear 1", false)] {
        shell.click(button);
        let now = free_boxes(&mut shell);
        assert_eq!(now[&ash], on, "{button}");
        for (id, checked) in now.iter().filter(|(id, _)| **id != ash) {
            assert!(
                before.get(id).is_none_or(|was| was == checked),
                "{button}: {id}"
            );
        }
    }
}

#[test]
fn failed_refresh_keeps_the_folder_draft_and_names_the_repair() {
    let sizes =
        crate::gui::harness::layouts("campaign-settings-refresh", Seed::Campaign, |shell| {
            shell.click_through(&["Campaign", "Link and folder"]);
            run_settings_read(shell);
            let campaign = shell.campaign();
            let field = format!("id:run_folder-{}", campaign.id);
            shell.type_in(&field, " 2");
            assert!(shell.read_app(|app| app.encounters.folder_unsaved(CombatFolder::Runs)));
            let folder = |shell: &mut Shell| {
                shell.read_app(|app| {
                    app.encounters
                        .folder(CombatFolder::Runs)
                        .unwrap()
                        .to_owned()
                })
            };
            let draft = folder(shell);
            let file = campaign.path.join("Campaign.md");
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(&file, text.replacen(&campaign.id.to_string(), "broken", 1)).unwrap();
            shell.press("f5");
            shell.wait_until("the failed refresh", |root| !root.app.encounters.busy());
            shell.settle();
            shell.expect_contains("last settings it could read");
            shell.expect_focus(&field);
            let input = shell.expect_unclipped(&field);
            let repair = shell.expect_unclipped("Check Packages");
            let notice = shell.expect_unclipped("Window results");
            assert!(!notice.intersects(&input) && !notice.intersects(&repair));
            let discard = shell.expect_unclipped("id:run-folder-discard");
            let save = shell.expect_unclipped("id:run-folder-save");
            let hint = shell.expect_text(
                "Holds the saved fights. Use a folder in the campaign, or a full path.".into(),
            );
            let unsaved = shell.expect_text("Unsaved".into());
            for part in [hint, unsaved, discard, save] {
                assert!(!notice.intersects(&part), "{notice:?} over {part:?}");
            }
            assert!(input.bottom() <= repair.top());
            assert_eq!(folder(shell), draft);
            shell.capture_layout("campaign-settings-refresh-link");
            shell.click("Rules and runs");
            shell.expect_unclipped("Check Packages");
            shell.capture_layout("campaign-settings-refresh-rules");
            let rule = shell.expect_unclipped("Monsters at 0 HP leave the turn order");
            let fallback = shell.expect_bounds("Use a fallback party", "previous party settings");
            shell.click("Check Packages");
            shell.expect_campaign_content();
            std::fs::write(file, text).unwrap();
            shell.click_through(&["Try again", "Link and folder"]);
            shell.expect_no_target("Check Packages", "the repair resolved the failure");
            assert_eq!(folder(shell), draft);
            (fallback.left() > rule.right(), input.size.width)
        });
    assert!(!sizes.minimum.0 && !sizes.narrow.0);
    assert!(sizes.compact.0 && sizes.desktop.0 && sizes.tall.0 && sizes.full_4k.0);
    assert!(sizes.compact.1 < sizes.desktop.1);
    assert_eq!(sizes.desktop.1, sizes.full_4k.1);
}

fn run_settings_read(shell: &mut Shell) {
    assert!(shell.poll_until(200, |shell| {
        shell.read_app(|app| app.encounters.run_form().is_some())
    }));
}
/// The rows that one frame draws for a review of `count` changes, one of ten on hold.
fn many_changes(shell: &mut Shell, count: usize) -> usize {
    use splat::character::campaign_package::{Move, Proposal};
    shell.update_and_notify(move |root| {
        let change = |at| {
            let held = (at >= count - count / 10).then_some("It has local edits.");
            let name = format!("Many {at}");
            Proposal::for_tests(&name, &name, "item", Move::Forget, held)
        };
        root.app.campaign_content.review.rows = (0..count).map(change).collect();
    });
    crate::gui::kit::key_list::take_visits();
    shell.update_and_notify(|_| {});
    crate::gui::kit::key_list::take_visits()
}
#[test]
fn a_required_rule_keeps_its_source_and_its_reason_in_both_lists() {
    use std::fs;

    let sizes = crate::gui::harness::layouts("rule-twins", Seed::Campaign, |shell| {
        let package = shell.read_app(|app| app.campaigns.modules()[0].clone());
        let twins = ["Dawn.md", "Dusk.md"].map(|file| {
            let id = crate::hermetic::new_uuid();
            let fields =
                format!("splat_id: {id}\nsplat_kind: rule\nsplat_name: Ward\nsplat_rule: {{}}\n");
            let text = splat::content::formats::fixture(file, &fields, "").unwrap();
            fs::write(package.path.join(file), text).unwrap();
            (id, file)
        });
        let wolf = package.path.join("Creatures/Cinder Wolf.md");
        let old = fs::read_to_string(&wolf).unwrap();
        let needs = twins.map(|(id, _)| crate::content_workspace::EntryRef::id(id));
        let new = crate::gui::pages::library::tests::requires(&old, &needs);
        fs::write(&wolf, new).unwrap();
        shell.click("Campaign");
        shell.expect_campaign_content();
        shell.focus_window_again();
        shell.expect_campaign_content();
        shell.click(&format!("id:content-package-{}", package.id));
        shell.type_in("Find an entry in this package", "Ward");
        shell.press("ctrl-k");
        shell.capture_layout("campaign-locked-rules");
        let list = shell.expect_unclipped("Entries in this package").size;
        let check = |shell: &mut Shell, prefix: &str| {
            twins.map(|(id, file)| {
                let at = shell.expect_unclipped(&format!("id:{prefix}-{id}"));
                let in_row = shell
                    .texts()
                    .into_iter()
                    .filter(|(_, bounds)| at.contains(&bounds.center()));
                let shown = in_row.map(|(words, _)| words).collect::<Vec<_>>().join(" ");
                (file, shown)
            })
        };
        let locked = check(shell, "content-entry-name");
        shell.press("escape");
        shell.click_starting("Included automatically");
        shell.replace_in("Find a needed entry", "Ward");
        shell.capture_layout("campaign-automatic-rules");
        let automatic = check(shell, "content-needed-row");
        for rows in [&locked, &automatic] {
            for (file, words) in rows {
                assert!(
                    words.contains(*file) && words.contains("Needed by Cinder Wolf"),
                    "locked {locked:?}, automatic {automatic:?}"
                );
            }
        }
        if shell.size().width == gpui::px(1200.) {
            shell.click(&format!("id:content-package-{}", package.id));
            shell.replace_in("Find an entry in this package", "Ward");
            shell.click("Ward · Dawn.md stays");
            shell.expect_contains("Ward · Dawn.md stays: Cinder Wolf needs it.");

            // Without the dependency the two rules can be chosen independently.
            fs::write(wolf, old).unwrap();
            shell.focus_window_again();
            shell.expect_campaign_content();
            let campaign = shell.campaign().path.join("Campaign.md");
            let before = fs::read(&campaign).unwrap();
            for (id, file) in twins {
                let subject = format!("Ward · {file}");
                shell.click(&format!("Use {subject}"));
                let result = format!("Using “{subject}”.");
                shell.expect_contains(&result);
                shell.expect_unclipped(&format!("Undo use {subject}"));
                assert!(free_boxes(shell)[&id]);
                shell.click("Rules and runs");
                shell.press("ctrl-z");
                shell.expect_contains(&format!(
                    "Campaign → Packages · {result} Press again to undo."
                ));
                assert_ne!(fs::read(&campaign).unwrap(), before);
                shell.press("ctrl-z");
                assert_eq!(fs::read(&campaign).unwrap(), before);
                shell.click("Packages");
                shell.expect_campaign_content();
            }
        }
        list
    });
    assert!(sizes.minimum.height < sizes.narrow.height);
    assert!(sizes.compact.width < sizes.desktop.width);
    assert!(sizes.desktop.width < sizes.full_4k.width);
    assert!(sizes.desktop.height < sizes.tall.height);
}

#[test]
fn campaign_tab_layouts() {
    let entries = crate::gui::harness::layout(
        "campaign-package-entries",
        Seed::Campaign,
        |shell| {
            shell.show_page(Page::Campaign);
            shell.expect_campaign_content();
        },
        |shell| {
            let uses = "Whole package · 2,065";
            let shown = shell.expect_text(uses.into()).size.width;
            let whole = shell.read_window(|window, _| {
                crate::gui::kit::measure::width(window, crate::gui::theme::Type::Small, uses)
            });
            assert!(shown >= whole, "{shown} of {whole}");
            let list = shell.expect_unclipped("Entries in this package");
            // An unambiguous title leaves its path to the hint.
            let (name, path) = shell.update_app(|app| {
                let first = app.campaign_content.found().ids[0];
                let row = app.campaign_content.entry_row(first).unwrap();
                (row.name, row.path)
            });
            let words = shell.texts().into_iter();
            let words = words.filter(|(words, at)| *words == name && list.contains(&at.center()));
            let title = words.map(|(_, at)| at).next().expect("the first row");
            assert!(!shell.shows_text(&path));
            shell.hint_at(title.center(), &path);
            shell.screen_reader();
            // The source reference for this single rule is not another choice.
            shell.accessible("CheckBox", "Use Ability Check");
            shell.type_in("Find an entry in this package", "Ability Modifier");
            shell.press("ctrl-k");
            shell.capture_layout("campaign-package-rules-beside");
            let marches = shell.read_app(|app| {
                app.campaign_content
                    .package_rows()
                    .into_iter()
                    .find(|row| row.name == "Ashen Marches")
                    .unwrap()
            });
            expect_package_counts(shell, &marches);
            let width = |shell: &mut Shell, words: &str| {
                shell.read_window(|window, _| {
                    crate::gui::kit::measure::width(window, crate::gui::theme::Type::Small, words)
                })
            };
            for heading in ["Ability Checks", "Attack Rolls", "Saving Throws"] {
                let row = format!("Ability Modifier · {heading}");
                let button = format!("Use {row}");
                assert!(shell.has_target(&button), "a separate box for {heading}");
                let at = shell.expect_unclipped(&row);
                let check = shell.expect_unclipped(&button);
                assert!(at.contains(&check.center()));
                shell.accessible("ListBoxOption", &row);
                shell.accessible("CheckBox", &button);
                let shown = shell.texts().into_iter().find(|(words, bounds)| {
                    words.ends_with(heading) && at.contains(&bounds.center())
                });
                let (_, label) = shown.unwrap_or_else(|| panic!("no visible {heading}"));
                assert!(label.size.width >= width(shell, heading), "{heading} fits");
            }
            let with_lookup = shell.expect_unclipped("Entries in this package").size;
            let folder = shell.campaign().path;
            for (notes, capture) in [
                (
                    "\n## Personal notes\n\nKeep this.\n",
                    "campaign-package-held-files",
                ),
                (
                    splat::content::generated::PERSONAL_NOTES,
                    "campaign-package-duplicate-files",
                ),
            ] {
                spare_rods(&folder, 2, notes);
                recheck(shell);
                shell.capture_layout(capture);
                for end in ["Spare Rod 00.md", "Spare Rod 01.md"] {
                    let path = format!("Campaign Package/Items/{end}");
                    let row = if notes == splat::content::generated::PERSONAL_NOTES {
                        let row = format!(
                            "Spare Rod 00 (item): remove; no current entry uses it · {path}"
                        );
                        let button = format!("Apply {row}");
                        shell.expect_unclipped(&button);
                        shell.accessible("CheckBox", &button);
                        row
                    } else {
                        shell.expect_unclipped(&format!("Open {path} in Library"));
                        format!("Spare Rod 00 · {path} · On hold · It has personal notes.")
                    };
                    let at = shell.expect_unclipped(&row);
                    shell.accessible("ListBoxOption", &row);
                    let file = shell.expect_text(path.as_str().into());
                    assert!(at.contains(&file.center()) && file.size.width >= width(shell, end));
                }
            }
            shell.expect_unclipped("Apply 2 changes");
            shell.press("escape");
            shell.replace_in("Find an entry in this package", "");
            let drawn = [500, 5_000].map(|count| many_changes(shell, count));
            assert!(drawn[0] > 0 && drawn[0] == drawn[1], "{drawn:?}");
            shell.capture_layout("campaign-package-changes");
            shell.expect_unclipped("Apply 4,500 changes");
            shell.expect_words("Removing an import link alone leaves the notes in place.");
            shell.expect_unclipped("4,500 to review");
            let changes = shell.expect_unclipped("Changes to review").size;
            shell.click("Rules and runs");
            run_settings_read(shell);
            shell.capture_layout("campaign-rules-and-runs");
            let rule = shell.expect_unclipped("Monsters at 0 HP leave the turn order");
            let fallback = shell.expect_unclipped("Use a fallback party");
            let beside = fallback.left() > rule.right();
            assert_eq!(beside, shell.size().width >= gpui::px(1200.0));
            (list.size, changes, with_lookup)
        },
    );
    let beside = entries.map(|(_, _, beside)| *beside);
    assert!(beside.minimum.height < beside.narrow.height);
    assert!(
        beside.compact.width < beside.desktop.width && beside.desktop.width < beside.full_4k.width
    );
    let changes = entries.map(|(_, changes, _)| changes.height);
    assert!(changes.minimum < changes.compact && changes.compact < changes.desktop);
    assert!(changes.desktop < changes.tall);
    let entries = entries.map(|(entries, _, _)| *entries);
    assert!(entries.minimum.height < entries.narrow.height);
    assert!(entries.compact.height < entries.desktop.height);
    assert!(entries.desktop.height < entries.tall.height);
    assert!(
        entries.compact.width < entries.desktop.width
            && entries.desktop.width < entries.full_4k.width
    );
    assert_eq!(entries.tall.height, entries.full_4k.height);
}
#[test]
fn note_folder_keys_and_repair() {
    let mut shell = campaign("folder-keys-1200x800");
    shell.click("Link and folder");
    run_settings_read(&mut shell);
    let campaign = shell.campaign();
    let id = campaign.id;
    shell.click(&format!("id:run_folder-{id}"));
    shell.tab_into(&format!("id:encounter_folder-{id}"), 5);
    shell.press("ctrl-a");
    shell.type_text("Combat/Fights");
    shell.tab_into(&format!("id:group_folder-{id}"), 5);
    shell.press("ctrl-a");
    shell.type_text("../Groups");
    shell.tab_into("Save group folder", 5);
    shell.press("enter");
    assert!(shell.shows_text("Not saved"));
    let manifest = campaign.path.join("Campaign.md");
    let old = std::fs::read_to_string(&manifest).unwrap();
    assert!(!old.contains("splat_encounter_folder"));
    std::fs::write(
        &manifest,
        old.replacen(
            "splat_schema: 2",
            "splat_schema: 2\nsplat_encounter_folder: Synced",
            1,
        ),
    )
    .unwrap();
    shell.update_and_notify(|root| {
        root.app
            .encounters
            .refresh_now(&campaign, root.app.campaigns.modules())
    });
    shell.click("Keep my changes");
    shell.click(&format!("id:encounter_folder-{id}"));
    shell.press("ctrl-s");
    assert!(
        std::fs::read_to_string(&manifest)
            .unwrap()
            .contains("splat_encounter_folder: Combat/Fights")
    );
    assert!(shell.read_app(|app| app.encounters.folder_unsaved(CombatFolder::Groups)));
    // A rename and an outside edit must point to the same file in both places.
    let winter = campaign.path.join("Winter.md");
    let saved = std::fs::read_to_string(&manifest).unwrap();
    let theirs = saved.replacen(
        "splat_schema: 2",
        "splat_schema: 2\nsplat_group_folder: Synced",
        1,
    );
    assert_ne!(theirs, saved);
    std::fs::rename(&manifest, &winter).unwrap();
    std::fs::write(&winter, &theirs).unwrap();
    shell.focus_window_again();
    shell.resize(1920., 1080.);
    shell.click("Technical details");
    shell.expect_contains("Group folder changed in Winter.md");
    shell.expect_contains("Splat keeps these settings in Winter.md");
    shell.expect_unclipped("Keep my changes");
    shell.capture("folder-keys__renamed-campaign__1920x1080");
    assert_eq!(std::fs::read_to_string(&winter).unwrap(), theirs);
    assert!(!manifest.exists());
}
#[test]
fn fallback_party_numbers_survive_a_restart() {
    let mut shell = campaign("fallback-party");
    shell.click("Rules and runs");
    run_settings_read(&mut shell);
    let path = shell.campaign().path.join("Campaign.md");
    let text = || std::fs::read_to_string(&path).unwrap();
    let original = text();
    let toggle = "Use a fallback party";
    shell.click(toggle);
    shell.replace_in("Characters", "11");
    shell.press("ctrl-s");
    assert!(text() == original);
    shell.replace_in("Level", "21");
    shell.capture("fallback-party__01-rejected__1200x800");
    shell.click("Save run settings");
    assert!(text() == original);
    shell = shell.reopen("fallback-party");
    shell.click_through(&["Campaign", "Rules and runs"]);
    run_settings_read(&mut shell);
    shell.click_through(&["Discard", "Undo discard of Run settings"]);
    shell.click("Characters");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("11", "recover the rejected party size");
    shell.type_text("1");
    shell.click("Level");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("21", "recover the rejected level");
    shell.press("ctrl-s");
    assert!(text() == original);
    shell.replace_in("Level", "2");
    shell.press("ctrl-s");
    let saved = text();
    assert!(saved.contains("splat_weigh_for_characters: 1\n"));
    assert!(saved.contains("splat_weigh_for_level: 2\n"));
    run_settings_read(&mut shell);
    shell.click("Characters");
    shell.press("ctrl-a backspace");
    shell = shell.reopen("fallback-party");
    shell.click_through(&["Campaign", "Rules and runs"]);
    run_settings_read(&mut shell);
    assert!(shell.shows_text("Enter a whole number."));
    shell.click("Discard");
    let duplicate = saved.replacen(
        "---\n",
        "---\nsplat_payload:\n  splat_weigh_for_level: 8\n",
        1,
    );
    std::fs::write(&path, &duplicate).unwrap();
    shell = shell.reopen("fallback-party");
    shell.click_through(&["Campaign", "Rules and runs"]);
    run_settings_read(&mut shell);
    shell.click(toggle);
    shell.press("ctrl-s");
    assert_eq!(text(), duplicate);
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    shell.expect_contains("Campaign.md");
    shell.expect_contains("splat_weigh_for_level");
    shell.expect_contains("twice");
    shell.capture("fallback-party__02-duplicate-level__1200x800");
    // The first attempt must name both numbers or the DM has to fix the file twice.
    let both = duplicate.replace(
        "splat_payload:\n",
        "splat_payload:\n  splat_weigh_for_characters: 7\n",
    );
    assert_ne!(both, duplicate);
    std::fs::write(&path, &both).unwrap();
    shell.focus_window_again();
    shell.resize(960., 640.);
    shell.press("ctrl-s");
    shell.expect_contains("splat_weigh_for_characters");
    shell.expect_contains("splat_weigh_for_level");
    shell.expect_contains("twice");
    shell.expect_unclipped("Save run settings");
    shell.capture("fallback-party__03-duplicate-pair__960x640");
    assert_eq!(text(), both);
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    std::fs::write(&path, &saved).unwrap();
    shell.focus_window_again();
    shell.press("ctrl-s");
    let cleared: String = saved
        .split_inclusive('\n')
        .filter(|row| !row.starts_with("splat_weigh_for_"))
        .collect();
    assert_eq!(text(), cleared);
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    // A mistyped list leaves the fallback party usable on the first read.
    let winter = path.with_file_name("Winter.md");
    let wrong = cleared.replacen(
        "splat_schema: 2\n",
        "splat_schema: 2\nsplat_in_play: Renown # Keep this\n",
        1,
    );
    assert_ne!(wrong, cleared);
    std::fs::rename(&path, &winter).unwrap();
    std::fs::write(&winter, &wrong).unwrap();
    shell = shell.reopen("fallback-party");
    shell.resize(1200., 800.);
    shell.click_through(&["Campaign", "Rules and runs"]);
    assert!(shell.poll_until(200, |s| !s.read_app(|app| app.encounters.busy())));
    shell.settle();
    shell.expect_contains("Winter.md");
    shell.expect_contains("splat_in_play");
    shell.expect_unclipped("Use a fallback party");
    shell.click("Make a house rule note");
    assert!(!winter.with_file_name("House rules.md").exists());
    assert_eq!(std::fs::read_to_string(&winter).unwrap(), wrong);
    shell.click("Use a fallback party");
    shell.replace_in("Level", "5");
    shell.press("ctrl-s");
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    let saved = std::fs::read_to_string(&winter).unwrap();
    assert!(saved.contains("splat_weigh_for_level: 5\n"));
    let rest: String = saved
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("splat_weigh_for_"))
        .collect();
    assert_eq!(rest, wrong);
    assert!(!path.exists());
    shell.expect_contains("splat_in_play");
    shell.capture("fallback-party__04-unread-rules__1200x800");
    shell.press("ctrl-t");
    shell.expect_contains("Trackers not read");
    let fault = shell.read_app(|app| app.trackers.fault()).unwrap();
    assert!(
        fault.contains("Winter.md") && fault.contains("splat_in_play"),
        "{fault}"
    );
    shell.capture("fallback-party__05-unread-trackers__1200x800");
    std::fs::write(
        &winter,
        saved.replace(
            "splat_in_play: Renown # Keep this",
            "splat_in_play: [] # Keep this",
        ),
    )
    .unwrap();
    shell.focus_window_again();
    shell.expect_contains("No trackers yet");
    assert!(!shell.has_text(|words| words.contains("splat_in_play")));
}

#[test]
fn a_bad_selected_rule_keeps_the_party_editable() {
    let name = "selected-initiative";
    let mut shell = campaign(name);
    shell.click("Rules and runs");
    run_settings_read(&mut shell);
    shell.click_through(&[
        "Use a fallback party",
        "Roll NPC initiative",
        "Individually",
        "Save run settings",
    ]);
    let path = shell.campaign().path;
    let manifest = path.join("Campaign.md");
    let rule = path.join("Rules/Encounter Initiative.md");
    let right = std::fs::read_to_string(&rule).unwrap();
    for (field, wrong, level, capture) in [
        (
            "within_group",
            right.replace("within_group: controller", "within_group: later"),
            2,
            "selected-initiative__01-order__1200x800",
        ),
        (
            "parameters",
            right.replace("parameters:", "settings:"),
            3,
            "selected-initiative__02-parameters__960x640",
        ),
    ] {
        assert_ne!(wrong, right);
        let before = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&rule, &wrong).unwrap();
        shell = shell.reopen(name);
        shell.click_through(&["Campaign", "Rules and runs"]);
        assert!(shell.poll_until(200, |s| !s.read_app(|app| app.encounters.busy())));
        shell.settle();
        if field == "parameters" {
            shell.resize(960.0, 640.0);
        }
        shell.expect_contains("Rules/Encounter Initiative.md");
        shell.expect_contains(field);
        if field == "within_group" {
            shell.expect_contains("later");
        }
        assert!(!shell.has_text(|s| s.contains("default") || s.contains("Save replaces")));
        shell.expect_contains("Unavailable");
        shell.expect_unclipped("Roll NPC initiative");
        shell.expect_unclipped("Use a fallback party");
        shell.expect_unclipped("Save run settings");
        shell.capture(capture);
        shell.click("Break initiative ties in roster order");
        assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
        shell.replace_in("Level", &level.to_string());
        shell.press("ctrl-s");
        let saved = before.replace(
            &format!("splat_weigh_for_level: {}", level - 1),
            &format!("splat_weigh_for_level: {level}"),
        );
        assert_ne!(before, saved);
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), saved);
        assert_eq!(std::fs::read_to_string(&rule).unwrap(), wrong);
        assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
        shell.expect_contains(field);
        std::fs::write(&rule, &right).unwrap();
        shell.focus_window_again();
        shell.expect_contains("Individually");
        assert!(!shell.has_text(|s| s.contains("Rules/Encounter Initiative.md")));
        let form = shell.read_app(|app| app.encounters.run_form().unwrap());
        assert_eq!(form.weigh_for, Some((4, level)));
    }
    // Sync gave the Rules folder to another campaign. Only the party may change.
    let game = path.join("Rules/Game.md");
    let saved = std::fs::read_to_string(&manifest).unwrap();
    let other = saved.replacen(
        &shell.campaign().id.to_string(),
        &uuid::Uuid::new_v4().to_string(),
        1,
    );
    assert_ne!(other, saved);
    std::fs::write(&game, &other).unwrap();
    shell = shell.reopen(name);
    shell.click_through(&["Campaign", "Rules and runs"]);
    run_settings_read(&mut shell);
    shell.settle();
    shell.expect_contains("Rules/Encounter Initiative.md");
    shell.expect_contains("another campaign");
    shell.expect_contains("Rules/Game.md");
    assert!(!shell.has_text(|s| s.contains("Save replaces")));
    shell.replace_in("Level", "4");
    shell.press("ctrl-s");
    let after = saved.replace("splat_weigh_for_level: 3", "splat_weigh_for_level: 4");
    assert_ne!(saved, after);
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), after);
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    shell.expect_contains("another campaign");
    shell.expect_unclipped("Save run settings");
    shell.capture("selected-initiative__03-foreign-folder__960x640");
    shell.click("Break initiative ties in roster order");
    shell.press("ctrl-s");
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), after);
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), right);
    assert_eq!(std::fs::read_to_string(&game).unwrap(), other);
    std::fs::remove_file(&game).unwrap();
    shell.focus_window_again();
    shell.expect_contains("Individually");
    shell.click("Save run settings");
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    let changed = right.replace("tie: core_rule", "tie: roster");
    assert_ne!(changed, right);
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), changed);
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), after);
    // A damaged rule holds an earlier initiative edit. Say how to save it.
    shell.click("Break initiative ties in roster order");
    let wrong = changed.replace("tie: roster", "tie: later");
    assert_ne!(wrong, changed);
    std::fs::write(&rule, &wrong).unwrap();
    shell.focus_window_again();
    shell.press("ctrl-s");
    let (hint, save) = shell.read_app(|app| {
        let active = app.campaigns.active_campaign().unwrap();
        let form = app.encounters.run_form().unwrap();
        (
            form.initiative_wait,
            app.encounters.run_save(&active).unwrap(),
        )
    });
    assert_eq!(
        hint,
        Some("Fix the selected initiative rule before saving.")
    );
    assert_eq!(save.waits.as_deref(), hint);
    shell.expect_contains("Fix the selected initiative rule before saving");
    shell.expect_contains("later");
    shell.capture("selected-initiative__04-save-waits__960x640");
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), wrong);
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), after);
    std::fs::write(&rule, &changed).unwrap();
    shell.focus_window_again();
    shell.press("ctrl-s");
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), right);
    // Only the selected rule changed. Keep the pending grouping until the DM chooses.
    shell.click_through(&["Roll NPC initiative", "In one group per side"]);
    let outside = right.replace("grouping: individual", "grouping: identical");
    assert_ne!(outside, right);
    std::fs::write(&rule, &outside).unwrap();
    shell.focus_window_again();
    shell.press("ctrl-s");
    shell.expect_unclipped("Keep my changes");
    shell.capture("selected-initiative__05-rule-conflict__960x640");
    shell.expect_contains("Rules/Encounter Initiative.md");
    assert!(!shell.has_text(|words| words.contains("Campaign.md")));
    shell.expect_contains("In one group per side");
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), after);
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), outside);
    shell.click("Keep my changes");
    shell.press("ctrl-s");
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), after);
    assert_eq!(
        std::fs::read_to_string(&rule).unwrap(),
        right.replace("grouping: individual", "grouping: by_side")
    );
}

#[test]
fn rules_and_runs_discard_and_undo() {
    let mut shell = campaign("campaign-rules");
    shell.block_campaign_drafts();
    shell.expect_campaign_content();
    shell.click("Rules and runs");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::RunSettings));
    run_settings_read(&mut shell);
    shell.capture("campaign-rules__01-rules-and-runs__1200x800");
    let rules = |shell: &mut Shell| {
        let form = shell.read_app(|app| app.encounters.run_form().expect("the form"));
        [form.roster_ties, form.dead_leave]
    };
    let folder = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.encounters
                .folder(CombatFolder::Runs)
                .expect("the folder")
                .to_owned()
        })
    };
    let saved_rules = rules(&mut shell);
    let changed = saved_rules.map(|rule| !rule);
    let both = [
        "Break initiative ties in roster order",
        "Monsters at 0 HP leave the turn order",
    ];
    shell.click_through(&both);
    assert_eq!(rules(&mut shell), changed);
    shell.click("Discard");
    assert_eq!(rules(&mut shell), saved_rules);
    shell.capture("campaign-rules__02-discarded__1200x800");
    shell.click("Undo discard of Run settings");
    assert_eq!(rules(&mut shell), changed);
    // A sync writes Campaign.md under the draft. The command that the refusal names helps.
    let manifest = shell.campaign().path.join("Campaign.md");
    let synced = std::fs::read_to_string(&manifest).unwrap() + "\nFrom the laptop.\n";
    std::fs::write(&manifest, &synced).unwrap();
    shell.click("Save run settings");
    shell.expect_contains(crate::design::RELOAD);
    shell.click_through(&["Settings", "id:settings-reload"]);
    shell.expect_contains("Splat did not read the list of campaigns.");
    shell.click("Campaign");
    run_settings_read(&mut shell);
    assert_eq!(rules(&mut shell), changed, "the draft stays");
    shell.click("Save run settings");
    let saved = std::fs::read_to_string(&manifest).unwrap();
    assert!(saved.contains("From the laptop.") && saved != synced);
    shell.click_through(&both);
    // The rule's bytes still match, but sync gave its folder to another campaign.
    let active = shell.campaign();
    let game = active.path.join("Rules/Game.md");
    let other = saved.replacen(&active.id.to_string(), &uuid::Uuid::new_v4().to_string(), 1);
    let rule = active.path.join("Rules/Encounter Initiative.md");
    let before = std::fs::read(&rule).unwrap();
    std::fs::write(&game, &other).unwrap();
    shell.press("ctrl-s");
    shell.expect_contains("Rules/Encounter Initiative.md");
    shell.expect_contains("Rules/Game.md");
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(rules(&mut shell), saved_rules);
    assert_eq!(std::fs::read(&rule).unwrap(), before);
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), saved);
    assert_eq!(std::fs::read_to_string(&game).unwrap(), other);
    shell.capture("campaign-rules__02b-rule-in-another-campaign__1200x800");
    std::fs::remove_file(&game).unwrap();
    shell.click("Save run settings");
    run_settings_read(&mut shell);
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(rules(&mut shell), saved_rules);
    assert_ne!(std::fs::read(&rule).unwrap(), before);
    shell.click_through(&both);
    // The campaign file is unchanged, but another initiative choice arrived by sync.
    let current = std::fs::read_to_string(&rule).unwrap();
    let newer = current.replace("grouping: identical", "grouping: by_side");
    assert_ne!(newer, current);
    std::fs::write(&rule, &newer).unwrap();
    shell.press("ctrl-s");
    shell.expect_contains("Encounter Initiative.md");
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), newer);
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(rules(&mut shell), changed);
    shell.capture("campaign-rules__02c-rule-changed-on-disk__1200x800");
    shell.click_through(&["Settings", "id:settings-reload", "Campaign"]);
    run_settings_read(&mut shell);
    assert_eq!(rules(&mut shell), changed);
    shell.click("Link and folder");
    let saved = folder(&mut shell);
    let id = shell.campaign().id;
    shell.click(&format!("id:run_folder-{id}"));
    shell.type_text(" 2");
    assert_eq!(folder(&mut shell), format!("{saved} 2"));
    shell.click("id:run-folder-discard");
    assert_eq!(folder(&mut shell), saved);
    shell.capture("campaign-rules__03-run-folder-discarded__1200x800");
    shell.click("Rules and runs");
    shell.press("ctrl-z");
    assert_eq!(folder(&mut shell), saved, "the folder is on the other tab");
    shell.click_through(&[
        "Link and folder",
        "Recent actions",
        "Undo discard of run folder",
    ]);
    assert_eq!(folder(&mut shell), format!("{saved} 2"));
    shell.click("id:session_folder");
    shell.press("end");
    shell.type_text(" more");
    assert!(shell.read(|root| root.app.sessions.folder_unsaved()));
    shell.capture("campaign-rules__03b-both-folders__1200x800");
    shell.press("ctrl-s");
    assert!(!shell.read(|root| root.app.sessions.folder_unsaved()));
    shell.expect_words("Saved");
    shell.click_through(&["D&D Beyond campaign link", "Not linked"]);
    assert_eq!(shell.campaign().dndbeyond_campaign_id, None);
    let undo = format!("Undo rename {}", shell.campaign().name);
    shell.click(&format!("id:campaign-rename-{id}"));
    shell.type_text("New name");
    shell.press("enter");
    assert_eq!(shell.campaign().name, "New name");
    shell.expect_unclipped(&undo);
    shell.click_through(&["Recent actions", "Undo link campaign"]);
    assert!(shell.campaign().dndbeyond_campaign_id.is_some());
    assert_eq!(shell.campaign().name, "New name");
    shell.press("ctrl-s");
    assert!(shell.read(|root| root.app.encounters.folder_unsaved(CombatFolder::Runs)));
    shell.click("Save without moving");
    run_settings_read(&mut shell);
    assert!(!shell.read(|root| root.app.encounters.folder_unsaved(CombatFolder::Runs)));
    assert_eq!(folder(&mut shell), format!("{saved} 2"));
    let campaign = shell.campaign();
    assert_eq!(
        crate::sessions::folder_setting(&campaign).unwrap(),
        shell.read(|root| root.app.sessions.typed_folder().to_owned())
    );
    assert_eq!(rules(&mut shell), changed);
    shell.click("Rules and runs");
    shell.click("Save run settings");
    run_settings_read(&mut shell);
    assert!(!shell.read(|root| root.app.encounters.settings_unsaved()));
    assert_eq!(rules(&mut shell), changed);
    assert!(
        std::fs::read_to_string(&rule)
            .unwrap()
            .contains("grouping: by_side")
    );
    shell.click("Link and folder");
    for (field, value) in [
        ("encounter_folder", "Combat/Encounters"),
        ("group_folder", "Combat/Groups"),
    ] {
        shell.replace_in(&format!("id:{field}-{id}"), value);
    }
    shell.click("id:encounter-folder-discard");
    shell.press("ctrl-s");
    run_settings_read(&mut shell);
    shell.click("Undo discard of encounter folder");
    shell.capture("campaign-rules__06-folder-undo__1200x800");
    shell.click("Save encounter folder");
    run_settings_read(&mut shell);
    let manifest = std::fs::read_to_string(campaign.path.join("Campaign.md")).unwrap();
    assert!(manifest.contains("splat_encounter_folder: Combat/Encounters"));
    assert!(manifest.contains("splat_group_folder: Combat/Groups"));
    assert!(campaign.path.join("Encounters/Bridge Ambush.md").is_file());
    // Sync damaged the opening line while the DM was changing the grouping.
    shell.click_through(&["Rules and runs", "Roll NPC initiative", "Individually"]);
    let right = std::fs::read_to_string(&rule).unwrap();
    let plain = format!("x{right}");
    std::fs::write(&rule, &plain).unwrap();
    shell.update_and_notify(|root| {
        root.app
            .encounters
            .refresh_now(&campaign, root.app.campaigns.modules())
    });
    shell.capture("campaign-rules__06b-plain-initiative__1200x800");
    shell.expect_contains("Rules/Encounter Initiative.md");
    shell.expect_no_target("Keep my changes", "the rule cannot be compared yet");
    shell.expect_contains("Restore the rule or move the file");
    shell.press("ctrl-s");
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), plain);
    shell.click("Discard");
    assert!(!shell.has_text(|words| words.contains("Save replaces")));
    shell.click("Link and folder");
    std::fs::write(&rule, &right).unwrap();
    // A duplicate prevents an initiative edit, but the party can still be saved.
    let copy = campaign.path.join("Rules/Initiative copy.md");
    let original = std::fs::read(&rule).unwrap();
    std::fs::write(&copy, &original).unwrap();
    shell.update_and_notify(|root| {
        root.app
            .encounters
            .refresh_now(&campaign, root.app.campaigns.modules())
    });
    shell.click("Rules and runs");
    run_settings_read(&mut shell);
    shell.click("Use a fallback party");
    shell.click("Save run settings");
    run_settings_read(&mut shell);
    assert_eq!(std::fs::read(&rule).unwrap(), original);
    assert_eq!(std::fs::read(&copy).unwrap(), original);
    let saved = std::fs::read_to_string(campaign.path.join("Campaign.md")).unwrap();
    assert!(saved.contains("splat_weigh_for_level: 1\n"));
    shell.expect_contains("Rules/Encounter Initiative.md");
    shell.expect_contains("Rules/Initiative copy.md");
    shell.capture("campaign-rules__07-duplicate-initiative__1200x800");
    shell.resize(960.0, 640.0);
    shell.click(both[0]);
    shell.press("ctrl-s");
    shell.expect_unclipped("Save run settings");
    shell.capture("campaign-rules__08-initiative-waits__960x640");
    assert!(shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(std::fs::read(&rule).unwrap(), original);
    assert_eq!(
        std::fs::read_to_string(campaign.path.join("Campaign.md")).unwrap(),
        saved
    );
    shell.click("Discard");
    std::fs::remove_file(&copy).unwrap();
    let guest = crate::library::note_text("Guest", "world", None);
    std::fs::write(&rule, &guest).unwrap();
    shell.update_and_notify(|root| {
        root.app
            .encounters
            .refresh_now(&campaign, root.app.campaigns.modules())
    });
    shell.expect_contains("Rules/Encounter Initiative.md");
    shell.expect_contains("another note");
    assert!(!shell.has_text(|words| words.contains("Save replaces")));
    shell.click("Use a fallback party");
    shell.press("ctrl-s");
    run_settings_read(&mut shell);
    assert!(!shell.read_app(|app| app.encounters.settings_unsaved()));
    assert_eq!(std::fs::read_to_string(&rule).unwrap(), guest);
    let kept: String = saved
        .split_inclusive('\n')
        .filter(|l| !l.starts_with("splat_weigh_for_"))
        .collect();
    assert_eq!(
        std::fs::read_to_string(campaign.path.join("Campaign.md")).unwrap(),
        kept
    );
    shell.capture("campaign-rules__09-other-note__960x640");
    // The rule went away. The link to repair its choice follows the campaign file.
    let winter = campaign.path.join("Winter.md");
    std::fs::rename(campaign.path.join("Campaign.md"), &winter).unwrap();
    std::fs::remove_file(&rule).unwrap();
    shell.focus_window_again();
    shell.expect_contains("Save replaces");
    shell.click("Edit in Obsidian");
    let opened = shell.read(|root| root.opened_files.last().cloned());
    assert_eq!(opened, Some(crate::gui::kit::file::obsidian_url(&winter)));
    assert_eq!(std::fs::read_to_string(&winter).unwrap(), kept);
    assert!(!campaign.path.join("Campaign.md").exists());
}

#[test]
fn recovering_a_package_checks_the_namespace_before_changing_registration() {
    use std::fs;
    let mut shell = Shell::new("campaign-namespace", Seed::Campaign);
    let first = shell.home().join("original/guide");
    let next = shell.home().join("replacement/guide");
    let (old, other) = shell.update_app(|app| {
        let campaigns = &mut app.campaigns;
        let (old, why) = campaigns
            .create_package(&first, "Guide", "guide", true)
            .unwrap();
        assert_eq!(why, None);
        campaigns.unregister_module(&old).unwrap();
        let (other, _) = campaigns
            .create_package(&next, "Guide", "guide", false)
            .unwrap();
        (old, other)
    });
    let file = first.join("Package.md");
    let second = next.join("Package.md");
    let before = fs::read(&file).unwrap();
    let kept = fs::read(&second).unwrap();
    shell.click("Campaign");
    shell.expect_campaign_content();
    for action in ["Add it again", "Find the folder…"] {
        if action == "Find the folder…" {
            crate::hermetic::closed::next_folder(first.clone());
        }
        shell.click(action);
        shell.expect_campaign_content();
        shell.read_app(|app| {
            assert_eq!(app.campaigns.unregistered_module(old.id), Some(&old));
            assert_eq!(app.campaigns.registered_module(other.id), Some(&other));
        });
        shell.expect_contains("original/guide/Package.md");
        shell.expect_contains("replacement/guide/Package.md");
        shell.expect_contains("Remove from Splat");
        shell.expect_no_target(
            "Undo recover Guide in original/guide/",
            "the recovery was refused",
        );
    }
    shell.capture_step("campaign-namespace__01-refused");
    shell.click("Add package…");
    shell.click("Remove Guide from Splat");
    shell.click("Campaign");
    shell.click("Add it again");
    shell.expect_campaign_content();
    shell.expect_unclipped("Undo recover Guide in original/guide/");
    assert!(!shell.has_text(|line| line.contains("The namespace guide belongs to")));
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(fs::read(&second).unwrap(), kept);
    // A move can replace the original registration while both folders are still on disk.
    let moved = first.with_file_name("moved");
    fs::create_dir(&moved).unwrap();
    fs::copy(&file, moved.join("Package.md")).unwrap();
    let new = crate::library::local_module(&moved).unwrap();
    shell.update_app(|app| {
        app.campaigns
            .restore_module(new.clone(), Some(&old))
            .unwrap();
        assert_eq!(app.campaigns.registered_module(old.id), Some(&new));
    });
}

#[test]
fn an_outside_namespace_conflict_names_both_manifests_and_the_removal() {
    use std::fs;
    let mut shell = Shell::new("campaign-namespace-edit", Seed::Campaign);
    let first = shell.home().join("original");
    let other = shell.home().join("other");
    shell.update_app(|app| {
        let campaigns = &mut app.campaigns;
        campaigns
            .create_package(&first, "Guide", "guide", false)
            .unwrap();
        campaigns
            .create_package(&other, "Tours", "tours", false)
            .unwrap();
    });
    shell.click("Campaign");
    shell.expect_campaign_content();
    let file = other.join("Tours.md");
    fs::rename(other.join("Package.md"), &file).unwrap();
    let original = fs::read_to_string(&file).unwrap();
    let text = crate::content_workspace::patch_fields(
        &original,
        &[("splat_namespace", Some("guide".into()))],
    )
    .unwrap();
    assert_ne!(text, original);
    fs::write(&file, &text).unwrap();
    shell.press("f5");
    shell.expect_campaign_content();
    shell.click("1 content issue to repair");
    shell.expect_contains("original/Package.md");
    shell.expect_contains("other/Tours.md");
    shell.expect_contains("Manage packages…");
    shell.expect_contains("Remove from Splat");
    shell.capture_step("campaign-namespace__02-outside-edit");
    shell.click("Add package…");
    shell.click("Remove Tours from Splat");
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.expect_no_target(
        "1 content issue to repair",
        "the first registration remains alone",
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    assert!(first.join("Package.md").is_file());
}

#[test]
fn packages_repair_an_invalid_note() {
    const BROKEN: &str = "Notes/Broken.md";
    let mut shell = campaign("campaign-content-repair");
    shell.expect_campaign_content();
    let active = shell.campaign();
    shell.update_and_notify(|root| root.app.campaign_content.stop_initial_load());
    shell.expect_words("Loading stopped. Try again.");
    assert!(shell.read_app(|app| app.campaigns.manifest_error(active.id).is_none()));
    shell.click("Try again");
    shell.expect_campaign_content();
    std::fs::create_dir_all(active.path.join("Notes")).unwrap();
    let file = active.path.join(BROKEN);
    std::fs::write(&file, "---\nsplat_schema: 2\nsplat_id: [\n---\n").unwrap();
    let marches = shell.read_app(|app| app.campaign_content.package_rows()[1].id);
    shell.click(&format!("id:content-use-{marches}"));
    shell.expect_contains("Using “");
    // Splat stays in front, as when a sync writes.
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
    let away = active.path.with_extension("away");
    std::fs::rename(&active.path, &away).unwrap();
    let answer = shell.reload_from_disk();
    assert!(
        answer.ends_with("It was moved or deleted outside Splat."),
        "{answer}"
    );
    assert!(shell.shows_text("Folder missing"));
    std::fs::rename(&away, &active.path).unwrap();
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.expect_contains("Notes/Broken.md cannot be read. Line 3 opens a list");
    shell.capture("campaign-content__11-repair-needed__1200x800");
    shell.click("Repair Broken.md in Library");
    crate::gui::pages::library::tests::loaded(&mut shell);
    assert!(shell.library_source_open());
    let valid = crate::library::note_text("Broken", "rule", None);
    let words = valid.clone();
    shell.update_app(move |app| app.library.edit_draft(&words));
    // The draft waits while the DM adds a package.
    shell.click("Campaign");
    shell.press("ctrl-n");
    assert_eq!(shell.page(), Page::Library);
    let form = shell.read_app(|app| app.library.form);
    assert_eq!(form, crate::library::Form::Packages);
    shell.press("escape");
    shell.open_draft(&format!(
        "{BROKEN} in the {} campaign · Library",
        active.name
    ));
    assert_eq!(shell.library_draft(), valid);
    shell.click("id:library-save");
    crate::gui::pages::library::tests::loaded(&mut shell);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), valid);
    shell.click("Campaign");
    shell.expect_campaign_content();
    assert!(!shell.has_target("Repair Broken.md in Library"));
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
}

#[cfg(unix)]
#[test]
fn a_linked_package_does_not_block_a_campaign_rename() {
    use std::fs;
    let mut shell = Shell::new("campaign-linked-package", Seed::Campaign);
    let active = shell.campaign();
    let file = active.path.join("Campaign.md");
    let original = fs::read(&file).unwrap();
    let package = shell.read_app(|app| app.campaigns.modules()[0].clone());
    let away = package.path.with_extension("away");
    fs::rename(&package.path, &away).unwrap();
    std::os::unix::fs::symlink(&away, &package.path).unwrap();
    shell.click("Campaign");
    shell.expect_campaign_content();
    assert!(shell.read_app(|app| app.campaigns.manifest_error(active.id).is_none()));
    shell.expect_contains(&format!(
        "{}: The folder is now a symbolic link.",
        package.name
    ));
    shell.expect_unclipped("Try again");
    shell.expect_no_target("id:content-repair", "the campaign is sound");
    shell.capture_step("campaign-linked-package__01-error");
    shell.click("id:nav-settings");
    assert!(!shell.has_text(|words| words.contains("The folder is now a symbolic link.")));
    shell.choose_menu(&format!("id:campaign-more-{}", active.id), "Rename…");
    shell.expect_focus(&format!("id:campaign-name-{}", active.id));
    shell.capture_step("campaign-linked-package__02-rename");
    shell.press("escape");
    shell.click_through(&["Campaign", "Link and folder"]);
    shell.expect_words("Folder available");
    shell.capture_step("campaign-linked-package__03-link");

    // Read Packages alone. A separate name check could update the held copy too.
    shell.click("Packages");
    let renamed = active.path.join("Game.md");
    fs::rename(file, &renamed).unwrap();
    shell.update_and_notify(|root| {
        root.app
            .campaign_content
            .reload(&root.ctx, &root.app.campaigns)
    });
    shell.expect_campaign_content();
    shell.expect_contains("The folder is now a symbolic link.");
    let held = shell.read_app(|app| app.campaigns.held_path(active.id));
    assert_eq!(held.as_deref(), Some("Game.md"));
    assert_eq!(fs::read(renamed).unwrap(), original);
}

fn checked(shell: &mut Shell) {
    shell.wait_until("the package check", |root| {
        !root.app.campaign_content.busy()
    });
    shell.settle();
}

fn recheck(shell: &mut Shell) {
    shell.update(|root, _, _| {
        let crate::gui::SplatRoot { app, ctx, .. } = root;
        app.campaign_content.check_now(ctx, &app.campaigns);
    });
    checked(shell);
}

fn generated_note(path: &str, id: uuid::Uuid, name: &str, notes: &str) -> String {
    use sha2::Digest;
    let generated = splat::content::formats::fixture(
        path,
        &format!(
            "splat_id: {id}\nsplat_kind: item\nsplat_name: {name}\nsplat_item:\n  category: gear\n"
        ),
        &format!("\n# {name}\n"),
    )
    .expect("schema-2 fixture");
    let hash = format!("{:x}", sha2::Sha256::digest(generated.as_bytes()));
    format!("{generated}\n<!-- splat-generated-sha256:{hash} -->\n{notes}")
}

fn spare_rods(folder: &std::path::Path, count: u128, personal: &str) {
    std::fs::create_dir_all(folder.join("Campaign Package/Items")).unwrap();
    for at in 0..count {
        let path = format!("Campaign Package/Items/Spare Rod {at:02}.md");
        std::fs::write(
            folder.join(&path),
            generated_note(
                &path,
                uuid::Uuid::from_u128(0x5000 + at),
                &format!("Spare Rod {:02}", if at == 1 { 0 } else { at }),
                personal,
            ),
        )
        .unwrap();
    }
}

#[test]
fn package_link_removals_name_their_destinations() {
    use crate::gui::theme::Type;
    use std::fs;
    use uuid::Uuid;

    let link = |place: &str, id| {
        let id = Uuid::from_u128(id);
        let package = Uuid::from_u128(0x5555);
        format!(
            "  item:{place}:\n    name: Rod\n    kind: item\n    id: {id}\n    package: {package}\n    link: ../../../Guide/{place}/Rod%20A.md\n    sources: [item:{place}]\n"
        )
    };
    let fields = format!(
        "splat_id: {}\nsplat_kind: package\nsplat_name: Campaign package\nsplat_namespace: campaign\nsplat_import_form: 3\nsplat_import_routes:\n{}{}",
        Uuid::from_u128(0x5e1f),
        link("East", 0x5531),
        link("West", 0x5532)
    );
    let before =
        splat::content::formats::fixture("Campaign Package/Package.md", &fields, "").unwrap();
    let sizes = crate::gui::harness::layouts("package-import-links", Seed::Campaign, |shell| {
        shell.click("Campaign");
        shell.expect_campaign_content();
        let file = shell.campaign().path.join("Campaign Package/Package.md");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, &before).unwrap();
        shell.focus_window_again();
        shell.expect_campaign_content();
        recheck(shell);
        shell.expect_unclipped("Apply 2 changes");
        shell.expect_words("Removing an import link alone leaves the notes in place.");
        shell.capture_layout("package-import-links__01-review");
        let list = shell.expect_unclipped("Entries in this package").size;
        let action = "Rod (item): remove the unused import link only";
        let width = shell
            .read_window(|window, _| crate::gui::kit::measure::width(window, Type::Body, action));
        shell.screen_reader();
        let [east, west] = ["East", "West"].map(|place| {
            let path = format!("../../../Guide/{place}/Rod A.md");
            let change = format!("{action} · {path}");
            shell.expect_words(&path);
            let row = shell.expect_unclipped(&change);
            let label = shell
                .texts()
                .into_iter()
                .find(|(text, at)| text == action && row.contains(&at.center()))
                .expect("the action beside this destination")
                .1;
            assert!(label.size.width >= width, "{action} fits beside {path}");
            shell.accessible("CheckBox", &format!("Apply {change}"));
            change
        });
        if shell.size().width != gpui::px(crate::gui::WINDOW_SIZE.0) {
            return list;
        }
        // A second check can replace both rows while the old result is still visible.
        fs::write(&file, before.replace("Rod%20A.md", "Rod%20B.md")).unwrap();
        shell.click("Apply 2 changes");
        checked(shell);
        shell.expect_contains("Splat skipped 2 changes");
        for place in ["East", "West"] {
            shell.expect_contains(&format!("Rod · ../../../Guide/{place}/Rod A.md"));
        }
        shell.capture_step("package-import-links__02-skipped");
        fs::write(&file, &before).unwrap();
        recheck(shell);
        shell.click(&east);
        shell.press("space");
        shell.expect_unclipped("Apply 2 changes");
        shell.click(&format!("Apply {west}"));
        shell.click("Apply 1 change");
        checked(shell);
        let after = fs::read_to_string(&file).unwrap();
        assert!(after.contains("West/Rod%20A.md") && !after.contains("East/Rod%20A.md"));
        shell.click("Undo apply");
        checked(shell);
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
        list
    });
    assert!(sizes.minimum.height < sizes.narrow.height);
    assert!(sizes.compact.width < sizes.desktop.width);
    assert!(sizes.desktop.width < sizes.full_4k.width);
    assert!(sizes.desktop.height < sizes.tall.height);
}

#[test]
fn packages_review_and_apply() {
    const NAME: &str = "campaign-content-review";
    const OLD: &str = "Campaign Package/Items/Old Rod.md";
    const KEPT: &str = "Campaign Package/Items/Kept Rod.md";
    let mut shell = campaign(NAME);
    shell.expect_campaign_content();
    let active = shell.campaign();
    std::fs::create_dir_all(active.path.join("Campaign Package/Items")).unwrap();
    std::fs::write(
            active.path.join("Campaign Package/Package.md"),
            splat::content::formats::fixture(
                "Campaign Package/Package.md",
                &format!(
                    "splat_id: {}\nsplat_kind: package\nsplat_name: Campaign package\nsplat_namespace: campaign\nsplat_import_form: 3\n",
                    uuid::Uuid::from_u128(0x5e1f)
                ),
                "",
            )
            .unwrap(),
        )
        .unwrap();
    let personal = splat::content::generated::PERSONAL_NOTES;
    std::fs::write(
        active.path.join(OLD),
        generated_note(OLD, uuid::Uuid::from_u128(0x01d), "Old Rod", personal),
    )
    .unwrap();
    std::fs::write(
        active.path.join(KEPT),
        generated_note(
            KEPT,
            uuid::Uuid::from_u128(0x6e7),
            "Kept Rod",
            "\n## Personal notes\n\nThe smith wants it back.\n",
        ),
    )
    .unwrap();
    shell.focus_window_again();
    shell.expect_campaign_content();
    recheck(&mut shell);
    shell.click_through(&["Link and folder", "1 to review"]);
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Packages));
    shell.expect_unclipped("Kept Rod · On hold · It has personal notes.");
    shell.expect_bounds("Apply 1 change", "the list shows with its Apply");
    shell.expect_words("Apply archives and removes each ticked unused note now.");
    shell.capture("campaign-content__19-package-changes-to-review__1200x800");
    shell.click("Old Rod (item): remove; no current entry uses it");
    list_help(
        &mut shell,
        "campaign-keys__review",
        &[("Enter or Space", "Tick or untick this change for Apply")],
    );
    shell.press("space");
    shell.expect_unclipped("Apply 1 change");
    shell.press("enter");
    shell.expect_unclipped("Apply changes");
    let old = active.path.join(OLD);
    let words = std::fs::read_to_string(&old).unwrap();
    std::fs::write(&old, format!("{words}Keep it.\n")).unwrap();
    recheck(&mut shell);
    shell.expect_target(
        "Old Rod · On hold · It has personal notes.",
        "the change is on hold",
    );
    std::fs::write(&old, words).unwrap();
    recheck(&mut shell);
    shell.expect_target("Apply changes", "Old Rod is still unticked");
    shell.expect_unclipped(&format!("Open {KEPT} in Library"));
    shell.click(&format!("Open {KEPT} in Library"));
    crate::gui::pages::library::tests::loaded(&mut shell);
    assert!(shell.read_app(|app| app.library.open_name() == Some("Kept Rod")));
    shell.press("alt-left");
    shell.expect_campaign_content();
    shell = shell.reopen(NAME);
    shell.click("Campaign");
    shell.expect_campaign_content();
    recheck(&mut shell);
    shell.click("Apply changes");
    assert!(active.path.join(OLD).exists());
    shell.click("Old Rod (item): remove; no current entry uses it");
    let package = shell.read_app(|app| app.campaign_content.package_rows()[0].id);
    let toggle = |shell: &mut Shell| shell.click(&format!("id:content-use-{package}"));
    let manifest = active.path.join("Campaign Package/Package.md");
    let kept_manifest = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, "---\nsplat_schema: 2\nsplat_id: [\n---\n").unwrap();
    shell.click("Apply 1 change");
    checked(&mut shell);
    shell.expect_campaign_content();
    assert!(active.path.join(OLD).exists());
    std::fs::write(&manifest, &kept_manifest).unwrap();
    recheck(&mut shell);
    let old_words = std::fs::read(active.path.join(OLD)).unwrap();
    shell.click("Apply 1 change");
    checked(&mut shell);
    assert!(!active.path.join(OLD).exists());
    shell.expect_campaign_content();
    shell.expect_unclipped("Undo apply");
    let archive = active
        .path
        .join("Campaign Package/Items/Old Rod.md.splat-archive");
    let campaign_md = active.path.join("Campaign.md");
    let before_b = std::fs::read(&campaign_md).unwrap();
    toggle(&mut shell);
    shell.expect_campaign_content();
    let saved_b = std::fs::read(&campaign_md).unwrap();
    assert_ne!(saved_b, before_b);
    shell.click_through(&["1 older result", "Undo apply"]);
    checked(&mut shell);
    shell.expect_campaign_content();
    assert_eq!(std::fs::read(active.path.join(OLD)).ok(), Some(old_words));
    assert!(!archive.exists());
    assert_eq!(std::fs::read(&campaign_md).unwrap(), saved_b);
    assert!(!shell.has_target("Undo apply"));
    shell.capture("campaign-content__20b-package-apply-undone__1200x800");
    toggle(&mut shell);
    shell.expect_campaign_content();
    recheck(&mut shell);
    let earlier = shell.add_day_to_undo();
    shell.click("Apply 1 change");
    checked(&mut shell);
    std::fs::write(active.path.join(OLD), "Outside edit").unwrap();
    shell.undo_hidden_write(&earlier, "Campaign → Packages");
    checked(&mut shell);
    shell.expect_campaign_content();
    shell.expect_contains("Undo did not work");
    shell.press("ctrl-z ctrl-z");
    assert!(
        shell.read_app(|app| app.timeline.position(&earlier).is_none()),
        "skip the refused Apply"
    );
    std::fs::remove_file(active.path.join(OLD)).unwrap();
    shell.click("Undo apply");
    checked(&mut shell);
    assert!(active.path.join(OLD).exists());
    shell.click("Apply 1 change");
    checked(&mut shell);
    spare_rods(&active.path, 16, personal);
    recheck(&mut shell);
    shell.click_through(&["Select all", "Clear all"]);
    shell.expect_target("Apply changes", "nothing is ticked");
    shell.click_through(&[
        "Spare Rod 00 (item): remove; no current entry uses it · Campaign Package/Items/Spare Rod 00.md",
        "Apply 1 change",
    ]);
    checked(&mut shell);
    let left = (0..16)
        .filter(|at| {
            active
                .path
                .join(format!("Campaign Package/Items/Spare Rod {at:02}.md"))
                .exists()
        })
        .collect::<Vec<_>>();
    assert_eq!(left, (1..16).collect::<Vec<_>>());
    // What an Apply left undone stays on the page. The result with its Undo closes by itself.
    let row = |at| format!("Spare Rod {at} (item): remove; no current entry uses it");
    // A check puts a new change above the ticked one: Enter still takes the ticked one.
    shell.click(&row("02"));
    let first = "Campaign Package/Items/Spare Rod 00.md";
    let id = uuid::Uuid::from_u128(0x5000);
    let words = generated_note(first, id, "Spare Rod 00", personal);
    std::fs::write(active.path.join(first), words).unwrap();
    recheck(&mut shell);
    shell.expect_target("Apply 2 changes", "a new change is ticked");
    shell.press("enter");
    shell.expect_target("Apply 1 change", "the first tick is gone");
    shell.click(&format!("{} · {first}", row("00")));
    shell.expect_target("Apply changes", "the other tick was of the new change");
    shell.click_through(&[&row("02"), &row("03")]);
    let changed = active.path.join("Campaign Package/Items/Spare Rod 03.md");
    let text = std::fs::read_to_string(&changed).unwrap();
    std::fs::write(&changed, format!("{text}Keep it.\n")).unwrap();
    shell.click("Apply 2 changes");
    checked(&mut shell);
    shell.expect_words("1 change applied.");
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Undo apply", "the result is behind Recent actions");
    shell.expect_words("Splat skipped 1 change because the review is out of date. Check the current files before applying again.\nSpare Rod 03 · Campaign Package/Items/Spare Rod 03.md");
    assert_eq!(
        std::fs::read_to_string(&changed).unwrap(),
        format!("{text}Keep it.\n")
    );
    assert!(
        !active
            .path
            .join("Campaign Package/Items/Spare Rod 02.md")
            .exists()
    );
    shell.capture("campaign-content__20c-apply-left-one__1200x800");
    shell.screen_reader();
    for file in ["Spare Rod 00.md", "Spare Rod 01.md"] {
        let label = format!(
            "Apply Spare Rod 00 (item): remove; no current entry uses it · Campaign Package/Items/{file}"
        );
        shell.accessible("CheckBox", &label);
    }
    shell.click("Dismiss this message");
    let held = shell.update(|root, _, _| root.app.campaign_content.hold_apply(active_id(root)));
    shell.show_page(Page::Settings);
    assert!(!shell.close_window());
    held.vanish();
    assert!(!shell.idle_until_closed(std::time::Duration::from_secs(1)));
    assert_eq!(shell.page(), Page::Campaign);
    shell.expect_contains("campaign package check stopped");
    let held = shell.update(|root, _, _| root.app.campaign_content.hold_apply(active_id(root)));
    let blocked = shell.read_app(|app| app.blocked_switch());
    assert_eq!(blocked, Some("Wait until Apply has finished."));
    assert!(!shell.close_window());
    held.finish();
    assert!(shell.idle_until_closed(std::time::Duration::from_secs(1)));
}

fn active_id(root: &crate::gui::SplatRoot) -> uuid::Uuid {
    root.app.campaigns.active_campaign().expect("a campaign").id
}
#[test]
fn data_integrity() {
    use std::fs;
    let mut shell = Shell::new("data-integrity", Seed::Campaign);
    let campaign = shell.campaign();
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "A long meeting name");
    let folder = crate::sessions::folder(&campaign).unwrap();
    let note = crate::sessions::list_notes(&folder).remove(0);
    let copy = folder.join("Session 0.md");
    fs::copy(&note.path, &copy).unwrap();
    shell.update_app(|app| app.sessions.refresh());
    let separate = "Make Session 0.md a separate session";
    shell.expect_target(separate, "available after an outside change");
    shell.capture("data-integrity__02-session-copy__1200x800");
    shell.click(separate);
    shell.expect_contains("Session 0.md is now a separate session.");
    let undo = "Undo separating Session 0.md";
    shell.expect_target(undo, "available after an outside change");
    assert_eq!(crate::sessions::list_notes(&folder).len(), 2);
    shell.capture("data-integrity__03-session-copy-repaired__1200x800");
    shell.click(undo);
    assert_eq!(crate::sessions::list_notes(&folder)[0].path, note.path);
    fs::remove_file(&copy).unwrap();
    // The system refuses to list a folder: one below, then the session folder.
    let refuses = |shell: &mut Shell, folder: &std::path::Path, words: &str, name: &str| {
        use std::os::unix::fs::PermissionsExt;
        let mode = |mode| fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
        mode(0o300);
        shell.refresh_sessions();
        mode(0o755);
        shell.expect_contains(words);
        shell.capture(&format!("data-integrity__{name}__1200x800"));
        shell.refresh_sessions();
        assert!(!shell.has_text(|shown| shown.contains(words)));
    };
    let below = folder.join("Arc 1");
    fs::create_dir(&below).unwrap();
    let words = "The sessions in it are not in the list.";
    refuses(&mut shell, &below, words, "08-folder-not-read");
    fs::remove_dir(&below).unwrap();
    let words = "Session folder not readable";
    refuses(&mut shell, &folder, words, "09-session-folder-not-read");
    let runs = shell.read_app(|app| app.encounters.saved_runs());
    let run_folder = runs
        .iter()
        .next()
        .expect("a saved run")
        .path
        .parent()
        .unwrap()
        .to_owned();
    // Splat must list the old folder before it can offer to move or leave the fights.
    use std::os::unix::fs::PermissionsExt;
    let permissions = fs::metadata(&run_folder).unwrap().permissions();
    fs::set_permissions(&run_folder, fs::Permissions::from_mode(0o300)).unwrap();
    shell.click("id:nav-Encounters");
    shell.press("f5");
    let advice = "Restore permission to list this folder, then press F5.";
    let path = run_folder.display().to_string();
    shell.expect_contains(&path);
    shell.expect_contains(advice);
    shell.capture_step("data-integrity__10-runs-not-read");
    shell.click("Edit run folder");
    let next = campaign.path.join("Other fights");
    fs::create_dir(&next).unwrap();
    crate::hermetic::closed::next_folder(next);
    shell.click("Browse for run folder");
    shell.expect_contains(&path);
    shell.expect_contains(advice);
    shell.expect_no_target("Save without moving", "the old folder is unreadable");
    shell.press("ctrl-s");
    assert!(shell.read_app(|app| app.encounters.folder_unsaved(CombatFolder::Runs)));
    shell.capture_step("data-integrity__11-runs-blocked");
    fs::set_permissions(&run_folder, permissions).unwrap();
    shell.press("f5");
    shell.expect_unclipped("Save without moving");
    assert!(!shell.has_text(|text| text.contains(advice)));
    assert!(
        shell.read_app(|app| app.encounters.folder(CombatFolder::Runs) == Some("Other fights"))
    );
    shell.click("id:run-folder-discard");
    let moved = campaign.path.join("Moved runs");
    fs::rename(&run_folder, &moved).unwrap();
    shell.click("id:nav-Encounters");
    let active = campaign.clone();
    shell.update_app(move |app| app.encounters.read_runs_again(&active));
    shell.expect_contains("Splat cannot find the run folder ");
    assert!(!shell.has_target("Resume fight for Bridge Ambush"));
    shell.click("Edit run folder");
    assert!(shell.read(
        |root| root.app.page == Page::Campaign && root.app.campaign_tab() == CampaignTab::Link
    ));
    shell.expect_bounds("Save run folder", "with the run folder");
    let before = shell.read_app(|app| app.encounters.folder(CombatFolder::Runs).map(str::to_owned));
    shell.type_text(" x");
    assert_eq!(
        shell.read(|root| root
            .app
            .encounters
            .folder(CombatFolder::Runs)
            .map(str::to_owned)),
        before.map(|folder| format!("{folder} x"))
    );
    shell.click("id:run-folder-discard");
    fs::rename(&moved, &run_folder).unwrap();
    shell.click("id:nav-Encounters");
    let active = campaign.clone();
    shell.update_app(move |app| app.encounters.read_runs_again(&active));
    shell.expect_bounds(
        "Resume fight for Bridge Ambush",
        "the paused run's row and its Resume are back",
    );
    shell.click("Session");
    fs::rename(&folder, campaign.path.join("Moved sessions")).unwrap();
    shell.update_app(|app| app.sessions.refresh());
    shell.expect_contains("Session folder not found");
    shell.expect_contains("It may have been moved or renamed.");
    shell.expect_target("Edit session folder", "available after an outside change");
    assert!(!shell.has_target("New session"));
    assert!(!shell.has_text(|words| words.contains("1 session")));
    shell.capture("data-integrity__07-session-folder-gone__1200x800");
    shell.click("id:session-actions-button");
    let why = |shell: &mut Shell| {
        let texts = shell.texts().into_iter();
        let why = texts.filter(|(words, _)| words == "The session folder is not available.");
        why.count()
    };
    assert_eq!(why(&mut shell), 2, "a new session and Templates wait");
    shell.press("escape");
    assert_eq!(why(&mut shell), 0);
    shell.press("ctrl-n");
    assert_eq!(why(&mut shell), 1, "the key says the same");
    shell.click("Edit session folder");
    shell.expect_unclipped("Session folder");
    let before = shell.read_app(|app| app.sessions.typed_folder().to_owned());
    shell.type_text(" x");
    assert_eq!(
        shell.read_app(|app| app.sessions.typed_folder().to_owned()),
        format!("{before} x")
    );
    crate::hermetic::closed::next_folder(campaign.path.join("Moved sessions"));
    shell.click("Browse for session folder");
    assert_eq!(
        shell.read_app(|app| app.sessions.typed_folder().to_owned()),
        "Moved sessions"
    );
    shell.expect_unclipped("Save session folder");
    shell.click("id:session-folder-discard");
    assert_eq!(
        shell.read_app(|app| app.sessions.typed_folder().to_owned()),
        before
    );
    // Browse again and save the new location, with no move from the missing path.
    let moved = campaign.path.join("Moved sessions");
    crate::hermetic::closed::next_folder(moved.clone());
    shell.click("Browse for session folder");
    shell.click("Save session folder");
    assert_eq!(
        crate::sessions::folder_setting(&campaign).unwrap(),
        "Moved sessions"
    );
    assert!(!folder.exists() && moved.is_dir());
    assert!(shell.read_app(|app| !app.sessions.folder_unsaved()));
    assert!(shell.read_app(|app| app.sessions.note_folder() == Some(moved.as_path())));
    assert!(shell.read_app(
        |app| app.timeline.path().and_then(std::path::Path::parent) == Some(moved.as_path())
    ));
    assert!(shell.read_app(|app| app.sessions.gv_selected() == Some(note.id)));
    shell.click("Session");
    shell.expect_contains("A long meeting name");

    // Even with a clean draft, a running fight locks the destination.
    crate::gui::pages::run::tests_open::open_saved(&mut shell, crate::fixtures::RUN);
    shell.show_page(Page::Sessions);
    fs::rename(&moved, &folder).unwrap();
    shell.refresh_sessions();
    assert!(!shell.read_app(|app| app.sessions.busy_with_edit()));
    shell.expect_no_target("Edit session folder", "the fight locks Campaign settings");
    shell.expect_unclipped("View session folder settings");
    shell.capture_step("data-integrity__12-view-session-folder");
    shell.click("View session folder settings");
    shell.expect_contains("Pause the fight to change the folder");
    shell.expect_unclipped("Session folder");
    assert!(
        !shell
            .focused_names()
            .iter()
            .any(|name| name == "Session folder")
    );
}
#[test]
fn repair_an_npc_at_its_missing_stat_block_in_library() {
    use std::fs;
    let mut shell = Shell::new("campaign-npc-repair", Seed::Campaign);
    let campaign = shell.campaign();
    let source = "Notes/Captain Varra.md";
    let path = campaign.path.join(source);
    let creature =
        splat::content::Entry::parse(source, &fs::read_to_string(&path).unwrap()).unwrap();
    let npc = crate::world::make_npc_note(&campaign, None, &creature).unwrap();
    let note = campaign.path.join(&npc.relative);
    let text = fs::read_to_string(&note).unwrap();
    let line = text
        .lines()
        .position(|s| s.starts_with("splat_stat_block:"))
        .unwrap()
        + 1;
    shell.click("Campaign");
    shell.expect_campaign_content();
    fs::rename(&path, shell.home().join("Moved creature.md")).unwrap();
    shell.focus_window_again();
    shell.expect_index();
    shell.expect_campaign_content();
    shell.click("1 content issue to repair");
    shell.click_starting("Repair Captain Varra in Library");
    shell.settle();
    assert_eq!(shell.page(), Page::Library);
    assert_eq!(shell.read_app(|app| app.library.open_id()), Some(npc.id));
    assert_eq!(
        shell.read_app(|app| app.library.open_file()),
        Some(note.clone())
    );
    assert_eq!(shell.library_draft(), text);
    shell.expect_unclipped("Markdown editor");
    let go = format!("Go to line {line}");
    shell.expect_unclipped(&go);
    shell.expect_contains("Replace the stat block link");
    shell.capture_step("campaign-npc-repair__stat-block");
    // The caret is at the broken property. Keep the original link as a comment.
    shell.type_text("# ");
    let fixed = text.replacen("splat_stat_block:", "# splat_stat_block:", 1);
    assert_eq!(shell.library_draft(), fixed);
    shell.expect_no_target(&go, "the draft no longer refers to the missing creature");
    shell.click("id:library-save");
    assert_eq!(fs::read_to_string(note).unwrap(), fixed);
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.expect_no_target(
        "1 content issue to repair",
        "the NPC no longer needs a creature",
    );
}

#[test]
fn list_formats_campaign() {
    use std::fs;
    let shell = &mut Shell::new("list-campaign", Seed::ListFormats);
    let cultist = crate::fixtures::module_entry_id("ember_cultist");
    let mut document = crate::content_workspace::CampaignDocument::load(&shell.campaign()).unwrap();
    let guides = ["north", "south"].map(|folder| {
            let package = crate::library::create_module(&shell.home().join(folder), "Book", folder)
                .unwrap();
            let id = crate::hermetic::new_uuid();
            let text = splat::content::formats::fixture(
                "Guide.md",
                &format!(
                    "splat_id: {id}\nsplat_kind: rule\nsplat_name: Guide\nsplat_rule: {{}}\nsplat_requires:\n- id: {cultist}\n"
                ),
                "",
            )
            .unwrap();
            fs::write(package.path.join("Guide.md"), text).unwrap();
            document.selections.push(crate::content_workspace::PackageSelection::all(
                Some(package.name.clone()),
                package.id,
            ));
            shell.update_app(|app| app.campaigns.register_module(package).unwrap());
            (folder, id)
        });
    document.save().unwrap();
    let path = shell.campaign().path.join("Campaign.md");
    let before = fs::read_to_string(&path).unwrap();
    let module = shell.read_app(|app| app.campaigns.modules()[0].id);
    let task = before
        .lines()
        .find(|l| l.ends_with(&format!(" ^{module}")))
        .unwrap();
    let after = before.replace(task, &task.replacen("[x]", "[ ]", 1));
    fs::write(&path, &after).unwrap();
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.focus_window_again();
    shell.expect_campaign_content();
    assert!(shell.has_target("Use Ashen Marches"));
    expect_mixed_package(shell);
    assert_eq!(fs::read_to_string(&path).unwrap(), after);
    shell.expect_unclipped("1 content issue to repair");
    shell.click("1 content issue to repair");
    let repair = shell.expect_unclipped("Repair Lost Patrol in Library · line 13");
    let heading = shell.expect_unclipped("1 content issue to repair");
    assert!(heading.bottom() <= repair.top(), "{heading:?} {repair:?}");
    let extra = after.replacen(
        "## Packages",
        &format!(
            "## Packages\n\n- [x] Missing ^{}",
            crate::hermetic::new_uuid()
        ),
        1,
    );
    fs::write(&path, extra).unwrap();
    shell.focus_window_again();
    shell.expect_campaign_content();
    shell.expect_unclipped("Remove from this campaign");
    shell.expect_contains("Lost Patrol needs entries that Splat cannot find.");
    for stage in ["missing", "removed"] {
        shell.click("Repair Lost Patrol in Library · line 13");
        assert!(shell.has_text(|s| s.starts_with("Line 13:") && s.contains("Replace the link")));
        shell.click("Campaign");
        shell.expect_campaign_content();
        if stage == "missing" {
            shell.click("Remove from this campaign");
            shell.expect_campaign_content();
        }
    }
    shell.click_through(&["Recent actions", "Undo remove Missing"]);
    shell.expect_campaign_content();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("- [x] Missing ^")
    );
    fs::write(&path, &after).unwrap();
    shell.focus_window_again();
    shell.expect_campaign_content();
    let damaged = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
    fs::write(&path, damaged).unwrap();
    shell.focus_window_again();
    shell.expect_campaign_content();
    shell.expect_contains("Campaign.md: Line 3 opens a list with [ that never closes.");
    shell.expect_unclipped("Repair Campaign.md in Library");
    shell.capture("campaign-content__21-broken-manifest__1200x800");
    shell.click("Repair Campaign.md in Library");
    crate::gui::pages::library::tests::loaded(shell);
    assert_eq!(
        shell.read_app(|app| app.library.open_file()),
        Some(path.clone())
    );
    assert_eq!(shell.library_draft(), damaged);
    shell.expect_contains(
        "Line 3 opens a list with [ that never closes. Use the original ID without brackets.",
    );
    fs::write(&path, &after).unwrap();
    shell.click("Campaign");
    shell.click("Try again");
    shell.expect_campaign_content();
    let broken = shell.campaign().path.join("Broken.md");
    fs::write(&broken, "---\nsplat_schema: 2\nsplat_id: [\n---\n").unwrap();
    shell.focus_window_again();
    shell.expect_campaign_content();
    shell.expect_unclipped("Repair Broken.md in Library");
    shell.expect_unclipped("Repair Lost Patrol in Library · line 13");
    fs::remove_file(broken).unwrap();
    let flagged = after.replacen(
        "| --- | --- |\n",
        "| --- | --- |\n| Combat initiative | Imaginary initiative %% splat rule=dnd2024:rules/combat_initiative id=00000000-0000-0000-0000-000000000002 %% |\n",
        1,
    );
    fs::write(&path, &flagged).unwrap();
    shell.focus_window_again();
    shell.expect_campaign_content();
    assert!(shell.has_target("Choose in Rules and runs"));
    shell.click("Choose in Rules and runs");
    assert!(shell.has_target("Roll NPC initiative"));
    assert_eq!(fs::read_to_string(&path).unwrap(), flagged);
    shell.click_through(&["Roll NPC initiative", "Individually", "Save run settings"]);
    let repaired = fs::read_to_string(&path).unwrap();
    assert!(!repaired.contains("Imaginary initiative"));
    assert!(repaired.contains(&task.replacen("[x]", "[ ]", 1)));
    let wolf = shell.read_app(|app| {
        app.campaigns.modules()[0]
            .path
            .join("Creatures/Cinder Wolf.md")
    });
    fs::rename(&wolf, wolf.with_extension("aside")).unwrap();
    fs::write(&path, &flagged).unwrap();
    shell.click("Packages");
    shell.focus_window_again();
    shell.expect_campaign_content();
    shell.press("ctrl-k");
    shell.click_starting("Included automatically");
    shell.replace_in("Find a needed entry", "Ember Cultist");
    shell.press("down shift-f10");
    let users = shell.read_app(|app| app.campaign_content.needed_users(cultist));
    assert!(users.len() > 1);
    let (last, name) = users.last().unwrap();
    let action = format!("Open {name}");
    shell.expect_unclipped(Query::menu(&action));
    shell.click(Query::menu(&action));
    shell.expect_index();
    assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(*last));
    for (folder, user) in guides {
        shell.click("Find a needed entry");
        shell.press("down shift-f10");
        let action = format!("Open Book · {folder} · Guide · Guide.md");
        shell.expect_unclipped(Query::menu(&action));
        shell.click(Query::menu(&action));
        shell.expect_index();
        assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(user));
        // Lookup keeps the source in the fixed heading and the kind below.
        let pane = ("lookup-entry", user.as_u128() as u64);
        shell.expect_text(Query::under(pane, "Guide"));
        shell.expect_text(Query::under(pane, &format!("Book · {folder}")));
        shell.expect_text(Query::under(pane, "Rule"));
    }
    shell.click("Clear package search");
    shell.expect_unclipped("3 content issues to repair · 1 affected encounter");
    shell.expect_unclipped("Open Bridge Ambush");
    let file = shell.read_app(|app| {
        app.campaigns.modules()[0]
            .path
            .join("Creatures/Ember Cultist.md")
    });
    fs::rename(&file, file.with_extension("aside")).unwrap();
    shell.focus_window_again();
    shell.expect_campaign_content();
    let issues = shell.update_app(|app| app.campaign_content.issues(&app.campaigns).unwrap());
    let repairs = issues.rows.iter().flat_map(|issue| &issue.repairs);
    let labels: Vec<_> = repairs.map(|(label, _)| label).collect();
    for folder in ["north", "south"] {
        assert!(labels.iter().any(|label| label.starts_with(&format!(
            "Repair Book · {folder} · Guide · Guide.md in Library"
        ))));
    }
}

#[test]
fn another_campaign_opens_its_packages_with_all_kinds() {
    let mut shell = campaign("campaign-package-kind");
    shell.expect_campaign_content();
    shell.click_starting("Creatures ");
    let kind = shell.read_app(|app| app.campaign_content.kind);
    assert_eq!(kind, crate::library::Section::Creatures);
    let first = shell.campaign().id;
    let other = shell.read_app(|app| {
        let mut all = app.campaigns.all().iter();
        all.find(|campaign| campaign.id != first).unwrap().id
    });
    shell.update_and_notify(|root| root.app.campaigns.choose(Some(other)));
    assert_eq!(shell.campaign().id, other);
    shell.expect_campaign_content();
    assert!(shell.read_app(|app| app.campaign_content.ready()));
    let kind = shell.read_app(|app| app.campaign_content.kind);
    assert_eq!(
        kind,
        crate::library::Section::All,
        "the packages of another campaign show all their entries"
    );
}
