//! The shell's screenshots and interaction tests (`docs/development.md`, GUI tests). Captures go to
//! `artifacts/screenshots/gpui/`, named `<scenario>__<step>__<width>x<height>`.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::gallery::Gallery;
use super::harness::{Query, Shell};
use crate::fixtures::Seed;
use crate::gui::kit::flex_row;
use crate::gui::theme::TypeFace;
use crate::{Page, SettingsTab};
use gpui::{Pixels, point, px, size};

impl Shell {
    pub(crate) fn expect_primary(&mut self, label: &str) {
        self.settle();
        let primaries: Vec<_> = super::kit::probe::names()
            .into_iter()
            .filter(|name| name.starts_with("primary:"))
            .collect();
        assert_eq!(primaries, [format!("primary:{label}")]);
    }

    /// A folder at the draft file's path prevents the atomic write. Closing must
    /// still offer the DM a way to keep work when local recovery fails.
    pub(crate) fn block_draft_writes(&mut self, campaign: Option<uuid::Uuid>) {
        let path = self.read_app(|app| app.ui_store.draft_path(campaign).unwrap());
        std::fs::create_dir_all(path).expect("block the draft file");
    }

    pub(crate) fn block_campaign_drafts(&mut self) {
        let id = self.campaign().id;
        self.block_draft_writes(Some(id));
    }
}

#[test]
fn restore_only_a_window_the_dm_can_use() {
    let rect = |x, y, w, h| gpui::Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
    let here = rect(0., 0., 1920., 1080.);
    let left = rect(-1920., 0., 1920., 1080.);
    let window = |x, y| rect(x, y, 1200., 800.);
    let restore = |x, y| super::can_restore(window(x, y), [here, left].into_iter());
    assert_eq!(
        [
            restore(1850., 0.),
            restore(30., -90.),
            restore(30., 900.),
            restore(-1840., 80.),
            restore(-600., 50.),
            restore(300., 80.)
        ],
        [false, false, false, true, true, true],
        "require a title bar and room to work, including across adjacent displays"
    );
}

#[test]
fn a_display_signal_delivers_one_frame() {
    let mut shell = Shell::new("display-frame", Seed::Empty);
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = count.clone();
    shell.update_unsettled(move |_, window, _| {
        window.on_next_frame(move |window, _| {
            seen.set(1);
            window.on_next_frame(move |_, _| seen.set(2));
        });
    });
    for expected in 1..=2 {
        shell.display_frame(std::time::Duration::from_millis(16));
        assert_eq!(count.get(), expected);
    }
    assert!(shell.close_window());
}

/// The shell over a campaign at the default size and at the smallest window.
#[test]
fn the_shell_at_its_sizes() {
    let mut shell = Shell::new("gpui-shell", Seed::Campaign);
    assert_eq!(shell.page(), Page::Encounters);
    assert_eq!(shell.size(), size(px(1200.0), px(800.0)));
    super::pages::encounters::tests::ready(&mut shell);
    shell.capture("gpui-shell__01-encounters__1200x800");
    let mut shell = Shell::small("gpui-shell", Seed::Campaign);
    assert_eq!(shell.size(), size(px(960.0), px(640.0)));
    super::pages::encounters::tests::ready(&mut shell);
    shell.capture("gpui-shell__01-encounters__960x640");
    shell.screen_reader();
    let account = shell.accessible("Label", "Not connected");
    assert!(
        account["description"]
            .as_str()
            .unwrap()
            .contains("Splat works without it")
    );

    // A file the app could not read needs a different remedy from an unsaved edit.
    let path = shell.read_app(|app| app.ui_store.draft_path(None).unwrap());
    std::fs::write(&path, "incomplete draft").unwrap();
    let mut shell = shell.restart("gpui-shell", super::harness::Exit::Crash);
    shell.click("Draft not read");
    assert!(shell.shows_text("Splat cannot read drafts for Settings."));
    let copy = shell.expect_unclipped("Copy global draft path");
    shell.click("Copy global draft path");
    assert_eq!(copy, shell.expect_unclipped("Copied"));
    assert_eq!(shell.clipboard_text().as_deref(), path.to_str());
    assert!(shell.has_text(|s| s.contains("reopen Splat")));
    check_draft_advice(&mut shell);
    shell.capture("gpui-shell__02-draft-not-read__960x640");
    shell.press("escape");

    // A separate write failure makes it unsafe to advise reopening the app.
    shell.block_campaign_drafts();
    shell.click_through(&["Session", "id:session-empty-new"]);
    shell.type_in("Session title", "Bridge night");
    shell.update_and_notify(|root| root.checkpoint());
    shell.click("Draft not saved");
    assert!(shell.has_text(|s| {
        s.contains("Keep Splat open") && s.contains("retries") && s.contains("unreadable file")
    }));
    assert!(!shell.has_text(|s| s.contains("reopen Splat")));
    shell.capture("gpui-shell__03-draft-errors__960x640");
    let file = format!("drafts-{}.json", shell.campaign().id);
    shell.press("end");
    let copy = shell.expect_unclipped("Copy campaign draft path");
    shell.click("Copy campaign draft path");
    assert_eq!(copy, shell.expect_unclipped("Copied"));
    assert!(shell.clipboard_text().unwrap().ends_with(&file));
    shell.press("escape");
    assert!(shell.has_text(|s| s.contains("drafts.json") && s.contains(&file)));

    let blocked = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::remove_dir(blocked).unwrap();
    shell.update_and_notify(|root| root.checkpoint());
    shell.click("Draft not read");
    assert!(shell.has_text(|s| s.contains("reopen Splat")));
    assert!(!shell.has_text(|s| s.contains(&file)));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "incomplete draft");
}

#[test]
fn window_settings_retry_without_a_page_change() {
    use super::StateRetry;
    let mut shell = Shell::new("window-settings-retry", Seed::Campaign);
    let path = shell.home().join("unavailable.json");
    std::fs::create_dir(&path).unwrap();
    shell.update_and_notify(|root| root.app.ui_store = crate::ui_state::Store::at(path.clone()));
    assert!(shell.read(|root| matches!(root.state_retry, Some(StateRetry::First(_)))));
    let retry = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            let expired = std::time::Instant::now() - std::time::Duration::from_secs(6);
            root.state_retry = Some(StateRetry::First(expired));
        })
    };
    retry(&mut shell);
    assert!(shell.shows_text("Window layout not saved"));
    std::fs::remove_dir(&path).unwrap();
    retry(&mut shell);
    assert!(!shell.shows_text("Window layout not saved"));
    assert!(shell.read(|root| root.state_retry.is_none()));
    assert_eq!(
        crate::ui_state::Store::at(path).load().page.as_deref(),
        Some(shell.page().name())
    );
}

/// A campaign write and a global read failure need separate paths even at minimum width.
#[test]
fn draft_recovery_layout() {
    let sizes = super::harness::layout(
        "draft-recovery",
        Seed::Campaign,
        |shell| {
            shell.update_app(|app| {
                let path = app.ui_store.draft_path(None).unwrap();
                std::fs::write(path, "incomplete draft").unwrap();
                app.recovery
                    .open(&app.ui_store, app.campaigns.active_campaign().as_ref());
            });
            shell.block_campaign_drafts();
            shell.click_through(&["Session", "id:session-empty-new"]);
            shell.type_in("Session title", "Bridge night");
            shell.update_and_notify(|root| root.checkpoint());
            shell.screen_reader();
            assert_eq!(
                shell.accessible("Button", "Draft not saved")["expanded"],
                false,
                "the recovery status offers a detail panel"
            );
            shell.click("Draft not saved");
        },
        |shell| {
            assert_eq!(
                shell.accessible("Button", "Draft not saved")["expanded"],
                true
            );
            check_draft_advice(shell);
            let first = shell.expect_unclipped("Copy global draft path");
            let second = shell.expect_unclipped("Copy campaign draft path");
            assert!(first.bottom() <= second.top());
            let advice = shell.read_app(|app| app.recovery.advice());
            shell.text_bounds(|line| line == advice).unwrap().size
        },
    );
    // The help reaches its reading width at the minimum size. Taller pages need no more rows.
    assert!(
        sizes.minimum.width == sizes.narrow.width
            && sizes.compact.width == sizes.desktop.width
            && sizes.desktop.height == sizes.tall.height
            && sizes.tall.width == sizes.full_4k.width
    );
}

fn check_draft_advice(shell: &mut Shell) {
    let (advice, path) = shell.read_app(|app| {
        let fault = app.recovery.faults().next().unwrap();
        (app.recovery.advice(), fault.path.display().to_string())
    });
    let edge = shell.read_root_window(super::SplatRoot::rail_width);
    let room = shell.size();
    for words in [path.as_str(), advice] {
        let label = shell
            .text_bounds(|line| line == words)
            .expect("the full draft advice and file path");
        assert!(
            label.right() > edge && label.right() <= room.width && label.bottom() <= room.height,
            "the recovery panel extends over the page within the window: {label:?}, {room:?}"
        );
    }
}

/// A first launch (no campaign, no page kept) opens on the no-campaign state: the page's purpose
/// line, what a campaign is, then Add campaign with the Library beside it. Every page that needs
/// a campaign starts with its own line (`Page::purpose`), and so does each empty page of a
/// campaign, with its first step. The add form stays on the page where it opened.
#[test]
fn each_page_says_what_it_is_for() {
    let shows = |shell: &mut Shell, words: &str| shell.has_text(|text| text.starts_with(words));
    let slug = |page: Page| page.name().to_lowercase().replace(' ', "-");
    for (w, h) in [(960.0, 1080.0), (1920.0, 1080.0)] {
        let mut shell = Shell::sized("gpui-empty", Seed::Empty, w, h);
        assert_eq!(
            shell.page(),
            Page::Encounters,
            "a first launch opens on the no-campaign state"
        );
        for page in [
            Page::Encounters,
            Page::Screen,
            Page::Sessions,
            Page::Timeline,
            Page::World,
            Page::Party,
            Page::Campaign,
        ] {
            shell.show_page(page);
            assert!(
                shows(&mut shell, page.purpose()),
                "{page:?} says what it is for"
            );
            shell.expect_bounds(
                "id:no-campaign-library",
                &format!("{page:?} offers the Library"),
            );
            shell.capture(&format!(
                "gpui-empty__01-{}-no-campaign__{w}x{h}",
                slug(page)
            ));
        }
        shell.show_page(Page::Encounters);
        shell.type_in("Campaign name", "East Hill");
        shell.click("Open the Library");
        shell.wait_until("the Library can be revisited", |root| {
            root.app.library.settled()
        });
        assert_eq!(shell.page(), Page::Library);
        shell.press("alt-left");
        assert_eq!(
            shell.page(),
            Page::Encounters,
            "Back reopens campaign setup"
        );
        shell.expect_unclipped("Campaign name");
        shell.expect_unclipped("Add campaign");
        shell.press("alt-right");
        assert_eq!(shell.page(), Page::Library, "Forward revisits the Library");
        shell.press("alt-left");
        assert_eq!(
            shell.read_app(|app| app.campaigns.form_words().0.to_owned()),
            "East Hill"
        );
        shell.click("Settings");
        assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Account));
        // Campaigns exist, but none is open (the DM closed it, or its folder went): each page
        // that needs one says what it is for and offers a choice of campaign; the Library says
        // what it is for and works on.
        let mut shell = Shell::sized("gpui-none-open", Seed::Campaign, w, h);
        shell.update_app(|app| app.campaigns.choose(None));
        assert!(
            shell
                .read_app(|app| app.campaigns.active_campaign().is_none()
                    && !app.campaigns.all().is_empty()),
            "a campaign exists and none is open"
        );
        for page in [
            Page::Encounters,
            Page::Screen,
            Page::Sessions,
            Page::Timeline,
            Page::World,
            Page::Party,
            Page::Campaign,
            Page::Library,
        ] {
            shell.show_page(page);
            assert!(
                shows(&mut shell, page.purpose()),
                "{page:?} says what it is for: {:?}",
                shell.texts()
            );
            let choose = if page == Page::Library {
                "id:library-no-campaign"
            } else {
                "id:no-campaign-action"
            };
            shell.expect_bounds(choose, &format!("{page:?} offers a choice of campaign"));
            shell.capture(&format!(
                "gpui-none-open__01-{}-none-open__{w}x{h}",
                slug(page)
            ));
        }
        shell.show_page(Page::World);
        shell.click("Open a campaign");
        let name = shell.read_app(|app| app.campaigns.labeled_campaigns().next().unwrap().1);
        shell.click(&name);
        assert_eq!(
            shell.page(),
            Page::World,
            "the campaign switcher keeps the page"
        );
        assert!(shell.read_app(|app| app.campaigns.active_id().is_some()));
    }
    for (w, h) in [
        super::WINDOW_MIN_SIZE,
        (960., 1080.),
        super::WINDOW_SIZE,
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ] {
        // A campaign with no sessions, events or World notes: each page's empty state starts
        // with the same line, and its first step is a control.
        let mut shell = Shell::sized("gpui-empty-pages", Seed::Campaign, w, h);
        shell.expect_index();
        let new_world = format!("New {}", super::icons::DOWN);
        for (page, first, primary) in [
            (Page::Sessions, "id:session-empty-new", "New session…"),
            (Page::Timeline, "Start with day 1", "Day 1"),
            (Page::World, "id:world-empty-new-0", new_world.as_str()),
        ] {
            shell.show_page(page);
            assert!(
                shows(&mut shell, page.purpose()),
                "{page:?} says what it is for"
            );
            let step = shell.expect_unclipped(first);
            if page == Page::Sessions {
                let natural = shell.read_window(|window, _| {
                    super::kit::Button::primary("session-empty-new", primary).width(window)
                });
                assert!(
                    step.size.width <= natural + px(1.),
                    "the first action fits its label at {w} × {h}"
                );
            }
            shell.expect_primary(primary);
            if page == Page::Timeline {
                shell.expect_unclipped("Other events");
                shell.expect_no_target("Add Travel", "first use has no event strip");
            }
            if page == Page::World {
                shell.expect_no_target("Storylines", "an empty World has no views to switch");
            }
            shell.capture(&format!("gpui-empty-pages__01-{}__{w}x{h}", slug(page)));
        }
    }
}

/// The first step on a work page keeps its action and the Library in reach.
#[test]
fn first_campaign_layout() {
    let sizes = super::harness::layout(
        "gpui-first-campaign",
        Seed::Empty,
        |shell| {
            shell.show_page(Page::World);
            let empty = shell.expect_unclipped("Campaign name");
            shell.type_in("Campaign name", "Salt Road");
            assert_eq!(
                shell.expect_unclipped("Campaign name"),
                empty,
                "typing keeps the form still"
            );
        },
        |shell| {
            let name = shell.expect_unclipped("Campaign name");
            let add = shell.expect_unclipped("Add campaign");
            let library = shell.expect_unclipped("Open the Library");
            shell.expect_unclipped("Connect to D&D Beyond…");
            assert!(
                add.bottom() <= name.top() && name.bottom() <= library.top(),
                "local setup stays in order"
            );
            name.size.width
        },
    );
    assert_eq!(
        sizes.desktop, sizes.full_4k,
        "the first form keeps its readable width"
    );
}

/// The rail switches pages, and the Settings tabs switch tabs.
#[test]
fn the_rail_switches_pages() {
    let mut shell = Shell::new("gpui-rail", Seed::Campaign);
    for (word, page) in [
        ("DM screen", Page::Screen),
        ("Library", Page::Library),
        ("Session", Page::Sessions),
        ("Timeline", Page::Timeline),
        ("World", Page::World),
        ("Party", Page::Party),
        ("Campaign", Page::Campaign),
        ("Settings", Page::Settings),
        ("Encounters", Page::Encounters),
    ] {
        shell.click(word);
        assert_eq!(shell.page(), page, "after {word}");
        if page == Page::Library {
            assert!(
                shell.read_root_window(|root, window, cx| root.focus.contains_focused(window, cx)),
                "a pointer press puts the keyboard on the Library page"
            );
        }
    }
    for (shortcut, page) in [
        ("ctrl-alt-1", Page::Screen),
        ("ctrl-alt-2", Page::Encounters),
        ("ctrl-alt-3", Page::Sessions),
        ("ctrl-alt-4", Page::Timeline),
        ("ctrl-alt-5", Page::World),
        ("ctrl-alt-6", Page::Party),
        ("ctrl-alt-7", Page::Library),
        ("ctrl-alt-8", Page::Campaign),
    ] {
        shell.press(shortcut);
        assert_eq!(shell.page(), page, "{shortcut} follows rail order");
    }
    shell.click_through(&["Settings", "Touchpad"]);
    assert!(shell.read_app(|app| app.settings_tab == SettingsTab::Account));
    shell.click_through(&["Scrolling speed", "8×"]);
    assert_eq!(
        shell.read_app(|app| app.touchpad_speed),
        crate::touchpad::TouchpadSpeed::Eight
    );
    // From inside a tab's page (the speed, a choice with no scope of its own), Ctrl+Shift+Tab
    // chooses the tab before of the Settings tabs over it; the speed stays. A click leaves the
    // keyboard on the speed control in Campaigns and account.
    shell.press("tab ctrl-shift-tab");
    assert!(
        shell.read(|root| root.app.settings_tab == SettingsTab::Recording),
        "Ctrl+Shift+Tab in the Touchpad control cycled to the previous tab"
    );
    assert_eq!(
        shell.read(|root| root.app.touchpad_speed),
        crate::touchpad::TouchpadSpeed::Eight,
        "a choice in the page heads no tabs"
    );
    // Tab leaves the tab strip. Ctrl+Tab in the page starts at the chosen tab.
    shell.click("Campaigns and account");
    shell.press("tab ctrl-tab");
    assert!(
        shell.read(|root| root.app.settings_tab == SettingsTab::Recording),
        "Tab leaves the tab strip"
    );
    shell.press("ctrl-tab");
    assert!(shell.read(|root| root.app.settings_tab == SettingsTab::Account));
    // Lookup is beside the page, outside the Settings tabs' scope: Ctrl+Tab in it changes no tab.
    shell.press("ctrl-k");
    assert!(shell.read(|root| root.app.lookup.open));
    shell.press("ctrl-tab");
    assert!(
        shell.read(|root| root.app.settings_tab == SettingsTab::Account),
        "Ctrl+Tab in Lookup leaves the Settings tabs behind it"
    );
    shell.press("escape");
    shell.click("Touchpad");
    shell.expect_no_target("Scrolling speed", "close the Touchpad section");
    shell.click("Touchpad");
    shell.capture("gpui-rail__01-settings-touchpad__1200x800");
    let sample = shell.expect_unclipped("Touchpad sample");
    let first = shell.text_bounds(|word| word == "Sample row 1").unwrap();
    shell.scroll(
        sample.center(),
        gpui::ScrollDelta::Pixels(point(px(0.0), px(-20.0))),
        gpui::Modifiers::default(),
    );
    assert!(
        shell
            .text_bounds(|word| word == "Sample row 1")
            .is_none_or(|after| after.top() < first.top()),
        "sample rows scroll"
    );
    // The chosen speed moves every scroll area: a touchpad's scroll goes 8× as far; a mouse
    // wheel's lines and a scroll with Ctrl held (a zoom) keep their distance.
    let handle = gpui::ScrollHandle::new();
    let column = handle.clone();
    shell.update(move |root, _, cx| {
        root.pages.reader.preview = Some(std::rc::Rc::new(move |_, _, _| {
            use gpui::{IntoElement, ParentElement, Styled};
            super::kit::target(
                gpui::div()
                    .size_full()
                    .child(super::kit::scroll::scroll_column_with(
                        "touchpad-column",
                        &column,
                        gpui::div().h(px(4000.0)),
                    )),
                "touchpad-column",
            )
            .into_any_element()
        }));
        cx.notify();
    });
    let at = shell
        .expect_bounds("touchpad-column", "the column")
        .center();
    let moved = |shell: &mut Shell, delta: gpui::ScrollDelta, modifiers: gpui::Modifiers| {
        let before = handle.offset().y;
        shell.scroll(at, delta, modifiers);
        before - handle.offset().y
    };
    let none = gpui::Modifiers::default();
    let touchpad = gpui::ScrollDelta::Pixels(point(px(0.0), px(-10.0)));
    assert_eq!(
        moved(&mut shell, touchpad, none),
        px(80.0),
        "a touchpad scroll"
    );
    let ctrl = gpui::Modifiers::control();
    assert_eq!(moved(&mut shell, touchpad, ctrl), px(10.0), "a zoom");
    let wheel = gpui::ScrollDelta::Lines(point(0.0, -1.0));
    let fast_wheel = moved(&mut shell, wheel, none);
    shell.update_app(|app| app.touchpad_speed = crate::touchpad::TouchpadSpeed::One);
    assert_eq!(moved(&mut shell, wheel, none), fast_wheel, "a mouse wheel");
    assert_eq!(moved(&mut shell, touchpad, none), px(10.0), "1×");
    // The column's bar stays in its view however far the column scrolled: at the end, a press
    // on the bar's track at the top of the view moves the column back up.
    moved(
        &mut shell,
        gpui::ScrollDelta::Lines(point(0.0, -1000.0)),
        none,
    );
    let end = handle.offset().y;
    assert_eq!(-end, handle.max_offset().y, "the column is at its end");
    let column = shell.expect_bounds("touchpad-column", "the column");
    shell.click_at(point(
        column.right() - crate::gui::theme::SCROLL_BAR_WIDTH / 2.0,
        column.top() + px(10.0),
    ));
    assert!(
        handle.offset().y > end / 2.0,
        "a press at the top of the bar's track moves the column up: {:?} from {end:?}",
        handle.offset().y
    );
}

