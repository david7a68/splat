//! Campaign: screenshots of its tabs (scenarios `campaign-content`, `signed-in` step 15), and the
//! Link and folder tab's flows (Edit details from the folder block; the session folder's draft).
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::CombatFolder;
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell};
use crate::gui::theme::{Type, TypeFace};
use crate::{CampaignTab, Page};

fn campaign(name: &str) -> Shell {
    let mut shell = Shell::new(name, Seed::Campaign);
    shell.click("Campaign");
    assert_eq!(shell.page(), Page::Campaign);
    shell
}

fn save_label(shell: &mut Shell, button: &str) {
    let bounds = shell.expect_bounds(button, "the Save button that owns Ctrl+S");
    let keys: Vec<_> = shell
        .texts()
        .into_iter()
        .filter(|(text, _)| text == "Ctrl+S")
        .collect();
    assert_eq!(keys.len(), 1, "one Save button owns the key: {keys:?}");
    assert!(
        bounds.contains(&keys[0].1.center()),
        "{button} shows the key"
    );
}

/// Link and folder: its blocks; Edit details opens the details form with the campaign's words;
/// an edit of the session folder makes a draft that Discard ends.
#[test]
fn link_and_folder() {
    let mut shell = campaign("campaign-link");
    shell.click("Link and folder");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Link));
    run_settings_read(&mut shell);
    let session = shell.expect_unclipped("Save session folder");
    for button in [
        "Save run folder",
        "Save encounter folder",
        "Save group folder",
    ] {
        assert_eq!(
            session.size.width,
            shell.expect_unclipped(button).size.width
        );
    }
    let details = shell.expect_unclipped("Technical details");
    assert!(details.top() >= session.bottom());
    shell.capture("campaign-link__01-link-and-folder__1200x800");
    // The tab is the campaign's for the session: another campaign opens on its own (Packages
    // first, then the one the DM chose there), and this one comes back on Link and folder.
    let first = shell.read_app(|app| app.campaigns.active_id().expect("a campaign"));
    let (other, other_name) = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|campaign| campaign.id != first)
            .map(|c| (c.id, c.name.clone()))
            .expect("a second campaign")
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
    // An edit of a different campaign belongs to Settings.
    shell.click("id:nav-settings");
    let edit_other = format!("id:campaign-edit-{other}");
    shell.click(&edit_other);
    shell.replace_in(&format!("id:campaign_name-{other}"), "Leave this draft");
    shell.click("Campaign");
    let details_shown = shell.has_target("Save details");
    shell.press("ctrl-s");
    let saved_other = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.id == other)
            .unwrap()
            .name
            .clone()
    });
    assert_eq!(
        (details_shown, saved_other),
        (false, other_name),
        "Link and folder must neither show nor save the other campaign's draft"
    );
    shell.click("id:link-edit-details");
    assert_eq!(
        shell.read_app(|app| app.campaigns.editing()),
        Some(active.id)
    );
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
        active.name
    );
    shell.capture("campaign-link__02-edit-details__1200x800");
    let save = shell.expect_bounds("Save details", "the details form opened");
    assert!(
        save.bottom() <= shell.size().height && shell.bounds("id:link-edit-details").is_none(),
        "show the whole form and prevent Edit details from resetting it"
    );
    let saved = shell.read_app(|app| app.sessions.folder_text().to_owned());
    shell.block_campaign_drafts();
    shell.type_in("id:session_folder", " more");
    assert!(
        shell.read(|root| root.app.blocked_switch().is_some()),
        "the session folder alone holds the campaign open"
    );
    assert_eq!(
        shell.read_app(|app| app.sessions.folder_text().to_owned()),
        format!("{saved} more")
    );
    shell.click("Discard");
    assert!(shell.read(|root| root.app.blocked_switch().is_none()));
    assert_eq!(
        shell.read_app(|app| app.sessions.folder_text().to_owned()),
        saved
    );
    // The open, unchanged details form does not take Ctrl+S from the folder the DM edits: the
    // folder's Save shows the key, and the key leaves the details form open.
    shell.type_in("id:session_folder", " more");
    // The folder is a registered form: the rail names its draft, closing asks first, and Keep
    // editing comes back to this tab from another.
    assert!(shell.shows_text("Session folder draft"));
    shell.click("Packages");
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    let line = format!(
        "The session folder for {} has unsaved changes.",
        active.name
    );
    assert!(shell.texts().iter().any(|(text, _)| *text == line));
    shell.click("Keep editing");
    assert!(shell.read_app(|app| app.campaign_tab() == crate::CampaignTab::Link));
    use crate::gui::pages::settings::campaign_list::campaign_save;
    assert!(
        shell.read(|root| campaign_save(root) == Some(crate::SettingsForm::SessionFolder)),
        "the folder owns Ctrl+S, and only its Save shows the key"
    );
    shell.press("ctrl-s");
    assert_eq!(
        shell.read_app(|app| app.campaigns.editing()),
        Some(active.id),
        "Ctrl+S did not press the unchanged details form's Save"
    );
    shell.expect_no_target("id:session-folder-discard", "Ctrl+S saved the folder");
    assert_eq!(
        shell.read_app(|app| app.sessions.folder_text().to_owned()),
        format!("{saved} more")
    );
    // A moved campaign folder: Packages offers to choose where it is now, first. The choice
    // opens the details form here with that folder, and Ctrl+S saves it (the tab's save while
    // the form is open).
    let moved = active.path.with_file_name(format!("{} moved", active.name));
    std::fs::rename(&active.path, &moved).unwrap();
    shell.click("Packages");
    shell.expect_campaign_content();
    assert!(shell.shows_text("The campaign folder is missing."));
    assert!(shell.shows_text(&active.path.display().to_string()));
    assert!(!shell.has_text(|text| text.contains("moved or deleted outside Splat")));
    let choose = shell.expect_bounds("Choose the new folder…", "the first choice");
    let create = shell.expect_bounds("Create campaign folder", "the second");
    assert!(choose.left() < create.left(), "{choose:?} {create:?}");
    shell.capture("campaign-link__03-folder-missing__1200x800");
    crate::hermetic::closed::next_folder(moved.clone());
    shell.click("Choose the new folder…");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Link));
    assert_eq!(
        shell.read_app(|app| app.campaigns.form_words().1.to_owned()),
        moved.to_string_lossy()
    );
    shell.press("ctrl-s");
    assert_eq!(
        shell.read_app(|app| app.campaigns.active_campaign().map(|c| c.path)),
        Some(moved.canonicalize().unwrap())
    );
    // Offline, the link's help leads to the account in Settings (iter1-C).
    shell.click("id:link-open-settings");
    assert_eq!(shell.page(), Page::Settings);
    shell.click(&edit_other);
    assert_eq!(
        shell.read_app(|app| (
            app.campaigns.editing(),
            app.campaigns.form_words().0.to_owned()
        )),
        (Some(other), "Leave this draft".to_owned()),
        "saving the active campaign kept the other campaign's details"
    );
}

fn expect_mixed_package(shell: &mut Shell) {
    shell.screen_reader();
    let choice = shell.accessible("CheckBox", "Use Ashen Marches");
    assert_eq!(choice["toggled"], "Mixed");
    assert!(
        choice["description"]
            .as_str()
            .is_some_and(|words| words.contains(" of ")
                && words.contains("Choose the whole package, including future additions."))
    );
}

