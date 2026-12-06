//! Settings: screenshots of the `settings` and `empty` scenarios' main states, and the
//! account tab's flows (Connect's reason, Edit details with Discard and its Undo, Remove with
//! its confirm, Add campaign).
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::settings::Account;
use crate::{Page, SettingsTab};
use gpui::{px, size};

fn settings(name: &str, seed: Seed) -> Shell {
    let mut shell = Shell::new(name, seed);
    shell.click("Settings");
    assert_eq!(shell.read(|root| root.app.page), Page::Settings);
    shell
}

/// The state the `settings` scenario's campaign steps start from (after the account steps): the
/// paused run read, the cookie typed, and the account connected and then lost, so the party's sync
/// stopped and the rail says so.
fn after_the_account_steps(shell: &mut Shell) {
    shell.settle();
    shell.update(|root, _, _| root.app.settings.simulate(Account::Connected));
    // Combat sync starts once the party's sheet is read (on a thread).
    for _ in 0..200 {
        if shell.read(|root| root.app.party.combat.enabled) {
            break;
        }
        shell.wait(std::time::Duration::from_millis(50));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    shell.update(|root, _, _| {
        root.app.settings.simulate(Account::NotConnected);
        root.app.settings.set_cookie("synthetic-not-a-real-cookie");
    });
    shell.settle();
    assert!(
        shell.read(|root| root.app.party.sync_stopped),
        "the party's sync stopped with the account"
    );
}

/// The connect form: Connect waits for a cookie and says why; a typed cookie makes it the
/// primary action; each account state has its words.
#[test]
fn account_states() {
    let mut shell = settings("settings", Seed::Campaign);
    shell.update(|root, _, _| root.app.settings.simulate(Account::NotConnected));
    shell.capture("settings__01-connect-form__1200x800");
    shell.click("Paste sign-in cookie");
    shell.type_text("synthetic-not-a-real-cookie");
    assert_eq!(
        shell.read(|root| root.app.settings.cookie().to_owned()),
        "synthetic-not-a-real-cookie"
    );
    shell.capture("settings__03-cookie-entered__1200x800");
    for (state, step) in [
        (Account::Busy, "05-account-connecting"),
        (Account::Connected, "06-account-connected"),
        (Account::KeyringWarning, "07-account-keyring-warning"),
        (Account::Failed, "04-connect-failed"),
    ] {
        shell.update(|root, _, _| root.app.settings.simulate(state));
        shell.capture(&format!("settings__{step}__1200x800"));
    }
    // Connected: Disconnect is there, and the sign-in form is not.
    shell.update(|root, _, _| root.app.settings.simulate(Account::Connected));
    assert!(shell.bounds("Disconnect").is_some());
    assert!(shell.bounds("Paste sign-in cookie").is_none());
    // The keyring warning names the sign-in; its Connect again opens the sign-in form, whose
    // cookie field asks for the keyboard.
    shell.update(|root, _, _| root.app.settings.simulate(Account::KeyringWarning));
    assert!(shell.bounds("Paste sign-in cookie").is_none());
    shell.click("Connect again");
    assert!(shell.read(|root| root.app.settings.signing_in_again()));
    assert!(shell.bounds("Paste sign-in cookie").is_some());
    // The cookie's help, last in the scenario, after the account was lost.
    after_the_account_steps(&mut shell);
    shell.click("How to get your sign-in cookie");
    assert!(shell.read(|root| root.pages.settings.cookie_help_open));
    shell.capture("settings__14-cookie-help__1200x800");
    shell.click("How to get your sign-in cookie");
    assert!(!shell.read(|root| root.pages.settings.cookie_help_open));
    let mut shell = Shell::with_size("settings", Seed::Campaign, size(px(960.0), px(640.0)));
    shell.click("Settings");
    shell.update(|root, _, _| root.app.settings.simulate(Account::NotConnected));
    shell.capture("settings__01-connect-form__960x640");
    // Narrow, the account is a compact line until the DM asks to connect.
    assert!(shell.bounds("Paste sign-in cookie").is_none());
    shell.click("Connect…");
    assert!(shell.bounds("Paste sign-in cookie").is_some());
    // Connected, the narrow account opens its sign-in and Disconnect as a caret section.
    shell.update(|root, _, _| {
        root.pages.settings.compact_open = false;
        root.app.settings.simulate(Account::Connected);
    });
    assert!(shell.bounds("Disconnect").is_none());
    shell.click("Sign-in details");
    assert!(shell.read(|root| root.pages.settings.sign_in_details_open));
    assert!(shell.bounds("Disconnect").is_some());
    // The header has the keyboard after the press: Enter closes it and opens it again.
    shell.press("enter");
    assert!(
        !shell.read(|root| root.pages.settings.sign_in_details_open),
        "Enter closes the section"
    );
    shell.press("enter");
    assert!(
        shell.read(|root| root.pages.settings.sign_in_details_open),
        "Enter opens the section"
    );
    assert!(shell.bounds("Disconnect").is_some());
}

/// The campaign list: Edit details opens the form under its row; an edit says Unsaved; Discard
/// brings the saved words back with an Undo in the footer, whose press puts the edit back.
#[test]
fn edit_details_discard_and_undo() {
    let mut shell = settings("settings", Seed::Campaign);
    after_the_account_steps(&mut shell);
    shell.capture("settings__08-campaign-list__1200x800");
    let first = shell.read(|root| root.app.campaigns.all()[0].clone());
    shell.click(&format!("id:campaign-edit-{}", first.id));
    assert_eq!(
        shell.read(|root| root.app.campaigns.editing()),
        Some(first.id)
    );
    assert!(shell.read(|root| root.app.campaigns.form_unchanged()));
    shell.capture("settings__09-edit-campaign__1200x800");
    shell.click(&format!("id:campaign_name-{}", first.id));
    shell.type_text(" Draft");
    assert!(!shell.read(|root| root.app.campaigns.form_unchanged()));
    // The details form is a registered form: the rail names its draft, and closing asks first.
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, _)| text == "Campaign details draft")
    );
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, _)| text == "Campaign details have unsaved changes.")
    );
    shell.click("Keep editing");
    shell.click("Discard");
    assert_eq!(
        shell.read(|root| root.app.campaigns.form_words().0.to_owned()),
        first.name
    );
    assert!(shell.bounds("Undo discard of Campaign details").is_some());
    shell.capture("settings__11-campaign-details-discarded__1200x800");
    shell.click("Undo discard of Campaign details");
    assert_eq!(
        shell.read(|root| root.app.campaigns.form_words().0.to_owned()),
        format!("{} Draft", first.name)
    );
    assert!(shell.bounds("Undo discard of Campaign details").is_none());
    // Cancel ends the edit (after Discard brings the saved words back).
    shell.click("Discard");
    shell.click("Cancel");
    assert_eq!(shell.read(|root| root.app.campaigns.editing()), None);
    // Review 2 P2: a form opened before a campaign change is blocked does not commit under the
    // block. B's details form is open; an unsaved NPC in Lookup blocks the change; Save details
    // (and Enter) refuse, and B neither becomes active nor takes the new name.
    let active = shell.read(|root| root.app.campaigns.active_id());
    let other = shell.read(|root| {
        root.app
            .campaigns
            .all()
            .iter()
            .find(|campaign| Some(campaign.id) != active)
            .cloned()
            .expect("a campaign that is not active")
    });
    shell.click(&format!("id:campaign-edit-{}", other.id));
    shell.click(&format!("id:campaign_name-{}", other.id));
    shell.type_text(" Renamed");
    shell.update(|root, _, _| root.app.lookup.generate());
    assert_eq!(
        shell.read(|root| root.app.blocked_switch()),
        Some("Save or discard your changes to change campaigns.")
    );
    shell.click("Save details");
    shell.press("enter");
    let stored = |shell: &mut Shell| {
        shell.read(|root| {
            root.app
                .campaigns
                .all()
                .iter()
                .find(|campaign| campaign.id == other.id)
                .map(|campaign| campaign.name.clone())
        })
    };
    assert_eq!(
        shell.read(|root| root.app.campaigns.active_id()),
        active,
        "the blocked Save did not change the active campaign"
    );
    assert_eq!(stored(&mut shell), Some(other.name.clone()));
    assert_eq!(
        shell.read(|root| root.app.campaigns.editing()),
        Some(other.id),
        "the form and its draft stay"
    );
    // Without the block, Ctrl+S in the field presses Save details: B's details change, and the
    // open campaign stays open (a save of details opens nothing).
    shell.update(|root, _, _| root.app.lookup.discard_generated());
    // On another tab the form is not on screen: Ctrl+S there saves nothing of it.
    shell.click("Recording and processing");
    shell.press("ctrl-s");
    assert_eq!(
        stored(&mut shell),
        Some(other.name.clone()),
        "Ctrl+S does not save a form that is not on screen"
    );
    shell.click("Account and campaigns");
    shell.click(&format!("id:campaign_name-{}", other.id));
    shell.press("ctrl-s");
    assert_eq!(stored(&mut shell), Some(format!("{} Renamed", other.name)));
    assert_eq!(shell.read(|root| root.app.campaigns.active_id()), active);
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
    let switcher = crate::gui::kit::probe::names()
        .into_iter()
        .find(|name| name.starts_with("Active campaign: "))
        .expect("the switcher");
    shell.click(&switcher);
    shell.click("Add campaign");
    assert_eq!(shell.read(|root| root.app.page), Page::Settings);
    assert!(
        shell.read(|root| root.pages.settings.add_open),
        "the add form opens"
    );
    let second = shell.read(|root| root.app.campaigns.all()[1].clone());
    let count = shell.read(|root| root.app.campaigns.all().len());
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.capture("settings__13-campaign-row-menu__1200x800");
    shell.click("Remove…");
    assert!(shell.bounds("Remove from Splat").is_some());
    shell.capture("settings__10-confirm-remove-campaign__1200x800");
    shell.press("escape");
    assert!(shell.bounds("Remove from Splat").is_none());
    assert_eq!(shell.read(|root| root.app.campaigns.all().len()), count);
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.click("Remove…");
    shell.click("Remove from Splat");
    assert_eq!(shell.read(|root| root.app.campaigns.all().len()), count - 1);
    assert!(shell.read(|root| !root.app.campaigns.all().iter().any(|c| c.id == second.id)));
    let order = |shell: &mut Shell| {
        shell.read(|root| {
            root.app
                .campaigns
                .all()
                .iter()
                .map(|c| c.id)
                .collect::<Vec<_>>()
        })
    };
    let active = |shell: &mut Shell| shell.read(|root| root.app.campaigns.active_id());
    // A: the open campaign's removal opens the first one left, and says so with Undo. The
    // earlier removal's result (B, unrelated) stays, with its own Undo: one result per campaign.
    let first = shell.read(|root| root.app.campaigns.active_campaign().expect("one is open"));
    let before = order(&mut shell);
    shell.click(&format!("id:campaign-more-{}", first.id));
    shell.click("Remove…");
    shell.click("Remove from Splat");
    assert!(
        active(&mut shell).is_some_and(|id| id != first.id),
        "another opens"
    );
    assert!(
        shell
            .bounds(&format!("Undo remove {}", second.name))
            .is_some(),
        "B keeps its own Undo"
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
    shell.update(|root, _, cx| root.show_page(Page::Settings, cx));
    // Undo of A by Ctrl+Z, which presses the newest Undo of the campaigns pane (A's, the newer
    // of the two): its registration comes back at its place, open again; B stays removed. The
    // key is held down across a frame: it acts once.
    shell.key_down("ctrl-z");
    shell.key_down("ctrl-z");
    shell.key_up("ctrl-z");
    assert!(
        shell.read(|root| !root.app.campaigns.all().iter().any(|c| c.id == second.id)),
        "B stays removed"
    );
    assert_eq!(order(&mut shell), before);
    assert_eq!(active(&mut shell), Some(first.id));
    assert!(
        shell
            .bounds(&format!("Undo remove {}", first.name))
            .is_none()
    );
    assert!(
        shell
            .bounds(&format!("Undo remove {}", second.name))
            .is_some(),
        "B's Undo stays"
    );
    // Undo of B: only the registration comes back; the editor's words stay in its file.
    shell.click(&format!("Undo remove {}", second.name));
    assert!(shell.read(|root| root.app.campaigns.all().iter().any(|c| c.id == second.id)));
    assert_eq!(
        std::fs::read_to_string(&manifest).unwrap(),
        renamed,
        "Undo writes no campaign file"
    );
    // After Splat's own later save, Undo puts back only that campaign's entry: the later save
    // stays (a third campaign opened since), and the removed one does not open over it.
    shell.click(&format!("id:campaign-more-{}", first.id));
    shell.click("Remove…");
    shell.click("Remove from Splat");
    let third = shell.read(|root| {
        root.app
            .campaigns
            .all()
            .iter()
            .find(|c| c.id != second.id && Some(c.id) != root.app.campaigns.active_id())
            .map(|c| c.id)
            .expect("a third campaign")
    });
    shell.update(|root, _, _| root.app.campaigns.open_campaign(third));
    assert_eq!(active(&mut shell), Some(third));
    shell.click(&format!("Undo remove {}", first.name));
    assert!(
        shell.read(|root| root.app.campaigns.all().iter().any(|c| c.id == first.id)),
        "the removed campaign is back"
    );
    assert_eq!(active(&mut shell), Some(third), "the later save stays");
    shell.update(|root, _, _| root.app.campaigns.open_campaign(first.id));
    // A Campaign.md gone since the removal: Undo refuses, and makes no file.
    shell.click(&format!("id:campaign-more-{}", second.id));
    shell.click("Remove…");
    shell.click("Remove from Splat");
    std::fs::remove_file(&manifest).unwrap();
    // Ctrl+Z does what the Undo does: it refuses, and says why.
    shell.press("ctrl-z");
    shell.settle();
    let why = format!("Undo cannot put {} back", second.name);
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name.starts_with(&why)),
        "the refusal says why: {:?}",
        crate::gui::kit::probe::names()
    );
    assert!(
        shell.read(|root| !root.app.campaigns.all().iter().any(|c| c.id == second.id)),
        "a removed campaign whose Campaign.md is gone stays removed"
    );
    assert!(!manifest.exists(), "Undo makes no Campaign.md");
    assert!(
        shell
            .bounds(&format!("Undo remove {}", second.name))
            .is_some(),
        "a refused Undo stays"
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
    let mut shell = settings("empty", Seed::Empty);
    assert!(shell.read(|root| root.app.settings_tab == SettingsTab::Account));
    shell.capture("empty__06-settings-no-campaigns__1200x800");
    assert_eq!(
        shell.read(|root| root.app.campaigns.form_reason_words()),
        Some("Enter a campaign name and a folder first.")
    );
    let folder = tempfile::tempdir().expect("a folder");
    shell.click("Campaign name");
    shell.type_text("Salt Road");
    assert_eq!(
        shell.read(|root| root.app.campaigns.form_reason_words()),
        Some("Choose a folder first.")
    );
    let path = folder.path().to_string_lossy().into_owned();
    shell.update(|root, _, _| root.app.campaigns.set_form_path(&path));
    shell.click("Add campaign");
    assert_eq!(shell.read(|root| root.app.campaigns.all().len()), 1);
    assert_eq!(
        shell.read(|root| root.app.campaigns.active_campaign().map(|c| c.name)),
        Some("Salt Road".to_owned())
    );
    assert!(shell.bounds("Build an encounter").is_some());
    shell.capture("empty__07-campaign-added__1200x800");
}