/// Faults and work in progress can fill the rail without moving its controls.
#[test]
fn rail_status_layout() {
    let views = super::harness::layout(
        "shell-statuses",
        Seed::Campaign,
        |shell| {
            shell.block_campaign_drafts();
            super::pages::sessions::tests::new_session_on_page(shell, "The crossing");
            shell.update_app(|app| app.processing.simulate_input("table.mic"));
            shell.click_through(&["Record this session", "Start recording", "New session"]);
            shell.type_in("Session title", "Bridge night");
            shell.update_app(|app| {
                app.sessions
                    .simulate_recorder_health(crate::recording::Health::Silent)
            });
            shell.click_through(&["Party", "id:party-add"]);
            shell.type_in("Name", "Taryn");
            shell.click("Library");
            super::pages::library::tests::loaded(shell);
            shell.click("Manage packages…");
            shell.type_in("Package folder", "Sources/Weather");
            shell.press("escape");
            shell.update_and_notify(|root| {
                let app = &mut root.app;
                let path = app.timeline.path().expect("the campaign's Timeline");
                std::fs::write(path, "---\ntimeline_version: 1\ntimeline: []\n---\n").unwrap();
                app.timeline.read_if_changed();
                app.party.reader.simulate_connection(false);
                app.party.sync_stopped = true;
                root.checkpoint();
            });
        },
        |shell| {
            let page = shell.expect_unclipped("id:nav-Campaign");
            let lower = shell.expect_unclipped("id:nav-lookup");
            let settings = shell.expect_unclipped("id:nav-settings");
            let live = shell.expect_unclipped("Recording silence");
            let fault =
                shell.expect_bounds("Timeline not readable", "an unsupported Timeline file");
            let first = shell.expect_bounds("Session draft", "an unsent session");
            let last = shell.expect_bounds("Package draft", "an unsent package");
            assert!(
                fault.bottom() <= first.top() && first.bottom() <= last.top(),
                "faults precede drafts"
            );
            // A click only needs the middle of its target. Scroll the rail to the
            // end so the whole last status must fit above the fixed controls.
            shell.scroll(
                point(fault.center().x, (live.bottom() + lower.top()) / 2.),
                gpui::ScrollDelta::Lines(point(0.0, -10.0)),
                gpui::Modifiers::default(),
            );
            assert!(shell.expect_unclipped("Package draft").bottom() <= lower.top());
            assert_eq!(
                shell.expect_unclipped("Recording silence"),
                live,
                "scrolling never hides the microphone warning"
            );
            assert_eq!(lower, shell.expect_unclipped("id:nav-lookup"));
            assert_eq!(settings, shell.expect_unclipped("id:nav-settings"));
            shell.click("Timeline not readable");
            assert_eq!(shell.page(), Page::Timeline);
            (
                lower.top() - page.bottom(),
                last.bottom() > lower.top(),
                settings.size.width,
            )
        },
    );
    assert!(
        views.minimum.1 && !views.narrow.1 && !views.compact.1,
        "{views:?}"
    );
    assert!(
        views.minimum.0 < views.compact.0
            && views.compact.0 < views.desktop.0
            && views.desktop.0 < views.tall.0
            && views.tall.0 == views.full_4k.0,
        "{views:?}"
    );
    assert!(
        views.narrow.2 < views.desktop.2 && views.desktop.2 == views.full_4k.2,
        "{views:?}"
    );
}

/// At a short window the open roster gets the space left by a narrow search.
/// At the default width Lookup keeps both panes side by side.
#[test]
fn encounter_lookup_layout() {
    let views = super::harness::layout(
        "shell-encounter-reference",
        Seed::Campaign,
        |shell| {
            super::pages::encounters::tests::ready(shell);
            shell.type_in("id:encounters-list-search", "Shrine of Cinders");
            shell.press("ctrl-k");
        },
        |shell| {
            let search = shell.expect_unclipped("id:encounters-list-search");
            shell.expect_unclipped("Select Shrine of Cinders");
            let list = shell.expect_unclipped("Encounters, groups and fights");
            if shell.size().width == px(1200.) {
                let needed = shell.read_window(|window, _| {
                    super::kit::measure::width(
                        window,
                        super::theme::Type::Strong,
                        "Shrine of Cinders",
                    )
                });
                assert!(
                    shell.texts().iter().any(|(label, bounds)| {
                        label == "Shrine of Cinders"
                            && list.contains(&bounds.center())
                            && bounds.size.width >= needed - px(1.)
                    }),
                    "the list itself shows the whole name next to Lookup"
                );
            }
            let detail = shell.expect_unclipped("Selected encounter pane");
            shell.expect_unclipped("Resize Lookup column");
            let stacked = detail.top() >= list.bottom();
            if stacked {
                assert!(
                    detail.top() - search.top() < detail.size.height,
                    "a short list leaves room for the roster: {list:?} {detail:?}"
                );
            } else {
                assert!(
                    detail.left() >= search.right(),
                    "the roster stays beside the list"
                );
            }
            (stacked, detail.size.width, detail.size.height)
        },
    );
    assert!(
        views.minimum.0 && views.narrow.0 && !views.compact.0 && !views.desktop.0,
        "{views:?}"
    );
    assert!(
        views.narrow.2 > views.minimum.2
            && views.desktop.1 > views.compact.1
            && views.tall.2 > views.desktop.2
            && views.full_4k.1 >= views.tall.1,
        "{views:?}"
    );
}

/// Leave two matching titles, pick the older by keyboard and revisit the newer.
pub(super) fn history_pair<T: PartialEq + std::fmt::Debug>(
    shell: &mut Shell,
    title: &str,
    [(older, first), (newer, second)]: [(&str, T); 2],
    current: impl Fn(&mut Shell) -> T,
) {
    let page = shell.page().name();
    shell.show_page(Page::Settings);
    shell.screen_reader();
    shell.right_click("id:nav-back");
    shell.capture_layout(&format!("history-{}", page.to_lowercase()));
    for detail in [newer, older] {
        assert!(shell.shows_text(detail), "{page} shows {detail}");
        shell.accessible("MenuItem", &format!("{title} · {page}. {detail}"));
    }
    shell.press("home down enter");
    assert_eq!(current(shell), first, "{page} opens {older}");
    shell.click("id:nav-forward");
    assert_eq!(current(shell), second, "{page} keeps {newer} on Forward");
}

#[test]
fn keyboard_help_layout() {
    let mut setup = Shell::small("setup-keys", Seed::Empty);
    setup.press("f1");
    assert!(
        setup.shows_text("On every page") && !setup.shows_text("In a roster or group"),
        "setup offers the keys that work before a campaign opens"
    );
    assert!(
        setup.shows_text("Open or add a campaign to take notes"),
        "first campaign help"
    );
    let check_keys = |shell: &mut Shell| {
        let window = shell.size();
        window == size(px(1200.), px(800.)) || window == size(px(960.), px(1080.))
    };
    let views = super::harness::layout_pixels(
        "shell-keys",
        Seed::Campaign,
        |shell| {
            shell.click("Library");
            if check_keys(shell) {
                shell.update(|_, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string("Copied notes".into()));
                });
            }
            shell.press("f1");
        },
        |shell, picture| {
            let panel = shell.expect_bounds("Keys panel", "the shortcut table");
            if shell.size().width == px(1200.) {
                let navigation = shell.text_bounds(|line| line == "Navigation").unwrap();
                assert!(
                    navigation.left() > panel.center().x,
                    "the second column holds Navigation"
                );
            }
            let scroll = shell
                .read_window(super::kit::menu::layer_scroll)
                .expect("the Keys panel is open");
            let page = shell
                .text_bounds(|line| line == "In the Library list")
                .expect("the page keys");
            let common = shell
                .text_bounds(|line| line == "On every page")
                .expect("common keys");
            assert!(
                page.top() < common.top(),
                "the page leads the shortcut table"
            );
            shell.expect_layer_thumb(picture, &scroll);
            let measured = (panel.size.width, scroll.max_offset().y);
            if check_keys(shell) {
                the_keys_panel_scrolls_by_key(shell, &scroll);
            }
            measured
        },
    );
    assert!(
        views.minimum.1 > views.narrow.1
            && views.desktop.1 < views.compact.1
            && views.desktop.0 > views.compact.0,
        "{views:?}"
    );
    assert_eq!(
        views.desktop.1,
        px(0.0),
        "the last actions fit at 1080p: {views:?}"
    );
    assert_eq!(views.tall.1, px(0.0), "{views:?}");
    assert_eq!(views.full_4k, views.tall, "both columns already fit");
}

/// The Keys panel's list scrolls by key while the panel has the keyboard.
/// Down and Up scroll it by a line, Page Down and Page Up by its view, and
/// Home and End go to its ends. Tab and Shift+Tab bring the button back into view. Down alone
/// reaches the last row. Check these paths at the default size and in the narrow panel.
fn the_keys_panel_scrolls_by_key(shell: &mut Shell, scroll: &gpui::ScrollHandle) {
    let size = shell.size();
    let (w, h) = (f32::from(size.width), f32::from(size.height));
    let most = scroll.max_offset().y;
    assert!(most > px(0.0), "{w}x{h}: the list is taller than the panel");
    let at = || -scroll.offset().y;
    // The last row is in view when the panel's content ends inside the layer's view.
    let end_shown = |shell: &mut Shell| {
        let panel = shell.bounds("Keys panel").expect("the panel");
        panel.bottom() <= scroll.bounds().bottom() + px(1.0)
    };
    assert_eq!(at(), px(0.0), "{w}x{h}: it opens at its top");
    assert!(
        !end_shown(shell),
        "{w}x{h}: the last row starts out of view"
    );
    shell.press("space enter");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Copied notes"));
    shell.press("down");
    let line = at();
    assert!(line > px(0.0), "{w}x{h}: Down scrolls the list");
    shell.press("up");
    assert_eq!(at(), px(0.0), "{w}x{h}: Up scrolls it back");
    shell.press("pagedown");
    assert!(
        at() > line * 2.0 || at() == most,
        "{w}x{h}: Page Down scrolls by the view: {:?}",
        at()
    );
    shell.press("pageup");
    assert_eq!(at(), px(0.0), "{w}x{h}: Page Up scrolls back");
    shell.press("end");
    assert_eq!(at(), most, "{w}x{h}: End goes to the end");
    assert!(end_shown(shell), "{w}x{h}: End shows the last row");
    shell.capture(&format!("gpui-keys__01-panel-end__{w}x{h}"));
    // Reading the list must not press Report, even after Tab once gave it the keyboard.
    for (tab, name) in [
        ("tab", "Report a problem"),
        ("shift-tab", "Copy system details"),
    ] {
        shell.press("end space enter");
        assert_eq!(shell.clipboard_text().as_deref(), Some("Copied notes"));
        shell.press(tab);
        let button = shell.expect_unclipped(name);
        assert!(
            button.top() >= scroll.bounds().top() - px(1.0)
                && button.bottom() <= scroll.bounds().bottom() + px(1.0),
            "{w}x{h}: {tab} brings {name} into view: {button:?}"
        );
    }
    shell.press("home");
    assert_eq!(at(), px(0.0), "{w}x{h}: Home goes to the top");
    let mut presses = 0;
    while at() < most && presses < 500 {
        shell.press("down");
        presses += 1;
    }
    assert!(end_shown(shell), "{w}x{h}: Down alone reaches the last row");
    assert!(
        shell.read_window(super::kit::menu::keyboard_inside),
        "{w}x{h}: the keyboard stays in the panel"
    );
    shell.press("tab enter");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Copied notes"));
    assert!(shell.read(|root| root.reported == Some("keys-report-problem")));
    shell.press("tab enter");
    assert_eq!(shell.clipboard_text(), Some(super::keys::system_words()));
    assert_eq!(
        shell.expect_unclipped("Copy system details"),
        shell.expect_unclipped("Copied")
    );
    shell.press("escape");
    assert!(!shell.read_window(super::keys::open));
}

/// Ctrl+K opens Lookup beside the page, and Escape closes it; Ctrl+J opens the notes.
#[test]
fn the_global_keys_open_and_close_panels() {
    let mut setup = Shell::small("setup-notes", Seed::Empty);
    setup.click("Library");
    setup.press("ctrl-j");
    setup.type_text("East Hill");
    assert!(
        setup.page() == Page::Sessions
            && !setup.notes_open()
            && setup.read_app(|app| app.campaigns.form_words().0 == "East Hill"),
        "Notes takes a new DM to the campaign name first"
    );
    setup.click("Connect to D&D Beyond…");
    setup.expect_unclipped("Paste sign-in cookie");
    setup.press("alt-left");
    assert!(
        setup.page() == Page::Sessions
            && setup.read_app(|app| app.campaigns.form_words().0 == "East Hill"),
        "checking sign-in preserves local setup"
    );
    let mut shell = Shell::new("gpui-keys", Seed::Campaign);
    shell.press("ctrl-k");
    assert!(shell.lookup_open());
    shell.press("escape");
    assert!(!shell.lookup_open());
    shell.press("ctrl-j");
    assert!(shell.notes_open());
    shell.press("ctrl-t");
    shell.screen_reader();
    assert_eq!(
        shell.accessible("Button", "Notes (waiting)")["description"],
        "Return to Notes (Ctrl+J)"
    );
    shell.press("ctrl-t");
    // Lookup takes the notes' place, and they come back when it closes.
    shell.press("ctrl-k");
    assert!(shell.read_app(|app| app.lookup.open && !app.sessions.notes_open));
    shell.expect_unclipped("Notes (waiting)");
    for key in ["Ctrl+K", "Ctrl+T", "Ctrl+J"] {
        assert!(shell.shows_text(key), "{key} remains on the narrow rail");
    }
    shell.press("escape");
    assert!(shell.read_app(|app| !app.lookup.open && app.sessions.notes_open));
    // The keyboard in the notes panel's editor, then the panel closed by its own key: the
    // editor's state lives on, but it left the window, so the keyboard comes back to the root
    // and the global keys still work. (A session first, so the panel has a note.)
    shell.press("ctrl-j");
    shell.click_through(&["Session", "id:session-empty-new", "Session title"]);
    shell.type_text("Ash night");
    shell.press("enter");
    shell.wait_until("the session is made", |root| {
        !root.app.sessions.gv_form_open() && root.app.sessions.gv_selected().is_some()
    });
    shell.click("Encounters");
    shell.press("ctrl-j");
    assert!(shell.read(|root| root.app.sessions.notes_open));
    shell.type_in("Note text", "Ash");
    shell.press("f1");
    assert!(shell.read(|root| root.keys_for_note));
    assert!(shell.texts().iter().any(|(text, _)| text == "In a note"));
    shell.press("escape");
    // The note's link picker takes its own Escape: the picker closes and the panel stays.
    shell.type_text(" /");
    shell.expect_bounds("Link picker", "the picker is open");
    shell.press("escape");
    shell.expect_no_target("Link picker", "Escape closed the picker");
    assert!(shell.notes_open(), "and not the notes panel");
    shell.press("ctrl-j");
    assert!(!shell.notes_open());
    shell.press("ctrl-k");
    assert!(
        shell.lookup_open(),
        "Ctrl+K works after the focused panel closed"
    );
    shell.press("escape");
    assert!(!shell.read(|root| root.app.lookup.open));
    // F1 opens the Keys panel and closes it; Escape closes it too. It lists the app's keys.
    let keys_open = |shell: &mut Shell| shell.read_window(super::keys::open);
    shell.press("f1");
    assert!(keys_open(&mut shell), "F1 opens the Keys panel");
    assert!(
        shell.has_text(|line| line.starts_with("Open or close Notes.")),
        "campaign Notes help"
    );
    // Common shortcuts are visible before scrolling past the editor reference.
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, _)| text == "Show or hide these keys"),
        "the panel lists the app's keys"
    );
    shell.press("f1");
    assert!(!keys_open(&mut shell), "F1 closes it");
    shell.press("f1 escape");
    assert!(!keys_open(&mut shell), "Escape closes it");
    // From a field with words: the panel takes the keyboard, so what is typed under it changes
    // nothing behind it, and its close gives the keyboard back to the field.
    let query = |shell: &mut Shell| shell.lookup_query();
    shell.press("ctrl-k");
    shell.type_text("Ash");
    assert_eq!(
        query(&mut shell),
        "Ash",
        "the keyboard is in Lookup's search"
    );
    shell.press("f1");
    shell.type_text("zz");
    assert_eq!(
        query(&mut shell),
        "Ash",
        "typing under the Keys panel reaches no field"
    );
    shell.press("escape");
    assert!(!keys_open(&mut shell));
    shell.type_text("y");
    assert_eq!(
        query(&mut shell),
        "Ashy",
        "the close gave the keyboard back to the field"
    );
    shell.press("escape");
    // Each page with keys shows its own rows in the panel, above the app's.
    for (page, action) in [
        ("Library", "Open the entry"),
        ("Session", "Show or hide the session list"),
    ] {
        shell.click(page);
        shell.press("f1");
        assert!(
            shell.texts().iter().any(|(text, _)| text == action),
            "Keys on {page} names `{action}`"
        );
        shell.press("escape");
    }
    // Escape in another page's search leaves the reference open.
    shell.click("Library");
    shell.press("ctrl-k");
    shell.type_in("id:library-search", "dragon");
    assert_eq!(shell.library_search(), "dragon");
    shell.press("escape");
    assert_eq!(shell.library_search(), "");
    assert!(shell.lookup_open(), "the field took Escape before Lookup");
    shell.press("escape");
    assert!(
        shell.read_root_window(|root, window, _| root.focus.is_focused(window)),
        "an empty field gives the keyboard to the page"
    );
    shell.press("escape");
    assert!(!shell.lookup_open());
    // Ctrl+, leaves the old field and focuses Settings.
    shell.click("id:library-search");
    shell.press("ctrl-,");
    assert!(shell.read_root_window(|root, window, _| root.focus.is_focused(window)));
    assert_eq!(
        shell.read(|root| root.app.page),
        crate::Page::Settings,
        "Ctrl+, opens Settings"
    );
    // Reporting keeps the failing words. Copying is a separate, deliberate action.
    shell.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("Failing words".into()))
    });
    let keys = shell.expect_unclipped("id:settings-keys");
    shell.click("id:settings-report-problem");
    assert_eq!(shell.expect_unclipped("id:settings-keys"), keys);
    assert_eq!(shell.clipboard_text().as_deref(), Some("Failing words"));
    let page = super::keys::issue_page();
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, _)| text.contains(page.as_str())),
        "Report a problem shows the issue address"
    );
    let copy = shell.expect_unclipped("id:settings-report-problem-copy");
    shell.click("id:settings-report-problem-copy");
    assert_eq!(shell.expect_unclipped("Copied"), copy);
    assert!(
        shell.has_text(|line| line.contains(page.as_str())),
        "the issue link stays available"
    );
    assert_eq!(shell.expect_unclipped("id:settings-keys"), keys);
    assert_eq!(shell.clipboard_text(), Some(super::keys::system_words()));

    // New uses the active list, including the first note in an empty World.
    shell.click("World");
    shell.expect_index();
    shell.press("f1 ctrl-n");
    assert!(keys_open(&mut shell));
    assert!(shell.read_app(|app| app.world_page.new_kind().is_none()));
    shell.press("escape ctrl-n");
    assert_eq!(
        shell.read_app(|app| app.world_page.new_kind()),
        Some("note")
    );
    shell.click("Library");
    shell.press("ctrl-k ctrl-n");
    assert!(shell.lookup_open());
    assert_eq!(shell.read_app(|app| app.library.forms()), (false, false));
    shell.press("ctrl-k ctrl-n");
    assert_eq!(shell.read_app(|app| app.library.forms()), (false, true));
    shell.click("Session");
    shell.press("ctrl-n");
    shell.expect_unclipped("Session title");
    shell.click("Templates");
    shell.press("ctrl-n");
    assert!(shell.read_app(|app| app.sessions.gv_new_template_open()));
    shell.click("Encounters");
    shell.press("ctrl-n");
    assert!(shell.encounter_editor_open());
    shell.type_text("Ambush");
    shell.press("ctrl-n");
    assert_eq!(
        shell.read_app(|app| app.encounters.draft_name()).as_deref(),
        Some("Ambush")
    );
}