/// Packages: the list and the chosen package; a box changes the choices (Unsaved), and Discard
/// brings Campaign.md's choices back with an Undo in the footer.
#[test]
fn packages_choose_and_discard() {
    let mut shell = campaign("campaign-content");
    shell.block_campaign_drafts();
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Packages));
    shell.expect_campaign_content();
    // The definition belongs where a package is added. Leave the space here for entries.
    let definition = crate::library::presentation::PACKAGE_MEANS;
    let repeated = shell.shows_text(definition);
    // A selection draft waits while the DM adds a package, and is there on the way back.
    let first = shell.read_app(|app| app.campaign_content.package_rows(&app.campaigns)[0].id);
    shell.click(&format!("id:content-use-{first}"));
    shell.expect_unclipped("Package selections draft");
    shell.click("Add package…");
    assert_eq!(shell.page(), Page::Library);
    assert!(
        shell.read_app(|app| app.library.forms().0),
        "Manage packages is open"
    );
    assert!(
        !repeated && shell.shows_text(definition),
        "only Manage packages needs the definition when the source list has packages"
    );
    shell.type_text("pending-folder");
    shell.settle();
    shell.update_app(|app| {
        assert_eq!(
            app.library.package_form_view(&app.campaigns).path,
            "pending-folder"
        );
        app.library.set_package_path("");
    });
    let parent = shell.home().join("pending-choices");
    let before = std::fs::read(shell.campaign().path.join("Campaign.md")).unwrap();
    shell.update_app(move |app| {
        app.library.set_package_name("Pending choices");
        app.library
            .set_package_folder(&parent.to_string_lossy(), &app.campaigns);
        let form = app.library.package_form_view(&app.campaigns);
        assert_eq!(
            form.creation.reason(),
            Some("Save or discard your changes in Campaign → Packages first.")
        );
        app.library.create_package(&mut app.campaigns);
        assert!(!parent.exists());
        app.library.toggle_package_used();
        assert!(
            app.library
                .package_form_view(&app.campaigns)
                .creation
                .reason()
                .is_none()
        );
        app.library.discard_package(&app.campaigns);
    });
    assert_eq!(
        std::fs::read(shell.campaign().path.join("Campaign.md")).unwrap(),
        before
    );
    shell.click("Campaign");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Packages));
    assert!(
        shell.read_app(|app| app.campaign_content.dirty()),
        "the selection draft is still there"
    );
    shell.click("id:content-discard");
    assert!(shell.read_app(|app| !app.campaign_content.dirty()));
    // The package list's splitter (`kit::EdgeColumn`): a drag moves its edge and the width is saved
    // under its id; a new start draws it there; Home gives the natural width back.
    let saved =
        |shell: &mut Shell| shell.read(|root| root.app.ui_store.saved_width("campaign_modules"));
    let splitter = "Resize campaign packages column";
    let edge = shell.expect_bounds(splitter, "the package list's splitter");
    // Hold the splitter near its top.
    let natural = edge.center().x;
    let needed = shell.expect_bounds("id:content-needed", "Included automatically");
    assert!(
        needed.right() <= edge.left(),
        "the list's rows end clear of the splitter: {needed:?} {edge:?}"
    );
    let at = gpui::point(natural, edge.top() + gpui::px(40.0));
    shell.drag(at, gpui::point(natural + gpui::px(60.0), at.y));
    let dragged = saved(&mut shell).expect("the dragged width is saved");
    assert_eq!(dragged, 236.0 + 60.0, "the edge followed the drag");
    {
        // A new start of the app on the same files: its settings and the ui state the first
        // window wrote to disk, read as the app's start reads them (`World::app`).
        let settings = shell
            .home()
            .join("campaign-content")
            .join("settings")
            .join("settings.json");
        assert!(
            settings.with_file_name("ui-state.json").exists(),
            "the first window wrote its ui state"
        );
        let app = crate::Splat {
            campaigns: crate::campaigns::Campaigns::open_at(settings.clone()),
            ui_store: crate::ui_state::Store::at(settings.with_file_name("ui-state.json")),
            ..Default::default()
        };
        let mut restarted = Shell::over(
            app,
            tempfile::tempdir().expect("a test folder"),
            gpui::size(gpui::px(1200.0), gpui::px(800.0)),
        );
        restarted.click("Campaign");
        restarted.expect_campaign_content();
        let edge = restarted
            .bounds(splitter)
            .expect("the splitter after a start");
        assert_eq!(
            edge.center().x,
            natural + gpui::px(60.0),
            "a new start draws the width saved on disk"
        );
    }
    let edge = shell.expect_bounds(splitter, "the package list's splitter");
    shell.click_at(gpui::point(edge.center().x, edge.top() + gpui::px(40.0)));
    shell.press("home");
    assert_eq!(saved(&mut shell), None, "Home forgets the dragged width");
    let edge = shell.expect_bounds(splitter, "the package list's splitter");
    assert_eq!(
        edge.center().x,
        natural,
        "Home gives the natural width back"
    );
    // The scenario's steps: the built-in package, Included automatically, then Ashen Marches,
    // where one entry is left out; choosing it changes that package only.
    let row = |start: &str| {
        crate::gui::kit::probe::unique_name(|name| name.starts_with(start))
            .unwrap_or_else(|| panic!("no row starts with {start:?}"))
    };
    let builtin = row("D&D 2024 · SRD");
    shell.click(&builtin);
    assert!(
        shell.read_app(|app| app
            .campaign_content
            .package_rows(&app.campaigns)
            .iter()
            .any(|row| row.selected && row.name.starts_with("D&D 2024"))),
        "the built-in package's choices show"
    );
    // Review 2 P3: the built-in package's thousands of entries are filtered and sorted once,
    // not on each frame; the list builds only the rows it shows.
    let sorts = || crate::campaign_content::view::ENTRY_SORTS.get();
    // #979: the affected encounters and each package's counts are kept with the snapshot, so a
    // quiet frame reads no catalogue entry either.
    let catalogue = || crate::campaign_content::view::CATALOGUE_READ.get();
    let before = (sorts(), catalogue());
    shell.frame_cost(5);
    assert_eq!(sorts(), before.0, "a quiet frame sorts no entries");
    assert_eq!(
        catalogue(),
        before.1,
        "a quiet frame reads no catalogue entry"
    );
    shell.capture("campaign-content__01-packages-tab__1200x800");
    shell.type_in("Find an entry in this package", "zzzznotfound");
    assert!(shell.shows_text(&crate::design::no_matches("entries")));
    shell.click(&builtin);
    assert!(shell.shows_text(&crate::design::no_matches("entries")));
    shell.click(&row("Included automatically"));
    assert!(shell.read_app(|app| app.campaign_content.needed_shown()));
    assert!(shell.shows_text(&crate::design::no_matches("entries")));
    shell.click("Find a needed entry");
    shell.press("ctrl-a backspace");
    shell.capture("campaign-content__02-required-dependencies__1200x800");
    // #979: the needed list is one Tab stop with one active row. Down in the search makes the
    // first row active; Tab moves to the list, End brings the last row into view, and Enter
    // opens it in Lookup.
    let (last, count) = shell.update_app(|app| {
        let content = &mut app.campaign_content;
        let found = content.needed_found();
        let row = content.needed_row(&found, found.len() - 1).expect("a row");
        (row, found.len())
    });
    assert!(
        count > 14,
        "more needed entries than the list shows: {count}"
    );
    let last_row = format!("{} · {}", last.name, last.detail);
    shell.expect_no_target(&last_row, "the last row is out of view");
    shell.click("Find a needed entry");
    shell.press("down tab end");
    let (list, shown) = (
        shell.expect_bounds("Needed entries", "the list"),
        shell
            .bounds(&last_row)
            .expect("End brings the last row into view"),
    );
    assert!(
        shown.top() >= list.top() && shown.bottom() <= list.bottom(),
        "the last row is whole in view: {shown:?} {list:?}"
    );
    shell.capture("campaign-content__02b-needed-last-row__1200x800");
    shell.expect_index();
    shell.press("enter");
    shell.expect_index();
    assert_eq!(
        shell.read_app(|app| app.lookup.current_id()),
        Some(last.id),
        "Enter in the list opens its active row"
    );
    shell.press("escape");
    shell.click(&row("Ashen Marches · "));
    shell.expect_bounds("Use Ash Wraith", "Ashen Marches lists its entries");
    expect_mixed_package(&mut shell);
    shell.capture("campaign-content__03-packages-partial-selection__1200x800");
    let live = shell.read_app(|app| app.campaign_content.context());
    let rows = shell.read_app(|app| app.campaign_content.package_rows(&app.campaigns));
    let (builtin_row, marches) = (
        rows.iter()
            .position(|row| row.name.starts_with("D&D 2024"))
            .expect("the built-in package"),
        rows.iter()
            .position(|row| row.name == "Ashen Marches")
            .expect("the fixture's package"),
    );
    let checked = rows[builtin_row].checked;
    // The search limits the rows. Both bulk actions still name the package they change.
    shell.type_in("Find an entry in this package", "Wraith");
    assert!(shell.has_text(|s| s.starts_with("1 of ") && s.ends_with(" match")));
    shell.click("Choose whole package");
    assert!(shell.shows_text("Whole package, including future additions"));
    shell.click("Use Ash Wraith");
    shell.click("Undo change to Ashen Marches");
    assert!(shell.shows_text("Whole package, including future additions"));
    shell.click("id:content-discard");
    shell.click("Choose whole package");
    let other = format!("id:content-use-{}", rows[builtin_row].id);
    shell.click(&other);
    shell.click("1 older result");
    shell.click("Undo use Ashen Marches");
    expect_mixed_package(&mut shell);
    assert_ne!(
        shell
            .read_app(|app| app.campaign_content.package_rows(&app.campaigns)[builtin_row].checked),
        checked
    );
    shell.click("id:content-discard");
    shell.click("Clear whole package");
    assert!(shell.shows_text("Required entries only"));
    assert!(!shell.shows_text("Not used"));
    let required = shell.read_app(|app| app.campaign_content.package_rows(&app.campaigns));
    assert_eq!(required[marches].detail, "0 of 6 chosen · 3 required");
    shell.click("Undo clear Ashen Marches");
    expect_mixed_package(&mut shell);
    shell.press("escape");
    shell.click("Find an entry in this package");
    // The filled search also has a Clear button in the Tab order.
    shell.press("down tab tab space");
    assert!(shell.read_app(|app| app.campaign_content.selections_changed()));
    let ash = crate::fixtures::module_entry_id("ash_wraith");
    shell.click("Ash Wraith");
    shell.expect_index();
    assert!(
        shell.lookup_open()
            && shell.read_app(|app| app.campaign_content.selections_changed()
                && app.lookup.current_id() == Some(ash)),
        "a plain press on the name inspects the entry without changing its box"
    );
    shell.press("escape");
    shell.click("Use Ash Wraith");
    assert!(!shell.read_app(|app| app.campaign_content.selections_changed()));
    shell.click("Find an entry in this package");
    shell.press("down enter");
    shell.expect_index();
    assert!(
        shell.lookup_open()
            && shell.read_app(|app| !app.campaign_content.selections_changed()
                && app.lookup.current_id() == Some(ash)),
        "Enter in package search inspects Ash Wraith without choosing it"
    );
    shell.press("escape");
    shell.click("Find an entry in this package");
    shell.press("ctrl-a backspace");
    shell.click("Use Ash Wraith");
    let now = shell.read_app(|app| app.campaign_content.package_rows(&app.campaigns));
    assert_eq!(
        now[builtin_row].checked, checked,
        "the built-in package keeps its choice"
    );
    assert!(
        now[marches].indeterminate && !now[marches].checked,
        "current entries do not include future additions"
    );
    assert!(shell.read_app(|app| app.campaign_content.selections_changed()));
    assert_eq!(now[marches].detail, "5 of 6 chosen · 1 required");
    assert!(shell.shows_text("Current choices only"));
    assert!(shell.has_text(|line| line.contains("package entries after saving")));
    shell.capture("campaign-content__04-selection-changed__1200x800");
    let (id, checked) = (rows[0].id, rows[0].checked);
    shell.click("id:content-discard");
    assert!(!shell.read_app(|app| app.campaign_content.selections_changed()));
    let after = shell.read_app(|app| app.campaign_content.package_rows(&app.campaigns));
    assert_eq!(
        after[0].checked, checked,
        "Discard brings the saved choice back"
    );
    assert_eq!(shell.read_app(|app| app.campaign_content.context()), live);
    // Ctrl+S saves the changed choices (issue #513).
    shell.click(&format!("id:content-use-{id}"));
    assert!(shell.read_app(|app| app.campaign_content.selections_changed()));
    save_label(&mut shell, "Save selections");
    shell.press("ctrl-s");
    assert!(!shell.read_app(|app| app.campaign_content.selections_changed()));
    let saved = shell.read_app(|app| app.campaign_content.package_rows(&app.campaigns));
    assert_eq!(saved[0].checked, !checked, "Ctrl+S saved the choice");
    // The packages column is a key list (`kit::Keys`): End goes to `Included automatically` and
    // Enter shows it; a package's menu (Shift+F10) uses it or stops, as its box does.
    shell.click(&row("Ashen Marches · "));
    shell.press("end enter");
    assert!(
        shell.read(|root| root.app.campaign_content.needed_shown()),
        "End and Enter show Included automatically"
    );
    shell.click(&row("Ashen Marches · "));
    let used = |shell: &mut Shell| {
        shell.read_app(|app| app.campaign_content.package_rows(&app.campaigns)[marches].checked)
    };
    let before = used(&mut shell);
    shell.press("shift-f10");
    shell.click(Query::menu(if before {
        "Stop using Ashen Marches"
    } else {
        "Use Ashen Marches"
    }));
    assert_eq!(
        used(&mut shell),
        !before,
        "the row's menu uses the package or stops"
    );
    // The package's entries are a key list too: a right-click opens the row's menu, which opens
    // the entry in Lookup.
    let wraith = shell.update(|root, _, _| {
        let content = &mut root.app.campaign_content;
        content
            .entry_ids()
            .iter()
            .copied()
            .find(|&id| {
                content
                    .entry_row(id)
                    .is_some_and(|row| row.name == "Ash Wraith")
            })
            .expect("Ash Wraith in the list")
    });
    shell.right_click("Use Ash Wraith");
    shell.click("Open in Lookup");
    shell.expect_index();
    assert_eq!(
        shell.read(|root| root.app.lookup.current_id()),
        Some(wraith),
        "the entry's menu opens it in Lookup"
    );
    shell.press("escape");
    shell.click("id:content-discard");
    // A Campaign.md flag (a rule choice that is not a rule) opens the issue list as it comes,
    // with its way to fix it.
    let manifest = shell.read_app(|app| {
        app.campaigns
            .active_campaign()
            .expect("a campaign")
            .path
            .join("Campaign.md")
    });
    let text = std::fs::read_to_string(&manifest).unwrap();
    let flagged = text.replacen(
        "| --- | --- |\n",
        "| --- | --- |\n| Combat initiative | Imaginary initiative %% splat rule=dnd2024:rules/combat_initiative id=00000000-0000-0000-0000-000000000002 %% |\n",
        1,
    );
    assert!(shell.bounds("Choose in Rules and runs").is_none());
    std::fs::write(&manifest, flagged).unwrap();
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    shell.expect_bounds(
        "Choose in Rules and runs",
        "the issue list opened with the flag",
    );
    // Review finding 6: the DM closes the flagged list; a second flag (a new count) keeps it
    // closed while Campaign.md has flags.
    let heading = shell.update_app(|app| {
        let active = app.campaigns.active_campaign().expect("a campaign");
        app.campaign_content
            .issues(&active)
            .expect("the issues")
            .heading
    });
    shell.click(&heading);
    shell.expect_no_target("Choose in Rules and runs", "closed");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replacen(
            "| Combat initiative |",
            "| Flanking | Imaginary flanking %% splat rule=dnd2024:rules/flanking id=00000000-0000-0000-0000-000000000003 %% |\n| Combat initiative |",
            1,
        ),
    )
    .unwrap();
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    let now = shell.update_app(|app| {
        let active = app.campaigns.active_campaign().expect("a campaign");
        app.campaign_content
            .issues(&active)
            .map(|issues| (issues.heading, issues.flags.len()))
    });
    assert!(
        now.as_ref()
            .is_some_and(|(words, flags)| *words != heading && *flags == 2),
        "a second flag changes the heading: {now:?}"
    );
    shell.expect_no_target("Choose in Rules and runs", "the list stays closed");
    // Re-check 3, finding 2: each value of flag presence keeps its own setting. Two files of
    // the package claim one entry: an error that stays throughout.
    let package = shell.read_app(|app| {
        app.campaigns
            .modules()
            .iter()
            .find(|module| module.name == "Ashen Marches")
            .map(|module| module.path.clone())
            .expect("the package")
    });
    std::fs::copy(
        package.join("Rules/Ash Exposure.md"),
        package.join("Rules/Ash Exposure copy.md"),
    )
    .unwrap();
    let flagless: String = std::fs::read_to_string(&manifest)
        .unwrap()
        .lines()
        .filter(|line| !line.contains("Imaginary"))
        .map(|line| format!("{line}\n"))
        .collect();
    let issues = |shell: &mut Shell| {
        shell.update_app(|app| {
            let active = app.campaigns.active_campaign().expect("a campaign");
            app.campaign_content
                .issues(&active)
                .map(|issues| (issues.heading, issues.errors, issues.flags.len()))
                .expect("the issues")
        })
    };
    let error_seen =
        |shell: &mut Shell, error: &str| shell.texts().iter().any(|(text, _)| text == error);
    std::fs::write(&manifest, &flagless).unwrap();
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    let (heading, errors, flags) = issues(&mut shell);
    assert!(
        flags == 0 && !errors.is_empty(),
        "an error, no flag: {errors:?}"
    );
    let error = errors[0].clone();
    if !error_seen(&mut shell, &error) {
        shell.click(&heading);
    }
    assert!(
        error_seen(&mut shell, &error),
        "the error-only list is open"
    );
    // A flag comes; the DM closes the flagged list.
    std::fs::write(&manifest, flagged_manifest(&flagless)).unwrap();
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    let (heading, _, flags) = issues(&mut shell);
    assert_eq!(flags, 1);
    if shell.has_target("Choose in Rules and runs") {
        shell.click(&heading);
    }
    shell.expect_no_target("Choose in Rules and runs", "the flagged list is closed");
    // The flag repaired: the error-only list is open as the DM left it, with no press.
    std::fs::write(&manifest, &flagless).unwrap();
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    assert!(
        error_seen(&mut shell, &error),
        "the error-only list keeps its own setting (open)"
    );
    // Review finding 4: Close and lose changes during an Apply waits for its writes too.
    let row = shell.read_app(|app| app.campaign_content.package_rows(&app.campaigns)[0].id);
    shell.click(&format!("id:content-use-{row}"));
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    assert!(
        shell.read_app(|app| app.close_state.prompting()),
        "the prompt asks first"
    );
    let held = shell.update(|root, _, _| root.app.campaign_content.hold_apply(active_id(root)));
    shell.click("id:close-discard");
    assert!(
        !shell.closed_after_a_frame(),
        "Close and lose changes waits during the Apply"
    );
    held.finish();
    assert!(shell.closed_after_a_frame(), "then the window closes");
}

/// Wait for the run settings' read (it runs on a thread, in real time).
fn run_settings_read(shell: &mut Shell) {
    assert!(shell.poll_until(200, |shell| {
        shell.read_app(|app| app.encounters.run_form().is_some())
    }));
}

fn expect_package_highlight(shell: &mut Shell, image: &image::RgbaImage) {
    let id = shell.read_app(|app| {
        app.campaign_content
            .package_rows(&app.campaigns)
            .into_iter()
            .find(|row| row.selected)
            .unwrap()
            .id
    });
    let row = shell.expect_unclipped(&format!("id:content-package-{id}"));
    let check = shell.expect_unclipped(&format!("id:content-use-{id}"));
    let menu = shell.expect_unclipped(Query::child(
        "content-packages",
        format!("menu:{id}"),
        "More actions for the selected row",
    ));
    // Sample above the text and icons, just inside the keyboard ring.
    let scale = image.width() as f32 / f32::from(shell.size().width);
    let pixel = |p| (f32::from(p) * scale) as u32;
    let selected = gpui::Rgba::from(crate::gui::theme::colors().selected);
    let rgb = [selected.r, selected.g, selected.b].map(|c| (c * 255.).round() as u8);
    for x in [check.center().x, row.center().x, menu.center().x] {
        let fill = image.get_pixel(pixel(x), pixel(row.top() + gpui::px(4.)));
        assert_eq!(
            &fill.0[..3],
            &rgb,
            "selection covers the checkbox, name and menu at {x:?}"
        );
    }
}