/// Settings → Recording and processing draws its groups.
#[test]
fn recording_tab() {
    let mut shell = settings("settings-recording", Seed::Campaign);
    shell.click("Recording and processing");
    assert!(shell.read(|root| root.app.settings_tab == SettingsTab::Recording));
    assert!(shell.bounds("Speech API key").is_some());
    shell.capture("settings-recording__01-tab__1200x800");
    // Reset puts Splat's own instructions back, and the DM's words wait in a result with Undo.
    // A: the first pass; an unrelated B: the second pass. Undo of A brings A's words back on
    // screen and in the settings, and B's reset stays.
    // The tab scrolls at 1200 × 800: each press below brings its control into view first.
    use crate::processing::settings::view::Prompt;
    let prompt = |shell: &mut Shell, which: Prompt| {
        shell.read(move |root| root.app.processing.prompt(which).to_owned())
    };
    let defaults = (
        prompt(&mut shell, Prompt::Clean),
        prompt(&mut shell, Prompt::Review),
    );
    shell.click("Transcript and summary instructions");
    // A control that gains the keyboard by Tab comes whole into view, and the DM's own wheel
    // is not pulled back: the wheel takes the speech model's field, which has the keyboard,
    // out of view; each Tab after it brings the next control whole into view.
    let beside = gpui::point(px(1150.0), px(400.0));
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
    shell.scroll(beside, wheel(-2000.0), gpui::Modifiers::default());
    assert!(
        !whole(&mut shell),
        "the wheel took the field out of view, and it stays out"
    );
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
    shell.click("First pass: clean and mark");
    shell.type_text(" Keep the bard’s rhymes.");
    // The first editor's long text takes the wheel over it, as any text with room to scroll
    // does; beside the form, the wheel scrolls the tab.
    shell.scroll(beside, wheel(-2000.0), gpui::Modifiers::default());
    shell.click("Second pass: check and summarize");
    shell.type_text(" Short.");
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
    shell.click("Reset: First pass: clean and mark");
    shell.click("Reset: Second pass: check and summarize");
    assert_eq!(prompt(&mut shell, Prompt::Clean), defaults.0);
    assert_eq!(prompt(&mut shell, Prompt::Review), defaults.1);
    shell.capture("settings-recording__02-instructions-reset__1200x800");
    shell.click("Undo change to first pass instructions");
    assert_eq!(prompt(&mut shell, Prompt::Clean), mine);
    assert_eq!(prompt(&mut shell, Prompt::Review), defaults.1, "B stays");
    // The editor follows the setting (`kit::field`'s `follow`): A's words are back on screen.
    shell.capture("settings-recording__03-reset-undone__1200x800");
    assert!(
        shell
            .bounds("Undo change to first pass instructions")
            .is_none()
    );
    // An edit of the second pass ends its Reset's Undo: the Undo would write over the edit.
    shell.click("Second pass: check and summarize");
    shell.type_text("!");
    assert!(
        shell
            .bounds("Undo change to second pass instructions")
            .is_none()
    );
    // One rule for the tab: every change above waits for Save settings. Nothing is in use yet,
    // the rail names the draft, and Ctrl+S saves it.
    let in_use =
        |shell: &mut Shell| shell.read(|root| root.app.processing.in_use().clean_prompt.clone());
    let rail = |shell: &mut Shell| {
        shell
            .texts()
            .iter()
            .any(|(text, _)| text == "Recording settings draft")
    };
    assert_eq!(
        in_use(&mut shell),
        defaults.0,
        "an edit is not in use before Save"
    );
    assert!(rail(&mut shell), "the rail names the draft");
    shell.capture("settings-recording__04-unsaved__1200x800");
    // Closing asks first, and Keep editing comes back to this tab, from another one.
    shell.click("Touchpad");
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    shell.click("Keep editing");
    assert!(
        shell.read(|root| root.app.settings_tab == SettingsTab::Recording),
        "Keep editing opens the tab that holds the draft"
    );
    shell.click("Second pass: check and summarize");
    shell.press("ctrl-s");
    assert_eq!(in_use(&mut shell), mine, "Ctrl+S saved the form");
    assert!(!rail(&mut shell), "no draft is left");
    // `Choose input` on a session's recording opens this tab with the keyboard on the input
    // drop-down: a key opens its list.
    shell.click("Account and campaigns");
    shell.update(|root, _, _| root.app.sessions.wants_recording_input = true);
    shell.settle();
    assert!(shell.read(|root| root.app.settings_tab == SettingsTab::Recording));
    assert!(
        shell.bounds("Table microphone").is_none(),
        "the list is closed"
    );
    shell.press("enter");
    assert!(
        shell.bounds("Table microphone").is_some(),
        "the input drop-down has the keyboard: {:?}",
        crate::gui::kit::probe::names()
    );
    // The drop-down shows the form's choice, also before Save; the input in use changes on
    // Save only.
    shell.click("Table microphone");
    let input = |shell: &mut Shell| shell.read(|root| root.app.processing.in_use().input.clone());
    let shown = |shell: &mut Shell| {
        shell.click("Recording input");
        let shown = shell.bounds("Table microphone (checked)").is_some();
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
}

/// Signed in, with Add from D&D Beyond's list of the account's campaigns read.
fn remote_list(shell: &mut Shell) {
    shell.update(|root, _, _| root.app.settings.simulate(Account::Connected));
    if shell.bounds("Add Salt Road from D&D Beyond").is_none() {
        shell.click("Add from D&D Beyond");
    }
    for _ in 0..200 {
        if shell.read(|root| root.app.dndbeyond.loaded()) {
            break;
        }
        shell.wait(std::time::Duration::from_millis(50));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    shell.settle();
    assert!(shell.bounds("Add Salt Road from D&D Beyond").is_some());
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
        shell.read(|root| root
            .app
            .dndbeyond
            .remotes()
            .find(|remote| remote.name == "The Emberfall Marches")
            .is_some_and(|remote| root.app.campaigns.is_added(remote.id))),
        "The Emberfall Marches is listed and added"
    );
    assert!(
        shell
            .bounds("Add The Emberfall Marches from D&D Beyond")
            .is_none()
    );
    // Refresh stands at its words' width, not the section's.
    let refresh = shell.bounds("Refresh from D&D Beyond").expect("Refresh");
    let add = shell.bounds("Add Salt Road from D&D Beyond").expect("Add…");
    assert!(
        refresh.right() < add.right() + crate::gui::theme::L,
        "Refresh is not stretched to the section: {refresh:?}"
    );
    shell.capture("signed-in__02-remote-campaign-list__1200x800");
    shell.click("Add Salt Road from D&D Beyond");
    assert!(
        shell.read(|root| root
            .app
            .dndbeyond
            .remotes()
            .any(|remote| remote.name == "Salt Road" && root.app.campaigns.importing(remote.id))),
        "Add… opens the import form of that campaign"
    );
    shell.capture("signed-in__03-import-remote-campaign__1200x800");
    // The link picker: a campaign another local campaign links is blocked, with its reason.
    shell.click("Campaign");
    shell.click("Link and folder");
    let (choices, current) = shell.read(|root| {
        (
            root.app.dndbeyond.link_choices(&root.app.campaigns),
            root.app
                .campaigns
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
    assert!(
        shell.bounds(&name).is_some(),
        "the blocked choice is listed"
    );
    shell.capture("campaign-link__03-link-blocked-choice__1200x800");
    shell.click(&name);
    assert_eq!(
        shell.read(|root| root
            .app
            .campaigns
            .active_campaign()
            .and_then(|campaign| campaign.dndbeyond_campaign_id)),
        current,
        "a blocked choice changes nothing"
    );
    // An open campaign with no link: each remote campaign is offered to it as a link (not only
    // as a second, new campaign), and the press leads to the link's result on Link and folder.
    let open = shell.read(|root| root.app.campaigns.active_campaign().expect("one is open"));
    shell.update(|root, _, _| {
        root.app.campaigns.cancel_import();
        root.app.campaigns.link(None).unwrap();
    });
    // The picker stays open after a blocked choice; a press outside it would only close it.
    shell.press("escape");
    shell.click("Settings");
    shell.settle();
    let salt = shell.read(|root| {
        root.app
            .dndbeyond
            .remotes()
            .find(|remote| remote.name == "Salt Road")
            .map(|remote| remote.id.to_owned())
            .expect("Salt Road")
    });
    shell.click(&format!("Link Salt Road to {}", open.name));
    assert_eq!(
        shell.read(|root| root
            .app
            .campaigns
            .active_campaign()
            .and_then(|campaign| campaign.dndbeyond_campaign_id)),
        Some(salt)
    );
    assert!(shell.read(|root| root.app.page == Page::Campaign
        && root.app.campaign_tab() == crate::CampaignTab::Link));
    // The link's result there has Undo: the campaign has no link again.
    assert!(shell.bounds("Campaign link saved.").is_some());
    shell.click("Undo link campaign");
    assert_eq!(
        shell.read(|root| root
            .app
            .campaigns
            .active_campaign()
            .and_then(|campaign| campaign.dndbeyond_campaign_id)),
        None,
        "Undo puts back no link"
    );
    assert!(shell.bounds("Undo link campaign").is_none());
    // In a short window the import form opens below the fold: Add… brings it into view whole,
    // down to its Cancel, once (R30).
    let height = px(560.0);
    let mut shell = Shell::with_size("signed-in", Seed::Campaign, size(px(1200.0), height));
    shell.click("Settings");
    shell.update(|root, _, _| root.app.settings.simulate(Account::Connected));
    if shell.bounds("Add Salt Road from D&D Beyond").is_none() {
        shell.click("Add from D&D Beyond");
    }
    for _ in 0..200 {
        if shell.read(|root| root.app.dndbeyond.loaded()) {
            break;
        }
        shell.wait(std::time::Duration::from_millis(50));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    shell.settle();
    shell.click("Add Salt Road from D&D Beyond");
    let cancel = shell.bounds("Cancel").expect("the import form's Cancel");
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
    let after = shell.bounds("Cancel").expect("the import form's Cancel");
    assert!(
        after.top() > top,
        "the page scrolls back up and stays: {after:?}"
    );

    // Add… opened by a key with its row at the column's bottom edge, in a window short enough
    // that the list scrolls: the form comes into view in one move of the column, its reveal in
    // place of its name field's own ask.
    let mut shell = Shell::with_size(
        "signed-in-short",
        Seed::Campaign,
        size(px(960.0), px(480.0)),
    );
    // Shorter than the smallest Splat is built for: the page opens as a link opens it.
    shell.update(|root, _, cx| root.show_page(Page::Settings, cx));
    remote_list(&mut shell);
    // The last campaign with Add…, its row at the column's bottom edge.
    let last = shell.read(|root| {
        root.app
            .dndbeyond
            .remotes()
            .filter(|remote| !root.app.campaigns.is_added(remote.id))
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
    shell.update(|root, _, cx| root.show_page(Page::Settings, cx));
    shell.settle();
    if shell.bounds("connect your account").is_none() {
        shell.click("Add campaign");
    }
    shell.click("connect your account");
    let field = shell
        .bounds("Paste sign-in cookie")
        .expect("the sign-in form");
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
    let active = shell.read(|root| root.app.campaigns.active_campaign().expect("a campaign"));
    let copy = active.path.with_file_name("emberfall-copy");
    std::fs::create_dir_all(&copy).unwrap();
    std::fs::copy(active.path.join("Campaign.md"), copy.join("Campaign.md")).unwrap();
    if shell.bounds("Campaign name").is_none() {
        shell.click("Add campaign");
    }
    shell.click("Campaign name");
    shell.type_text(NAME);
    let path = copy.to_string_lossy().into_owned();
    shell.update(|root, _, _| root.app.campaigns.set_form_path(&path));
    shell.click("id:campaign-add");
    assert!(
        shell.bounds("Register as a new campaign").is_some(),
        "a copied folder offers to register as new: {:?}",
        crate::gui::kit::probe::names()
            .into_iter()
            .filter(|name| name.starts_with("Reg") || name.starts_with("id:campaign"))
            .collect::<Vec<_>>()
    );
    shell.click("Register as a new campaign");
    assert!(
        shell.read(|root| root.app.campaigns.all().iter().any(|c| c.name == NAME)),
        "the copy is registered"
    );
    // The rail's status link wraps at the rail's edge ("Session folder not / found"), and is never
    // cut there.
    let status = shell
        .bounds("Session folder not found")
        .expect("the rail's status link");
    assert!(
        status.size.height > crate::gui::theme::Type::Small.line() * 1.5,
        "the status's word wraps onto a second line: {status:?}"
    );
    shell.capture("campaign-copy-registered__01-copy-registered__1200x800");
}