/// Escape leaves the active form after its menu and before the panel.
#[test]
fn escape_takes_the_menu_then_the_form_then_lookup() {
    let mut shell = Shell::new("gpui-escape", Seed::Campaign);
    shell.block_campaign_drafts();
    shell.click_through(&["Session", "id:session-empty-new"]);
    let form_open = |shell: &mut Shell| shell.read_app(|app| app.sessions.gv_form_open());
    assert!(form_open(&mut shell), "New session opens the form");
    shell.type_in("Session title", "Bridge night");
    shell.click("id:session-template");
    let menu_open = |shell: &mut Shell| shell.read_window(super::kit::menu::any_open);
    assert!(menu_open(&mut shell), "the template list is open");
    shell.press("escape");
    assert!(!menu_open(&mut shell), "Escape closed the list");
    assert!(form_open(&mut shell), "and not the form");
    shell.press("ctrl-k");
    assert!(shell.lookup_open());
    shell.click("Session title");
    shell.press("escape");
    assert!(!form_open(&mut shell), "Escape left the active form");
    assert!(shell.lookup_open(), "Lookup stays open");
    shell.press("escape");
    assert!(!shell.lookup_open(), "Escape closed Lookup");
    shell.click("id:session-empty-new");
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().title),
        "Bridge night"
    );
    // The typed title is work a close would lose: the close button asks first, and so does
    // Ctrl+Q from the title field. Escape (Keep editing) keeps it.
    let close = |shell: &mut Shell| shell.close_window();
    assert!(!close(&mut shell), "the typed title keeps the window open");
    let file = format!("drafts-{}.json", shell.campaign().id);
    let cause = shell.read_app(|app| app.recovery.error().unwrap().to_owned());
    assert!(cause.contains(&file));
    let warning = format!("Splat cannot save drafts for {}.", shell.campaign().name);
    assert!(shell.shows_text(&warning));
    shell.expect_unclipped("Copy campaign draft path");
    shell.press("escape");
    assert!(form_open(&mut shell), "Keep editing keeps the form");
    shell.click("Session title");
    shell.press("ctrl-q");
    assert!(
        shell.read(|root| root.app.close_state.prompting()),
        "Ctrl+Q asks first about the new session"
    );
    shell.press("escape");
    assert!(!shell.read(|root| root.app.close_state.prompting()));
    assert!(form_open(&mut shell), "Keep editing keeps the form");
    assert!(
        shell
            .read(|root| root.app.sessions.form_not_saved())
            .is_some_and(|item| item.contains("Bridge night")),
        "and its title"
    );
    shell.click_through(&["Library", "Draft not saved"]);
    assert!(shell.shows_text(&warning));
    check_draft_advice(&mut shell);
    shell.capture("gpui-escape__01-local-write-error__1200x800");
    shell.press("escape");
    assert!(
        shell.has_text(|line| line.contains(&cause)),
        "the focused link keeps the file and system words"
    );
    shell.press("enter");
    assert!(menu_open(&mut shell), "Enter opens the recovery advice");
    shell.press("escape");
    shell.click("Session draft");
    let path = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    std::fs::remove_dir(&path).unwrap();
    shell.update_and_notify(|root| root.checkpoint());
    assert!(!shell.has_target("Draft not saved"));
    assert!(
        std::fs::read_to_string(path)
            .unwrap()
            .contains("Bridge night")
    );
    // The form can also leave the page with no panel open.
    shell.click("Session title");
    shell.press("escape");
    assert!(!form_open(&mut shell), "Escape leaves the form");
}

fn switcher_campaigns(shell: &mut Shell, long: &str) {
    let names: Vec<String> = std::iter::once(long.to_owned())
        .chain((1..=8).map(|n| format!("Campaign {n:02}")))
        .collect();
    shell.update_and_notify(|root| {
        let active = root.app.campaigns.active_campaign().expect("a campaign");
        let parent = active.path.parent().expect("its parent folder").to_owned();
        for (at, name) in names.iter().enumerate() {
            let campaign = crate::persistence::Campaign::local(
                uuid::Uuid::new_v4(),
                name.clone(),
                parent.join(format!("more-{at}")),
            );
            std::fs::create_dir_all(&campaign.path).expect("its folder");
            crate::content_workspace::CampaignDocument::new(&campaign)
                .expect("its manifest")
                .save()
                .expect("its Campaign.md");
            root.app.campaigns.open_for_test(&campaign);
        }
        root.app.campaigns.choose(Some(active.id));
    });
}

#[test]
fn switcher_menu_layout() {
    let name = "The Lanterns Under the Ninefold Bridges of the Ashen Reach ".repeat(4);
    let name = name.trim_end();
    let views = super::harness::layout(
        "switcher-menu",
        Seed::Campaign,
        |shell| {
            switcher_campaigns(shell, name);
            shell.click("id:active-campaign");
        },
        |shell| {
            let row = shell.expect_unclipped(name);
            let next = shell.expect_unclipped("Close campaign");
            let required = shell.read_window(|window, _| {
                super::kit::measure::width(window, super::theme::Type::Small, name)
            });
            shell.press("home");
            let index = shell.read_app(|app| {
                app.campaigns
                    .all()
                    .iter()
                    .position(|c| c.name == name)
                    .unwrap()
            });
            for _ in 0..index {
                shell.press("down");
            }
            assert_eq!(shell.expect_unclipped(name), row);
            assert_eq!(shell.expect_unclipped("Close campaign"), next);
            if row.size.width < required {
                assert!(shell.has_text(|line| line.starts_with(name) && line.ends_with("more-0")));
                let tip = shell.text_bounds(|line| line.ends_with("more-0")).unwrap();
                assert!(
                    tip.left() >= row.right() && tip.right() <= shell.size().width,
                    "the campaign details must leave the other choices clear: {tip:?}, {row:?}"
                );
            }
            assert!(row.right() <= shell.size().width * 0.6);
            row.size.width
        },
    );
    assert!(views.minimum < views.compact && views.compact < views.desktop);
    assert_eq!(views.narrow, views.minimum);
    assert_eq!(views.desktop, views.tall);
    assert_eq!(views.desktop, views.full_4k);
}

/// The campaign switcher's menu opens from the rail and changes the campaign. At the smallest
/// window, with 12 campaigns and a long name: the campaigns come first, one line each and
/// inside the window, then `Close campaign` and `Add campaign` after them.
#[test]
fn the_switcher_changes_the_campaign() {
    let mut shell = Shell::sized("gpui-switcher", Seed::Campaign, 960.0, 1080.0);
    let before = shell.read_app(|app| app.campaigns.active_campaign().map(|c| c.name));
    assert_eq!(before.as_deref(), Some("The Emberfall Marches"));
    const LONG: &str = "The Lanterns Under the Ninefold Bridges of the Ashen Reach";
    switcher_campaigns(&mut shell, LONG);
    let all: Vec<String> = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .map(|campaign| campaign.name.clone())
            .collect()
    });
    assert_eq!(all.len(), 12);
    // The menu can extend beyond the rail to show complete campaign names.
    let splitter = shell.expect_bounds("Resize navigation column", "the rail's splitter");
    shell.click("id:active-campaign");
    let row = shell.expect_unclipped(LONG);
    let required = shell.read_window(|window, _| {
        super::kit::measure::width(window, super::theme::Type::Small, LONG)
    });
    assert!(row.right() > splitter.right());
    assert!(row.size.width >= required + super::theme::S * 2. + super::theme::ICON_SLOT);
    shell.capture("gpui-switcher__01-menu__960x1080");
    shell.update(|_, window, cx| {
        window.dispatch_event(super::harness::pointer::hover(row.center()), cx);
    });
    shell.wait(std::time::Duration::from_secs(1));
    let detail = shell
        .text_bounds(|s| s.ends_with("more-0"))
        .expect("hover shows the campaign folder");
    assert!(
        detail.left() >= row.right(),
        "hover leaves the other choices clear"
    );
    shell.capture("gpui-switcher__01a-folder__960x1080");
    // A hovered row on the raised layer takes `raised_hover`, which stands apart from it.
    let hovered = shell.bounds("Campaign 03").expect("a campaign row");
    shell.mouse(
        crate::gui::harness::MouseInput::Move,
        hovered.center(),
        gpui::Modifiers::default(),
    );
    let picture = shell.capture_pixels("gpui-switcher__01b-hovered-row__960x1080");
    assert_eq!(
        shell.expect_unclipped("Campaign 03"),
        hovered,
        "hover keeps the row in place"
    );
    // The row's fill, beside its words, is `raised_hover` (the layer sets the surface).
    let scale = picture.width() as f32 / f32::from(shell.size().width);
    let fill = picture.get_pixel(
        ((f32::from(hovered.right()) - 6.0) * scale) as u32,
        (f32::from(hovered.center().y) * scale) as u32,
    );
    let want = gpui::Rgba::from(super::theme::colors().raised_hover);
    let want = [want.r, want.g, want.b].map(|channel| (channel * 255.0).round() as i32);
    assert!(
        (0..3).all(|at| (i32::from(fill[at]) - want[at]).abs() <= 3),
        "the hovered row on the raised layer is raised_hover: {fill:?}, not {want:?}"
    );
    let mark = gpui::Rgba::from(super::theme::colors().selected_mark);
    let mark = [mark.r, mark.g, mark.b].map(|channel| (channel * 255.).round() as i32);
    let ink = picture.get_pixel(
        (f32::from(hovered.left()) * scale) as u32,
        (f32::from(hovered.center().y) * scale) as u32,
    );
    assert!(
        (0..3).all(|at| (i32::from(ink[at]) - mark[at]).abs() <= 3),
        "hover edge {ink:?} expected {mark:?}"
    );
    // One line of a menu row: the token's height, not another row's.
    let one_line = super::theme::Density::Read.control();
    let none = shell.expect_unclipped("Close campaign");
    let add = shell.expect_unclipped("Add campaign");
    assert!(none.bottom() <= add.top(), "Add campaign is the last item");
    let size = shell.size();
    for (name, bounds) in all
        .iter()
        .map(|name| (name.as_str(), shell.expect_unclipped(name)))
        .chain([("Close campaign", none), ("Add campaign", add)])
    {
        if name != "Close campaign" && name != "Add campaign" {
            assert!(
                bounds.bottom() <= none.top(),
                "{name} comes before Close campaign"
            );
        }
        assert_eq!(bounds.size.height, one_line, "{name} keeps one line");
        assert!(
            bounds.right() <= size.width && bounds.bottom() <= size.height,
            "{name} stays inside the window: {bounds:?}"
        );
    }
    shell.click(LONG);
    shell.capture("gpui-switcher__01c-long-name__960x1080");
    let selected = shell.expect_unclipped(&format!("Active campaign: {LONG} value"));
    assert!(selected.size.height <= super::theme::Type::Small.line_px() * 2.0);
    assert!(selected.bottom() <= shell.expect_unclipped("id:nav-screen").top());
    shell.click("id:active-campaign");
    shell.press("home");
    for _ in 0..all.iter().position(|name| name == LONG).unwrap() {
        shell.press("down");
    }
    assert_eq!(
        shell.expect_unclipped(LONG),
        row,
        "the keyboard keeps the whole label on one line"
    );
    shell.capture("gpui-switcher__01d-by-key__960x1080");
    shell.press("escape");
    shell.update_and_notify(|root| {
        let parent = root.app.campaigns.active_campaign().unwrap().path;
        for folder in ["winter/spare", "summer/spare"] {
            let copy = crate::persistence::Campaign::local(
                uuid::Uuid::new_v4(),
                "Campaign 08",
                parent.parent().unwrap().join(folder),
            );
            std::fs::create_dir_all(&copy.path).unwrap();
            crate::content_workspace::CampaignDocument::new(&copy)
                .unwrap()
                .save()
                .unwrap();
            root.app.campaigns.open_for_test(&copy);
        }
    });
    shell.click("id:active-campaign");
    shell.expect_unclipped("winter/spare · Campaign 08");
    shell.expect_unclipped("summer/spare · Campaign 08");
    shell.click("more-8 · Campaign 08");
    assert!(shell.read_app(|app| {
        app.campaigns
            .active_campaign()
            .unwrap()
            .path
            .ends_with("more-8")
    }));
    shell.click("id:active-campaign");
    shell.click("Quiet Harbor");
    let after = shell.read_app(|app| app.campaigns.active_campaign().map(|c| c.name));
    assert_eq!(after.as_deref(), Some("Quiet Harbor"));
    // The campaign owns these fields until the DM submits or cancels them.
    let locked = |shell: &mut Shell| shell.read(|root| root.app.blocked_switch().is_some());
    // The switcher's save failed. Keep the old campaign, then reload and retry.
    let original = shell.campaign().id;
    let undo = "Undo discard of Campaign details";
    shell.click_through(&["Settings", &format!("id:campaign-edit-{original}")]);
    shell.replace_in("Campaign name", "Harbor draft");
    shell.click("Discard");
    assert!(shell.has_target(undo));
    shell.click("id:nav-screen");
    let settings = shell.home().join("gpui-switcher/settings/settings.json");
    let mut data: crate::persistence::UserData =
        serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    let destination = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.name == "The Emberfall Marches")
            .unwrap()
            .id
    });
    data.campaigns.reverse();
    let outside = serde_json::to_vec(&data).unwrap();
    std::fs::write(&settings, &outside).unwrap();
    let screen = shell.expect_unclipped("id:nav-screen");
    shell.click_through(&["id:active-campaign", "The Emberfall Marches"]);
    assert_eq!(shell.campaign().id, original);
    assert_eq!(std::fs::read(&settings).unwrap(), outside);
    shell.expect_unclipped("Switch failed");
    assert!(
        shell.read_app(|app| app.campaigns.switch_error().is_some_and(|why| why
            .contains("The Emberfall Marches")
            && why.contains("Quiet Harbor"))),
        "name the destination and the campaign still open"
    );
    assert_eq!(
        screen,
        shell.expect_unclipped("id:nav-screen"),
        "a switch failure never moves the pages"
    );
    shell.capture("gpui-switcher__02-switch-failed__960x1080");
    shell.click("Switch failed");
    assert_eq!(shell.page(), Page::Settings);
    assert!(shell.has_text(|s| s.contains("Settings changed outside this window")));
    shell.click(undo);
    assert!(shell.read_app(|app| app.campaigns.form_words().0 == "Harbor draft"));
    shell.click("Discard");
    shell.click("id:campaigns-reload");
    assert!(!shell.has_target("Switch failed"));
    shell.replace_in("Campaign name", "Second draft");
    shell.click("Discard");
    assert!(shell.has_target(undo));
    shell.click_through(&["id:active-campaign", "The Emberfall Marches"]);
    assert_eq!(shell.campaign().id, destination);
    shell.click(undo);
    assert!(
        shell.read_app(|app| app.campaigns.editing() == Some(original)
            && app.campaigns.form_words().0 == "Second draft"
            && app.campaigns.active_id() == Some(destination)),
        "Undo restores Quiet Harbor's details and leaves Emberfall open"
    );
    shell.click("Discard");
    data.active_campaign_id = Some(destination);
    assert_eq!(
        serde_json::from_slice::<crate::persistence::UserData>(&std::fs::read(&settings).unwrap())
            .unwrap(),
        data
    );
    shell.click_through(&["id:active-campaign", "Quiet Harbor"]);
    shell.click("Session");
    shell.click("New session");
    let empty = locked(&mut shell);
    shell.type_text("The winter court");
    let session = locked(&mut shell);
    shell.click_through(&["Library", "Session draft"]);
    assert_eq!(
        shell.update_app(|app| app.sessions.gv_form().unwrap().title),
        "The winter court"
    );
    shell.click("Create session");
    let created = locked(&mut shell);
    shell.click_through(&["Plan", "Add a scene"]);
    shell.type_text("A warning");
    let scene = locked(&mut shell);
    shell.click_through(&["Library", "Scene draft"]);
    shell.expect_unclipped("id:plan-scene-field");
    assert!(shell.read_app(|app| app.sessions.holds_campaign()));
    shell.click("id:plan-scene-cancel");
    let cancelled = locked(&mut shell);
    shell.click("Templates");
    shell.click("New template");
    shell.type_text("Winter");
    let template = locked(&mut shell);
    shell.click_through(&["Library", "Template draft"]);
    assert_eq!(
        [empty, session, created, scene, cancelled, template],
        [false, true, false, true, false, true],
        "the campaign switch waits for each unsent session field"
    );
    assert_eq!(
        shell.read(|root| root.app.sessions.gv_new_template_name().map(str::to_owned)),
        Some("Winter".to_owned())
    );
    shell.click("Template name");
    shell.press("ctrl-a backspace");
    assert!(!locked(&mut shell));
    shell.update_and_notify(|root| root.checkpoint());
    shell.click_through(&["id:active-campaign", "Close campaign"]);
    assert_eq!(shell.read_app(|app| app.campaigns.active_id()), None);
    shell.click_through(&["id:active-campaign", "Quiet Harbor"]);
    assert_eq!(
        shell.read_app(|app| app.campaigns.active_id()),
        Some(original)
    );
    shell.click_through(&["Party", "id:party-empty-add"]);
    shell.type_in("Name", "Taryn");
    shell.click("Library");
    super::pages::library::tests::loaded(&mut shell);
    shell.click_through(&["Manage packages…"]);
    shell.type_in("Package folder", "Sources/Weather");
    shell.press("escape");
    assert!(!shell.read_app(|app| app.library.forms().0));
    shell.capture("gpui-switcher__03-two-drafts__960x1080");
    shell.update_and_notify(|root| root.checkpoint());
    let local = shell.read_app(|app| app.ui_store.draft_path(Some(original)).unwrap());
    let saved_forms = std::fs::read(&local).unwrap();
    std::fs::write(&local, "Changed outside Splat").unwrap();
    shell.click_through(&["id:active-campaign", "The Emberfall Marches"]);
    assert_eq!(
        shell.campaign().id,
        original,
        "the local copy is no longer safe"
    );
    assert_eq!(
        std::fs::read_to_string(&local).unwrap(),
        "Changed outside Splat"
    );
    std::fs::write(&local, saved_forms).unwrap();
    shell.update_and_notify(|root| root.checkpoint());
    shell.click_through(&["id:active-campaign", "The Emberfall Marches"]);
    assert_eq!(shell.campaign().id, destination);
    assert!(!shell.read_app(|app| app.library.package_draft() || app.party.by_hand.dirty()));
    shell.click_through(&["id:active-campaign", "Quiet Harbor"]);
    assert_eq!(shell.campaign().id, original);
    shell.click("Character draft");
    assert_eq!(shell.page(), Page::Party);
    assert_eq!(
        shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.name.clone()),
        "Taryn"
    );
    shell.click("id:party-hand-discard");
    assert!(
        !locked(&mut shell),
        "the saved package belongs to Quiet Harbor"
    );
    shell.click("Package draft");
    assert_eq!(shell.page(), Page::Library);
    assert_eq!(
        shell.update_app(|app| app.library.package_form_view(&app.campaigns).path),
        "Sources/Weather"
    );
    shell.click("Package folder");
    shell.press("ctrl-a backspace escape");
    assert!(!locked(&mut shell));
    shell.click("Session");
    shell.click("id:active-campaign");
    shell.click("The Emberfall Marches");
    assert_eq!(
        shell.read(|root| root.app.campaigns.active_campaign().map(|c| c.name)),
        before
    );
    assert!(!shell.read(|root| root.app.sessions.gv_new_template_open()));
    // A sync can make the first save fail while switching campaigns.
    shell.click("id:templates-back");
    super::pages::sessions::tests::new_session(&mut shell, "Camp");
    let path = super::pages::sessions::tests::session_file(&mut shell);
    let timeline_pending = shell.update_app(|app| {
        app.timeline.add(crate::timeline::Kind::Day, None);
        let pending = app.blocked_switch().is_some();
        app.timeline.save();
        pending
    });
    shell.click("Templates");
    shell.type_in("New template", "Travel");
    shell.click("Create template");
    assert!(!locked(&mut shell));
    shell.type_in("Template text", "First day.");
    let template_pending = locked(&mut shell);
    shell.press("ctrl-s");
    assert!(!locked(&mut shell));
    let note_pending = shell.update_app(|app| {
        app.sessions.gv_note_set("At the camp.");
        std::fs::write(&path, "An outside edit.").unwrap();
        app.blocked_switch().is_some()
    });
    assert!(
        timeline_pending && template_pending && note_pending,
        "pending writes hold the campaign open before the first save: timeline={timeline_pending}, template={template_pending}, note={note_pending}"
    );
    shell.click_through(&["id:active-campaign", "Close campaign"]);
    assert_eq!(
        shell.read_app(|app| app.campaigns.active_campaign().map(|c| c.name)),
        before
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), "An outside edit.");
}

/// Warnings stay readable by keyboard while the safe action and the other choices stay put.
#[test]
fn long_dialog_layout() {
    use super::kit;
    use gpui::ParentElement as _;
    let views = super::harness::layout(
        "long-dialog",
        Seed::Empty,
        |shell| {
            shell.show_preview(std::rc::Rc::new(|_, window, cx| {
                kit::Dialog::new("many-warnings", "Close with unsaved changes?")
                    .children(
                        (1..=120)
                            .map(|n| kit::body_text(format!("Session {n} has unsaved changes."))),
                    )
                    .action(kit::Button::destructive(
                        "discard",
                        "Close and lose changes",
                    ))
                    .action(kit::Button::secondary("keep", "Keep editing"))
                    .present(window, cx)
            }));
        },
        |shell| {
            let safe = shell.expect_unclipped("Keep editing");
            let loss = shell.expect_unclipped("Close and lose changes");
            assert_eq!(
                loss.left() - safe.right(),
                super::theme::L + super::theme::HAIRLINE_WIDTH * 2.
            );
            let lines = shell
                .texts()
                .iter()
                .filter(|(text, _)| text.starts_with("Session "))
                .count();
            assert!(lines > 0 && lines < 120);
            assert!(shell.shows_text("Session 1 has unsaved changes."));
            shell.press("shift-tab pagedown");
            assert!(!shell.shows_text("Session 1 has unsaved changes."));
            shell.press("end");
            assert!(shell.shows_text("Session 120 has unsaved changes."));
            assert_eq!(safe, shell.expect_unclipped("Keep editing"));
            assert_eq!(loss, shell.expect_unclipped("Close and lose changes"));
            shell.press("home");
            assert!(shell.shows_text("Session 1 has unsaved changes."));
            lines
        },
    );
    assert!(views.minimum < views.compact && views.compact < views.desktop);
    assert_eq!(views.narrow, views.desktop);
    assert!(views.desktop < views.tall && views.tall == views.full_4k);
}