/// At each size, measure the same populated package and forms. Both forms
/// stop widening when their fields reach the design system's form width.
#[test]
fn campaign_tab_layouts() {
    use crate::gui::harness::{layout_pixels, layout_resized};
    let entries = layout_pixels(
        "campaign-package-entries",
        Seed::Campaign,
        |shell| {
            shell.show_page(Page::Campaign);
            shell.expect_campaign_content();
            shell.click_starting("D&D 2024 · SRD");
        },
        |shell, image| {
            expect_package_highlight(shell, image);
            let reload = shell.expect_unclipped(Query::under("content-reload", "Reload from disk"));
            assert!(
                reload.bottom()
                    <= shell
                        .expect_unclipped(Query::under(
                            "campaign-tabs",
                            "id:campaign-tabs-Packages"
                        ))
                        .top(),
                "Campaign keeps Reload above the tabs and out of the save row"
            );
            let save = shell.expect_unclipped("Save selections");
            let list = shell.expect_unclipped("Entries in this package");
            let first = shell.update_app(|app| app.campaign_content.entry_ids()[0]);
            let source = format!("id:content-entry-file-{first}");
            if list.size.width >= crate::gui::theme::LIST_MEASURE {
                let path = shell.expect_unclipped(&source);
                if shell.size().width >= gpui::px(1920.) {
                    let long = "definitions/rules/create_your_character_adjust_ability_scores.md";
                    let width = shell.update(|_, window, _| {
                        crate::gui::kit::text::width(window, Type::Small, long)
                    });
                    assert!(
                        shell
                            .text_bounds(|words| words == long)
                            .is_some_and(|shown| shown.size.width.ceil() >= width),
                        "wide rows draw the complete source path"
                    );
                }
                assert!(
                    path.left() - list.left() <= crate::gui::theme::READER_MEASURE * 1.5,
                    "keep the source beside the entry"
                );
            } else {
                shell.expect_no_target(&source, "compact rows keep the detail");
            }
            shell.click("Find an entry in this package");
            shell.press("down tab end");
            assert_eq!(shell.expect_unclipped("Save selections"), save);
            shell.press("ctrl-k");
            shell.expect_index();
            shell.click_starting("Ashen Marches · ");
            shell.click("Clear whole package");
            shell.capture_layout("campaign-required-entries");
            let name = "Ember Cultist";
            let title = shell.expect_text(Query::from(name));
            let width =
                shell.update(|_, window, _| crate::gui::kit::text::width(window, Type::Body, name));
            assert!(
                title.size.width.ceil() >= width,
                "the dependency list squeezed {name} into {title:?}, needs {width:?}"
            );
            list.size
        },
    );
    assert!(entries.minimum.height < entries.narrow.height);
    assert!(entries.compact.height < entries.desktop.height);
    assert!(entries.desktop.height < entries.tall.height);
    assert!(
        entries.compact.width < entries.desktop.width
            && entries.desktop.width < entries.full_4k.width
    );
    assert_eq!(entries.tall.height, entries.full_4k.height);

    // An unused package has no required entries, so its checkbox can be completely empty.
    let mut shell = Shell::sized("campaign-package-selection", Seed::Campaign, 960., 640.);
    let spare =
        crate::library::create_module(&shell.home().join("spare"), "Spare", "spare").unwrap();
    let id = spare.id;
    shell.update_app(|app| app.campaigns.register_module(spare).unwrap());
    shell.show_page(Page::Campaign);
    shell.expect_campaign_content();
    shell.click_starting("D&D 2024 · SRD");
    shell.click("Use Spare");
    shell.expect_unclipped("Entries in this package");
    shell.click(Query::child(
        "content-packages",
        format!("menu:{id}"),
        "More row actions",
    ));
    shell.click(Query::menu("Stop using Spare"));
    shell.expect_unclipped("Entries in this package");
    shell.click_starting("Ashen Marches · ");
    shell.press("end up enter");
    assert!(shell.shows_text("Not used"));
    let image = shell.capture_pixels("campaign-package-selection__unchecked__960x640");
    expect_package_highlight(&mut shell, &image);

    // Two empty packages can have the same name and count. Keep their folder labels
    // in the list, its menu and the heading. Each choice belongs to only one id.
    let second =
        crate::library::create_module(&shell.home().join("other"), "Spare", "other").unwrap();
    let other = second.id;
    shell.click("Add package…");
    crate::gui::pages::library::tests::loaded(&mut shell);
    shell.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            second.path.display().to_string(),
        ));
    });
    shell.press("ctrl-v enter");
    crate::gui::pages::library::tests::loaded(&mut shell);
    assert!(shell.read_app(|app| {
        app.campaigns
            .modules()
            .iter()
            .any(|module| module.id == other)
    }));
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    shell.click("Use spare · Spare");
    shell.click_starting("other · Spare · ");
    shell.press("shift-f10");
    shell.expect_unclipped(Query::menu("Use other · Spare"));
    shell.capture("campaign-package-selection__same-names__960x640");
    shell.press("enter");
    let choices = |shell: &mut Shell| {
        shell.read_app(|app| {
            let rows = app.campaign_content.package_rows(&app.campaigns);
            [id, other].map(|key| rows.iter().find(|row| row.id == key).unwrap().checked)
        })
    };
    assert_eq!(choices(&mut shell), [true, true]);
    shell.click("Use spare · Spare");
    assert_eq!(choices(&mut shell), [false, true]);
    let edge = shell.expect_bounds("Resize campaign packages column", "the package list edge");
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, bounds)| text == "other · Spare" && bounds.left() >= edge.right()),
        "the heading above entry search identifies the selected folder"
    );
    shell.click("Save selections");
    let path = shell.home().join("other");
    let add = |name: &str| {
        std::fs::write(
            path.join(format!("{name}.md")),
            crate::library::note_text(name, "rule", None),
        )
        .unwrap();
    };
    add("Current rule");
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    shell.click_starting("other · Spare · ");
    shell.click("Use Current rule");
    shell.click("Undo change to other · Spare");
    add("Future rule");
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    let chosen = shell.read_app(|app| {
        app.campaign_content
            .package_rows(&app.campaigns)
            .into_iter()
            .find(|row| row.id == other)
            .unwrap()
    });
    assert!(chosen.checked);
    assert_eq!(chosen.detail, "All chosen · 2 entries");

    for (name, tab, field, next) in [
        (
            "campaign-folders",
            "Link and folder",
            "Session folder",
            "Run folder",
        ),
        (
            "campaign-run-settings",
            "Rules and runs",
            "Roll NPC initiative",
            "Use a fallback party",
        ),
    ] {
        let fields = layout_resized(
            name,
            Seed::Campaign,
            |shell| {
                shell.show_page(Page::Campaign);
                shell.click(tab);
                run_settings_read(shell);
            },
            |shell| {
                let action = shell.expect_unclipped("Open campaign entries");
                assert!(
                    shell.texts().iter().any(|(words, bounds)| {
                        let gap = action.left() - bounds.right();
                        words == "Campaign" && gap >= gpui::px(0.) && gap <= crate::gui::theme::L
                    }),
                    "the page action stays beside its title"
                );
                let first = shell.expect_bounds(field, "the first group");
                let second = shell.expect_bounds(next, "the second group");
                if tab == "Rules and runs" {
                    let save = shell.expect_unclipped("Save run settings");
                    assert!(
                        save.right()
                            <= first.left()
                                + crate::gui::theme::FORM_WIDTH * 2.0
                                + crate::gui::theme::XXL,
                        "Save stays above its fields"
                    );
                }
                (first.size.width, first.right() < second.left())
            },
        );
        assert!(!fields.minimum.1 && !fields.narrow.1);
        assert!(fields.compact.1 && fields.desktop.1 && fields.tall.1 && fields.full_4k.1);
        assert!(fields.desktop.0 > fields.compact.0);
        assert_eq!(fields.tall.0, fields.full_4k.0);
    }
}

#[test]
fn note_folder_keys_and_repair() {
    for (width, height) in [(960, 1080), (1200, 800), (1920, 1080)] {
        let size = format!("{width}x{height}");
        let mut shell = Shell::sized(
            &format!("folder-keys-{size}"),
            Seed::Campaign,
            width as f32,
            height as f32,
        );
        shell.show_page(Page::Campaign);
        shell.click("Link and folder");
        run_settings_read(&mut shell);
        let campaign = shell.campaign();
        let id = campaign.id;
        let session = shell.expect_bounds("id:session_folder", "the session folder");
        let edit = shell.expect_bounds("Edit details", "the campaign details");
        let run = shell.expect_bounds("Run folder", "the first combat folder");
        let link = shell.bounds("D&D Beyond campaign link");
        assert!(
            shell.texts().iter().any(|(words, bounds)| {
                words == &campaign.name
                    && bounds.top() >= edit.top()
                    && bounds.right() <= edit.right()
            }) && link.is_some_and(|link| link.bottom() <= session.top())
                && if width == 960 {
                    session.bottom() <= run.top()
                } else {
                    session.right() < run.left()
                },
            "the session folder follows the campaign and link, beside the combat folders when they fit: {size}"
        );
        assert!(!shell.shows_text("No changes"));
        for name in ["session", "run", "encounter", "group"] {
            shell.expect_bounds(
                &format!("Browse for {name} folder"),
                "each draft can browse",
            );
        }
        shell.capture(&format!("folder-keys__00-link-and-folder__{size}"));
        let tab_to = |shell: &mut Shell, name: &str| {
            for _ in 0..5 {
                shell.press("tab");
                let field = shell.expect_bounds(name, "a folder control");
                if crate::gui::kit::probe::focused()
                    .is_some_and(|(focus, _)| field.contains(&focus.center()))
                {
                    return;
                }
            }
            panic!("Tab did not reach {name}");
        };
        shell.click(&format!("id:run_folder-{id}"));
        tab_to(&mut shell, &format!("id:encounter_folder-{id}"));
        shell.press("ctrl-a");
        shell.type_text("Combat/Fights");
        tab_to(&mut shell, &format!("id:group_folder-{id}"));
        shell.press("ctrl-a");
        shell.type_text("../Groups");
        tab_to(&mut shell, "Save group folder");
        save_label(&mut shell, "Save group folder");
        shell.press("enter");
        shell.capture(&format!("folder-keys__01-refused__{size}"));
        assert!(
            shell.shows_text("Not saved"),
            "Enter tries only the focused folder"
        );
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
        shell.capture(&format!("folder-keys__02-conflict__{size}"));
        shell.click("Keep my changes");
        shell.click(&format!("id:encounter_folder-{id}"));
        shell.press("ctrl-s");
        assert!(
            std::fs::read_to_string(&manifest)
                .unwrap()
                .contains("splat_encounter_folder: Combat/Fights")
        );
        assert!(shell.read_app(|app| app.encounters.folder_unsaved(CombatFolder::Groups)));
        shell.press("ctrl-k");
        shell.capture(&format!("folder-keys__03-beside-lookup__{size}"));
    }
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
    assert!(text() == original, "the size alone blocks Save");
    shell.replace_in("Level", "21");
    shell.capture("fallback-party__01-rejected__1200x800");
    shell.click("Save run settings");
    assert!(text() == original, "saved an unfinished fallback");
    shell.click(toggle);
    shell = shell.reopen("fallback-party");
    shell.click_through(&["Campaign", "Rules and runs"]);
    run_settings_read(&mut shell);
    shell.click(toggle);
    shell.click_through(&["Discard", "Undo discard of Run settings"]);
    shell.click("Characters");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("11"),
        "recover the rejected party size"
    );
    shell.type_text("1");
    shell.click("Level");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("21"),
        "recover the rejected level"
    );
    shell.press("ctrl-s");
    assert!(text() == original, "the level alone blocks Save");
    shell.replace_in("Level", "2");
    shell.press("ctrl-s");
    let saved = text();
    assert!(
        saved.contains("splat_weigh_for_characters: 1\n"),
        "save the corrected party size"
    );
    assert!(
        saved.contains("splat_weigh_for_level: 2\n"),
        "save the corrected level"
    );
    // The empty well alone must keep a draft even when the accepted pair is on disk.
    run_settings_read(&mut shell);
    shell.click("Characters");
    shell.press("ctrl-a backspace");
    shell = shell.reopen("fallback-party");
    shell.click_through(&["Campaign", "Rules and runs"]);
    run_settings_read(&mut shell);
    assert!(
        shell.shows_text("Enter a whole number."),
        "recover an empty well on its own"
    );
}

/// The rules on Rules and runs and the run folder on Link and folder are two drafts (issue
/// #1130). An edit makes its own form Unsaved; its Discard brings the saved value back with its
/// own Undo, which puts the edit back and leaves the other draft as it is; each Save writes its
/// own value, and the read after it keeps the other draft.
#[test]
fn rules_and_runs_discard_and_undo() {
    let mut shell = campaign("campaign-rules");
    shell.block_campaign_drafts();
    shell.expect_campaign_content();
    let entries = shell.expect_unclipped("Open campaign entries");
    let save = shell.expect_unclipped("Save selections");
    shell.click("Rules and runs");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::RunSettings));
    run_settings_read(&mut shell);
    assert_eq!(entries, shell.expect_unclipped("Open campaign entries"));
    assert_eq!(
        save.right(),
        shell.expect_unclipped("Save run settings").right()
    );
    assert!(shell.shows_text("Run settings saved"));
    shell.capture("campaign-rules__01-rules-and-runs__1200x800");
    // Row 10: the stated party a fight is weighed for, while the campaign has none. Its switch
    // starts it at four at level 1, and its steppers change it.
    let stated = |shell: &mut Shell| {
        shell.read(|root| root.app.encounters.run_form().expect("the form").weigh_for)
    };
    assert_eq!(stated(&mut shell), None);
    let make = crate::trackers::view::MAKE_HOUSE_RULE;
    let before = shell.expect_unclipped(make);
    shell.click("Increase Level");
    assert_eq!(stated(&mut shell), None, "the stepper waits for the switch");
    let fallback = format!("id:run_weigh_for-{}", shell.campaign().id);
    shell.click(&fallback);
    assert_eq!(stated(&mut shell), Some((4, 1)));
    shell.click("Increase Level");
    assert_eq!(stated(&mut shell), Some((4, 2)));
    let level = shell.expect_bounds("Increase Level", "the fallback stays editable");
    assert!(
        shell
            .text_bounds(|text| text == "Using the campaign party")
            .is_some_and(|state| state.bottom() <= level.top())
            && shell.has_target("Use a fallback party"),
        "show which party sets difficulty above the fallback values"
    );
    shell.click(&fallback);
    assert_eq!(stated(&mut shell), None);
    shell.click(&fallback);
    assert_eq!(
        stated(&mut shell),
        Some((4, 2)),
        "a temporary switch keeps the last level"
    );
    assert_eq!(before.top(), shell.expect_unclipped(make).top());
    assert!(shell.shows_text("Save or discard the changes in Rules and runs first."));
    shell.capture("campaign-rules__01b-stated-party__1200x800");
    let ties = |shell: &mut Shell| {
        shell.read_app(|app| app.encounters.run_form().expect("the form").roster_ties)
    };
    let folder = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.encounters
                .folder(CombatFolder::Runs)
                .expect("the folder")
                .to_owned()
        })
    };
    let saved_ties = ties(&mut shell);
    shell.click("Break initiative ties in roster order");
    assert_eq!(ties(&mut shell), !saved_ties);
    shell.click("Discard");
    assert_eq!(ties(&mut shell), saved_ties);
    shell.capture("campaign-rules__02-discarded__1200x800");
    shell.click("Undo discard of Run settings");
    assert_eq!(ties(&mut shell), !saved_ties);
    // The run folder is with the Session folder, a draft of its own.
    shell.click("Link and folder");
    let saved = folder(&mut shell);
    let id = shell.campaign().id;
    shell.click(&format!("id:run_folder-{id}"));
    shell.type_text(" 2");
    assert_eq!(folder(&mut shell), format!("{saved} 2"));
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, _)| text == "Run folder draft"),
        "the rail names the run folder's draft"
    );
    shell.click("id:run-folder-discard");
    assert_eq!(folder(&mut shell), saved);
    shell.capture("campaign-rules__03-run-folder-discarded__1200x800");
    shell.click("Undo discard of run folder");
    assert_eq!(folder(&mut shell), format!("{saved} 2"));
    assert_eq!(
        ties(&mut shell),
        !saved_ties,
        "the folder's Discard and Undo leave the rules draft as it is"
    );
    // Both drafts still block a campaign switch. On this campaign the other settings
    // can change, and the run folder's next save must keep those changes.
    assert!(shell.read(|root| root.app.blocked_switch().is_some()));
    shell.click("id:session_folder");
    shell.press("end");
    shell.type_text(" more");
    assert!(
        shell.read(|root| root.app.sessions.folder_unsaved()),
        "a run folder draft leaves the session folder open for editing"
    );
    shell.capture("campaign-rules__03b-both-folders__1200x800");
    shell.press("ctrl-s");
    assert!(!shell.read(|root| root.app.sessions.folder_unsaved()));
    assert!(shell.shows_text("to refresh the list."));
    shell.click("D&D Beyond campaign link");
    shell.click("Not linked");
    let active = |shell: &mut Shell| {
        shell.read(|root| root.app.campaigns.active_campaign().expect("a campaign"))
    };
    assert_eq!(active(&mut shell).dndbeyond_campaign_id, None);
    shell.click("id:link-edit-details");
    assert_eq!(shell.read(|root| root.app.campaigns.editing()), Some(id));
    shell.click(&format!("id:campaign_name-{id}"));
    shell.press("ctrl-a");
    shell.type_text("New name");
    shell.press("ctrl-s");
    assert_eq!(active(&mut shell).name, "New name");
    shell.click("Undo link campaign");
    assert!(active(&mut shell).dndbeyond_campaign_id.is_some());
    assert_eq!(active(&mut shell).name, "New name");
    assert_eq!(folder(&mut shell), format!("{saved} 2"));
    // Ctrl+S here is the run folder's while it alone holds a change. The campaign's paused run
    // stays in the old folder, so Save waits for the warning's choices (ruling M4) and the key
    // writes nothing.
    use crate::gui::pages::settings::campaign_list::campaign_save;
    assert!(
        shell.read(|root| campaign_save(root)
            == Some(crate::SettingsForm::CombatFolder(CombatFolder::Runs)))
    );
    shell.press("ctrl-s");
    assert!(
        shell.read(|root| root.app.encounters.folder_unsaved(CombatFolder::Runs)),
        "Save waits for the folder warning's choices"
    );
    // A choice saves the folder. Until the read after it lands, closing still asks for the
    // rules draft: it stays where it lives.
    let name = shell.campaign().name;
    let asks = |shell: &mut Shell, line: &str| {
        let asked = !shell.update(|root, window, cx| root.should_close(window, cx));
        let said = shell.texts().iter().any(|(text, _)| text == line);
        if asked {
            shell.click("Keep editing");
        }
        asked && said
    };
    let held = |shell: &mut Shell, on: bool| {
        shell.update_app(move |app| app.encounters.hold_reads = on);
    };
    held(&mut shell, true);
    shell.click("Save without moving");
    assert!(
        shell.read(|root| root.app.encounters.folder(CombatFolder::Runs).is_none()),
        "the read after the save is held"
    );
    assert!(
        asks(
            &mut shell,
            &format!("Run settings for {name} have unsaved changes.")
        ),
        "closing during the folder's save asks for the rules draft"
    );
    held(&mut shell, false);
    run_settings_read(&mut shell);
    assert!(
        !shell.read(|root| root.app.encounters.folder_unsaved(CombatFolder::Runs)),
        "the choice saved the run folder"
    );
    assert_eq!(folder(&mut shell), format!("{saved} 2"));
    let campaign = active(&mut shell);
    assert_eq!(
        crate::sessions::folder_setting(&campaign).unwrap(),
        shell.read(|root| root.app.sessions.folder_text().to_owned()),
        "saving the run folder kept the session folder"
    );
    assert_eq!(
        ties(&mut shell),
        !saved_ties,
        "the folder's Save kept the rules draft"
    );
    shell.capture("campaign-rules__04-run-folder-saved__1200x800");
    // The other order: the rules save while the folder holds a change.
    shell.click("Link and folder");
    shell.click(&format!("id:run_folder-{id}"));
    shell.press("end");
    shell.type_text(" 3");
    shell.click("Rules and runs");
    held(&mut shell, true);
    shell.click("Save run settings");
    assert!(
        asks(
            &mut shell,
            &format!("The run folder for {name} has unsaved changes.")
        ),
        "closing during the rules' save asks for the folder draft"
    );
    held(&mut shell, false);
    run_settings_read(&mut shell);
    assert!(!shell.read(|root| root.app.encounters.settings_unsaved()));
    assert_eq!(ties(&mut shell), !saved_ties, "the rules saved");
    // The new folder holds no run: the folder's change leaves none, and Ctrl+S saves it.
    shell.click("Link and folder");
    assert!(
        shell.read(|root| campaign_save(root)
            == Some(crate::SettingsForm::CombatFolder(CombatFolder::Runs)))
    );
    shell.press("ctrl-s");
    run_settings_read(&mut shell);
    assert!(
        !shell.read(|root| root.app.encounters.folder_unsaved(CombatFolder::Runs)),
        "Ctrl+S saved the run folder"
    );
    assert_eq!(
        (ties(&mut shell), folder(&mut shell)),
        (!saved_ties, format!("{saved} 2 3")),
        "the file holds both saves"
    );
    // A discard belongs to one folder. A save of another survives Undo and the next save.
    for (field, value) in [
        ("encounter_folder", "Combat/Encounters"),
        ("group_folder", "Combat/Groups"),
    ] {
        shell.replace_in(&format!("id:{field}-{id}"), value);
    }
    let picture = shell.capture_pixels("campaign-rules__05-note-folders__1200x800");
    save_label(&mut shell, "Save group folder");
    let fill = |shell: &mut Shell, name| {
        let bounds = shell.expect_bounds(name, "both folders can be saved");
        picture
            .get_pixel(
                f32::from(bounds.left()) as u32 + 4,
                f32::from(bounds.center().y) as u32,
            )
            .0
    };
    assert_ne!(
        fill(&mut shell, "Save encounter folder"),
        fill(&mut shell, "Save group folder"),
        "only the focused folder owns the primary action"
    );
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.press("ctrl-s");
    assert!(
        shell.read_app(|app| [CombatFolder::Encounters, CombatFolder::Groups]
            .into_iter()
            .all(|kind| app.encounters.folder_unsaved(kind))),
        "navigation cannot choose between pending forms"
    );
    shell.click(&format!("id:run_folder-{id}"));
    shell.press("ctrl-s");
    assert!(
        shell.read_app(|app| [CombatFolder::Encounters, CombatFolder::Groups]
            .into_iter()
            .all(|kind| app.encounters.folder_unsaved(kind))),
        "an unchanged focused folder cannot save either pending form"
    );
    shell.click("id:encounter-folder-discard");
    shell.press("ctrl-s");
    run_settings_read(&mut shell);
    shell.click("Undo discard of encounter folder");
    shell.capture("campaign-rules__06-folder-undo__1200x800");
    let folders = |shell: &mut Shell| {
        shell.read_app(|app| {
            [CombatFolder::Encounters, CombatFolder::Groups].map(|kind| {
                (
                    app.encounters.folder(kind).unwrap().to_owned(),
                    app.encounters.folder_unsaved(kind),
                )
            })
        })
    };
    assert_eq!(
        folders(&mut shell),
        [
            ("Combat/Encounters".into(), true),
            ("Combat/Groups".into(), false)
        ],
        "Undo restores only the encounter folder draft"
    );
    shell.click("Save encounter folder");
    run_settings_read(&mut shell);
    assert_eq!(
        folders(&mut shell),
        [
            ("Combat/Encounters".into(), false),
            ("Combat/Groups".into(), false)
        ]
    );
    let manifest = std::fs::read_to_string(campaign.path.join("Campaign.md")).unwrap();
    assert!(manifest.contains("splat_encounter_folder: Combat/Encounters"));
    assert!(manifest.contains("splat_group_folder: Combat/Groups"));
    assert!(
        campaign.path.join("Encounters/Bridge Ambush.md").is_file(),
        "saving folders leaves existing notes in place"
    );
}

/// `manifest` with one rule choice that is not a rule (a Campaign.md flag).
fn flagged_manifest(manifest: &str) -> String {
    manifest.replacen(
        "| --- | --- |\n",
        "| --- | --- |\n| Combat initiative | Imaginary initiative %% splat rule=dnd2024:rules/combat_initiative id=00000000-0000-0000-0000-000000000002 %% |\n",
        1,
    )
}

/// An invalid note in the campaign (scenario `campaign-content` 11-14): its message offers Repair,
/// which opens the note's editor and save row; Discard brings the file's text back with an
/// Undo, and a draft Save accepts saves with Ctrl+S, after which the page reads the campaign
/// again and the repair ends.
#[test]
fn packages_repair_an_invalid_note() {
    const BROKEN: &str = "Notes/Broken.md";
    let mut shell = campaign("campaign-content-repair");
    shell.expect_campaign_content();
    let active = shell.campaign();
    shell.update_and_notify(|root| root.app.campaign_content.stop_initial_load());
    shell.expect_no_target("Reload from disk", "no snapshot");
    shell.click("Try again");
    shell.expect_campaign_content();
    shell.expect_unclipped("Reload from disk");
    std::fs::create_dir_all(active.path.join("Notes")).unwrap();
    std::fs::write(
        active.path.join(BROKEN),
        "---\nsplat_schema: 2\nsplat_id: [\n---\n",
    )
    .unwrap();
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    let open = |shell: &mut Shell| {
        shell.read(|root| {
            let open = root.pages.campaigns.repairs_open.clone();
            root.app
                .campaign_content
                .repair_rows(&|path| open.contains(path))
        })
    };
    let rows = open(&mut shell);
    assert_eq!(rows.len(), 1, "the invalid note is in repair");
    assert!(rows[0].words.starts_with("Notes/Broken.md cannot be read."));
    shell.expect_no_target("Save repaired note", "closed, no editor");
    let repair = shell.expect_unclipped("Repair");
    shell.capture("campaign-content__11-repair-needed__1200x800");
    shell.click("Repair");
    shell.expect_bounds("Save repaired note", "Repair opens the editor");
    assert!(shell.has_target("Close repair"));
    assert!(shell.has_text(|s| s.contains("Notes/Broken.md") && s.contains("Line 3")));
    assert_eq!(
        shell.update(|root, _, cx| root.pages.campaigns.repair_editors
            [&(active.id, BROKEN.to_owned())]
            .caret(cx)),
        "---\nsplat_schema: 2\n".len()
    );
    shell.capture("campaign-content__12-repair-open__1200x800");
    assert!(!shell.shows_text("Ctrl+S"), "neither Save can write yet");
    // A draft Save accepts: Unsaved, Save is the primary.
    let valid = crate::library::note_text("Broken", "rule", None);
    let edit = |shell: &mut Shell, words: String| {
        let id = open(shell)[0].key.draft();
        shell.update_app(move |app| app.campaign_content.edit_repair(id, &words));
    };
    edit(&mut shell, valid.clone());
    assert_eq!(open(&mut shell)[0].draft, valid);
    save_label(&mut shell, "Save repaired note");
    assert_eq!(shell.expect_unclipped("Close repair").left(), repair.left());
    shell.expect_no_target("Package selections draft", "only a note repair is dirty");
    assert!(
        shell.shows_text("The repair to Notes/Broken.md is ready to save."),
        "the repaired draft is valid"
    );
    assert!(
        shell.shows_text("Save the repair to Notes/Broken.md first."),
        "only the disk write still waits"
    );
    shell.capture("campaign-content__13-repair-dirty__1200x800");
    shell.click("Close repair");
    shell.click("Rules and runs");
    shell.click("Repair draft · Broken.md");
    shell.expect_unclipped("Save repaired note");
    assert_eq!(open(&mut shell)[0].draft, valid);
    // Discard: the file's text comes back, with its Undo in the footer.
    shell.click("Discard");
    assert!(open(&mut shell)[0].draft.contains("splat_id: ["));
    shell.click("Undo discard of Broken.md");
    assert_eq!(
        open(&mut shell)[0].draft,
        valid,
        "Undo gives the draft back"
    );
    // Ctrl+S saves the repair; the page reads the campaign again and the repair ends.
    shell.press("ctrl-s");
    shell.expect_campaign_content();
    assert_eq!(
        std::fs::read_to_string(active.path.join(BROKEN)).unwrap(),
        valid
    );
    assert!(open(&mut shell).is_empty(), "the repaired note reads again");

    // Two visible repairs have independent targets. A blocked editor keeps its key.
    let second = "Notes/Second.md";
    let broken = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
    for path in [BROKEN, second] {
        std::fs::write(active.path.join(path), broken).unwrap();
    }
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    let first_field = crate::world::repair::editor_name(BROKEN);
    let second_field = crate::world::repair::editor_name(second);
    // The first editor was already open before the reload.
    shell.click("Repair");
    shell.click(&first_field);
    shell.press("ctrl-a");
    shell.insert_text(&valid);
    shell.click(&second_field);
    shell.press("ctrl-s");
    assert_eq!(
        std::fs::read_to_string(active.path.join(BROKEN)).unwrap(),
        broken
    );
    let second_note = crate::library::note_text("Second", "rule", None);
    shell.press("ctrl-a");
    shell.insert_text(&second_note);
    shell.click(&first_field);
    shell.click(&second_field);
    shell.press("ctrl-s");
    assert_eq!(
        std::fs::read_to_string(active.path.join(second)).unwrap(),
        second_note
    );
    assert_eq!(
        std::fs::read_to_string(active.path.join(BROKEN)).unwrap(),
        broken
    );
    shell.click(&first_field);
    shell.press("ctrl-s");
    assert_eq!(
        std::fs::read_to_string(active.path.join(BROKEN)).unwrap(),
        valid
    );
}