/// Every kit part, and the parts that keep state working: a text field takes typed words into the
/// caller's `String`, a drop-down chooses, a menu item presses and closes its menu, a dialog opens
/// and Escape keeps editing.
#[test]
fn the_kit_parts_work() {
    let mut shell = Shell::new("gpui-kit", Seed::Campaign);
    shell.update_and_notify(|root| {
        root.gallery = Some(Gallery::default());
    });
    shell.screen_reader();
    let packages_selected = |shell: &mut Shell| {
        shell.accessible("Tab", "Packages")["selected"]
            .as_bool()
            .unwrap()
    };
    assert!(packages_selected(&mut shell));
    shell.capture("gpui-kit__01-gallery__1200x800");
    blocked_button(&mut shell, "1200x800");
    // A message's action stands `L` after its words when it fits on their line (FK3).
    let words = shell.expect_bounds("Saved “Bridge Ambush”.", "the message's words");
    let undo = shell.expect_bounds("id:g-undo", "its Undo");
    assert!(
        undo.top() < words.bottom()
            && (undo.left() - words.right() - super::theme::L).abs() <= px(1.0),
        "the Undo {undo:?} is L after the words {words:?}"
    );
    // Choices start at the message's text, safe first, with exactly `L` before the one that
    // loses data: on one line, and when it wraps to a line of its own.
    // A bordered button's target is inside its hairline: its frame is one hairline wider.
    let frame = |shell: &mut Shell, name: &str| {
        shell
            .bounds(name)
            .unwrap_or_else(|| panic!("{name}"))
            .dilate(super::theme::HAIRLINE_WIDTH)
    };
    let keep = frame(&mut shell, "id:g-keep");
    let lose = frame(&mut shell, "id:g-lose");
    let measured = shell.read_window(|window, _| {
        super::kit::Button::secondary("g-keep", "Keep running").width(window)
    });
    assert!(
        measured >= keep.size.width && measured - keep.size.width <= px(1.0),
        "the button measurement includes its frame: {measured:?} for {keep:?}"
    );
    assert!(
        (lose.top() - keep.top()).abs() < px(1.0) && lose.left() - keep.right() == super::theme::L,
        "on one line, L before the destructive choice: {keep:?} {lose:?}"
    );
    let text = shell.expect_bounds("Mira has unsaved changes.", "the narrow message's words");
    let keep = frame(&mut shell, "id:g-narrow-keep");
    let lose = frame(&mut shell, "id:g-narrow-lose");
    assert!(
        lose.top() > keep.bottom() && keep.left() == text.left() && lose.left() == text.left(),
        "a wrapped destructive choice starts at the text: {text:?} {keep:?} {lose:?}"
    );
    // Under the help, Undo starts its words at the text edge with its icon in the gutter.
    // With no help, Undo stays `L` after the words.
    let hang = super::theme::S + super::theme::ICON_SLOT;
    let text = shell.expect_bounds("Removed “Ash”.", "the helped line's words");
    let undo = shell.expect_bounds("Undo remove Ash", "its Undo");
    assert!(
        undo.top() > text.bottom() && undo.left() + hang == text.left(),
        "the Undo under the help starts its words at the text: {text:?} {undo:?}"
    );
    let text = shell.expect_bounds("Removed “Rook”.", "the plain line's words");
    let undo = shell.expect_bounds("Undo remove Rook", "its Undo");
    assert!(
        undo.top() < text.bottom() && undo.left() - text.right() == super::theme::L,
        "the Undo after the words keeps its place: {text:?} {undo:?}"
    );
    // Ctrl+Z presses the newest Undo of the scope the keyboard is in (`kit::undo_key`), as its
    // button does. Each line is in a pane of its own, each pane its scope; Rook's is newer.
    let undone = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let gallery = root.gallery.as_mut().expect("the gallery");
            std::mem::take(&mut gallery.pressed).join(",")
        })
    };
    // The label as it is drawn: `Ctrl+Z` laid out inside the Undo's button.
    let labelled = |shell: &mut Shell, undo: &str| {
        let at = shell.expect_bounds(undo, "its Undo");
        shell
            .texts()
            .iter()
            .any(|(words, seen)| words == "Ctrl+Z" && at.contains(&seen.center()))
    };
    shell.click("id:g-undo");
    assert_eq!(
        undone(&mut shell),
        "undo-save",
        "the saved message has a working Undo"
    );
    let (ash, rook) = ("Undo remove Ash", "Undo remove Rook");
    // The keyboard in Rook's pane: Rook's Undo shows the key and takes it. An Undo out of view
    // takes no key: the panes come into view first.
    shell.scroll_into_view("Undo remove Rook");
    shell.click("id:g-in-rook");
    undone(&mut shell);
    assert!(
        labelled(&mut shell, rook) && !labelled(&mut shell, ash),
        "Rook's line shows Ctrl+Z"
    );
    shell.press("ctrl-z");
    assert_eq!(undone(&mut shell), "undo-rook", "the pane's own Undo");
    // From there to blank room in Ash's pane: the page has the keyboard, and the press says
    // whose scope it is. Ash's Undo, never Rook's newer one.
    shell.scroll_into_view("Undo remove Ash");
    let edit = shell.expect_bounds("id:g-in-ash", "Ash's button");
    shell.click_at(point(edit.left() + px(4.0), edit.bottom() + px(12.0)));
    assert!(
        labelled(&mut shell, ash) && !labelled(&mut shell, rook),
        "Ash's line shows Ctrl+Z"
    );
    shell.press("ctrl-z");
    assert_eq!(undone(&mut shell), "undo-ash", "the scope of the press");
    // A control in Ash's pane has the keyboard: Ash's.
    shell.click("id:g-in-ash");
    shell.press("ctrl-z");
    assert_eq!(undone(&mut shell), "undo-ash");
    // A text field (in no pane) keeps Ctrl+Z for its own edits.
    shell.click("Name");
    assert!(
        !labelled(&mut shell, ash) && !labelled(&mut shell, rook),
        "no line shows the key"
    );
    shell.press("ctrl-z");
    assert_eq!(undone(&mut shell), "", "a field's Ctrl+Z is its own");
    // From there the keyboard to the page, whose last press was in no scope: no Undo shows the
    // key or takes it.
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    assert!(
        !labelled(&mut shell, ash) && !labelled(&mut shell, rook),
        "no scope, no key"
    );
    shell.press("ctrl-z");
    assert_eq!(undone(&mut shell), "", "no scope, no press");
    // An open menu takes it from every result.
    shell.click("id:g-menu-button");
    shell.press("ctrl-z");
    assert_eq!(
        undone(&mut shell),
        "",
        "an open menu takes no result's Undo"
    );
    shell.press("escape");
    let gallery = |shell: &mut Shell, read: fn(&Gallery) -> String| {
        shell.read(|root| read(root.gallery.as_ref().expect("the gallery")))
    };
    shell.type_in("Name", "Ashen");
    assert_eq!(gallery(&mut shell, |g| g.name.clone()), "Ashen");
    // The program's change replaces the field's words.
    shell.update_and_notify(|root| {
        root.gallery.as_mut().expect("the gallery").name = "Reset".into()
    });
    shell.type_in("Name", "!");
    assert!(gallery(&mut shell, |g| g.name.clone()).contains("Reset"));
    shell.click_through(&["id:g-kind", "Spell"]);
    assert_eq!(gallery(&mut shell, |g| g.kind.unwrap().to_owned()), "Spell");
    assert_eq!(shell.accessible("ComboBox", "Kind")["value"], "Spell");
    assert_eq!(shell.accessible("ComboBox", "Fight")["value"], "No fight");
    // A press on another trigger switches menus. Other actions only dismiss.
    shell.click("id:g-menu-button");
    shell.expect_bounds("Rename", "the menu is open");
    assert_eq!(shell.accessible("Button", "Packages")["expanded"], true);
    shell.click("id:g-kind");
    shell.expect_no_target("Rename", "the menu closed");
    shell.expect_unclipped("Spell");
    assert_eq!(shell.accessible("Button", "Packages")["expanded"], false);
    shell.click("id:g-menu-button");
    shell.expect_unclipped("Rename");
    shell.expect_no_target("Spell", "the other menu closed");
    shell.click("Remember my sign-in");
    shell.expect_no_target("Rename", "the menu closed");
    assert_eq!(
        gallery(&mut shell, |g| g.remember.to_string()),
        "false",
        "the press that closed the menu pressed nothing"
    );
    // Nor does it give a splitter the keyboard: Right after it moves no edge.
    let rail = |shell: &mut Shell| shell.read_root_window(super::SplatRoot::rail_width);
    let before = rail(&mut shell);
    shell.click_through(&["id:g-menu-button", "Resize navigation column"]);
    shell.expect_no_target("Rename", "the menu closed");
    shell.press("right");
    assert_eq!(
        rail(&mut shell),
        before,
        "the press that closed the menu gave the splitter no keyboard"
    );
    // A pane that overflows shows its scroll bar all the time.
    assert_eq!(
        shell.inspect(|cx| gpui_component::Theme::global(cx).scrollbar_mode),
        gpui_component::scroll::ScrollbarMode::Always
    );
    shell.click("id:g-menu-button");
    shell.capture("gpui-kit__02-menu__1200x800");
    shell.click("Rename");
    assert_eq!(gallery(&mut shell, |g| g.pressed.join(",")), "rename");
    shell.expect_no_target("Rename", "the menu closed");
    // A menu that opens from code (`LayerMenu`, a row's Shift+F10): the same keys. Its first
    // item has the keyboard; Enter picks by key and closes it; Escape closes it.
    for (keys, acted) in [
        ("enter", "roll"),
        ("down enter", "skip"),
        ("up up enter", "roll"),
    ] {
        shell.update(|root, _, _| root.gallery.as_mut().expect("the gallery").pressed.clear());
        shell.click("Row actions");
        shell.expect_bounds("Skip the bite", "the menu opened");
        shell.press(keys);
        assert_eq!(
            gallery(&mut shell, |g| g.pressed.join(",")),
            acted,
            "{keys} in the menu from code"
        );
        shell.expect_no_target("Skip the bite", &format!("{keys} closed it"));
    }
    shell.click("Row actions");
    shell.press("escape");
    shell.expect_no_target("Skip the bite", "Escape closed it");
    // A menu's keys: the first enabled item has the keyboard as it opens; Down and Up skip a
    // blocked item and wrap; End and Home go to the ends; a letter goes to the next item that
    // starts with it; Enter acts and closes the menu.
    for (keys, acted) in [
        ("down enter", "remove"),
        ("up enter", "remove"),
        ("end up enter", "rename"),
        ("r enter", "remove"),
        ("end home enter", "rename"),
    ] {
        shell.update(|root, _, _| root.gallery.as_mut().expect("the gallery").pressed.clear());
        shell.click("id:g-menu-button");
        shell.press(keys);
        assert_eq!(
            gallery(&mut shell, |g| g.pressed.join(",")),
            acted,
            "{keys} in the menu"
        );
        shell.expect_no_target("Rename", &format!("{keys} closed the menu"));
    }
    // Escape gives the keyboard back to the button that opened the menu: Enter opens it again.
    shell.click("id:g-menu-button");
    shell.press("down");
    shell.capture("gpui-kit__02b-menu-keys__1200x800");
    shell.press("escape");
    shell.expect_no_target("Rename", "Escape closed the menu");
    shell.press("enter");
    shell.expect_bounds("Rename", "Enter on its button opened it");
    shell.press("escape");
    // A drop-down opens on its chosen item: Down goes to the one after it.
    shell.click("id:g-kind");
    shell.press("down enter");
    assert_eq!(
        gallery(&mut shell, |g| g.kind.unwrap().to_owned()),
        "Item",
        "the drop-down opened on its chosen item"
    );
    shell.click("Remember my sign-in");
    assert_eq!(gallery(&mut shell, |g| g.remember.to_string()), "true");
    shell.click("Rules and runs");
    assert_eq!(gallery(&mut shell, |g| g.tab.to_string()), "1");
    assert!(!packages_selected(&mut shell));
    // With the keyboard on a tab, Right and Left choose the next and the one before, and wrap.
    let tab = |shell: &mut Shell| gallery(shell, |g| g.tab.to_string());
    shell.press("right");
    assert_eq!(tab(&mut shell), "2", "Right chose the next tab");
    shell.press("right");
    assert_eq!(
        tab(&mut shell),
        "0",
        "Right on the last tab wrapped to the first"
    );
    shell.press("left");
    assert_eq!(
        tab(&mut shell),
        "2",
        "Left on the first tab wrapped to the last"
    );
    // Ctrl+Tab and Ctrl+Shift+Tab do the same, from the same table.
    shell.press("ctrl-tab");
    assert_eq!(
        tab(&mut shell),
        "0",
        "Ctrl+Tab on the last tab wrapped to the first"
    );
    shell.press("ctrl-shift-tab");
    assert_eq!(tab(&mut shell), "2", "Ctrl+Shift+Tab chose the tab before");
    // A text field keeps its own Left and Right: Left moves its caret, and chooses no tab.
    shell.click("Name");
    shell.press("end left");
    shell.type_text("X");
    assert_eq!(tab(&mut shell), "2", "Left in a field chose no tab");
    let name = gallery(&mut shell, |g| g.name.clone());
    assert!(
        name.ends_with("X!"),
        "Left moved the field's caret back one: {name:?}"
    );
    shell.click("Open dialog");
    shell.capture("gpui-kit__03-dialog__1200x800");
    shell.expect_primary("Save and close");
    let safe = frame(&mut shell, "id:g-keep-editing");
    let commit = shell.expect_unclipped("id:g-save");
    let discard = frame(&mut shell, "id:g-discard");
    assert!(safe.right() < commit.left() && safe.top() == discard.top());
    assert_eq!(discard.left() - commit.right(), super::theme::L);
    // The safe action has the keyboard when the dialog opens: Enter keeps editing.
    shell.press("enter");
    assert_eq!(
        gallery(&mut shell, |g| g.dialog.to_string()),
        "false",
        "Enter on the opened dialog pressed Keep editing"
    );
    shell.click("Open dialog");
    // Tab and Shift+Tab keep the keyboard inside: past its last action to its first, never to
    // the page under it. Its three actions come round again after three of either.
    let focused = |shell: &mut Shell| {
        shell
            .read_window(gpui::Window::focused)
            .expect("the dialog has the keyboard")
    };
    let start = focused(&mut shell);
    shell.press("tab");
    let picture = shell.capture_pixels("gpui-kit__03b-focused-primary__1200x800");
    assert_eq!(
        shell.expect_unclipped("id:g-save"),
        commit,
        "focus keeps the control in place"
    );
    shell.expect_ring_color(&picture, "id:g-save", super::theme::colors().on_accent);
    shell.press("shift-tab");
    for keys in ["tab", "shift-tab"] {
        let mut seen = vec![start.clone()];
        for _ in 0..3 {
            shell.press(keys);
            seen.push(focused(&mut shell));
        }
        assert!(
            seen[1] != seen[0] && seen[2] != seen[1] && seen[3] == seen[0],
            "{keys} goes round the dialog's three actions"
        );
    }
    // The dialog covers the page: a press on the page's primary does nothing.
    shell.click("Start fight");
    assert_eq!(gallery(&mut shell, |g| g.pressed.join(",")), "rename");
    shell.press("escape");
    assert_eq!(gallery(&mut shell, |g| g.dialog.to_string()), "false");
    shell.expect_primary("Start fight");
    shell.click("Start fight");
    assert_eq!(
        gallery(&mut shell, |g| g.pressed.join(",")),
        "rename,primary"
    );
    the_picker_works(&mut shell);
    shell.wait(std::time::Duration::from_millis(200));
    // The picker at the smallest window and at a whole 1080p one: matches, none (with Create),
    // and Clear.
    for (w, h) in [(960.0, 1080.0), (1920.0, 1080.0)] {
        let mut shell = Shell::sized("gpui-kit", Seed::Campaign, w, h);
        shell.update_and_notify(|root| {
            root.gallery = Some(Gallery::default());
        });
        blocked_button(&mut shell, &format!("{w}x{h}"));
        shell.expect_unclipped("Undo remove Rook");
        shell.type_in("id:g-picker", "ambush");
        shell.capture(&format!("gpui-kit__07-picker-matches__{w}x{h}"));
        shell.type_text("zzz");
        shell.capture(&format!("gpui-kit__08-picker-no-match__{w}x{h}"));
        shell.press("escape");
        shell.click("id:g-picker");
        shell.capture(&format!("gpui-kit__09-picker-clear__{w}x{h}"));
    }

    // At minimum height the Kind menu scrolls under the keyboard focus.
    let mut shell = Shell::sized("gpui-kit", Seed::Campaign, 960., 640.);
    shell.update_and_notify(|root| root.gallery = Some(Gallery::default()));
    shell.click("id:g-kind");
    shell.press("end enter");
    shell.click("id:g-kind");
    shell.press("home");
    shell.capture_layout("gpui-kit-kind-open");
    let creature = Query::menu("Creature");
    let (row, _) = creature.control();
    let hint = "A monster or ally";
    assert!(shell.shows_text(hint), "Home shows the Creature hint");
    shell.scroll(
        row.center(),
        gpui::ScrollDelta::Pixels(point(px(0.), -row.size.height * 5.)),
        gpui::Modifiers::default(),
    );
    shell.capture_layout("gpui-kit-kind-wheel");
    let (row, view) = creature.control();
    assert!(row.bottom() <= view.top(), "the wheel hides Creature");
    assert!(!shell.shows_text(hint), "the hidden choice has no hint");
    shell.press("enter");
    assert!(shell.shows_text(hint), "Enter restores the Creature hint");
}

fn blocked_button(shell: &mut Shell, size: &str) {
    let reason = "Paste your sign-in cookie first.";
    shell.click("id:g-key");
    shell.press("tab");
    assert!(shell.shows_text(reason), "Tab shows why Connect is blocked");
    let picture = shell.capture_pixels(&format!("gpui-kit__01a-blocked__{size}"));
    shell.expect_ring_color(&picture, "id:g-blocked", super::theme::colors().focus);
    shell.press("enter space tab");
    assert!(
        !shell.shows_text(reason),
        "leaving Connect hides its reason"
    );
    shell.press("shift-tab");
    assert!(shell.shows_text(reason), "Shift+Tab shows the reason again");
    shell.click("id:g-blocked");
    assert!(
        gallery_pressed(shell).is_empty(),
        "blocked Connect never acts"
    );
}