/// Wait for the campaign package check (and its Apply), which runs on a thread.
fn checked(shell: &mut Shell) {
    shell.wait_until("the package check", |root| {
        !root.app.campaign_content.busy()
    });
    shell.settle();
}

/// A generated campaign package note, as Splat writes one: its words, then the stamp of their
/// hash, then `notes`.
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

/// The campaign package check: the changes to review under their heading, a box for each one that
/// can apply and the reason for one that cannot, and `Apply N changes` with its refusals. Apply
/// carries out the ticked change on the disk (the old note goes to its archive) and says so in the
/// footer; the blocked change stays to review.
#[test]
fn packages_review_and_apply() {
    const NAME: &str = "campaign-content-review";
    const OLD: &str = "Campaign Package/Items/Old Rod.md";
    const KEPT: &str = "Campaign Package/Items/Kept Rod.md";
    let mut shell = campaign(NAME);
    shell.expect_campaign_content();
    let active = shell.campaign();
    let review_folder = |root: &std::path::Path| {
        std::fs::create_dir_all(root.join("Campaign Package/Items")).unwrap();
        std::fs::write(
            root.join("Campaign Package/Package.md"),
            splat::content::formats::fixture(
                "Campaign Package/Package.md",
                &format!(
                    "splat_id: {}\nsplat_kind: package\nsplat_name: Campaign package\nsplat_namespace: campaign\n",
                    uuid::Uuid::from_u128(0x5e1f)
                ),
                "",
            )
            .unwrap(),
        )
        .unwrap();
    };
    review_folder(&active.path);
    let personal = "\n## Personal notes\n\nThis section is kept when the sheet refreshes.\n";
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
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    assert!(
        shell.update_app(|app| app.campaign_content.review().is_none()),
        "no list before a check"
    );
    let check = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let crate::gui::SplatRoot { app, ctx, .. } = root;
            app.campaign_content.check_now(ctx, &app.campaigns);
        });
        checked(shell);
    };
    check(&mut shell);
    let stale = shell.update(|root, _, _| {
        let crate::gui::SplatRoot { app, ctx, .. } = root;
        let Some(crate::campaign_content::view::Review::List { rows, .. }) =
            app.campaign_content.review()
        else {
            panic!("the first check is ready");
        };
        app.campaign_content.check_now(ctx, &app.campaigns);
        assert!(matches!(
            app.campaign_content.review(),
            Some(crate::campaign_content::view::Review::List {
                refusal: Some("Checking the campaign package…"),
                ..
            })
        ));
        rows
    });
    checked(&mut shell);
    shell.update(|root, _, _| {
        let crate::gui::SplatRoot { app, ctx, .. } = root;
        app.campaign_content
            .apply_changes(ctx, &app.campaigns, &stale);
        assert!(
            !app.campaign_content.applying(),
            "the previous check cannot apply the replacement list"
        );
    });
    let review = |shell: &mut Shell| {
        shell.update_app(|app| match app.campaign_content.review() {
            Some(crate::campaign_content::view::Review::List {
                rows,
                apply,
                refusal,
            }) => (
                rows.rows
                    .iter()
                    .map(|row| (row.words.clone(), row.blocked.clone(), row.chosen))
                    .collect::<Vec<_>>(),
                apply,
                refusal,
            ),
            _ => panic!("the changes to review show"),
        })
    };
    let (rows, apply, refusal) = review(&mut shell);
    assert_eq!(
        rows,
        vec![
            (
                "Old Rod (item): remove; no current entry uses it".to_owned(),
                None,
                true
            ),
            (
                "Kept Rod (item): remove; no current entry uses it".to_owned(),
                Some("It has personal notes.".to_owned()),
                false
            ),
        ]
    );
    assert_eq!((apply.as_str(), refusal), ("Apply 1 change", None));
    assert_eq!(
        shell.read_app(|app| app.campaign_content.review_detail()),
        Some("1 to review".to_owned()),
        "the rail counts only changes that can apply"
    );
    shell.click("Link and folder");
    shell.click("1 to review");
    assert!(shell.read_app(|app| app.campaign_tab() == CampaignTab::Packages));
    shell.expect_unclipped("Kept Rod · On hold · It has personal notes.");
    shell.expect_bounds("Apply 1 change", "the list shows with its Apply");
    // The save row above names its own subject, so it does not read as the review's.
    assert!(shell.shows_text("Selections saved"));
    assert!(
        shell.shows_text("Saving selections leaves these changes for review."),
        "say what Apply changes separately from Save selections"
    );
    assert!(!shell.shows_text("No changes"));
    shell.expect_no_target(
        "Kept Rod (item): remove; no current entry uses it",
        "a blocked change has no box",
    );
    shell.capture("campaign-content__19-package-changes-to-review__1200x800");
    // Unticked, Apply has nothing to do; ticked again, it has one change.
    shell.click("Old Rod (item): remove; no current entry uses it");
    shell.click(&format!("Open {KEPT} in Library"));
    crate::gui::pages::library::tests::loaded(&mut shell);
    assert!(shell.read_app(|app| app.library.open_name() == Some("Kept Rod")));
    shell.press("alt-left");
    shell.expect_campaign_content();
    assert_eq!(
        review(&mut shell).1,
        "Apply changes",
        "Back keeps the unchecked change"
    );
    shell = shell.reopen(NAME);
    shell.click("Campaign");
    shell.expect_campaign_content();
    check(&mut shell);
    let (_, apply, refusal) = review(&mut shell);
    assert_eq!(
        (apply.as_str(), refusal),
        ("Apply changes", Some("Tick a change to apply it."))
    );
    shell.click("Apply changes");
    assert!(
        active.path.join(OLD).exists(),
        "a refused Apply changes nothing"
    );
    shell.click("Old Rod (item): remove; no current entry uses it");
    assert_eq!(review(&mut shell).1, "Apply 1 change");
    // Unsaved package choices refuse Apply until they are saved or discarded.
    let package = shell.read_app(|app| {
        app.campaign_content
            .package_rows(&app.campaigns)
            .first()
            .map(|row| (row.id, row.checked))
            .expect("a package")
    });
    shell.update(move |root, _, _| {
        root.app
            .campaign_content
            .toggle_package(active_id(root), package.0, !package.1);
    });
    assert_eq!(
        review(&mut shell).2,
        Some("Save or discard your selection changes first.")
    );
    shell.click("Discard");
    assert_eq!(review(&mut shell).2, None);
    let toned = |shell: &mut Shell| {
        shell.read_app(|app| {
            let active = app.campaigns.active_campaign().expect("a campaign");
            app.campaign_content
                .footer_lines(&app.campaigns, &active)
                .into_iter()
                .map(|line| (line.tone, line.words))
                .collect::<Vec<_>>()
        })
    };
    let footer = |shell: &mut Shell| {
        toned(shell)
            .into_iter()
            .map(|(_, words)| words)
            .collect::<Vec<_>>()
    };
    // A failed Apply: the campaign package's manifest breaks after the review. Apply reports
    // the choice as not done, in the system's words; the report is a kept page result, so it
    // stays through the reload the page asks for, and no file changed.
    let manifest = active.path.join("Campaign Package/Package.md");
    let kept_manifest = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, "---\nsplat_schema: 2\nsplat_id: [\n---\n").unwrap();
    shell.click("Apply 1 change");
    checked(&mut shell);
    shell.expect_campaign_content();
    shell.frame_cost(3);
    let lines = toned(&mut shell);
    let (tone, failed) = lines
        .iter()
        .find(|(_, words)| words.starts_with("Old Rod was not changed: "))
        .cloned()
        .expect("the footer says the choice was not done");
    // R11: nothing was applied, so no success line stands over it: a warning alone.
    assert_eq!(tone, crate::design::Tone::Warning, "{lines:?}");
    assert!(
        !lines.iter().any(|(_, words)| words.contains("applied.")),
        "{lines:?}"
    );
    assert!(
        shell.shows_text(&failed),
        "the report is drawn after the reload: {failed}"
    );
    assert!(
        active.path.join(OLD).exists(),
        "the failed Apply changed no file"
    );
    std::fs::write(&manifest, &kept_manifest).unwrap();
    shell.update(|root, _, _| {
        let crate::gui::SplatRoot { app, ctx, .. } = root;
        app.campaign_content.check_now(ctx, &app.campaigns);
    });
    checked(&mut shell);
    // Apply: the old note goes to its archive, the footer says so, and the blocked change stays.
    let old_words = std::fs::read(active.path.join(OLD)).unwrap();
    shell.click("Apply 1 change");
    checked(&mut shell);
    assert!(
        !active.path.join(OLD).exists(),
        "the applied change moved the note"
    );
    assert!(
        active
            .path
            .join("Campaign Package/Items/Old Rod.md.splat-archive")
            .exists()
    );
    assert!(active.path.join(KEPT).exists());
    let (rows, _, refusal) = review(&mut shell);
    assert_eq!(rows.len(), 1, "the blocked change stays to review");
    assert_eq!(
        refusal,
        Some("Resolve the issues above before applying these changes.")
    );
    shell.expect_no_target("Apply changes", "no available change");
    assert!(shell.shows_text(refusal.unwrap()));
    assert_eq!(
        shell.read_app(|app| app.campaign_content.review_detail()),
        None
    );
    shell.expect_no_target("1 to review", "only an unavailable change remains");
    // The words for a successful Apply.
    let words = footer(&mut shell);
    assert!(
        words
            .iter()
            .any(|words| words == "1 change applied. The old note is archived beside its path."),
        "{words:?}"
    );
    assert!(
        !words.iter().any(|words| words == &failed),
        "a newer report ends the failed one"
    );
    let undo = shell.read_app(|app| {
        app.campaign_content
            .footer_lines(&app.campaigns, &active)
            .into_iter()
            .filter_map(|line| line.undo)
            .find(|undo| undo.label == "Undo apply")
            .unwrap()
    });
    assert!(
        matches!(undo.lock, crate::design::outcome::Lock::None),
        "a ready Undo reserves no empty line"
    );
    shell.capture("campaign-content__20-package-change-applied__1200x800");
    // #977: the Apply's result keeps its Undo through an act on another object (B: a package
    // choice saved with Ctrl+S, which writes Campaign.md). The Undo puts the note back and
    // removes the archive the Apply made; B's change stays, and the Apply's words go with its
    // data.
    const APPLIED: &str = "1 change applied. The old note is archived beside its path.";
    const OLD_ROW: &str = "Old Rod (item): remove; no current entry uses it";
    let archive = active
        .path
        .join("Campaign Package/Items/Old Rod.md.splat-archive");
    let campaign_md = active.path.join("Campaign.md");
    let before_b = std::fs::read(&campaign_md).unwrap();
    shell.update(move |root, _, _| {
        root.app
            .campaign_content
            .toggle_package(active_id(root), package.0, !package.1);
    });
    shell.press("ctrl-s");
    shell.expect_campaign_content();
    let saved_b = std::fs::read(&campaign_md).unwrap();
    assert_ne!(saved_b, before_b, "B wrote Campaign.md");
    assert!(
        footer(&mut shell).iter().any(|words| words == APPLIED),
        "B keeps the Apply's result: {:?}",
        footer(&mut shell)
    );
    shell.click("Undo apply");
    checked(&mut shell);
    shell.expect_campaign_content();
    assert_eq!(
        std::fs::read(active.path.join(OLD)).ok(),
        Some(old_words),
        "the note's exact bytes"
    );
    assert!(!archive.exists(), "the archive the Apply made goes");
    assert_eq!(
        std::fs::read(&campaign_md).unwrap(),
        saved_b,
        "B's change stays"
    );
    let words = footer(&mut shell);
    assert!(
        !words.iter().any(|words| words == APPLIED)
            && words.iter().any(|words| words == "Apply undone.")
            && !shell.has_target("Undo apply"),
        "the Apply's words and Undo go with its data: {words:?}"
    );
    assert!(
        review(&mut shell)
            .0
            .iter()
            .any(|(words, ..)| words == OLD_ROW),
        "the change is there to review again"
    );
    shell.capture("campaign-content__20b-package-apply-undone__1200x800");
    // #1037: the package B turned off is turned on again and saved, as the DM does it. Its line
    // stayed in the file, so it is chosen again at that line. Then the change is applied again:
    // the rest of this test starts from that Apply.
    shell.update(move |root, _, _| {
        root.app
            .campaign_content
            .toggle_package(active_id(root), package.0, package.1);
    });
    shell.press("ctrl-s");
    shell.expect_campaign_content();
    let ticked = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .lines()
            .filter(|line| line.starts_with("- [x]"))
            .count()
    };
    assert_eq!(
        (
            shell.read_app(|app| app.campaign_content.failure_words().map(str::to_owned)),
            ticked(&std::fs::read(&campaign_md).unwrap()),
        ),
        (None, ticked(&before_b)),
        "a package turned off and saved, then on and saved, is saved"
    );
    shell.update(|root, _, _| {
        let crate::gui::SplatRoot { app, ctx, .. } = root;
        app.campaign_content.check_now(ctx, &app.campaigns);
    });
    checked(&mut shell);
    shell.click("Apply 1 change");
    checked(&mut shell);
    assert!(
        !active.path.join(OLD).exists() && archive.exists(),
        "the change applied again: {:?}",
        footer(&mut shell)
    );
    // Issue 953: a move that an Apply committed and did not finish is a row of its own, read
    // from the record in the manifest. One waits only for its clean-up; one waits for a sheet
    // that has no saved D&D Beyond data, so it is blocked.
    const GONE: &str = "Campaign Package/Items/Gone Rod.md";
    const ASH: &str = "Characters/Ash.md";
    std::fs::write(
        active.path.join(GONE),
        generated_note(GONE, uuid::Uuid::from_u128(0x9a1), "Gone Rod", personal),
    )
    .unwrap();
    std::fs::create_dir_all(active.path.join("Characters")).unwrap();
    std::fs::write(
        active.path.join(ASH),
        generated_note(ASH, uuid::Uuid::from_u128(0xa5), "Ash", personal),
    )
    .unwrap();
    let journal = format!(
        "splat_import_routes:\n  moved:\n    name: Moved Rod\n    kind: item\n    id: {}\n  waiting:\n    name: Waiting Rod\n    kind: item\n    id: {}\nsplat_import_moves:\n  moved:\n    from:\n    - route: moved\n      entry: {}\n      note: {GONE}\n  waiting:\n    from:\n    - route: waiting\n      entry: {}\n    owed:\n    - {}\n",
        uuid::Uuid::from_u128(0x9a2),
        uuid::Uuid::from_u128(0x9b2),
        uuid::Uuid::from_u128(0x9a1),
        uuid::Uuid::from_u128(0x9b1),
        uuid::Uuid::from_u128(0xa5),
    );
    std::fs::write(
        &manifest,
        splat::content::formats::fixture(
            "Campaign Package/Package.md",
            &format!(
                "splat_id: {}\nsplat_kind: package\nsplat_name: Campaign package\nsplat_namespace: campaign\n{journal}",
                uuid::Uuid::from_u128(0x5e1f)
            ),
            "",
        )
        .unwrap(),
    )
    .unwrap();
    shell.update(|root, _, _| {
        let crate::gui::SplatRoot { app, ctx, .. } = root;
        app.campaign_content.check_now(ctx, &app.campaigns);
    });
    checked(&mut shell);
    let (rows, apply, refusal) = review(&mut shell);
    const FINISH: &str = "Moved Rod (item): finish its move";
    const WAITING: &str = "Waiting Rod (item): finish its move; Ash must be saved again";
    assert_eq!(
        rows.iter()
            .filter(|(words, ..)| words.contains("finish its move"))
            .cloned()
            .collect::<Vec<_>>(),
        [
            (FINISH.to_owned(), None, true),
            (
                WAITING.to_owned(),
                Some("Ash has no saved D&D Beyond data. Read the sheet first.".to_owned()),
                false
            ),
        ]
    );
    assert_eq!((apply.as_str(), refusal), ("Apply 1 change", None));
    shell.expect_bounds(FINISH, "the Finish row has its box");
    assert!(
        !shell.has_target(WAITING)
            && shell.has_target(
                "Waiting Rod · On hold · Ash has no saved D&D Beyond data. Read the sheet first."
            ),
        "the unavailable Finish row names the item, its status and its reason"
    );
    shell.expect_unclipped(&format!("Open {ASH} in Library"));
    shell.capture("campaign-content__21-package-finish-rows__1200x800");
    // Apply on the Finish row finishes it: the old note goes to its archive and the record goes.
    shell.click("Apply 1 change");
    checked(&mut shell);
    shell.expect_campaign_content();
    assert!(!active.path.join(GONE).exists());
    assert!(
        active
            .path
            .join("Campaign Package/Items/Gone Rod.md.splat-archive")
            .exists()
    );
    let (rows, ..) = review(&mut shell);
    assert!(
        rows.iter().any(|(words, ..)| words == WAITING)
            && !rows.iter().any(|(words, ..)| words == FINISH),
        "only the blocked Finish row stays: {rows:?}"
    );
    assert!(
        footer(&mut shell)
            .iter()
            .any(|words| words == "1 change applied. The old note is archived beside its path."),
        "{:?}",
        footer(&mut shell)
    );
    // A mixed report draws separate success and warning lines after reload.
    {
        use splat::character::campaign_package::{Applied, Left, Line, Move, Outcome, Proposal};
        let line = |name: &str, outcome: Outcome| Line {
            proposal: Proposal::for_tests("key", name, "item", Move::Forget, None),
            outcome,
        };
        let held = shell.update(|root, _, _| root.app.campaign_content.hold_apply(active_id(root)));
        held.finish_with(Applied::of_lines(vec![
            line("Orb", Outcome::Removed { archived: None }),
            line(
                "Staff",
                Outcome::Unfinished {
                    left: Left::Sheets(vec!["Ash".into()]),
                    error: "Could not save campaign copy.".into(),
                },
            ),
        ]));
        checked(&mut shell);
        shell.expect_campaign_content();
        shell.frame_cost(3);
        // R11: the kept line says what was applied; a warning under it says the rest.
        let done = "1 change applied.";
        let mixed = "Staff moved, but Ash must be saved again: Could not save campaign copy. \
                     Fix the problem and select Apply again.";
        let lines = toned(&mut shell);
        let at = |words: &str| lines.iter().position(|(_, said)| said == words);
        assert_eq!(lines[at(done).unwrap()].0, crate::design::Tone::Success);
        assert_eq!(lines[at(mixed).unwrap()].0, crate::design::Tone::Warning);
        assert!(
            shell.shows_text(done) && shell.shows_text(mixed),
            "both are drawn"
        );
        shell.capture("campaign-content__22-package-apply-report__1200x800");
        // #977 R3: an Undo's outcome is one kept result in the Apply's place, with its warning
        // inside it. Nothing of it is the page's answer; it ends as a plain result ends.
        use splat::character::campaign_package::Undone;
        for (undone, said, warning) in [
            (
                Undone::NeedsRepair("Rod.md could not be put back.".into()),
                None,
                "Undo did not work: Rod.md could not be put back. Review the affected notes before making another change.",
            ),
            (
                Undone::Done {
                    kept: Vec::new(),
                    faults: vec!["The folder Items did not sync.".into()],
                },
                Some("Apply undone."),
                "The folder Items did not sync.",
            ),
        ] {
            let held =
                shell.update(|root, _, _| root.app.campaign_content.hold_apply(active_id(root)));
            held.finish_undo(Applied::of_lines(Vec::new()), undone);
            checked(&mut shell);
            shell.expect_campaign_content();
            shell.frame_cost(3);
            assert!(
                shell.shows_text(warning)
                    && said.is_none_or(|said| shell.shows_text(said))
                    && !shell.shows_text(done)
                    && !shell.has_target("Undo apply"),
                "the Undo's outcome is drawn in the Apply's place: {:?}",
                toned(&mut shell)
            );
            assert_eq!(
                shell.read_app(|app| app.campaign_content.failure_words().map(str::to_owned)),
                None,
                "nothing of the Undo is the page's answer"
            );
            if said.is_none() {
                shell.capture("campaign-content__22b-package-undo-failed__1200x800");
            }
            // A newer plain result ends it, warning and all.
            shell.update_app(|app| {
                app.campaign_content
                    .show_applied(Applied::of_lines(Vec::new()))
            });
            shell.frame_cost(1);
            assert!(
                !shell.shows_text(warning),
                "the warning ends with its result"
            );
        }
        // #977 R1: an Apply whose record does not know what a file held before it has no Undo.
        // Its result says so, by the file, and shows no Undo.
        use splat::character::campaign_package::NotKnown;
        let held = shell.update(|root, _, _| root.app.campaign_content.hold_apply(active_id(root)));
        held.finish_with(Applied::not_known_for_tests(
            vec![line("Orb", Outcome::Removed { archived: None })],
            std::path::Path::new("Items/Orb.md"),
            NotKnown::Changed,
        ));
        checked(&mut shell);
        shell.expect_campaign_content();
        shell.frame_cost(3);
        let why = "1 change applied. This Apply has no Undo: another program changed Orb.md \
                   while Splat wrote it.";
        assert!(
            shell.shows_text(why) && !shell.has_target("Undo apply"),
            "the Apply says why it has no Undo, by the file: {:?}",
            toned(&mut shell)
        );
    }
    // The journal goes, so the review below holds the Spare Rods and Kept Rod only.
    std::fs::write(&manifest, &kept_manifest).unwrap();
    std::fs::remove_file(active.path.join(ASH)).unwrap();
    // Review finding 7: a long review is worded once, not on each redraw, and builds only the
    // rows in view; a tick words it again and changes the count.
    let spare_rods = |root: &std::path::Path| {
        for at in 0..16 {
            let path = format!("Campaign Package/Items/Spare Rod {at:02}.md");
            std::fs::write(
                root.join(&path),
                generated_note(
                    &path,
                    uuid::Uuid::from_u128(0x5000 + at),
                    &format!("Spare Rod {at:02}"),
                    personal,
                ),
            )
            .unwrap();
        }
    };
    spare_rods(&active.path);
    shell.update(|root, _, _| {
        let crate::gui::SplatRoot { app, ctx, .. } = root;
        app.campaign_content.check_now(ctx, &app.campaigns);
    });
    checked(&mut shell);
    let (rows, apply, _) = review(&mut shell);
    assert_eq!((rows.len(), apply.as_str()), (17, "Apply 16 changes"));
    let wordings = || crate::campaign_content::view::REVIEW_WORDINGS.get();
    let built = || super::packages::REVIEW_ROWS_BUILT.get();
    let worded = wordings();
    let per_frame = shell.frame_work(5, built) / 5;
    assert_eq!(wordings(), worded, "quiet frames word no row");
    assert!(
        per_frame > 0 && per_frame < rows.len(),
        "a frame builds only the rows in view: {per_frame} of {}",
        rows.len()
    );
    shell.capture("campaign-content__21a-review-selection__1200x800");
    let elsewhere = rows
        .iter()
        .filter(|(words, _, chosen)| *chosen && !shell.has_target(words))
        .count();
    assert!(
        (1..16).contains(&elsewhere)
            && shell.shows_text(&format!("{elsewhere} selected on other pages")),
        "count the ticks missing from this page ({elsewhere}): {:?}",
        shell.visible_words().collect::<Vec<_>>()
    );
    shell.click("id:review-next");
    shell.expect_no_target(
        "Spare Rod 00 (item): remove; no current entry uses it",
        "Next changes the rows",
    );
    shell.click("id:review-previous");
    shell.click("Spare Rod 00 (item): remove; no current entry uses it");
    assert_eq!(review(&mut shell).1, "Apply 15 changes");
    assert_eq!(wordings(), worded + 1, "the tick words the rows once");
    shell.click("Select all");
    assert_eq!(review(&mut shell).1, "Apply 16 changes");
    shell.click("Clear all");
    assert!(shell.shows_text("0 selected on other pages"));
    shell.click("Spare Rod 00 (item): remove; no current entry uses it");
    shell.click("Apply 1 change");
    checked(&mut shell);
    let left = (0..16)
        .filter(|at| {
            active
                .path
                .join(format!("Campaign Package/Items/Spare Rod {at:02}.md"))
                .exists()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        left,
        (1..16).collect::<Vec<_>>(),
        "only the selected note moved"
    );
    // Two equally named removals need distinct targets, including by keyboard.
    let rods =
        ["First", "Second"].map(|folder| format!("Campaign Package/Items/{folder}/Old Rod.md"));
    for (index, rod) in rods.iter().enumerate() {
        let file = active.path.join(rod);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            file,
            generated_note(
                rod,
                uuid::Uuid::from_u128(0x9234 + index as u128),
                "Old Rod",
                personal,
            ),
        )
        .unwrap();
    }
    check(&mut shell);
    shell.click("Clear all");
    let targets = rods.each_ref().map(|path| format!("{OLD_ROW} · {path}"));
    let names = review(&mut shell)
        .0
        .into_iter()
        .map(|(words, ..)| words)
        .collect::<Vec<_>>();
    assert!(
        targets.iter().all(|name| names.contains(name)),
        "both Old Rod paths are distinct"
    );
    for _ in 0..3 {
        if shell.has_target(&targets[0]) {
            break;
        }
        shell.click("id:review-next");
    }
    shell.click(&targets[0]);
    shell.click("Apply 1 change");
    checked(&mut shell);
    let archived = active.path.join(format!("{}.splat-archive", rods[0]));
    assert!(
        archived.exists() && active.path.join(&rods[1]).exists(),
        "only the first Old Rod is archived"
    );
    shell.click("Undo apply");
    checked(&mut shell);
    assert!(
        active.path.join(&rods[0]).exists() && !archived.exists(),
        "Undo restores the chosen Old Rod"
    );
    // R12: a long report is worded once, when it comes in; redraws word nothing.
    {
        use splat::character::campaign_package::{Applied, Line, Move, Outcome, Proposal};
        let report = Applied::of_lines(
            (0..40)
                .map(|at| Line {
                    proposal: Proposal::for_tests(
                        &format!("key {at}"),
                        &format!("Spare Rod {at:02}"),
                        "item",
                        Move::Forget,
                        None,
                    ),
                    outcome: Outcome::NotDone {
                        reason: "It has personal notes.".into(),
                        added: None,
                        archived: None,
                    },
                })
                .chain([Line {
                    proposal: Proposal::for_tests("key", "Orb", "item", Move::Forget, None),
                    outcome: Outcome::Removed { archived: None },
                }])
                .collect(),
        );
        let reports = || crate::campaign_content::APPLIED_WORDINGS.get();
        let before = reports();
        shell.update_app(move |app| app.campaign_content.show_applied(report));
        assert_eq!(
            reports(),
            before + 1,
            "the report is worded when it comes in"
        );
        shell.frame_cost(5);
        assert_eq!(reports(), before + 1, "quiet frames word no report");
    }
    // Review finding 4: with nothing unsaved, a close during an Apply waits for its writes,
    // then the window closes.
    let held = shell.update(|root, _, _| root.app.campaign_content.hold_apply(active_id(root)));
    let close = shell.update(|root, window, cx| root.should_close(window, cx));
    assert!(!close, "the window waits while Apply writes");
    assert!(!shell.closed_after_a_frame(), "still open during the Apply");
    shell.expect_unclipped("Stay open");
    assert!(shell.shows_text("Closing after Apply"));
    assert!(
        shell.read_app(|app| app.sessions.modal),
        "Save waits behind the close prompt"
    );
    shell.click("Stay open");
    assert_eq!(
        shell.read_app(|app| app.close_state.clone()),
        crate::CloseState::Open
    );
    assert!(!shell.read_app(|app| app.sessions.modal));
    shell.show_page(Page::Settings);
    assert!(!shell.close_window());
    // A worker ending without a reply is a failure. The idle poll alone must catch it.
    held.vanish();
    assert!(!shell.idle_until_closed(std::time::Duration::from_secs(1)));
    assert_eq!(shell.page(), Page::Campaign);
    assert!(shell.has_text(|line| line.contains("campaign package check stopped")));
    let held = shell.update(|root, _, _| root.app.campaign_content.hold_apply(active_id(root)));
    assert!(!shell.close_window());
    held.finish();
    assert!(
        shell.idle_until_closed(std::time::Duration::from_secs(1)),
        "the waiting close goes on after the worker ends"
    );
    drop(shell);

    let sizes = crate::gui::harness::layout(
        "campaign-package-review",
        Seed::Campaign,
        |shell| {
            shell.click("Campaign");
            shell.expect_campaign_content();
            let root = shell.campaign().path;
            review_folder(&root);
            spare_rods(&root);
            check(shell);
        },
        |shell| {
            shell.expect_unclipped("Select all");
            shell.expect_unclipped("Clear all");
            (0..16)
                .filter(|at| {
                    shell.has_target(&format!(
                        "Spare Rod {at:02} (item): remove; no current entry uses it"
                    ))
                })
                .count()
        },
    );
    assert!(
        sizes.minimum > 0
            && sizes.minimum < sizes.compact
            && sizes.compact < sizes.desktop
            && sizes.narrow == sizes.desktop
            && sizes.desktop < sizes.tall
            && sizes.tall == sizes.full_4k,
        "a taller review shows more choices before Next: {sizes:?}"
    );
}

fn active_id(root: &crate::gui::SplatRoot) -> uuid::Uuid {
    root.app.campaigns.active_campaign().expect("a campaign").id
}

/// Scenario `data-integrity`: Splat keeps what the DM wrote outside it. An encounter changed on
/// disk while its draft is open, a copied session note, a recording whose audio is gone, the
/// Timeline's prose, and the run and session folders moved away.
#[test]
fn data_integrity() {
    use std::fs;
    let mut shell = Shell::new("data-integrity", Seed::Campaign);
    let shown = |shell: &mut Shell, words: &str| shell.has_text(|text| text.contains(words));
    let all_texts = |shell: &mut Shell| shell.visible_words().collect::<Vec<_>>();
    let campaign = shell.campaign();
    // 01: the encounter's references written as list format, then a draft of it while the file
    // changes on disk: Save compares the draft with the file.
    let entries = splat::content::read_directory(&campaign.path).unwrap().0;
    let entry = entries
        .iter()
        .find(|entry| entry.name == "Shrine of Cinders")
        .unwrap();
    let path = campaign.path.join(&entry.path);
    let before = fs::read_to_string(&path).unwrap();
    let modules = shell.read_app(|app| app.campaigns.modules().to_vec());
    let catalogue = crate::content_workspace::Catalogue::load(&modules, Some(&campaign)).unwrap();
    let source = splat::content::list_formats::write_references(
        &before,
        catalogue.entries.values().map(|entry| &entry.entry),
    )
    .unwrap();
    fs::write(&path, &source).unwrap();
    shell.click("id:nav-Encounters");
    let edit = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with("id:edit:") && name.contains("Shrine of Cinders")
    })
    .unwrap_or_else(|| panic!("Shrine of Cinders' Edit"));
    shell.click(&edit);
    shell.replace_in("Encounter name", "Cinders at dawn");
    let disk = source.replace("splat_schema: 2", "tags: [dawn]\nsplat_schema: 2");
    fs::write(&path, format!("{disk}\nDM's outside account.\n")).unwrap();
    shell.press("ctrl-s");
    assert!(
        shell.has_target("Overwrite with my draft") && shell.has_target("Use disk version"),
        "the two ways on"
    );
    assert!(shown(&mut shell, "your draft says “Cinders at dawn”"));
    shell.click("Compare source text");
    assert!(
        shown(&mut shell, "1 line differs"),
        "only the name differs in the disk's layout: {:?}",
        all_texts(&mut shell)
    );
    shell.capture("data-integrity__01-encounter-disk-comparison__1200x800");
    // Keeping the draft keeps the disk's own properties.
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    let saved = fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains("tags: [dawn]") && saved.contains("Cinders at dawn"),
        "the draft's name and the disk's property"
    );
    shell.click("id:encounter-back");
    // 02: a session note copied outside Splat: both files claim one session.
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "A long meeting name");
    let folder = crate::sessions::folder(&campaign).unwrap();
    let note = crate::sessions::list_notes(&folder).remove(0);
    let copy = folder.join("Session 0.md");
    fs::copy(&note.path, &copy).unwrap();
    shell.update_app(|app| app.sessions.refresh());
    let claim = format!(
        "{} and Session 0.md claim to be the same session.",
        note.path.file_name().unwrap().to_string_lossy()
    );
    let separate = "Make Session 0.md a separate session";
    assert!(
        shown(&mut shell, &claim) && shell.has_target(separate),
        "{:?}",
        all_texts(&mut shell)
    );
    shell.capture("data-integrity__02-session-copy__1200x800");
    // 03: the copy made a separate session, with an Undo.
    shell.click(separate);
    assert!(
        shown(&mut shell, "Session 0.md is now a separate session.")
            && shell.has_target("Undo separate session"),
        "{:?}",
        all_texts(&mut shell)
    );
    assert_eq!(crate::sessions::list_notes(&folder).len(), 2);
    shell.capture("data-integrity__03-session-copy-repaired__1200x800");
    // Undo keeps the original as the known session.
    shell.click("Undo separate session");
    assert_eq!(crate::sessions::list_notes(&folder)[0].path, note.path);
    fs::remove_file(&copy).unwrap();
    shell.update_app(|app| app.sessions.refresh());
    // 04: a recording whose audio is gone keeps its summary and transcript.
    let made = crate::sessions::recordings_folder(&folder, note.id);
    fs::create_dir_all(&made).unwrap();
    fs::write(
        made.join("Evening.transcript.md"),
        "# Raw transcript\n\nThe party crossed the bridge.",
    )
    .unwrap();
    fs::write(
        made.join("Evening.summary.md"),
        "# Summary\n\nThe party reached the mill.",
    )
    .unwrap();
    let id = note.id;
    shell.update_app(move |app| {
        app.sessions.select(None);
        app.sessions.select(Some(id));
    });
    shell.choose_menu("Left panel view", "Recordings");
    assert!(
        shown(&mut shell, "Audio removed")
            && shell.has_target("Summary")
            && shell.has_target("Raw transcript"),
        "{:?}",
        all_texts(&mut shell)
    );
    assert!(!shown(&mut shell, "Audio removed ·"));
    shell.capture("data-integrity__04-recording-audio-removed__1200x800");
    // 05: the Timeline keeps a paragraph the DM wrote in its file.
    shell.click("Timeline");
    let timeline = folder.join("Timeline.md");
    shell.update_app(|app| {
        let timeline = &mut app.timeline;
        timeline.add(crate::timeline::Kind::Travel, None);
        timeline.events_mut()[0].notes = (1..=48)
            .map(|day| format!("Day {day}: The party followed the river."))
            .collect::<Vec<_>>()
            .join("\n");
        timeline.run_open = true;
        timeline.save();
        timeline.run_open = false;
    });
    let text = format!(
        "{}DM's paragraph.\n",
        fs::read_to_string(&timeline).unwrap()
    );
    fs::write(&timeline, &text).unwrap();
    shell.update_app(|app| {
        app.timeline.reload();
        app.timeline.touch();
        app.timeline.save();
    });
    assert_eq!(fs::read_to_string(&timeline).unwrap(), text);
    assert!(
        shown(&mut shell, "1 event"),
        "the page counts the one journey: {:?}",
        all_texts(&mut shell)
    );
    shell.capture("data-integrity__05-timeline-keeps-outside-prose__1200x800");
    // 06: the run folder moved away: Encounters says so once, and offers Edit run folder.
    let runs = shell.read_app(|app| app.encounters.saved_runs());
    let run_folder = runs
        .iter()
        .next()
        .expect("a saved run")
        .path
        .parent()
        .unwrap()
        .to_owned();
    let run_bytes = |folder: &std::path::Path| {
        let mut files: Vec<_> = fs::read_dir(folder)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| (entry.file_name(), fs::read(entry.path()).ok()))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        files
    };
    let bytes_before = run_bytes(&run_folder);
    assert!(!bytes_before.is_empty());
    let moved = campaign.path.join("Moved runs");
    fs::rename(&run_folder, &moved).unwrap();
    shell.click("id:nav-Encounters");
    let active = campaign.clone();
    shell.update_app(move |app| app.encounters.read_runs_again(&active));
    const UNFINISHED_GONE: &str =
        "Splat cannot find the run folder, so it cannot show unfinished runs.";
    const ENDED_GONE: &str = "Splat cannot find the run folder, so it cannot show ended fights.";
    assert!(
        shown(&mut shell, "Splat cannot find the run folder ")
            && shell.has_target("Edit run folder"),
        "{:?}",
        all_texts(&mut shell)
    );
    assert!(
        shown(&mut shell, UNFINISHED_GONE)
            && shown(&mut shell, ENDED_GONE)
            && !shown(&mut shell, "No unfinished runs")
            && !shown(&mut shell, "No unfinished fights")
            && !shown(&mut shell, "No ended fights yet"),
        "the lists say the folder cannot be found: {:?}",
        all_texts(&mut shell)
    );
    shell.expect_no_target("Resume fight", "no Resume");
    shell.capture("data-integrity__06-run-folder-gone__1200x800");
    // Edit run folder opens the run folder, with the Session folder on Link and folder.
    shell.click("Edit run folder");
    assert!(
        shell
            .read(|root| root.app.page == Page::Campaign
                && root.app.campaign_tab() == CampaignTab::Link),
        "Edit run folder opens Link and folder"
    );
    shell.expect_bounds("Save run folder", "with the run folder");
    // The keyboard is in the run folder field: the DM types there at once.
    let before = shell.read_app(|app| app.encounters.folder(CombatFolder::Runs).map(str::to_owned));
    shell.type_text(" x");
    assert_eq!(
        shell.read(|root| root
            .app
            .encounters
            .folder(CombatFolder::Runs)
            .map(str::to_owned)),
        before.map(|folder| format!("{folder} x")),
        "Edit run folder puts the keyboard in the run folder field"
    );
    shell.click("id:run-folder-discard");
    // The folder back: Encounters shows its runs again, with Resume, and their files keep
    // their bytes.
    fs::rename(&moved, &run_folder).unwrap();
    shell.click("id:nav-Encounters");
    let active = campaign.clone();
    shell.update_app(move |app| app.encounters.read_runs_again(&active));
    assert!(
        !shown(&mut shell, UNFINISHED_GONE) && !shown(&mut shell, ENDED_GONE),
        "Encounters no longer says the folder is gone: {:?}",
        all_texts(&mut shell)
    );
    shell.expect_bounds(
        "Resume fight",
        "the paused run's row and its Resume are back",
    );
    assert_eq!(run_bytes(&run_folder), bytes_before);
    // 07: the session folder moved away: the page says so, with Edit session folder, and no New
    // session.
    shell.click("Session");
    fs::rename(&folder, campaign.path.join("Moved sessions")).unwrap();
    shell.update_app(|app| app.sessions.refresh());
    assert!(
        shown(&mut shell, "Session folder not found")
            && shown(&mut shell, "It may have been moved or renamed.")
            && shell.has_target("Edit session folder"),
        "{:?}",
        all_texts(&mut shell)
    );
    assert!(!shell.has_target("New session"));
    assert!(!shown(&mut shell, "1 session"));
    shell.capture("data-integrity__07-session-folder-gone__1200x800");
    shell.click("Edit session folder");
    shell.expect_unclipped("Session folder");
    let before = shell.read_app(|app| app.sessions.folder_text().to_owned());
    shell.type_text(" x");
    assert_eq!(
        shell.read_app(|app| app.sessions.folder_text().to_owned()),
        format!("{before} x")
    );
    crate::hermetic::closed::next_folder(campaign.path.join("Moved sessions"));
    shell.click("Browse for session folder");
    assert_eq!(
        shell.read_app(|app| app.sessions.folder_text().to_owned()),
        "Moved sessions"
    );
    shell.expect_unclipped("Save session folder");
    shell.click("id:session-folder-discard");
    assert_eq!(
        shell.read_app(|app| app.sessions.folder_text().to_owned()),
        before
    );
}