/// The kit's searchable picker (`kit::picker`), on the gallery's `Fight`: as it opens its search
/// has the keyboard and the chosen row is active (`No fight`, then a fight at 5,000 rows, in
/// view); typing filters and makes the first match active; Down goes on from the search; Enter
/// picks by the row's id (the second of two `Bridge Ambush`es, told apart by their folders); an
/// input method's Enter commits its words and picks nothing; no match says so and offers
/// `Create`; Escape gives the keyboard back to the trigger; a press outside closes it and does
/// nothing else; a row a sync removes under the keyboard is not picked; a second picker keeps
/// nothing of the first's; and an open, typing, a redraw or a key cost as much at 10,000 rows
/// as at 5,000, a redraw and an arrow with no search.
fn the_picker_works(shell: &mut Shell) {
    use super::gallery::{FIGHT_FINDS, FIGHT_ROWS_ASKED};
    use super::kit::Pick;
    let picked = |shell: &mut Shell| {
        shell.read(|root| root.gallery.as_ref().expect("the gallery").picked.clone())
    };
    let set = |shell: &mut Shell, change: fn(&mut Gallery)| {
        shell.update_and_notify(move |root| change(root.gallery.as_mut().expect("the gallery")));
    };
    let search = "Find a fight";
    shell.click("id:g-picker");
    shell.expect_bounds(search, "the picker opened");
    // The search has the keyboard: the words land in it (one input, as an input method commits
    // them), and the first match is active.
    shell.insert_text("ambush");
    let (north, south) = (
        "Bridge Ambush · Encounters/North",
        "Bridge Ambush · Encounters/South",
    );
    assert!(
        shell.has_target(north) && shell.has_target(south),
        "two fights of one name are two rows, told apart by their folders"
    );
    shell.expect_no_target("Fight 7", "typing filters");
    shell.expect_unclipped("Clear search");
    shell.press("escape");
    shell.expect_unclipped(search);
    shell.expect_no_target("Clear search", "Escape clears the words before closing");
    let before = picked(shell);
    shell.insert_text("Bridge Ambush");
    shell.press("enter");
    assert_eq!(
        picked(shell),
        before,
        "an exact name in two folders needs a choice"
    );
    shell.expect_unclipped(north);
    shell.expect_unclipped(south);
    shell.press("escape");
    shell.insert_text("ambush");
    shell.press("tab");
    assert!(
        shell.shows_text("Clear search"),
        "Tab reaches the new Clear button"
    );
    shell.press("tab");
    let picture = shell.capture_pixels("gpui-kit__04-picker-matches__1200x800");
    shell.expect_focus_ring(&picture, "Fight choices");
    shell.press("shift-tab shift-tab");
    assert!(shell.read_window(|window, _| super::kit::field::typing(window)));
    shell.press("down enter");
    assert_eq!(
        picked(shell),
        Some(Pick::Row(1)),
        "Down from the search, then Enter, picks the second Bridge Ambush by its id"
    );
    shell.expect_no_target(search, "a pick closes the picker");
    // Opened again, it starts afresh on the chosen row; an input method's Enter commits its
    // words in the field and picks nothing.
    shell.click("id:g-picker");
    shell.expect_bounds(
        &format!("{south} (checked)"),
        "the chosen fight shows its check",
    );
    shell.update(|_, window, cx| super::kit::field::compose_in_focused_field("fi", window, cx));
    shell.press("enter");
    shell.expect_bounds(search, "the composing Enter kept the picker open");
    assert_eq!(picked(shell), Some(Pick::Row(1)), "and picked nothing");
    shell.press("escape");
    if shell.has_target(search) {
        shell.expect_no_target("Clear search", "Escape cleared the committed search");
        shell.press("escape");
    }
    shell.expect_no_target(search, "Escape closes the empty picker");
    // With no match it says so, and Enter creates.
    shell.type_in("id:g-picker", "zzz");
    assert!(
        shell.shows_text("No choices match. Try fewer words."),
        "no match says so"
    );
    shell.capture("gpui-kit__05-picker-no-match__1200x800");
    shell.press("enter");
    assert_eq!(picked(shell), Some(Pick::Create("zzz".to_owned())));
    // Nothing chosen: Clear is active as it opens, and Enter picks it.
    shell.click("id:g-picker");
    shell.capture("gpui-kit__06-picker-clear__1200x800");
    shell.press("enter");
    assert_eq!(picked(shell), Some(Pick::Clear));
    // Escape closes it and gives the keyboard back to its trigger: Enter opens it again.
    shell.click("id:g-picker");
    shell.press("escape");
    shell.expect_no_target(search, "Escape closed the picker");
    shell.press("enter");
    shell.expect_bounds(search, "Enter on its trigger opened it");
    // A pick the act refuses keeps the picker open, with its words and the keyboard, and says
    // why; new words end the reason.
    let before = picked(shell);
    shell.type_text("fight 7");
    shell.press("enter");
    let says = |shell: &mut Shell| shell.shows_text("Fight 7 is in use. Pick another.");
    assert!(
        says(shell) && shell.has_target("Fight 7") && !shell.has_target("Fight 2"),
        "the refused pick kept its words and said why: {:?}",
        shell.texts()
    );
    assert_eq!(picked(shell), before, "and picked nothing");
    shell.press("backspace");
    assert!(
        !says(shell) && shell.has_target("Fight 2"),
        "the search kept the keyboard"
    );
    // A press outside closes it and presses nothing.
    let pressed = gallery_pressed(shell);
    shell.click("Start fight");
    shell.expect_no_target(search, "the press outside closed it");
    assert_eq!(
        gallery_pressed(shell),
        pressed,
        "the press that closed the picker pressed nothing"
    );
    // At 5,000 rows the chosen fight, near the end, is active and in view as it opens.
    set(shell, |gallery| {
        gallery.fights = Some(5_000);
        gallery.fight = Some(4_990);
        gallery.revision += 1;
    });
    shell.click("id:g-picker");
    let list = shell.expect_bounds("Fight choices", "the list");
    let chosen = shell.expect_bounds("Fight 4990 (checked)", "the chosen row is drawn");
    assert!(
        chosen.top() >= list.top() && chosen.bottom() <= list.bottom() + px(1.0),
        "the chosen row is in view: {chosen:?} in {list:?}"
    );
    shell.press("pagedown");
    shell.expect_bounds(
        "Fight 4998",
        "Page Down moved the active row a page and kept it in view",
    );
    shell.press("pageup pageup enter");
    assert_eq!(
        picked(shell),
        Some(Pick::Row(4_982)),
        "the chosen row was active"
    );
    // A sync removes the row with the keyboard: Enter picks nothing in its place.
    set(shell, |gallery| {
        gallery.picked = None;
        gallery.fight = None;
    });
    shell.click("id:g-picker");
    shell.press("down down");
    set(shell, |gallery| {
        gallery.gone = Some(1);
        gallery.revision += 1;
    });
    shell.press("enter");
    assert_eq!(
        picked(shell),
        None,
        "the removed row's place is not picked by a key meant for it"
    );
    shell.press("escape");
    // A second picker is its own owner: the first's words, matches and active row stay out of
    // it, and its Enter picks into it alone.
    set(shell, |gallery| gallery.gone = None);
    shell.type_in("id:g-picker", "ambush");
    shell.press("escape escape");
    shell.click("id:g-picker-rematch");
    shell.expect_bounds(
        "Fight 2",
        "the second picker's rows are not filtered by the first's words",
    );
    shell.type_text("fight 3");
    shell.press("enter");
    let (fight, rematch) = shell.read(|root| {
        let gallery = root.gallery.as_ref().expect("the gallery");
        (gallery.fight, gallery.rematch)
    });
    assert_eq!(
        (fight, rematch),
        (None, Some(3)),
        "Enter picked into the second"
    );
    shell.click("id:g-picker");
    shell.expect_bounds("Fight 2", "the first opens afresh, with no words");
    shell.press("escape");
    // The cost of an open, typing, a redraw and an arrow does not grow with the rows: 5,000,
    // then 10,000, counted from before the open.
    let count = || (FIGHT_ROWS_ASKED.get(), FIGHT_FINDS.get());
    let mut costs = Vec::new();
    for fights in [5_000, 10_000] {
        shell.update_and_notify(move |root| {
            let gallery = root.gallery.as_mut().expect("the gallery");
            gallery.fights = Some(fights);
            gallery.revision += 1;
        });
        let mut steps = vec![count()];
        shell.click("id:g-picker");
        steps.push(count());
        shell.type_text("fight");
        steps.push(count());
        shell.update(|_, _, cx| cx.notify());
        steps.push(count());
        shell.press("down");
        steps.push(count());
        shell.press("escape escape");
        shell.expect_no_target(search, "the next measurement starts closed");
        let step: Vec<(usize, usize)> = steps
            .windows(2)
            .map(|pair| (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1))
            .collect();
        costs.push(step);
    }
    assert_eq!(
        costs[0], costs[1],
        "an open, typing, a redraw and a key cost as much at 10,000 rows as at 5,000: {costs:?}"
    );
    let [_, _, (redraw_rows, redraw_finds), (_, key_finds)] = costs[0][..] else {
        panic!("four steps: {costs:?}");
    };
    assert_eq!(
        (redraw_finds, key_finds),
        (0, 0),
        "a redraw and an arrow search nothing: {costs:?}"
    );
    // Each draw builds the rows in view and one over.
    assert!(
        redraw_rows > 0 && redraw_rows <= 6 * (super::kit::picker::PAGE + 1),
        "a redraw asks only for the rows in view: {costs:?}"
    );
}

fn gallery_pressed(shell: &mut Shell) -> Vec<&'static str> {
    shell.read(|root| root.gallery.as_ref().expect("the gallery").pressed.clone())
}

/// The rail, the side panel and a page's columns keep the widths the DM drags them to
/// (`design::Column`): the panel leaves room for both encounter panes at 1200.
/// A drag stops at the column's range, the widths are saved for the next start
/// under their column ids, and Home or a double-click on a splitter gives the natural width back.
#[test]
fn columns_keep_the_widths_the_dm_drags() {
    let mut shell = Shell::new("gpui-columns", Seed::Campaign);
    super::pages::encounters::tests::ready(&mut shell);
    let saved =
        |shell: &mut Shell, key: &str| shell.read(|root| root.app.ui_store.saved_width(key));
    // The rail: dragged wider, then only as far as its range.
    assert_eq!(
        shell.read_root_window(super::SplatRoot::rail_width),
        px(136.0)
    );
    let edge = shell.expect_bounds("Resize navigation column", "the rail's splitter");
    let y = edge.center().y;
    shell.click_at(edge.center());
    shell.press("left");
    assert_eq!(
        saved(&mut shell, "navigation"),
        None,
        "a blocked move keeps the automatic width"
    );
    // While the drag goes on the rail follows it, and nothing is written: the width is saved
    // once, when the drag ends.
    shell.hold_and_move(edge.center(), point(px(200.0), y));
    assert_eq!(
        shell.read_root_window(super::SplatRoot::rail_width),
        px(200.0)
    );
    assert_eq!(
        saved(&mut shell, "navigation"),
        None,
        "no write during a drag"
    );
    shell.release(point(px(200.0), y));
    assert_eq!(saved(&mut shell, "navigation"), Some(200.0));
    shell.capture("gpui-columns__01-rail-dragged__1200x800");
    let edge = shell.expect_bounds("Resize navigation column", "the rail's splitter");
    shell.drag(edge.center(), point(px(600.0), y));
    assert_eq!(
        shell.read_root_window(super::SplatRoot::rail_width),
        px(320.0)
    );
    // Home on the splitter: the natural width, and nothing saved.
    let edge = shell.expect_bounds("Resize navigation column", "the rail's splitter");
    shell.click_at(edge.center());
    shell.press("home");
    assert_eq!(
        shell.read_root_window(super::SplatRoot::rail_width),
        px(136.0)
    );
    assert_eq!(saved(&mut shell, "navigation"), None);
    // A double-click on the splitter does what Home does.
    let edge = shell.expect_bounds("Resize navigation column", "the rail's splitter");
    shell.drag(edge.center(), point(px(200.0), y));
    assert_eq!(saved(&mut shell, "navigation"), Some(200.0));
    let edge = shell.expect_bounds("Resize navigation column", "the rail's splitter");
    shell.click_at_count(edge.center(), 1);
    shell.click_at_count(edge.center(), 2);
    assert_eq!(
        shell.read_root_window(super::SplatRoot::rail_width),
        px(136.0),
        "a double-click gives back the rail's natural width"
    );
    assert_eq!(saved(&mut shell, "navigation"), None);
    // A press beside the splitter, then a quick one on it, is no double-click on it: the width
    // the DM dragged stays.
    let edge = shell.expect_bounds("Resize navigation column", "the rail's splitter");
    shell.drag(edge.center(), point(px(200.0), y));
    let edge = shell.expect_bounds("Resize navigation column", "the rail's splitter");
    shell.click_at_count(point(edge.right() + px(2.0), y), 1);
    shell.click_at_count(edge.center(), 2);
    assert_eq!(
        saved(&mut shell, "navigation"),
        Some(200.0),
        "a press beside the splitter and one on it keep the width"
    );
    shell.click_at_count(edge.center(), 1);
    shell.click_at_count(edge.center(), 2);
    assert_eq!(saved(&mut shell, "navigation"), None);
    // Lookup beside the ledger, dragged wider, then Left on its splitter. Its
    // rail toggle gives its state apart from its name.
    shell.expect_no_target("Lookup (open)", "Lookup is closed");
    shell.press("ctrl-k");
    shell.expect_bounds("Lookup (open)", "the toggle's state is open");
    assert_eq!(
        shell.read_root_window(super::SplatRoot::side_width),
        Some(px(340.0))
    );
    shell.capture("gpui-columns__02-lookup__1200x800");
    let edge = shell.expect_bounds("Resize Lookup column", "Lookup's splitter");
    shell.drag(edge.center(), point(edge.center().x - px(60.0), y));
    assert_eq!(
        shell.read_root_window(super::SplatRoot::side_width),
        Some(px(400.0))
    );
    assert_eq!(saved(&mut shell, "lookup"), Some(400.0));
    let edge = shell.expect_bounds("Resize Lookup column", "Lookup's splitter");
    shell.click_at(edge.center());
    shell.press("left");
    assert_eq!(
        shell.read_root_window(super::SplatRoot::side_width),
        Some(px(416.0))
    );
    shell.press("ctrl-j");
    assert!(shell.notes_open());
    assert_eq!(
        shell.read_root_window(super::SplatRoot::side_width),
        Some(px(416.0)),
        "Notes uses the same dragged width"
    );
    shell.press("ctrl-j ctrl-k");
    shell.press("escape");
    assert_eq!(shell.read_root_window(super::SplatRoot::side_width), None);
    // A page's splitter (the Library's entry list) keeps its width under `library_entries`.
    shell.click("Library");
    let list = shell.bounds("column library_entries").unwrap_or_else(|| {
        panic!(
            "the Library's entry column: {:?}",
            super::kit::probe::names()
        )
    });
    let splitter = point(list.right(), list.center().y);
    shell.drag(splitter, point(splitter.x + px(50.0), splitter.y));
    let width = saved(&mut shell, "library_entries").expect("the list's width is kept");
    let wanted = f32::from(list.size.width) + 50.0;
    assert!(
        (width - wanted).abs() <= 2.0,
        "the list is {width} px wide, not {wanted}"
    );
    // The page splitter has the keyboard after the press: it shows the focus colour, Right moves it
    // by L, and Home gives the list back its default width.
    shell.expect_bounds(
        "Resize Library entries column (focused)",
        "the pressed splitter shows the focus ring",
    );
    shell.capture("gpui-columns__03-page-splitter-focused__1200x800");
    // Tab order follows the page: the splitter left of the entries comes before their search,
    // the one left of the reader after the list.
    shell.click("id:library-search");
    shell.press("shift-tab");
    shell.expect_bounds(
        "Resize Library categories column (focused)",
        "Shift+Tab from the search reaches the splitter on its left",
    );
    shell.press("tab");
    shell.expect_no_target(
        "Resize Library categories column (focused)",
        "and Tab goes back to the search",
    );
    let list = shell.expect_bounds("column library_entries", "the list");
    shell.click_at(point(list.right(), list.center().y));
    shell.press("right");
    let right = saved(&mut shell, "library_entries").expect("the list's width is kept");
    assert!(
        (right - width - 16.0).abs() <= 1.0,
        "Right widens the list by L: {width} to {right}"
    );
    let list = shell.expect_bounds("column library_entries", "the list");
    assert!((f32::from(list.size.width) - right).abs() <= 1.0);
    shell.press("left left");
    let left = saved(&mut shell, "library_entries").expect("the list's width is kept");
    assert!(
        (left - (right - 32.0)).abs() <= 1.0,
        "Left narrows it: {left}"
    );
    shell.press("home");
    assert_eq!(
        saved(&mut shell, "library_entries"),
        None,
        "Home forgets the dragged width"
    );
    let list = shell.expect_bounds("column library_entries", "the list");
    assert!(
        (f32::from(list.size.width) - (width - 50.0)).abs() <= 2.0,
        "Home gives back the default width: {:?}",
        list.size.width
    );
    // A double-click on the splitter does what Home does.
    let splitter = point(list.right(), list.center().y);
    shell.drag(splitter, point(splitter.x + px(50.0), splitter.y));
    assert!(saved(&mut shell, "library_entries").is_some());
    let list = shell.expect_bounds("column library_entries", "the list");
    let splitter = point(list.right(), list.center().y);
    shell.click_at_count(splitter, 1);
    shell.click_at_count(splitter, 2);
    assert_eq!(
        saved(&mut shell, "library_entries"),
        None,
        "a double-click forgets the dragged width"
    );
    let list = shell.expect_bounds("column library_entries", "the list");
    assert!(
        (f32::from(list.size.width) - (width - 50.0)).abs() <= 2.0,
        "a double-click gives back the default width: {:?}",
        list.size.width
    );
}

/// A menu keeps inside the pane that holds its trigger: near the pane's foot it
/// opens above its trigger, and in a narrow pane it is no wider than the pane's body, clear of
/// the scroll bar's lane, with its words wrapped.
#[test]
fn a_menu_keeps_inside_its_pane() {
    use super::kit::{Button, MenuButton, MenuItem, Pane};
    use gpui::{IntoElement, ParentElement, Styled};
    const PACKAGE: &str = "Storms of the Northern Sea · The winter crossing · Appendix";
    let mut shell = Shell::new("gpui-menu-room", Seed::Campaign);
    shell.update_and_notify(|root| {
        root.pages.reader.preview = Some(std::rc::Rc::new(|_, _, _| {
            let menu = MenuButton::new("room-menu", Button::secondary("room-more", "More"))
                .item(MenuItem::new("Rename"))
                .item(MenuItem::new("Move this creature to another encounter"))
                .item(MenuItem::new("Remove"))
                .item(MenuItem::new(PACKAGE).one_line());
            flex_row()
                .size_full()
                .child(gpui::div().flex_1())
                .child(
                    super::kit::target(gpui::div().w(px(220.0)).h_full(), "narrow-pane").child(
                        Pane::new("room-pane")
                            .child(gpui::div().h(px(690.0)))
                            .child(menu),
                    ),
                )
                .into_any_element()
        }));
    });
    shell.click("More");
    let trigger = shell.expect_bounds("More", "the trigger");
    let pane = shell.expect_bounds("narrow-pane", "the pane");
    shell.capture("gpui-menu-room__01-open__1200x800");
    let right = pane.right() - super::theme::M - super::theme::SCROLL_BAR_WIDTH;
    for item in [
        "Rename",
        "Move this creature to another encounter",
        "Remove",
        PACKAGE,
    ] {
        let bounds = shell.expect_unclipped(item);
        assert!(
            bounds.bottom() <= trigger.top(),
            "{item} opens above its trigger"
        );
        assert!(bounds.right() <= right, "{item} keeps inside the pane");
    }
    let row = shell.expect_unclipped(PACKAGE);
    let width = shell.read_window(|window, _| {
        super::kit::measure::width(window, super::theme::Type::Body, PACKAGE)
    });
    assert!(width > row.size.width);
    assert!(!shell.shows_text(PACKAGE));
    shell.press("end");
    assert!(
        shell.shows_text(PACKAGE),
        "the full name shows on keyboard focus"
    );
    assert_eq!(shell.expect_unclipped(PACKAGE), row);
    shell.capture("gpui-menu-room__02-full-name__1200x800");
}

/// A scroll bar paints only inside the lane its column keeps (`SCROLL_BAR_WIDTH`, a solid 8 px
/// bar): the content's right edge beside it stays whole, and the thumb fills the lane.
#[test]
fn a_scroll_bar_paints_inside_its_lane() {
    use super::kit::Pane;
    use gpui::{IntoElement, ParentElement, Styled};
    let mut shell = Shell::new("gpui-scroll-lane", Seed::Campaign);
    let fill = super::theme::colors().focus;
    shell.update(move |root, _, cx| {
        root.pages.reader.preview = Some(std::rc::Rc::new(move |_, _, _| {
            flex_row()
                .size_full()
                .child(gpui::div().flex_1())
                .child(
                    gpui::div()
                        .w(px(300.0))
                        .h_full()
                        .child(Pane::new("lane-pane").child(super::kit::target(
                            gpui::div().w_full().h(px(3000.0)).bg(fill),
                            "lane-content",
                        ))),
                )
                .into_any_element()
        }));
        cx.notify();
    });
    let content = shell.expect_bounds("lane-content", "the pane's content");
    let picture = shell.capture_pixels("gpui-scroll-lane__01-bar-in-lane__1200x800");
    let pixel = |x: Pixels| {
        let rgba = picture.get_pixel(
            f32::from(x) as u32,
            f32::from(content.top() + px(100.0)) as u32,
        );
        [rgba[0], rgba[1], rgba[2]].map(i32::from)
    };
    let rgb = |color: gpui::Hsla| {
        let rgba = gpui::Rgba::from(color);
        [rgba.r, rgba.g, rgba.b].map(|channel| (channel * 255.0).round() as i32)
    };
    let near = |a: [i32; 3], b: [i32; 3]| (0..3).all(|at| (a[at] - b[at]).abs() <= 8);
    for inside in 1..=4 {
        let x = content.right() - px(inside as f32);
        assert!(
            near(pixel(x), rgb(fill)),
            "the content's edge at {x:?} is whole, not under the bar: {:?}",
            pixel(x)
        );
    }
    let thumb = content.right() + super::theme::SCROLL_BAR_WIDTH / 2.0;
    assert!(
        near(pixel(thumb), rgb(super::theme::colors().field_border)),
        "the thumb fills the lane at {thumb:?}: {:?}",
        pixel(thumb)
    );
}