#[test]
fn list_formats_campaign() {
    use crate::gui::harness::{list_capture, list_formats};
    use std::fs;
    list_formats("list-campaign", |shell, size| {
        // Two packages with equal names and relative paths need the same creature.
        let cultist = crate::fixtures::module_entry_id("ember_cultist");
        let mut document =
            crate::content_workspace::CampaignDocument::load(&shell.campaign()).unwrap();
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
        assert_ne!(before, after);
        fs::write(&path, &after).unwrap();
        shell.click("Campaign");
        shell.expect_campaign_content();
        shell.click("Reload from disk");
        shell.expect_campaign_content();
        assert!(shell.has_target("Use Ashen Marches"));
        expect_mixed_package(shell);
        let add = shell.expect_bounds("Add package…", "the source list action");
        let edge = shell.expect_bounds("Resize campaign packages column", "the source list edge");
        assert!(
            add.top() >= edge.top() && add.right() <= edge.left(),
            "Add package belongs in the source column clear of its splitter: {add:?} {edge:?}"
        );
        list_capture(shell, size, "02-package-off");
        assert_eq!(fs::read_to_string(&path).unwrap(), after);
        // A missing entry alone is a repair, even when Campaign.md has no flags.
        shell.expect_unclipped("1 content issue to repair");
        shell.click("Show missing entries");
        shell.expect_unclipped("Repair Lost Patrol in Library · line 13");
        list_capture(shell, size, "02b-missing-entry");
        if size == "1200x800" {
            let extra = after.replacen(
                "## Packages",
                &format!(
                    "## Packages\n\n- [x] Missing ^{}",
                    crate::hermetic::new_uuid()
                ),
                1,
            );
            fs::write(&path, extra).unwrap();
            shell.click("Reload from disk");
            shell.expect_campaign_content();
            shell.expect_unclipped("Remove from this campaign");
            for stage in ["missing", "removed"] {
                assert!(
                    shell.has_target("Repair Lost Patrol in Library · line 13"),
                    "Lost Patrol stays repairable with package {stage}"
                );
                shell.click("Repair Lost Patrol in Library · line 13");
                assert!(
                    shell.has_text(|s| s.starts_with("Line 13:") && s.contains("Replace the link")),
                    "open Lost Patrol on line 13 with package {stage}"
                );
                shell.click("Campaign");
                shell.expect_campaign_content();
                if stage == "missing" {
                    shell.click("Remove from this campaign");
                    shell.expect_campaign_content();
                }
            }
            fs::write(&path, &after).unwrap();
            shell.click("Reload from disk");
            shell.expect_campaign_content();
        }
        let broken = shell.campaign().path.join("Broken.md");
        fs::write(&broken, "---\nsplat_schema: 2\nsplat_id: [\n---\n").unwrap();
        shell.click("Reload from disk");
        shell.expect_campaign_content();
        shell.expect_unclipped("Repair");
        shell.expect_unclipped("Repair Lost Patrol in Library · line 13");
        fs::remove_file(broken).unwrap();
        shell.click("1 content issue to repair");
        let flagged = flagged_manifest(&after);
        fs::write(&path, &flagged).unwrap();
        shell.click("Reload from disk");
        shell.expect_campaign_content();
        assert!(shell.has_target("Choose in Rules and runs"));
        list_capture(shell, size, "03-flagged-rule");
        let heading = "2 content issues to repair";
        shell.click(heading);
        shell.expect_no_target("Choose in Rules and runs", "the repair list is closed");
        shell.pointer_batch(vec![
            crate::gui::harness::pointer::hover(Default::default()),
        ]);
        let picture = shell.capture_pixels(&format!("list-formats__03b-issues-closed__{size}"));
        let bounds = shell.expect_bounds(heading, "the count stays visible");
        let warning = gpui::Rgba::from(crate::gui::theme::colors().result.warning);
        let rgb = [warning.r, warning.g, warning.b].map(|c| (c * 255.0).round() as u8);
        let scale = picture.width() as f32 / f32::from(shell.size().width);
        let pixel = |p| (f32::from(p) * scale) as u32;
        assert!(
            (pixel(bounds.top())..pixel(bounds.bottom())).any(|y| {
                (pixel(bounds.left())..pixel(bounds.right())).any(|x| {
                    let ink = picture.get_pixel(x, y);
                    (0..3).all(|i| ink[i].abs_diff(rgb[i]) <= 8)
                })
            }),
            "the closed issue count keeps its warning colour"
        );
        shell.click(heading);
        shell.focus_window_again();
        shell.expect_campaign_content();
        shell.click("Choose in Rules and runs");
        assert!(shell.has_target("Roll NPC initiative"));
        list_capture(shell, size, "04-flagged-choice");
        assert_eq!(fs::read_to_string(&path).unwrap(), flagged);
        shell.click_through(&["Roll NPC initiative", "Individually", "Save run settings"]);
        let repaired = fs::read_to_string(&path).unwrap();
        assert!(
            !repaired.contains("Imaginary initiative"),
            "{:?}",
            shell.visible_words().collect::<Vec<_>>()
        );
        assert!(repaired.contains(&task.replacen("[x]", "[ ]", 1)));
        list_capture(shell, size, "05-repaired-choice");

        // An outside change breaks two slots in the same encounter while a rule is flagged.
        let wolf = shell.read_app(|app| {
            app.campaigns.modules()[0]
                .path
                .join("Creatures/Cinder Wolf.md")
        });
        fs::rename(&wolf, wolf.with_extension("aside")).unwrap();
        fs::write(&path, &flagged).unwrap();
        shell.click_through(&["Packages", "Reload from disk"]);
        shell.expect_campaign_content();
        shell.press("ctrl-k");
        shell.expect_index();
        list_capture(shell, size, "06-issues-beside-lookup");
        // Even beside Lookup, the last user is reachable from the row menu.
        shell.replace_in("Find a needed entry", "Ember Cultist");
        shell.press("down shift-f10");
        let users = shell.read_app(|app| app.campaign_content.needed_users(cultist));
        assert!(users.len() > 1);
        let (last, name) = users.last().unwrap();
        assert_eq!(
            (*last, name.as_str()),
            (
                splat::character::stable_id("visual:encounter:Shrine of Cinders"),
                "Shrine of Cinders · Encounters/Shrine of Cinders.md"
            ),
            "the list of users includes the last encounter with its path"
        );
        let action = format!("Open {name}");
        shell.expect_unclipped(Query::menu(&action));
        let edge = shell.expect_bounds("Resize campaign packages column", "the package list edge");
        let menu = crate::gui::kit::probe::layout::menu_bounds().expect("the needed entry menu");
        assert!(
            menu.left() >= edge.right(),
            "the needed entry menu {menu:?} crosses the package splitter {edge:?}"
        );
        let entry = shell.target_starting("Ember Cultist · ");
        let row = shell.expect_bounds(&entry, "the entry whose users are shown");
        assert!(
            menu.bottom() <= row.top() || menu.top() >= row.bottom(),
            "the needed entry menu {menu:?} covers its own row {row:?}"
        );
        list_capture(shell, size, "06b-needed-users");
        shell.click(Query::menu(&action));
        shell.expect_index();
        assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(*last));
        for (folder, user) in guides {
            shell.click("Find a needed entry");
            shell.press("down shift-f10");
            let action = format!("Open {folder} · Book · Guide · Guide.md");
            shell.expect_unclipped(Query::menu(&action));
            shell.click(Query::menu(&action));
            shell.expect_index();
            assert_eq!(
                shell.read_app(|app| app.lookup.current_id()),
                Some(user),
                "the package folder identifies the file that opens in Lookup"
            );
            assert!(
                shell.shows_text(&format!("Rule · {folder} · Book")),
                "Lookup names the same package folder as the menu"
            );
        }
        let both_guides = |words: &str| {
            ["north", "south"]
                .iter()
                .all(|folder| words.contains(&format!("{folder} · Book · Guide · Guide.md")))
        };
        assert!(
            shell.has_text(|words| words.contains("needed by ") && both_guides(words)),
            "the dependency summary identifies both Guides"
        );
        let row = shell.read_app(|app| app.campaign_content.entry_row(cultist).unwrap());
        assert!(
            row.needed.as_deref().is_some_and(both_guides)
                && row.locked.as_deref().is_some_and(both_guides),
            "the package row and locked choice identify both Guides"
        );
        shell.click("Clear package search");
        shell.expect_unclipped("3 content issues to repair · 1 affected encounter");
        shell.expect_unclipped("Open Bridge Ambush");
        // The two repairs name the same file but belong to different member rows.
        for (at, id, step) in [
            (
                0,
                crate::fixtures::module_entry_id("cinder_wolf"),
                "07-missing-wolf",
            ),
            (
                1,
                splat::character::stable_id("visual:group:lost:creature"),
                "08-missing-member",
            ),
        ] {
            let choices = [14, 13].map(|line| {
                shell.expect_unclipped(&format!("Repair Lost Patrol in Library · line {line}"))
            });
            let repairs = crate::gui::kit::probe::names()
                .into_iter()
                .filter(|name| name.starts_with("Repair Lost Patrol in Library · line "))
                .count();
            assert_eq!(repairs, choices.len(), "one repair per broken link");
            shell.click_at(choices[at].center());
            assert!(shell.library_source_open());
            list_capture(shell, size, step);
            // The selected link gets repair advice. The other keeps its warning.
            let (selected, other) = if at == 0 { (14, 13) } else { (13, 14) };
            let advice = format!("Line {selected}:");
            assert!(shell.has_text(|s| s.starts_with(&advice) && s.contains("Replace the link")));
            assert!(shell.shows_text(&format!("Line {other}: This link names no entry.")));
            if size != "960x1080" {
                // The narrowest view shows only the editor beside Lookup.
                let lost = shell.target_starting("Lost Patrol · ");
                assert!(lost.contains("2 broken links"), "{lost}");
            }
            let compact_filters = |shell: &mut Shell| {
                shell.expect_no_target("Sections", "sections fold beside Lookup");
                for name in ["What the Library shows value", "Section value"] {
                    let value = shell.expect_unclipped(name);
                    assert_eq!(value.size.height, Type::Body.line_px(), "{name}");
                }
            };
            if size == "1200x800" {
                compact_filters(shell);
            }
            let draft = shell.library_draft();
            let row = draft
                .lines()
                .find(|line| line.contains(&id.to_string()))
                .expect("member row");
            shell.type_text("x");
            assert_eq!(
                shell.library_draft(),
                draft.replacen(row, &format!("x{row}"), 1),
                "Repair gives the keyboard to the row for {id}"
            );
            if size == "1200x800" && at == 1 {
                shell.click("Campaign");
                shell.click("Add package…");
                assert_eq!(
                    shell.page(),
                    Page::Campaign,
                    "the draft blocks package management"
                );
                shell.click("Return to Library draft");
                assert!(shell.library_source_open());
                assert_eq!(
                    shell.library_draft(),
                    draft.replacen(row, &format!("x{row}"), 1)
                );
                shell.click("Markdown editor");
            }
            shell.press("ctrl-z");
            assert_eq!(shell.library_draft(), draft);
            if size == "1200x800" {
                // Widening Lookup hides the list before it squeezes the editor.
                let before = shell.expect_unclipped("Markdown editor").size.width;
                let edge = shell.expect_unclipped("Resize Lookup column").center();
                shell.drag(edge, gpui::point(edge.x - gpui::px(60.), edge.y));
                for name in ["What the Library shows value", "Section value"] {
                    shell.expect_no_target(name, "the editor uses the list's space");
                }
                assert!(shell.expect_unclipped("Markdown editor").size.width >= before);
                let edge = shell.expect_unclipped("Resize Lookup column").center();
                shell.click_at_count(edge, 1);
                shell.click_at_count(edge, 2);
                compact_filters(shell);
                assert_eq!(shell.expect_unclipped("Markdown editor").size.width, before);
            }
            shell.click("Campaign");
            shell.expect_campaign_content();
        }
        if size == "1200x800" {
            // Both Guides have the same name, path and missing reference.
            let file = shell.read_app(|app| {
                app.campaigns.modules()[0]
                    .path
                    .join("Creatures/Ember Cultist.md")
            });
            fs::rename(&file, file.with_extension("aside")).unwrap();
            shell.click("Reload from disk");
            shell.expect_campaign_content();
            let active = shell.campaign();
            let issues = shell.update_app(|app| app.campaign_content.issues(&active).unwrap());
            let labels = issues
                .missing
                .into_iter()
                .flat_map(|(_, actions)| actions)
                .map(|(name, _)| name)
                .collect::<Vec<_>>();
            for folder in ["north", "south"] {
                assert!(
                    labels.iter().any(|label| label.starts_with(&format!(
                        "Repair {folder} · Book · Guide · Guide.md in Library"
                    ))),
                    "identify each Guide repair by folder: {labels:?}"
                );
            }
        }
    });
}