#[test]
fn scoped_click_and_text_follow_the_control_through_its_first_frame() {
    use super::kit;
    use gpui::{InteractiveElement, IntoElement, ParentElement};
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;

    let mut shell = Shell::new("probe-order", Seed::Empty);
    for order in [["reader", "list"], ["list", "reader"]] {
        let panes = |reader: bool| {
            let clicked = Rc::new(Cell::new(None));
            let preview: super::pages::reader::Preview = Rc::new(move |_, _, _| {
                // Only the first frame after the click has the receipt.
                let receipt = clicked.take();
                flex_row()
                    .children(order.map(|pane| {
                        let column = kit::v_flex().id(pane);
                        if pane == "reader" && !reader {
                            return column;
                        }
                        let clicked = clicked.clone();
                        column
                            .child(kit::body_text(if receipt == Some(pane) {
                                "Clicked"
                            } else {
                                "Ready"
                            }))
                            .child(kit::Button::secondary("open", "Open").on_click(
                                move |_, window, _| {
                                    clicked.set(Some(pane));
                                    window.refresh();
                                },
                            ))
                    }))
                    .into_any_element()
            });
            preview
        };
        shell.show_preview(panes(true));
        let in_reader = |name| Query::under("reader", name);
        let rejected = |reason: &str, check: &mut dyn FnMut()| {
            catch_unwind(AssertUnwindSafe(check)).is_err_and(|error| {
                error.downcast_ref::<String>().is_some_and(|message| {
                    message.starts_with(reason) && message.contains("Candidates:")
                })
            })
        };
        assert!(
            rejected("Ambiguous match", &mut || {
                shell.expect_unclipped("Open");
            }) && rejected("Ambiguous match", &mut || {
                shell.text_bounds(|s| s == "Ready");
            }),
            "duplicate targets and text need a scope"
        );
        assert!(
            rejected("expected a control. No match", &mut || {
                shell.expect_unclipped(in_reader("Open").role(gpui::Role::Link));
            }),
            "a button cannot stand in for a link"
        );
        shell.click_first_frame(in_reader("Open").role(gpui::Role::Button));
        shell.expect_text(in_reader("Clicked"));
        shell.settle();
        shell.expect_text(in_reader("Ready"));
        shell.show_preview(panes(false));
        assert!(
            shell.shows_text("Ready")
                && shell.has_target("Open")
                && rejected("expected a control. No match", &mut || {
                    shell.click(in_reader("Open"));
                })
                && rejected("expected visible text. No match", &mut || {
                    shell.expect_text(in_reader("Ready"));
                }),
            "the list cannot stand in for a missing reader child"
        );
    }
}

/// `Shell::click` presses only what the DM can see: a button below its pane's scroll is
/// scrolled into view first and pressed there, at the default touchpad speed (4×); one that no
/// scroll brings into view fails.
#[test]
fn a_click_scrolls_its_target_into_view() {
    use super::kit::{Button, Pane};
    use gpui::{IntoElement, ParentElement, Styled};
    use std::cell::Cell;
    use std::rc::Rc;
    let mut shell = Shell::new("gpui-click-in-view", Seed::Campaign);
    super::kit::probe::layout::begin();
    let pressed = Rc::new(Cell::new(0));
    let seen = pressed.clone();
    shell.update(move |root, _, cx| {
        let seen = seen.clone();
        root.pages.reader.preview = Some(Rc::new(move |_, _, _| {
            let (low, hidden) = (seen.clone(), seen.clone());
            flex_row()
                .size_full()
                .child(
                    gpui::div().w(px(300.0)).h_full().child(
                        Pane::new("click-pane")
                            .child(gpui::div().h(px(2000.0)))
                            .child(
                                Button::secondary("low-button", "Low button")
                                    .on_click(move |_, _, _| low.set(low.get() + 1)),
                            )
                            // Room below it too: a scroll that went past it could come
                            // back past it again (the touchpad's speed multiplies a scroll).
                            .child(gpui::div().h(px(2000.0))),
                    ),
                )
                .child(
                    gpui::div()
                        .w(px(300.0))
                        .h(px(100.0))
                        .overflow_hidden()
                        .child(
                            gpui::div().mt(px(400.0)).child(
                                Button::secondary("hidden-button", "Hidden button")
                                    .on_click(move |_, _, _| hidden.set(hidden.get() + 100)),
                            ),
                        ),
                )
                .child(
                    gpui::div()
                        .w(px(100.))
                        .overflow_hidden()
                        .child(super::kit::target(
                            gpui::div().w(px(150.)).child(
                                super::kit::body_text("A partially clipped label")
                                    .whitespace_nowrap(),
                            ),
                            "clipped control",
                        )),
                )
                .into_any_element()
        }));
        cx.notify();
    });
    let findings = super::kit::probe::layout::take();
    assert!(
        findings
            .iter()
            .any(|item| item.name == "A partially clipped label"),
        "the capture report flags the cut label"
    );
    // The centre alone would pass even though the rightmost 50 px are missing.
    let (control, view) = super::kit::probe::find_in_view("clipped control").unwrap();
    assert!(view.contains(&control.center()) && control.right() > view.right());
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            shell.expect_unclipped("clipped control");
        }))
        .is_err(),
        "the whole control must fit"
    );
    let before = shell.expect_bounds("Low button", "the low button is laid out");
    assert!(
        before.top() > shell.size().height,
        "it starts below the window"
    );
    shell.click("Low button");
    assert_eq!(pressed.get(), 1, "the low button took the press");
    let after = shell.expect_bounds("Low button", "the low button");
    assert!(
        after.bottom() <= shell.size().height,
        "it was scrolled into view: {after:?}"
    );
    let unreachable = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        shell.click("Hidden button");
    }));
    assert!(
        unreachable.is_err(),
        "a target no scroll reaches fails the press"
    );
    assert_eq!(pressed.get(), 1, "and nothing pressed it");
}

/// A press long after the last frame starts a timed result at the press's time: the Timeline's
/// Add keeps its result and Undo, though no frame moved the clock since long before (the
/// pointer still on Add, then a press and release within one frame). GPUI's test mode draws
/// after each input, which the app does not, so the clock is set back between the press and
/// the release, where the Add's handler runs.
#[test]
fn a_press_long_after_the_last_frame_keeps_its_undo() {
    let mut shell = Shell::new("gpui-still-press", Seed::Campaign);
    shell.click("Timeline");
    if shell.has_target("Start with day 1") {
        shell.click("Start with day 1");
    } else {
        shell.click("Add Day");
    }
    let add = shell.scroll_into_view("Add long rest to Timeline");
    shell.hold_and_move(add, add);
    // The last frame was long ago: the clock stands far behind the release.
    splat_design::frame_clock::set(-1000.0);
    shell.release(add);
    let undo = || {
        super::kit::probe::names()
            .into_iter()
            .any(|name| name.starts_with("Undo add Long rest"))
    };
    assert!(undo(), "the Add's result keeps its Undo");
    // The keyboard's press: Space on the focused Add, which presses as the key comes up. The
    // pointer gives it the keyboard (down on Add, up away from it: no press).
    let events = |shell: &mut Shell| shell.read_app(|app| app.timeline.events().len());
    let before = events(&mut shell);
    let add = shell.scroll_into_view("Add long rest to Timeline");
    shell.hold_and_move(add, point(add.x, px(5.0)));
    shell.release(point(add.x, px(5.0)));
    assert_eq!(
        events(&mut shell),
        before,
        "the pointer only gave Add the keyboard"
    );
    shell.key_down("space");
    splat_design::frame_clock::set(-1000.0);
    shell.key_up("space");
    assert_eq!(events(&mut shell), before + 1, "Space pressed Add once");
    assert!(undo(), "the keyboard's Add keeps its Undo");
}

/// A focused field shows its caret in a capture, steady (R43: no blink).
#[test]
fn a_focused_field_shows_its_caret() {
    use gpui::{IntoElement, ParentElement, Styled};
    let mut shell = Shell::new("gpui-caret", Seed::Campaign);
    shell.update_and_notify(|root| {
        root.pages.reader.preview = Some(std::rc::Rc::new(|_, _, _| {
            gpui::div()
                .w(px(300.0))
                .child(
                    super::kit::TextField::new("caret-field", "")
                        .name("Caret field")
                        .focus(true),
                )
                .into_any_element()
        }));
    });
    let field = shell.expect_bounds("Caret field", "the field");
    let picture = shell.capture_pixels("gpui-caret__01-focused-field__1200x800");
    let caret = gpui::Rgba::from(super::theme::colors().focus);
    let caret = [caret.r, caret.g, caret.b].map(|channel| (channel * 255.0).round() as i32);
    // Inside the field's border, away from its focus ring: the caret's pixels.
    let rows = f32::from(field.top()) as u32 + 5..f32::from(field.bottom()) as u32 - 5;
    let caret_in = |x: u32| {
        rows.clone()
            .filter(|y| {
                let pixel = picture.get_pixel(x, *y);
                (0..3).all(|at| (i32::from(pixel[at]) - caret[at]).abs() <= 24)
            })
            .count()
    };
    let columns = (f32::from(field.left()) as u32 + 4..f32::from(field.left()) as u32 + 40)
        .map(caret_in)
        .collect::<Vec<_>>();
    let inside: usize = columns.iter().sum();
    assert!(inside >= 6, "the caret is drawn: {inside} caret pixels");
    // The kit's caret is `CARET_WIDTH` wide (2 px at this scale), not gpui-base's 1 px stroke.
    let wide = columns.iter().filter(|count| **count >= 6).count();
    assert_eq!(
        wide,
        f32::from(super::kit::field::CARET_WIDTH) as usize,
        "the caret's width in columns: {columns:?}"
    );
}

/// Ctrl+S has one owner. A rail item can save the only draft on the page.
/// A menu or a field in Lookup keeps both page drafts untouched.
#[test]
fn ctrl_s_saves_only_the_page_shown() {
    let mut shell = Shell::new("gpui-ctrl-s", Seed::Campaign);
    let library_dirty = |shell: &mut Shell| shell.library_dirty();
    let encounter_dirty = |shell: &mut Shell| shell.encounter_dirty();
    // A Library draft: a local entry's Markdown, typed into.
    shell.click("Library");
    super::pages::library::tests::loaded(&mut shell);
    shell.click_through(&[
        "id:library-scope",
        "Ashen Marches",
        "Ash Exposure · Rule",
        "Edit Markdown",
        "Markdown editor",
    ]);
    shell.press("ctrl-end");
    shell.type_text(" More ash.");
    assert!(library_dirty(&mut shell));
    // An Encounters draft: a saved encounter's roster, reordered.
    shell.click("Encounters");
    assert!(
        shell.read_app(|app| app.encounters.loaded() && !app.encounters.busy()),
        "the page is read"
    );
    let paused = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    shell.click(&format!("id:edit:{}", paused.display()));
    shell.click("id:roster-menu:actor_wolf_1-button");
    shell.click("Move down");
    assert!(encounter_dirty(&mut shell));
    // The campaign cannot change with a draft open: the switcher shows its lock.
    shell.expect_bounds(
        "Active campaign: The Emberfall Marches (locked)",
        "the switcher is locked",
    );
    // It still opens, by a press and by a key, and says why at the top of its list; its
    // choices are blocked: a press on one changes nothing.
    let reason = "Save or discard your changes to change campaigns.";
    let says = |shell: &mut Shell| shell.texts().iter().any(|(text, _)| text == reason);
    assert!(!says(&mut shell), "no reason before it opens");
    let active = |shell: &mut Shell| shell.read_app(|app| app.campaigns.active_id());
    let was = active(&mut shell);
    shell.click("Active campaign: The Emberfall Marches");
    assert!(says(&mut shell), "the reason heads the list");
    shell.expect_unclipped("Resume Library draft");
    let encounter = shell.read_app(|app| format!("Resume {}", app.encounters.draft_word()));
    shell.expect_unclipped(&encounter);
    shell.capture("gpui-switcher-locked__01-reason__1200x800");
    shell.click("Close campaign");
    assert_eq!(active(&mut shell), was, "a blocked choice changes nothing");
    assert!(says(&mut shell), "and the list stays open");
    shell.press("escape");
    assert!(!says(&mut shell), "Escape closed it");
    // The keyboard is back on the switcher: Enter opens it with its reason, and the keyboard
    // goes into the list, though no choice can take it, and stays there through Tab.
    shell.press("enter");
    assert!(says(&mut shell), "a key opens it with its reason");
    let inside = |shell: &mut Shell| shell.read_window(crate::gui::kit::menu::keyboard_inside);
    assert!(inside(&mut shell), "the keyboard is in the open list");
    for key in ["tab", "shift-tab"] {
        shell.press(key);
        assert!(inside(&mut shell), "{key} keeps the keyboard in the list");
        assert!(says(&mut shell), "{key} leaves the list open");
    }
    shell.press("escape");
    assert!(!says(&mut shell), "Escape closed it");
    // The keyboard is back on the switcher: Enter opens it again.
    shell.press("enter");
    assert!(
        says(&mut shell),
        "Escape gave the keyboard back to the switcher"
    );
    shell.click("Resume Library draft");
    assert_eq!(shell.page(), Page::Library);
    shell.click_through(&["id:active-campaign", &encounter]);
    assert_eq!(shell.page(), Page::Encounters);
    assert_eq!(was, active(&mut shell));
    // A menu over the page: Ctrl+S waits.
    shell.click("id:roster-menu:actor_wolf_1-button");
    shell.press("ctrl-s");
    assert!(encounter_dirty(&mut shell), "no save under an open menu");
    shell.press("escape");
    // The keyboard in Lookup's field leaves both page drafts alone.
    shell.press("ctrl-k ctrl-s");
    assert!(
        encounter_dirty(&mut shell),
        "Lookup kept the encounter pending"
    );
    assert!(
        library_dirty(&mut shell),
        "Lookup kept the Library draft pending"
    );
    shell.press("escape ctrl-s");
    assert!(!encounter_dirty(&mut shell), "Ctrl+S saved the encounter");
    assert!(library_dirty(&mut shell), "and not the Library's draft");
    // Give the Library rail item the keyboard. Enter leaves it there and Ctrl+S
    // saves the one visible draft.
    shell.click("id:active-campaign");
    shell.press("escape");
    let library = shell.expect_unclipped("id:nav-Library");
    let on_library = || super::kit::probe::focused().is_some_and(|(focused, _)| focused == library);
    assert!(
        (0..10).any(|_| {
            shell.press("tab");
            on_library()
        }),
        "Tab reaches Library from the switcher"
    );
    shell.press("enter");
    assert!(on_library(), "Enter keeps the keyboard on Library");
    assert_eq!(shell.page(), Page::Library);
    shell.press("ctrl-s");
    super::pages::library::tests::loaded(&mut shell);
    assert!(
        !library_dirty(&mut shell),
        "Ctrl+S saved the Library's draft"
    );
}

#[test]
fn message_choices_keep_their_help_and_room() {
    use super::kit;
    use crate::design::outcome::{Choice, MessageChoice, Notice};
    use gpui::{IntoElement, ParentElement, Styled};
    use std::{cell::Cell, rc::Rc};

    let mut shell = Shell::new("message-choices", Seed::Campaign);
    let waiting = Rc::new(Cell::new(true));
    let pressed = Rc::new(Cell::new(None));
    let (lock, seen) = (waiting.clone(), pressed.clone());
    shell.update(move |root, _, cx| {
        root.pages.reader.preview = Some(Rc::new(move |_, _, _| {
            let line = Notice::new(crate::sentence!("The file changed."))
                .choice(
                    Choice::new(MessageChoice::Choice("Compare"), 1)
                        .help(crate::sentence!("Show both versions.")),
                )
                .choice(
                    Choice::new(MessageChoice::Choice("Copy"), 2)
                        .help(crate::sentence!("Keep a separate copy.")),
                )
                .choice(
                    Choice::new(MessageChoice::Lose("Replace"), 3)
                        .locked_when(lock.get(), crate::sentence!("Wait for the read.")),
                )
                .into_plain();
            let seen = seen.clone();
            kit::v_flex()
                .w_full()
                .child(kit::messages::message(
                    "choice".into(),
                    &kit::UndoScope::new("choice"),
                    line,
                    Rc::new(move |press, _, _| seen.set(Some(press.id))),
                    false,
                ))
                .child(kit::Button::secondary("next", "Continue"))
                .into_any_element()
        }));
        cx.notify();
    });
    shell.screen_reader();
    let compare = shell.expect_unclipped("Compare");
    let copy = shell.expect_unclipped("Copy");
    let replace = shell.expect_unclipped("Replace");
    let below = shell.expect_unclipped("Continue");
    let first_help = shell
        .text_bounds(|words| words == "Show both versions.")
        .unwrap();
    let second_help = shell
        .text_bounds(|words| words == "Keep a separate copy.")
        .unwrap();
    // A button's probe fills the inside of its one-pixel border.
    let edge = super::theme::HAIRLINE_WIDTH;
    assert_eq!(first_help.top() - compare.bottom() - edge, super::theme::XS);
    assert_eq!(copy.top() - first_help.bottom() - edge, super::theme::L);
    assert_eq!(second_help.top() - copy.bottom() - edge, super::theme::XS);
    assert_eq!(replace.top() - second_help.bottom() - edge, super::theme::M);
    assert_eq!(
        shell.accessible("Button", "Compare")["description"],
        "Show both versions."
    );
    assert_eq!(
        shell.accessible("Button", "Replace")["description"],
        "Wait for the read."
    );
    shell.capture("message-choices__01-waiting__1200x800");
    assert!(
        shell
            .text_bounds(|text| text == "Wait for the read.")
            .is_some()
    );
    shell.click("Replace");
    assert_eq!(pressed.get(), None);
    waiting.set(false);
    shell.update(|_, _, cx| cx.notify());
    shell.capture("message-choices__02-ready__1200x800");
    assert!(
        shell
            .text_bounds(|text| text == "Wait for the read.")
            .is_none()
    );
    assert_eq!(shell.expect_unclipped("Continue"), below);
    shell.click("Replace");
    assert_eq!(pressed.get(), Some(3));
}

/// A menu whose trigger is no longer drawn (its row went in a reload, its form closed) closes:
/// no invisible menu keeps the global keys refused. A drop-down asked to take the keyboard has
/// it: Enter opens its list.
#[test]
fn a_menu_closes_when_its_trigger_goes() {
    use super::kit::{Button, Dropdown, MenuButton, MenuItem};
    use gpui::{IntoElement, ParentElement, Styled};
    use std::cell::Cell;
    use std::rc::Rc;
    let mut shell = Shell::new("gpui-menu-gone", Seed::Campaign);
    let shown = Rc::new(Cell::new(true));
    let focus = Rc::new(Cell::new(false));
    // What the menus below chose, by the id of what they act on.
    let acted: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
    // The sessions of a drop-down that a sync can change while it is open.
    let sessions: Rc<std::cell::RefCell<Vec<(&str, &str)>>> =
        Rc::new(vec![("s1", "Session"), ("s2", "Session"), ("s3", "Session 3")].into());
    let (draws, focuses) = (shown.clone(), focus.clone());
    let (acts, listed) = (acted.clone(), sessions.clone());
    shell.update(move |root, _, cx| {
        let (draws, focuses) = (draws.clone(), focuses.clone());
        let (acts, listed) = (acts.clone(), listed.clone());
        root.pages.reader.preview = Some(Rc::new(move |_, _, _| {
            let act = |id: &'static str| {
                let acts = acts.clone();
                move |_: &gpui::ClickEvent, _: &mut gpui::Window, _: &mut gpui::App| {
                    acts.borrow_mut().push(id.to_owned())
                }
            };
            // Two encounters of one name: two items, each its own encounter's.
            let same = MenuButton::new("same-menu", Button::secondary("same-more", "Move"))
                .item(MenuItem::keyed("enc-a", "Move to Ambush").on_click(act("enc-a")))
                .item(MenuItem::keyed("enc-b", "Move to Ambush").on_click(act("enc-b")));
            let list = listed.borrow().clone();
            let chose = acts.clone();
            let session = Dropdown::keyed("sync-session", "Session", list, None).on_select(
                move |id, _, _| {
                    chose.borrow_mut().push((*id).to_owned());
                },
            );
            let long = Dropdown::keyed(
                "long-choice",
                "Long",
                (1..=80).map(|n| (n, format!("Choice {n}"))),
                None,
            );
            let mut page = flex_row()
                .child(
                    gpui::div().child(
                        Dropdown::new("focus-kind", "Kind", ["Creature", "Spell"], None)
                            .focus(focuses.take()),
                    ),
                )
                .child(gpui::div().w(gpui::px(140.0)).child(same))
                .child(gpui::div().w(gpui::px(140.0)).child(session))
                .child(gpui::div().w(gpui::px(140.0)).child(long));
            if draws.get() {
                page = page.child(
                    MenuButton::new("gone-menu", Button::secondary("gone-more", "More"))
                        .item(MenuItem::new("Rename")),
                );
            }
            page.into_any_element()
        }));
        cx.notify();
    });
    shell.click("More");
    shell.expect_bounds("Rename", "the menu is open");
    shown.set(false);
    shell.update(|_, _, cx| cx.notify());
    assert!(
        !shell.read_window(super::kit::menu::any_open),
        "the menu closed with its trigger"
    );
    shell.press("ctrl-k");
    assert!(shell.lookup_open(), "Ctrl+K works");
    shell.press("escape");
    focus.set(true);
    shell.update(|_, _, cx| cx.notify());
    shell.press("enter");
    shell.expect_bounds("Spell", "the focused drop-down opened on Enter");
    shell.press("escape");
    // Two items of one name are two: Down and Enter act on the second one's encounter.
    shell.click("Move");
    shell.press("down enter");
    assert_eq!(
        acted.borrow().as_slice(),
        ["enc-b"],
        "Down and Enter moved to the second encounter of the name"
    );
    acted.borrow_mut().clear();
    // A sync changes the list while the keyboard is in it: the keyboard stays on its session.
    shell.click("id:sync-session");
    shell.press("down");
    sessions.borrow_mut().swap(0, 1);
    sessions.borrow_mut()[0].1 = "Renamed session";
    sessions.borrow_mut().remove(1);
    shell.update(|_, _, cx| cx.notify());
    let second = shell.expect_unclipped("id:sync-session-choice-1");
    assert!(
        second.contains(&shell.expect_unclipped("Renamed session").center()),
        "the menu element follows its key through a rename and reorder"
    );
    shell.press("enter");
    assert_eq!(
        acted.borrow().as_slice(),
        ["s2"],
        "Enter chose the session the keyboard was on, not the one in its place"
    );
    acted.borrow_mut().clear();
    // The session with the keyboard goes: the menu closes, and Enter chooses nothing.
    shell.click("id:sync-session");
    shell.press("down");
    sessions.borrow_mut().remove(1);
    shell.update(|_, _, cx| cx.notify());
    shell.expect_no_target(
        "Renamed session",
        "the menu closed when its focused choice went",
    );
    shell.press("enter");
    assert!(
        !acted.borrow().iter().any(|id| id.starts_with('s')),
        "Enter chose no other session: {:?}",
        acted.borrow()
    );
    shell.press("escape");
    // A long menu: the row the keyboard goes to comes into view, here the last.
    shell.click("Long");
    shell.press("end");
    let height = shell.size().height;
    let last = shell.expect_bounds("Choice 80", "the last choice");
    assert!(
        last.top() >= gpui::px(0.0) && last.bottom() <= height,
        "the row End went to is in view: {last:?}"
    );
    shell.press("escape");
}

/// A text editor's own edit (a command's result, words put in at the caret) keeps the DM's Undo
/// history under it; words from elsewhere end it.
#[test]
fn a_program_write_keeps_the_text_undo_when_it_is_the_fields_own() {
    use super::kit::{EditorHandle, TextEditor};
    use gpui::IntoElement;
    use std::cell::RefCell;
    use std::rc::Rc;
    let mut shell = Shell::new("gpui-text-undo", Seed::Campaign);
    let kept: Rc<RefCell<Option<EditorHandle>>> = Rc::default();
    let words: Rc<RefCell<String>> = Rc::default();
    let (draw_kept, draw_words) = (kept.clone(), words.clone());
    shell.update(move |root, _, cx| {
        let (kept, words) = (draw_kept.clone(), draw_words.clone());
        root.pages.reader.preview = Some(Rc::new(move |_, window, cx| {
            let handle = kept
                .borrow_mut()
                .get_or_insert_with(|| EditorHandle::new("", window, cx))
                .clone();
            let typed = words.clone();
            TextEditor::new("undo-editor", words.borrow().clone())
                .handle(&handle)
                .name("Undo editor")
                .on_change(move |now: &str, _, _| *typed.borrow_mut() = now.to_owned())
                .into_any_element()
        }));
        cx.notify();
    });
    let handle = || kept.borrow().clone().expect("the editor's handle");
    let shown = |shell: &mut Shell, handle: &EditorHandle| {
        let handle = handle.clone();
        shell.inspect(|cx| handle.words(cx).to_string())
    };
    shell.type_in("Undo editor", "Ash");
    assert_eq!(*words.borrow(), "Ash");
    // An editor with no type of its own draws in `Body`, not in gpui-component's smaller size.
    let line = {
        let handle = handle();
        shell.inspect(|cx| handle.caret_bounds(cx).map(|caret| caret.size.height))
    };
    assert_eq!(
        line,
        Some(super::theme::Type::Body.line_px()),
        "a Body line"
    );
    // The field's own edit (the caller's words change with it): the words change, and Ctrl+Z
    // takes the change back.
    let editor = handle();
    let (own, model) = (editor.clone(), words.clone());
    shell.update(move |_, window, cx| {
        *model.borrow_mut() = "Ash falls".to_owned();
        own.show_words("Ash falls", window, cx);
    });
    assert_eq!(shown(&mut shell, &editor), "Ash falls");
    shell.press("ctrl-z");
    assert_eq!(
        shown(&mut shell, &editor),
        "Ash",
        "Ctrl+Z took back the field's own edit"
    );
    // Words from elsewhere end the history: Ctrl+Z keeps them.
    let (other, model) = (editor.clone(), words.clone());
    shell.update(move |_, window, cx| {
        *model.borrow_mut() = "From disk".to_owned();
        other.show_other_words("From disk", window, cx);
    });
    shell.press("ctrl-z");
    assert_eq!(shown(&mut shell, &editor), "From disk");
}

/// A wrapped link in a row gives way to the row's other parts: its words wrap and never run
/// under the button beside it (a long fight title before `Add rewards`).
#[test]
fn a_wrapped_link_gives_way_in_a_row() {
    use super::kit::{Button, Link};
    use gpui::{IntoElement, ParentElement, Styled};
    let mut shell = Shell::new("gpui-link-wrap", Seed::Campaign);
    let draw = |shell: &mut Shell, selected| {
        shell.update_and_notify(move |root| {
            root.pages.reader.preview = Some(std::rc::Rc::new(move |_, _, _| {
                gpui::div()
                    .w(px(320.0))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(super::theme::S)
                    .child(
                        gpui::div().flex_1().min_w_0().child(
                            Link::new(
                                "long-title",
                                "Wolves at the Ford Below the Burning Shrine Road",
                            )
                            .wrap(),
                        ),
                    )
                    .child(Button::quiet("beside", "Add rewards").selected(selected))
                    .into_any_element()
            }));
        })
    };
    draw(&mut shell, false);
    let link = shell.expect_bounds(
        "Wolves at the Ford Below the Burning Shrine Road",
        "the link",
    );
    let button = shell.expect_bounds("Add rewards", "the button");
    assert!(
        link.right() <= button.left(),
        "the link {link:?} ends before the button {button:?}"
    );
    assert!(
        link.size.height > super::theme::Type::Body.line_px() * 1.5,
        "its words wrap: {link:?}"
    );
    draw(&mut shell, true);
    // The probe reports the inside of the selected button's border.
    let selected = shell
        .expect_unclipped("Add rewards")
        .dilate(super::theme::HAIRLINE_WIDTH);
    assert_eq!(
        selected, button,
        "the selected border takes no room from the wrapped link"
    );
    assert_eq!(
        shell.expect_unclipped("Wolves at the Ford Below the Burning Shrine Road"),
        link
    );
}

/// The app's dialogs (the `dialogs` captures): the copy dialog and its destination menu, a renamed
/// copy, its result and the copy's editor; then the close prompt over an unsaved Library draft,
/// where Escape and Enter both keep editing.
#[test]
fn dialogs() {
    let mut shell = Shell::new("dialogs", Seed::Campaign);
    shell.block_campaign_drafts();
    shell.click("Library");
    super::pages::library::tests::loaded(&mut shell);
    shell.click("Creatures");
    shell.click_starting("Aboleth ·");
    shell.click("Copy to…");
    shell.wait_until("the copy plan", |root| {
        root.app
            .copy_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.plan().is_some())
    });
    shell.capture("dialogs__01-copy-dialog__1200x800");
    // A press on the backdrop over the list's splitter is the dialog's: the splitter under it
    // does not take the keyboard, and Right moves nothing.
    let list = shell.expect_bounds("column library_entries", "the list under the dialog");
    let width = |shell: &mut Shell| {
        shell.inspect(|cx| super::kit::edge::column_width("library_entries", cx))
    };
    let before = width(&mut shell);
    let foot = list.bottom() - px(4.0);
    shell.click_at(point(list.right(), foot));
    shell.expect_no_target(
        "Resize Library entries column (focused)",
        "the splitter under the backdrop did not take the keyboard",
    );
    shell.press("right");
    assert_eq!(width(&mut shell), before, "Right moved no splitter");
    assert!(shell.read_app(|app| app.copy_dialog.is_some()));
    // The copy's Folder is an editable combo: its chevron is inside the field, and its menu starts
    // with `Main folder`, chosen while the field is empty.
    let field = shell.expect_bounds("id:copy-folder", "the copy's Folder");
    let chevron = shell.expect_bounds("Suggestions for Folder", "the Folder's chevron");
    assert!(
        field.contains(&chevron.center()) && chevron.right() <= field.right(),
        "the chevron {chevron:?} is inside the Folder field {field:?}"
    );
    shell.click("Suggestions for Folder");
    shell.click("Main folder");
    assert_eq!(
        shell.read_app(|app| app.copy_dialog.as_ref().map(|d| d.folder().to_owned())),
        Some(String::new()),
        "Main folder keeps the copy in the destination's main folder"
    );
    let destination = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.copy_dialog
                .as_ref()
                .and_then(|dialog| dialog.destination())
        })
    };
    let first = destination(&mut shell);
    // The drop-down's menu opens over the dialog (drawn above it), and its rows take the press.
    shell.click("Destination");
    shell.capture("dialogs__02-copy-destination-menu__1200x800");
    shell.click("id:copy-destination-choice-2");
    assert_ne!(
        destination(&mut shell),
        first,
        "a row of the menu took the press"
    );
    shell.click_through(&["Destination", "id:copy-destination-choice-1"]);
    assert_eq!(destination(&mut shell), first);
    // Escape with the drop-down open closes only the drop-down; a second Escape is the
    // dialog's safe action.
    let menu_open = |shell: &mut Shell| shell.read_window(super::kit::menu::any_open);
    let dialog_open = |shell: &mut Shell| shell.read_app(|app| app.copy_dialog.is_some());
    shell.click("Destination");
    assert!(menu_open(&mut shell), "the destination list is open");
    shell.press("escape");
    assert!(!menu_open(&mut shell), "Escape closed the list");
    assert!(dialog_open(&mut shell), "and not the dialog");
    shell.click("Suggestions for Folder");
    assert!(menu_open(&mut shell), "the Folder's menu is open");
    shell.press("escape");
    assert!(!menu_open(&mut shell), "Escape closed it");
    assert!(dialog_open(&mut shell), "and not the dialog");
    shell.press("escape");
    assert!(
        !dialog_open(&mut shell),
        "the second Escape closes the dialog"
    );
    shell.click("Copy to…");
    shell.wait_until("the copy plan", |root| {
        root.app
            .copy_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.plan().is_some())
    });
    assert_eq!(destination(&mut shell), first);
    shell.click("Copy name");
    // Ctrl+F in the dialog finds only in it: the keyboard stays in Copy name, and the Library's
    // search under the dialog keeps its words.
    let query = shell.library_search();
    shell.press("ctrl-f ctrl-a");
    shell.type_text("Watch Aboleth");
    shell.wait_until("the plan names the new file", |root| {
        root.app
            .copy_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.name() == "Watch Aboleth" && dialog.plan().is_some())
    });
    assert_eq!(
        shell.library_search(),
        query,
        "Ctrl+F in the dialog leaves the Library's search"
    );
    shell.capture("dialogs__03-copy-renamed__1200x800");
    let before = shell.read_app(|app| app.library.total());
    shell.expect_unclipped("Copy");
    shell.press("enter");
    assert!(
        shell.read_app(|app| app
            .copy_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.completed().is_some())),
        "Enter in Copy name writes the reviewed copy"
    );
    // The copy reloads the Library behind the dialog; the step waits until the page is still, so
    // the full Library shows with the copy in it.
    super::pages::library::tests::loaded(&mut shell);
    assert_eq!(
        shell.read_app(|app| app.library.total()),
        before + 1,
        "the reloaded Library counts the copy"
    );
    shell.capture("dialogs__04-copy-complete__1200x800");
    shell.click("Edit the copy");
    shell.wait_until("the copy opens", |root| {
        root.app.copy_dialog.is_none() && !root.app.library.loading()
    });
    shell.capture("dialogs__05-edit-the-copy__1200x800");
    // A Library draft, and the window's close button.
    shell.click_through(&[
        "id:library-scope",
        "Ashen Marches",
        "Ash Exposure · Rule",
        "Edit Markdown",
        "Markdown editor",
    ]);
    shell.press("ctrl-end");
    shell.type_text(" Draft ruling.");
    assert!(shell.library_dirty());
    // The last input is the mouse's, as when the DM presses the window's close button.
    shell.click("Markdown editor");
    let close = |shell: &mut Shell| shell.close_window();
    assert!(!close(&mut shell), "the draft keeps the window open");
    assert!(shell.read_app(|app| app.close_state.prompting()));
    let picture = shell.capture_pixels("dialogs__06-unsaved-changes-on-close__1200x800");
    // The safe default that has the keyboard shows the focus ring, though a press opened the
    // prompt, so the DM sees what Enter does.
    shell.expect_ring_color(&picture, "Stay here", super::theme::colors().focus);
    shell.press("escape");
    assert!(
        !shell.read_app(|app| app.close_state.prompting()),
        "Escape keeps editing"
    );
    assert!(shell.library_dirty());
    shell.capture("dialogs__07-kept-editing__1200x800");
    shell.show_page(Page::Timeline);
    assert!(!close(&mut shell));
    shell.press("escape");
    assert_eq!(
        shell.page(),
        Page::Timeline,
        "Escape stays on the original page"
    );
    // As with Escape, an immediate Enter stays on the page. Keep editing
    // has its own stop and tells the DM which page it opens.
    assert!(!close(&mut shell));
    assert!(
        shell.has_text(|line| line.starts_with("Keep editing opens Library.")
            && line.ends_with("Press Escape to stay here."))
    );
    shell.press("enter");
    assert_eq!(
        shell.page(),
        Page::Timeline,
        "Enter stays on the original page"
    );
    assert!(!shell.read_app(|app| app.close_state.prompting()));
    assert!(!close(&mut shell));
    shell.expect_unclipped("Keep editing in Library");
    shell.press("tab enter");
    assert!(
        !shell.read_app(|app| app.close_state.prompting()),
        "Enter keeps editing"
    );
    assert!(shell.read(|root| root.app.library.dirty()));
    assert_eq!(
        shell.page(),
        Page::Library,
        "Keep editing opens the named draft"
    );
    // Ctrl+Q takes the close button's path: the same prompt, and the draft stays. The Keys panel,
    // open first, closes, so it never covers the prompt.
    shell.press("f1");
    // F6 moves the keyboard nowhere over an open layer, nor under the close prompt.
    let focused = |shell: &mut Shell| shell.read_window(gpui::Window::focused);
    let in_panel = focused(&mut shell);
    shell.press("f6");
    assert!(
        focused(&mut shell) == in_panel && shell.read_window(super::keys::open),
        "F6 keeps the keyboard in the open Keys panel"
    );
    // The open layer is this window's: another window of the app has none, and its Escape and a
    // press in it close nothing here.
    let elsewhere = shell.in_another_window(|window, cx| {
        (
            super::keys::open(window, cx),
            super::kit::menu::any_open(window, cx),
            super::kit::layer::raised_drawn(window, cx),
            super::kit::menu::escape_open_popup(window, cx),
            super::kit::menu::press_outside(
                gpui::point(gpui::px(1.0), gpui::px(1.0)),
                gpui::MouseButton::Left,
                window,
                cx,
            ),
        )
    });
    assert_eq!(
        elsewhere,
        (false, false, false, false, false),
        "another window has no open layer, and closes none of this one's"
    );
    assert!(
        shell.read_window(super::keys::open),
        "the Keys panel stays open in its own window"
    );
    // A window that closes takes what the kit kept for it, whatever closed it: here GPUI's own
    // remove, as the title bar's close does, and no path of Splat's.
    let closed = shell.in_another_window(|window, cx| {
        super::kit::menu::open_popup("elsewhere-menu", window, cx);
        super::kit::focus::note_focus(window, cx);
        super::kit::find::begin_frame(window, cx);
        super::kit::undo_key::begin_frame(0, window, cx);
        let _ = super::kit::pane_step::kept(window, cx);
        let id = window.window_handle().window_id();
        assert_eq!(
            super::kit::kept_for(id, cx).len(),
            6,
            "the other window has an entry in each part"
        );
        id
    });
    let kept = shell.update(move |_, _, cx| super::kit::kept_for(closed, cx));
    assert!(
        kept.is_empty(),
        "a closed window leaves nothing in the kit's maps: {kept:?}"
    );
    shell.press("ctrl-q");
    let under = focused(&mut shell);
    shell.press("f6 shift-f6");
    assert!(
        focused(&mut shell) == under && shell.read(|root| root.app.close_state.prompting()),
        "F6 moves nothing under the close prompt"
    );
    let elsewhere = shell.in_another_window(|window, cx| {
        (
            super::kit::dialog::any_open(window, cx),
            super::kit::dialog::escape_open_dialog(window, cx),
        )
    });
    assert_eq!(
        elsewhere,
        (false, false),
        "the close prompt is this window's: another window has no dialog and its Escape takes none"
    );
    assert!(
        shell.read(|root| root.app.close_state.prompting()),
        "the prompt stays"
    );
    assert!(
        !shell.read_window(super::keys::open),
        "the Keys panel closed under the prompt"
    );
    shell.press("escape");
    assert!(!shell.read(|root| root.app.close_state.prompting()));
    assert!(shell.read(|root| root.app.library.dirty()));
    // Save and close writes the draft to its file and closes the window.
    let file = file_holding(shell.home(), "Ash Exposure");
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap()
            .contains("Draft ruling.")
    );
    assert!(!close(&mut shell));
    assert!(
        shell.click_to_close("Save and close"),
        "Save and close closes the window"
    );
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("Draft ruling."),
        "Save and close wrote the draft to {file:?}"
    );
}

/// The close prompt's `Close and lose changes`: the window closes and the draft's file on disk keeps
/// its words (the `dialogs` scenario's draft, discarded instead of saved).
#[test]
fn discard_and_close_leaves_the_file() {
    let mut shell = Shell::new("dialogs-discard", Seed::Campaign);
    shell.block_campaign_drafts();
    shell.click("Library");
    super::pages::library::tests::loaded(&mut shell);
    shell.click_through(&[
        "id:library-scope",
        "Ashen Marches",
        "Ash Exposure · Rule",
        "Edit Markdown",
        "Markdown editor",
    ]);
    shell.press("ctrl-end");
    shell.type_text(" Draft ruling.");
    assert!(shell.library_dirty());
    let file = file_holding(shell.home(), "Ash Exposure");
    let before = std::fs::read_to_string(&file).unwrap();
    assert!(!shell.close_window());
    let earlier = shell.read_app(crate::unsaved::CloseReview::read).unwrap();
    shell.press("escape");
    assert!(!shell.close_window());
    assert!(
        !shell.update(|root, _, _| earlier.discard(root)),
        "a reopened warning needs a fresh decision"
    );
    shell.press("escape");
    shell.click("id:nav-Session");
    shell.click("New session");
    let closes = shell.close_window();
    assert!(!closes, "the draft keeps the window open");
    // A pending edit arrives while the same warning is open. Only its contents change.
    let library_only = shell.read_app(crate::unsaved::CloseReview::read).unwrap();
    shell.update_and_notify(|root| {
        use crate::sessions::page::gpui_facade::FormField;
        root.app
            .sessions
            .gv_form_set(FormField::Title, "A winter night");
        root.app.sessions.gv_form_set(FormField::Date, "2026-");
    });
    assert!(
        !shell.update(|root, _, _| library_only.discard(root)),
        "approval for the Library alone must not discard a later session"
    );
    assert!(
        shell.bounds("Save and close").is_none(),
        "a Library save cannot also create an incomplete session"
    );
    assert!(
        shell.click_to_close("Close and lose changes"),
        "Close and lose changes closes the window"
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        before,
        "the discarded draft left {file:?} as it was"
    );
}

/// The one Markdown file under `folder` whose name starts with `name`.
fn file_holding(folder: &std::path::Path, name: &str) -> std::path::PathBuf {
    fn walk(folder: &std::path::Path, name: &str, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, name, found);
            } else if path.extension().is_some_and(|e| e == "md")
                && path
                    .file_name()
                    .is_some_and(|f| f.to_string_lossy().starts_with(name))
            {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    walk(folder, name, &mut found);
    assert_eq!(found.len(), 1, "one file named {name}: {found:?}");
    found.remove(0)
}

/// Each page keeps its state while the DM visits the others (the `nav-state` captures): the
/// Library's search and reader, Party's member and sheet page, the open encounter, and the Campaign
/// page's last tab.
#[test]
fn nav_state() {
    use crate::CampaignTab;
    let mut shell = Shell::new("nav-state", Seed::Campaign);
    shell.click("Library");
    super::pages::library::tests::loaded(&mut shell);
    shell.type_in("id:library-search", "dragon");
    shell.click_starting("Adult Black Dragon ·");
    let picture = shell.capture_pixels("nav-state__01-library-set-up__1200x800");
    // The search field shows its magnifier at its left, before the words: the strip from its edge
    // to where the words start holds the icon's strokes.
    let field = shell.expect_bounds("id:library-search", "the Library's search");
    let scale = picture.width() as f32 / f32::from(shell.size().width);
    let well = *picture.get_pixel(
        ((f32::from(field.left()) + 3.0) * scale) as u32,
        (f32::from(field.center().y) * scale) as u32,
    );
    let marked = (4..14)
        .flat_map(|x| (-6..=6).map(move |y| (x, y)))
        .filter(|(x, y)| {
            let pixel = picture.get_pixel(
                ((f32::from(field.left()) + *x as f32) * scale) as u32,
                ((f32::from(field.center().y) + *y as f32) * scale) as u32,
            );
            (0..3).any(|at| (i32::from(pixel[at]) - i32::from(well[at])).abs() > 40)
        })
        .count();
    assert!(marked > 4, "the magnifier is drawn: {marked} marked pixels");
    shell.click("Party");
    shell.wait_until("the party is read", |root| {
        !root.app.party.reader.members.is_empty() && !root.app.party.reader.loading()
    });
    shell.click("id:party-member-9100002");
    shell.click("Equipment");
    let party = |root: &super::SplatRoot| {
        (
            root.app.party.reader.selected.clone(),
            root.pages.party.page,
        )
    };
    let party_set_up = shell.read(party);
    assert_eq!(party_set_up.1, 3, "the Equipment page");
    // The first condition and its source have their own line above HP.
    let name = shell.expect_unclipped("Kestrel Dunmoor name");
    let condition = shell.expect_unclipped("Kestrel Dunmoor first condition");
    let hp = shell.expect_unclipped("Kestrel Dunmoor HP");
    let armor = shell.expect_unclipped("Kestrel Dunmoor AC");
    let words = shell
        .text_bounds(|words| words == "Sheet: Poisoned")
        .expect("the sheet names Poisoned");
    assert!(
        condition.contains(&words.center())
            && words.right() <= armor.left()
            && name.bottom() <= condition.top()
            && condition.bottom() <= hp.top(),
        "Kestrel’s condition fits between the name and HP"
    );
    shell.capture("nav-state__02-party-set-up__1200x800");
    shell.click("Encounters");
    shell.wait_until("the encounters are read", |root| {
        !root.app.encounters.busy() && root.app.encounters.loaded()
    });
    // The paused run's encounter, opened by Edit beside Bridge Ambush (its In progress row): its
    // editor offers Resume.
    let paused = shell
        .read_app(|app| app.encounters.paused_run().map(|run| run.path.clone()))
        .expect("the fixture's paused run");
    shell.click(&format!("id:edit:{}", paused.display()));
    assert!(shell.encounter_editor_open());
    let head = shell.update_app(|app| {
        let active = app.campaigns.active_campaign().expect("a campaign");
        app.encounters
            .editor_frame(&active)
            .map(|view| (view.name, view.start_word, view.run_state))
    });
    assert_eq!(
        head,
        Some((
            "Bridge Ambush".to_owned(),
            "Resume fight",
            Some("Round 2 · Paused".to_owned())
        )),
        "the editor shows the paused run's encounter, with Resume and its state"
    );
    shell.expect_bounds("id:encounter-start", "its Resume is drawn");
    shell.capture("nav-state__03-encounters-set-up__1200x800");
    shell.click_through(&["Campaign", "Rules and runs", "Settings"]);
    shell.capture("nav-state__04-settings__1200x800");
    shell.click("Library");
    assert_eq!(
        shell.library_search(),
        "dragon",
        "the Library keeps its search"
    );
    let dragon = shell.target_starting("Adult Black Dragon ·");
    assert!(shell.has_target(&dragon));
    // Issue #1041: a quiet frame walks no run row, even with a paused fight.
    shell.expect_no_target("id:nav-run", "paused fights live in Encounters");
    shell.settle();
    let walked = crate::encounters::rows_walked();
    shell.frame_cost(5);
    assert_eq!(
        crate::encounters::rows_walked() - walked,
        0,
        "a quiet frame with a paused run walks no run row"
    );
    shell.click("Campaign");
    assert!(
        shell.read_app(|app| app.campaign_tab() == CampaignTab::RunSettings),
        "the Campaign page reopens its last tab"
    );
    // A drop-down's value is in `Body`, as a text field's is.
    let value = shell.expect_bounds("Roll NPC initiative value", "the NPC initiative value");
    assert_eq!(value.size.height, super::theme::Type::Body.line_px());
    shell.capture("nav-state__06-campaign-returned__1200x800");
    shell.click("Party");
    assert_eq!(
        shell.read(party),
        party_set_up,
        "Party keeps its member and page"
    );
    shell.click("Encounters");
    assert!(
        shell.encounter_editor_open(),
        "Encounters keeps its open editor"
    );
}

/// A long measured column (`kit::measured_column`, World's notes) costs a quiet frame no more
/// than a short one: the frame makes only the rows in view, each once, whether the column holds
/// 2,000 rows or 20,000.
#[test]
fn a_quiet_frame_makes_only_the_rows_in_view() {
    use gpui::{IntoElement, ParentElement, Styled};
    use std::cell::Cell;
    use std::rc::Rc;
    let mut made = Vec::new();
    for count in [2_000usize, 20_000] {
        let mut shell = Shell::new("gpui-measured-quiet", Seed::Campaign);
        let calls = Rc::new(Cell::new(0usize));
        let seen = calls.clone();
        let state = gpui::ListState::new(count, gpui::ListAlignment::Top, px(400.0));
        shell.update(move |root, _, cx| {
            let state = state.clone();
            let seen = seen.clone();
            root.pages.reader.preview = Some(Rc::new(move |_, _, _| {
                let seen = seen.clone();
                gpui::div()
                    .size_full()
                    .child(super::kit::measured_column(
                        "quiet-rows",
                        &state,
                        move |at, _, _| {
                            seen.set(seen.get() + 1);
                            super::kit::target(
                                super::kit::text(
                                    super::theme::Type::Body,
                                    super::theme::colors().text,
                                    format!("Row {at} with some words"),
                                ),
                                "quiet row",
                            )
                            .into_any_element()
                        },
                    ))
                    .into_any_element()
            }));
            cx.notify();
        });
        let per_frame = shell.frame_work(20, || calls.get()) / 20;
        let in_view = super::kit::probe::find_all("quiet row").len();
        assert!(in_view > 5, "the column shows rows: {in_view}");
        assert_eq!(
            per_frame, in_view,
            "{count} rows: a quiet frame makes each row in view once"
        );
        made.push(per_frame);
    }
    assert_eq!(made[0], made[1], "the work does not grow with the rows");
    // A footer of many kept results (a clean-up of 200 notes) makes only the newest few: the
    // older ones wait closed under `N older results`, and a quiet frame makes none of them.
    let mut shell = Shell::new("gpui-footer-quiet", Seed::Campaign);
    let undone = Rc::new(Cell::new(None));
    let pressed = undone.clone();
    shell.update(move |root, _, cx| {
        root.pages.reader.preview = Some(Rc::new(move |_, _, _| {
            let pressed = pressed.clone();
            let lines = (1..=200u64)
                .map(|ticket| {
                    crate::design::outcome::plain::PlainLine::for_test_undo(
                        &format!("Removed note {ticket}."),
                        ticket,
                        &format!("Undo remove note {ticket}"),
                        ticket,
                    )
                })
                .collect();
            let scope = super::kit::UndoScope::new("footer-quiet");
            // Keep the pane footer's inset for the buttons centred on the first text line.
            let results =
                super::kit::v_flex()
                    .pt(super::theme::S)
                    .children(super::kit::messages::lines(
                        "footer-quiet",
                        &scope,
                        lines,
                        move |press, _, _| pressed.set(Some(press.id)),
                    ));
            scope
                .column()
                .size_full()
                .child(super::kit::scroll_column("footer-scroll", results))
                .into_any_element()
        }));
        cx.notify();
    });
    let per_frame = |shell: &mut Shell| {
        shell.frame_work(20, || super::kit::messages::MADE.with(std::cell::Cell::get)) / 20
    };
    let shows = |words: &str| !super::kit::probe::find_all(words).is_empty();
    let closed = per_frame(&mut shell);
    assert!(shows("Removed note 200."), "the newest result shows");
    assert!(!shows("Removed note 1."), "the oldest waits closed");
    assert_eq!(
        closed,
        super::kit::messages::KEPT_SHOWN,
        "a quiet frame makes only the newest results"
    );
    assert_eq!(
        shell.expect_unclipped("Undo"),
        shell.expect_unclipped("Undo remove note 200"),
        "the short button keeps the action’s accessible name"
    );
    shell.click("199 older results");
    assert!(
        shell.expect_unclipped("Undo remove note 199").top()
            < shell.expect_unclipped("Undo remove note 198").top()
    );
    assert!(shows("Removed note 1."), "open, the oldest shows");
    assert_eq!(per_frame(&mut shell), 200, "open, every result is made");
    // Leave the latest Undo outside the viewport with older actions still visible.
    let newest = "Undo remove note 200";
    shell.scroll_into_view("Undo remove note 15");
    let (button, mask) = super::kit::probe::find_in_view(newest).unwrap();
    assert!(!mask.contains(&button.center()));
    shell.press("ctrl-z");
    assert_eq!(
        undone.get(),
        None,
        "the first press only reveals the latest result"
    );
    shell.expect_unclipped(newest);
    assert!(shell.shows_text("Press Ctrl+Z again to undo."));
    shell.press("ctrl-z");
    assert!(!shell.shows_text("Press Ctrl+Z again to undo."));
    assert_eq!(undone.get(), Some(200), "scrolling never retargets Undo");
}

/// Each list keeps its place (`kit::list_place`) while the DM is on another page: the row they
/// scrolled to is where it was when they come back, and the chosen row is still chosen.
#[test]
fn a_list_keeps_its_place_after_a_visit() {
    let mut shell = Shell::sized("gpui-list-places", Seed::World, 960.0, 420.0);
    // Sessions enough to scroll, written as a sync would, then the folder read again.
    let sessions = shell.read_app(|app| {
        let campaign = app.campaigns.active_campaign().expect("a campaign");
        crate::sessions::folder(&campaign).expect("the sessions folder")
    });
    std::fs::create_dir_all(&sessions).expect("the sessions folder");
    for number in 1..=20_u32 {
        std::fs::write(
            sessions.join(format!("Session {number}.md")),
            format!(
                "---\nsession_id: {}\nsession_number: {number}\nsession_title: Road {number}\nsession_date: 2026-01-{number:02}\n---\n\nNotes.\n",
                uuid::Uuid::from_u128(0x5e55_0000 + u128::from(number))
            ),
        )
        .expect("a session note");
    }
    shell.update_app(|app| {
        app.sessions.refresh();
        // Open the draft as a campaign load does. A row clicked in the list would take
        // the keyboard and scroll fully into view when a new session moves it.
        app.sessions.select(app.sessions.current());
    });
    // World notes enough to scroll.
    let folder = sessions
        .parent()
        .expect("the campaign folder")
        .join("Places");
    std::fs::create_dir_all(&folder).expect("a notes folder");
    for number in 1..=30 {
        std::fs::write(
            folder.join(format!("Place {number}.md")),
            format!("# Place {number}\n\nA place on the road.\n"),
        )
        .expect("a world note");
    }
    shell.reload_index(None);
    // Timeline events enough to scroll.
    let events: Vec<crate::timeline::Event> = (1..=30)
        .map(|number| {
            serde_yaml_ng::from_str(&format!(
                "id: t-road-{number}\nkind: travel\ntitle: Road {number}\nduration: 10 minutes\n"
            ))
            .expect("an event")
        })
        .collect();
    std::fs::write(
        sessions.join(crate::timeline::FILE),
        crate::timeline::formats::render(&events, &Default::default()),
    )
    .expect("the timeline");
    shell.update_app(|app| app.timeline.reload());
    // A row of each list in view, by its harness name.
    let first = |shell: &mut Shell, page: Page| -> String {
        shell.update(|root, _, _| match page {
            Page::Sessions => {
                let model = root.app.sessions.gv_list();
                let id = root.app.sessions.gv_list_id(&model, 0).expect("a session");
                format!("id:session-row-{id}")
            }
            Page::Party => {
                let party = &root.app.party;
                let id = party
                    .reader
                    .members
                    .first()
                    .map(|member| member.id.clone())
                    .or_else(|| {
                        let member = party.by_hand.members().first()?;
                        Some(member.id.to_string())
                    })
                    .expect("a member");
                format!("id:party-member-{id}")
            }
            Page::World => {
                let index = root.app.lookup.index().expect("the index").clone();
                let groups = root.app.world_page.list_groups(&index);
                let row = groups
                    .first()
                    .and_then(|group| group.rows.first())
                    .expect("a note");
                format!("{} · {}", row.name, row.detail)
            }
            Page::Library => {
                let entry = root.app.library.entry_row(0, None).expect("an entry");
                format!("id:library-row-{}", entry.id)
            }
            Page::Timeline => {
                // The Timeline opens at its latest events: its last row.
                let view = root.app.timeline_page.view(&root.app.timeline);
                let index = *view.rows.last().expect("an event");
                format!("id:timeline-row-{}", root.app.timeline.events()[index].id)
            }
            _ => unreachable!(),
        })
    };
    let chosen = |shell: &mut Shell| {
        shell.read_app(|app| {
            (
                app.sessions.selected(),
                app.world_page.selected(),
                app.library.selected(),
                app.party.by_hand.selected,
                app.party.reader.selected.clone(),
                app.timeline_page.selected.clone(),
            )
        })
    };
    for (word, page) in [
        ("Session", Page::Sessions),
        ("Party", Page::Party),
        ("World", Page::World),
        ("Library", Page::Library),
        ("Timeline", Page::Timeline),
    ] {
        shell.click(word);
        if page == Page::Library {
            super::pages::library::tests::loaded(&mut shell);
        }
        if page == Page::Party {
            // Even without a shared inventory button, the ribbon must overflow.
            shell.update_app(|app| {
                let reader = &mut app.party.reader;
                reader
                    .members
                    .extend((1..=8).map(|n| splat_party::party_sync::Member {
                        id: (9300000 + n).to_string(),
                        name: format!("Guest {n}"),
                        level: Some(3),
                    }));
                reader.glances_changed();
            });
        }
        shell.settle();
        if page == Page::Sessions {
            shell.press("ctrl-\\");
        }
        // The DM turns the wheel over the row: the list moves under it.
        let name = first(&mut shell, page);
        let top = shell
            .bounds(&name)
            .unwrap_or_else(|| panic!("{word}: no row {name:?}: {:?}", super::kit::probe::names()));
        let up = if page == Page::Timeline { 6.0 } else { -6.0 };
        shell.scroll(
            top.center(),
            gpui::ScrollDelta::Pixels(point(px(0.0), px(up))),
            gpui::Modifiers::default(),
        );
        shell.settle();
        let place = shell.bounds(&name).expect("the row");
        if page == Page::Party {
            assert_ne!(place.left(), top.left(), "the ribbon scrolled");
        } else {
            assert_ne!(place.top(), top.top(), "{word}: the list scrolled");
        }
        let before = chosen(&mut shell);
        shell.click(if page == Page::Timeline {
            "Party"
        } else {
            "Timeline"
        });
        if page == Page::World {
            // A note comes in by a sync while the DM is away: the World list is built again,
            // and still shows the row that was at its top.
            std::fs::write(
                folder.join("Yonder Hill.md"),
                "# Yonder Hill\n\nA hill past the road.\n",
            )
            .expect("a world note");
            shell.reload_index(None);
        }
        shell.click(word);
        assert_eq!(
            shell.bounds(&name),
            Some(place),
            "{word}: the list keeps its place after a visit to another page"
        );
        assert_eq!(chosen(&mut shell), before, "{word}: the chosen row stays");
    }
    // The Timeline keeps a place for each set of filters: a search, then the list without it.
    let name = first(&mut shell, Page::Timeline);
    let place = shell.bounds(&name).expect("the Timeline row");
    shell.update_and_notify(|root| {
        root.app
            .timeline_page
            .edit_filters(|filters| filters.search = "Road 1".into())
    });
    shell.update_and_notify(|root| {
        root.app
            .timeline_page
            .edit_filters(|filters| filters.search.clear())
    });
    assert_eq!(
        shell.bounds(&name),
        Some(place),
        "Timeline: the list without its search is where it was"
    );
    // Leave the first session row partly scrolled out of view. While the DM is in another
    // campaign, a sync adds one session above that row and another below it.
    shell.click("Session");
    let name = first(&mut shell, Page::Sessions);
    let place = shell.bounds(&name).expect("the session row");
    let list = shell.expect_unclipped("id:session-list-keys");
    let today = Some(uuid::Uuid::from_u128(0x5e55_0001));
    assert_eq!(shell.selected_session(), today);
    shell.expect_no_target("id:last-time-link", "today is the first session");
    let here = shell.read_app(|app| app.campaigns.active_id());
    let other = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .map(|campaign| campaign.id)
            .find(|&id| Some(id) != app.campaigns.active_id())
            .expect("another campaign")
    });
    for campaign in [Some(other), here] {
        shell.update_and_notify(move |root| root.app.campaigns.choose(campaign));
        if campaign == Some(other) {
            for (number, date) in [(0_u32, "2025-12-31"), (21, "2026-01-21")] {
                std::fs::write(
                    sessions.join(format!("Session {number}.md")),
                    format!(
                        "---\nsession_id: {}\nsession_number: {number}\nsession_title: Road {number}, the long way round past the old mill and the ford where the ferryman sings\nsession_date: {date}\n---\n\nNotes.\n",
                        uuid::Uuid::from_u128(0x5e55_0000 + u128::from(number))
                    ),
                )
                .expect("a session note");
            }
        }
    }
    shell.update_app(|app| app.sessions.refresh());
    shell.wait_until("the sessions are read again", |root| {
        root.app.sessions.gv_notes().len() == 22
    });
    shell.settle();
    // Session 0 gives today's note a Last time line. It belongs over the note,
    // so the list and the part of the first row that was in view stay in place.
    assert_eq!(shell.selected_session(), today);
    let last = shell.expect_unclipped("id:last-time-link");
    assert!(
        last.left() >= list.right(),
        "Last time belongs above the note"
    );
    assert_eq!(
        shell.expect_unclipped("id:session-list-keys").top(),
        list.top(),
        "the new Last time line leaves the list in place"
    );
    assert_eq!(
        shell.bounds(&name),
        Some(place),
        "Session: the row and the pixels into it come back after another campaign"
    );
    // A quiet frame asks the place for one or two row keys, whatever the count of rows.
    let keys = crate::design::list_place::keys_made();
    shell.settle();
    let per_frame = (crate::design::list_place::keys_made() - keys) / 4;
    assert!(
        per_frame <= 2,
        "Session: a quiet frame made {per_frame} row keys"
    );
    // Visit the other campaign's Timeline. Back here, a link from Session
    // must select its event and scroll to it on the first visit.
    shell.update_and_notify(move |root| root.app.campaigns.choose(Some(other)));
    shell.click_through(&["Timeline", "Session"]);
    shell.update_and_notify(move |root| root.app.campaigns.choose(here));
    shell.update_and_notify(|root| root.app.sessions.wants_event = Some("t-road-1".into()));
    assert_eq!(shell.page(), Page::Timeline);
    assert!(
        shell.read_app(|app| app.timeline_page.selected.as_deref() == Some("t-road-1")),
        "the first event link after switching campaigns opens its event"
    );
    shell.click("Close details");
    shell.expect_unclipped("id:timeline-row-t-road-1");
    // The Encounters ledger, over a campaign with groups.
    let mut shell = Shell::sized("gpui-list-places-groups", Seed::Groups, 960.0, 420.0);
    // Groups enough to scroll, read again from disk.
    let groups = shell
        .read(|root| {
            root.app
                .campaigns
                .active_campaign()
                .expect("a campaign")
                .path
        })
        .join("Encounter Groups");
    std::fs::create_dir_all(&groups).expect("the groups folder");
    for number in 1..=12_u128 {
        std::fs::write(
            groups.join(format!("Road guards {number}.md")),
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Road guards {number}\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 2 | [Goblin](splat:dnd2024:creatures/goblin_warrior) | | | |\n",
                uuid::Uuid::from_u128(0x6a00_0000 + number)
            ),
        )
        .expect("a group");
    }
    shell.click_through(&["Encounters", "Reload from disk"]);
    shell.wait_until("the encounters are read", |root| {
        root.app.encounters.is_read()
    });
    shell.click("Groups 16");
    // The tab opens at its first group. The runs above it can be out of view.
    let group = "Select Goblin Wave";
    let top = shell.expect_bounds(group, "the first group");
    shell.scroll(
        top.center(),
        gpui::ScrollDelta::Pixels(point(px(0.0), px(-6.0))),
        gpui::Modifiers::default(),
    );
    shell.settle();
    let place = shell.expect_bounds(group, "the first group after scrolling");
    assert!(place.top() < top.top(), "Encounters: the list scrolled");
    shell.click_through(&["Timeline", "Encounters"]);
    assert_eq!(
        shell.bounds(group),
        Some(place),
        "Encounters: the list keeps its place after a visit to another page"
    );
    let keys = crate::design::list_place::keys_made();
    shell.settle();
    let per_frame = (crate::design::list_place::keys_made() - keys) / 4;
    assert!(
        per_frame <= 2,
        "Encounters: a quiet frame made {per_frame} row keys"
    );
}
