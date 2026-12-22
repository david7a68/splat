//! The app's keys and the Keys panel. GPUI binds each row's keys to its action, so a key without a
//! row cannot exist.
use super::{Dismiss, Save, ToggleLookup, ToggleNotes, ToggleRolls, ToggleTrackers};
use crate::Page;
use crate::gui::kit::key_table::{self, Bound, Section, bindings};
use crate::gui::kit::{self, Chord, KeyRow, RowGesture};
use crate::gui::theme::{Density, L, S, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, Surface, pages, places};
use gpui::{
    Action, AnyElement, App, ClickEvent, Context, ElementId, InteractiveElement, IntoElement,
    ParentElement, Styled, Window, actions, div, px,
};

actions!(
    app_keys,
    [
        ToggleKeys,
        StopRecording,
        Quit,
        OpenSettings,
        NewItem,
        EntrySource,
        FullScreen,
        NextPane,
        PreviousPane,
        NextTab,
        PreviousTab,
    ]
);

kit::key_table::actions! {
    pub(crate) AppKey, APP_KEYS {
        Keys [Chord::Plain("f1")] => "Show or hide these keys",
        Lookup [Chord::Ctrl("k")] =>
            "Open or focus Lookup. Press again to close the panel. The Lookup tile stays open. \
             In a note, link selected words or change a link",
        Notes [Chord::Ctrl("j")] =>
            "Open or close Notes. On Session, go to What happened in the current session. Alt+Left goes back",
        StopRecording [Chord::CtrlShift("r")] => "Stop recording without leaving this page",
        Rolls [Chord::Alt("r")] => "Show or hide recent D&D Beyond rolls",
        Trackers [Chord::Ctrl("t")] => "Open or close Trackers",
        Find [Chord::Ctrl("f")] =>
            "Find in the note or the reader, or go to the page\u{2019}s search",
        Replace [Chord::Ctrl("h")] => "Find and replace in the note you are writing",
        Save [Chord::Ctrl("s")] => "Save the draft you are working on",
        Back [Chord::Alt("left")] => "Go back",
        Forward [Chord::Alt("right")] => "Go forward",
        NextPane [Chord::Plain("f6")] =>
            "Move to the next pane and restore focus",
        PreviousPane [Chord::Shift("f6")] => "Move to the previous pane and restore focus",
        NextTab [Chord::Ctrl("tab")] =>
            "Go to the next tab in this pane",
        PreviousTab [Chord::CtrlShift("tab")] => "Go to the previous tab",
        Escape [Chord::Plain("escape")] =>
            "Close the menu or dialog. Leave the active edit before closing a side panel",
        Undo [Chord::Ctrl("z")] =>
            "Undo typing or the latest action in this pane. If Undo is off screen, reveal it first. Press again to undo.",
        Settings [Chord::Ctrl(",")] => "Open Settings",
        FullScreen [Chord::Plain("f11")] => "Enter or leave full screen",
        Quit [Chord::Ctrl("q")] =>
            "Quit. Splat keeps local drafts and asks first if you could lose work or need to make a choice",
    }
}

const NEW: KeyRow<()> = KeyRow::new((), &[Chord::Ctrl("n")], "Open the New form");
const SOURCE: KeyRow<()> = KeyRow::new((), &[Chord::Ctrl("e")], "Switch between Read and Source");

/// The pages in the rail's order. Ctrl+digit and Alt+digit are the DM screen's and the run's.
pub(crate) const PAGE_KEYS: &[KeyRow<Page>] = &[
    KeyRow::new(Page::Screen, &[Chord::CtrlAlt("1")], "Go to the DM screen"),
    KeyRow::new(Page::Encounters, &[Chord::CtrlAlt("2")], "Go to Encounters"),
    KeyRow::new(Page::Sessions, &[Chord::CtrlAlt("3")], "Go to Session"),
    KeyRow::new(Page::Timeline, &[Chord::CtrlAlt("4")], "Go to Timeline"),
    KeyRow::new(Page::World, &[Chord::CtrlAlt("5")], "Go to World"),
    KeyRow::new(Page::Party, &[Chord::CtrlAlt("6")], "Go to Party"),
    KeyRow::new(Page::Library, &[Chord::CtrlAlt("7")], "Go to Library"),
    KeyRow::new(Page::Campaign, &[Chord::CtrlAlt("8")], "Go to Campaign"),
];

pub(super) fn page_hint(page: Page) -> Option<String> {
    let row = PAGE_KEYS.iter().find(|row| row.action == page)?;
    Some(format!("{} ({})", row.words, row.keys()))
}

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = app_keys, no_json)]
struct OpenPage(Page);

/// The keys whose order the app's rows say. A page's own row of one is its step in that order.
const ORDERED: &[Chord] = &[
    Chord::Plain("escape"),
    Chord::Ctrl("z"),
    Chord::Ctrl("tab"),
    Chord::CtrlShift("tab"),
];

pub(crate) fn is(key: AppKey, event: &gpui::KeyDownEvent, cx: &App) -> bool {
    let keys = &event.keystroke;
    let ctrl = keys.modifiers.secondary(cx);
    key_table::find(APP_KEYS, &keys.key, keys.modifiers, ctrl) == Some(key)
}

/// Lookup's deeper context wins for Back and Forward while the keyboard is inside it.
fn bound(key: AppKey) -> Vec<Bound> {
    fn on(action: impl Action, context: Option<&'static str>) -> Bound {
        (Box::new(action), context)
    }
    let root = Some("SplatRoot");
    let lookup = Some("Lookup");
    vec![match key {
        AppKey::Keys => on(ToggleKeys, None),
        AppKey::Lookup => on(ToggleLookup, None),
        AppKey::Notes => on(ToggleNotes, None),
        AppKey::StopRecording => on(StopRecording, None),
        AppKey::Rolls => on(ToggleRolls, None),
        AppKey::Trackers => on(ToggleTrackers, None),
        AppKey::Find => on(kit::find::Find, None),
        AppKey::Replace => on(kit::find::FindReplace, None),
        AppKey::Save => on(Save, root),
        AppKey::Back => return vec![on(places::Back, root), on(pages::lookup::Back, lookup)],
        AppKey::Forward => {
            return vec![
                on(places::Forward, root),
                on(pages::lookup::Forward, lookup),
            ];
        }
        AppKey::NextPane => on(NextPane, None),
        AppKey::PreviousPane => on(PreviousPane, None),
        AppKey::NextTab => on(NextTab, None),
        AppKey::PreviousTab => on(PreviousTab, None),
        AppKey::Escape => on(Dismiss, root),
        // A key listener (`SplatRoot::undo_key`): a field's own Ctrl+Z comes first.
        AppKey::Undo => return Vec::new(),
        AppKey::Settings => on(OpenSettings, None),
        AppKey::FullScreen => on(FullScreen, None),
        AppKey::Quit => on(Quit, None),
    }]
}

pub(crate) fn bind(cx: &mut App) {
    let new = |_| -> Vec<Bound> { vec![(Box::new(NewItem), Some("SplatRoot"))] };
    let source = |_| -> Vec<Bound> { vec![(Box::new(EntrySource), Some("Library"))] };
    let mut all = bindings(APP_KEYS, bound, cx);
    all.extend(bindings(
        PAGE_KEYS,
        |page| vec![(Box::new(OpenPage(page)), None)],
        cx,
    ));
    all.extend(bindings(&[NEW], new, cx));
    all.extend(bindings(&[SOURCE], source, cx));
    all.extend(pages::library::bindings(cx));
    all.extend(pages::sessions::bindings(cx));
    all.extend(kit::note_editor::bindings(cx));
    cx.bind_keys(all);
}

/// The shown page's own keys, as the Keys panel shows them.
pub(crate) fn page_sections(page: Page) -> Vec<Section> {
    use kit::key_list::{ORDER_KEYS, TREE_KEYS};
    let mut sections = match page {
        Page::Run => pages::run::key_sections(),
        Page::Screen => pages::screen::key_sections(),
        Page::Library => pages::library::key_sections(),
        Page::Sessions => pages::sessions::key_sections(),
        Page::Encounters => vec![Section::in_mode(
            "In a roster or group",
            "a roster or group row has the keyboard",
            ORDER_KEYS,
        )],
        Page::Timeline => pages::timeline::key_sections(),
        Page::World => {
            let when = "the tree has the keyboard";
            vec![Section::in_mode("In the Places tree", when, TREE_KEYS)]
        }
        Page::Party => vec![Section::in_mode(
            "In party inventory",
            "the unfiltered inventory has the keyboard",
            TREE_KEYS,
        )],
        Page::Campaign | Page::Settings => Vec::new(),
    };
    if matches!(page, Page::World | Page::Sessions) {
        sections.push(pages::canvas::key_section());
    }
    if let Some(action) = pages::new_item(page) {
        let words = action.label;
        let new = KeyRow { words, ..NEW };
        match page {
            Page::Library => sections.push(Section::new("In the Library", &[new, SOURCE])),
            Page::Sessions => sections[0].push(&new),
            Page::Encounters => sections.push(Section::new("On Encounters", &[new])),
            Page::World => sections.push(Section::new("On World", &[new])),
            Page::Timeline => sections.push(Section::new("On Timeline", &[new])),
            _ => sections.push(Section::new("On Party", &[new])),
        }
    }
    sections
}

pub(super) const NOTES_SETUP: &str = "Open or add a campaign to take notes";

#[cfg(test)]
pub(crate) fn sections(page: Page) -> Vec<Section> {
    panel_sections(Some(page), true)
}

/// The page's own keys first, then those of the app.
fn panel_sections(page: Option<Page>, campaign_open: bool) -> Vec<Section> {
    let mut common = APP_KEYS.to_vec();
    if !campaign_open && let Some(row) = common.iter_mut().find(|row| row.action == AppKey::Notes) {
        row.words = NOTES_SETUP;
    }
    let mut all = page.map(page_sections).unwrap_or_default();
    all.push(
        Section::new("On every page", &common)
            .orders(ORDERED)
            .note("With focus in Lookup, Alt+Left and Alt+Right follow Lookup’s own history."),
    );
    all.push(Section::new("Navigation", PAGE_KEYS));
    let no_list = [Page::Run, Page::Screen, Page::Library, Page::Settings];
    if page.is_some_and(|page| !no_list.contains(&page)) {
        let shared = [RowGesture::Move, RowGesture::Open, RowGesture::Menu];
        let rows = kit::ROW_KEYS.iter().copied();
        let rows: Vec<_> = rows.filter(|row| shared.contains(&row.action)).collect();
        all.push(Section::in_mode(
            "In a list",
            "the list has the keyboard",
            &rows,
        ));
    }
    let tabs = kit::tabs::KEYS;
    all.push(Section::in_mode(
        "On a row of tabs",
        "a tab has the keyboard",
        tabs,
    ));
    let find = kit::find::KEYS;
    all.push(Section::in_field(
        "In the find bar",
        "a find bar has the keyboard",
        find,
    ));
    all.push(Section::in_field(
        "In Replace with",
        "the find bar’s Replace with field has the keyboard",
        kit::find::REPLACE_KEYS,
    ));
    let note = kit::note_editor::KEYS;
    all.push(
        Section::in_field("In a note", "a note’s words have the keyboard", note)
        .note("With no selection, Escape leaves the text in World or Lookup. In a table, Tab moves to the next cell, Shift+Tab goes back and Enter moves down. Ctrl+Alt+Down adds a row below."),
    );
    all
}

const PANEL: &str = "app-keys";

pub(crate) fn open(window: &Window, cx: &App) -> bool {
    kit::menu::is_open(&PANEL.into(), window, cx)
}

/// The panel opens only over the page. Any other open layer stays as it is.
pub(crate) fn toggle(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if open(window, cx) {
        kit::menu::close_open_popup(window, cx);
    } else if !root.modal_open(window, cx) {
        root.reported = None;
        root.copied_system = None;
        let stack = window.context_stack();
        root.keys_for_note = stack.iter().any(|context| context.contains("NoteEditor"));
        kit::menu::open_for_reading(PANEL.into(), window, cx);
    }
    cx.notify();
}

/// Over a raised layer, or with no row of tabs, a DM screen tile's own tabs take the key.
pub(super) fn step_tab(forward: bool, window: &mut Window, cx: &mut App) {
    if kit::layer::raised_drawn(window, cx) || !kit::tabs::step(forward, window, cx) {
        cx.propagate();
    }
}

fn open_page(root: &mut SplatRoot, page: Page, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if !root.modal_open(window, cx) {
        root.show_page(page, cx);
        window.focus(&root.focus, cx);
    }
}

pub(super) fn listeners(surface: Surface, cx: &mut Context<SplatRoot>) -> Surface {
    surface
        .on_action(cx.listener(|root, _: &ToggleKeys, window, cx| toggle(root, window, cx)))
        .on_action(cx.listener(|root, _: &Quit, window, cx| {
            if root.app.close_state == crate::CloseState::Open && root.should_close(window, cx) {
                window.remove_window();
            }
        }))
        .on_action(cx.listener(|root, page: &OpenPage, window, cx| {
            open_page(root, page.0, window, cx);
        }))
        .on_action(cx.listener(|root, _: &OpenSettings, window, cx| {
            open_page(root, Page::Settings, window, cx);
        }))
        .on_action(cx.listener(|root, _: &StopRecording, _, cx| {
            if root.app.sessions.recording() {
                root.app.sessions.gv_stop_recording(&root.ctx);
                cx.notify();
            }
        }))
        .on_action(|_: &FullScreen, window, _| window.toggle_fullscreen())
        .on_action(cx.listener(|root, _: &NextPane, window, cx| {
            kit::pane_step::step(true, &root.focus, window, cx);
            cx.notify();
        }))
        .on_action(cx.listener(|root, _: &PreviousPane, window, cx| {
            kit::pane_step::step(false, &root.focus, window, cx);
            cx.notify();
        }))
        .on_action(|_: &NextTab, window, cx| step_tab(true, window, cx))
        .on_action(|_: &PreviousTab, window, cx| step_tab(false, window, cx))
}

pub(crate) fn layer(
    root: &SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if !open(window, cx) {
        return None;
    }
    let left = root.rail_width(window, cx);
    let panel = panel(root, window.viewport_size().width - left, cx);
    let id = PANEL.into();
    let layer = kit::menu::layer_for(&id, panel, window, cx);
    let origin = div().absolute().left(left).top(S * 2.0).w(px(0.0));
    Some(origin.child(layer).into_any_element())
}

/// Two columns when they fit, each section whole.
fn panel(root: &SplatRoot, room: gpui::Pixels, cx: &mut Context<SplatRoot>) -> AnyElement {
    let campaign = root.app.campaigns.active_id().is_some();
    let mut keys = panel_sections(root.app.content_page(), campaign);
    // The keys of the editor that the panel was opened from come first.
    let note = keys
        .iter()
        .position(|section| section.heading == "In a note");
    if let Some(at) = note.filter(|_| root.keys_for_note) {
        keys[..=at].rotate_right(1);
    }
    let wide = room >= px(440.0) * 2.0 + L * 3.0;
    let (tables, width) = if wide {
        let column = ((room - L * 3.0) / 2.0).min(px(520.0) + L * 4.0);
        let lines = |sections: &[Section]| -> usize {
            sections
                .iter()
                .map(|section| section.lines().count() + 1)
                .sum()
        };
        let uneven = |at: &usize| lines(&keys[..*at]).abs_diff(lines(&keys[*at..]));
        let (left, right) = keys.split_at((1..keys.len()).min_by_key(uneven).unwrap_or(0));
        let row = kit::flex_row().items_start().gap(L);
        let row = row.child(key_table::panel(left).w(column));
        (
            row.child(key_table::panel(right).w(column)),
            column * 2.0 + L,
        )
    } else {
        (key_table::panel(&keys).w(px(520.0)), px(520.0))
    };
    let panel = kit::v_flex()
        .gap(S)
        .p(XS)
        .w(width + XS * 2.0)
        .child(kit::text(Type::Heading, colors().text, "Keys"))
        .child(tables)
        .child(report_section(root, "keys-report-problem", cx));
    kit::target(panel, "Keys panel").into_any_element()
}

/// Report a problem, and separately the system details, which replace the clipboard.
pub(crate) fn report_section(
    root: &SplatRoot,
    id: &'static str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    type Act = fn(&mut SplatRoot, &'static str, &mut Window, &mut Context<SplatRoot>);
    let press = |act: Act| {
        cx.listener(move |root, event: &ClickEvent, window, cx| {
            // After Tab, the wheel can scroll the button out of view.
            let hidden = match (event, kit::menu::layer_scroll(window, cx)) {
                (ClickEvent::Keyboard(press), Some(scroll)) => {
                    !scroll.bounds().contains(&press.bounds.center())
                }
                _ => false,
            };
            if !hidden {
                act(root, id, window, cx);
                cx.notify();
            }
        })
    };
    let report = kit::Button::quiet(id, "Report a problem")
        .density(Density::Read)
        .hint(REPORT_HINT)
        .on_click(press(|root, id, _, cx| {
            cx.open_url(&issue_page());
            root.reported = Some(id);
        }));
    let copied = root.copied_system.as_ref().and_then(kit::Copied::owner) == Some(&id);
    let copy = ElementId::Name(format!("{id}-copy").into());
    let copy = kit::Button::quiet(copy, "Copy system details")
        .copied(copied)
        .density(Density::Read)
        .hint("Copy the Splat version and operating system to the clipboard")
        .on_click(press(|root, id, window, cx| {
            root.copied_system = Some(kit::Copied::write(id, system_words(), window, cx));
        }));
    let words = format!("If no browser opened, go to {}", issue_page());
    let section = kit::v_flex()
        .gap(XS)
        .child(kit::button::line([report, copy]));
    let section = match root.reported == Some(id) {
        true => section.child(kit::help(words)),
        false if id == "settings-report-problem" => section.child(kit::gap(Type::Small.line_px())),
        false => section,
    };
    section.into_any_element()
}

pub(crate) const REPORT_HINT: &str =
    "Open the issue page in your browser. Splat sends nothing and leaves the clipboard unchanged.";

pub(crate) fn issue_page() -> String {
    let repository = env!("CARGO_PKG_REPOSITORY").trim_end_matches('/');
    format!("{repository}/issues/new")
}

pub(crate) fn system_words() -> String {
    use std::env::consts::{ARCH, OS};
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let session = if session.is_empty() {
        session
    } else {
        format!(", {session}")
    };
    format!(
        "Splat {}\nSystem: {OS} {ARCH}{session}",
        crate::commands::VERSION
    )
}

#[cfg(test)]
mod tests {
    use super::{key_table, sections};
    use crate::Page;

    /// On every page, no keystroke is in two rows that are live together: the app's table with
    /// the page's, and each of the page's tables with the others of its mode.
    #[test]
    fn no_page_has_one_key_in_two_live_rows() {
        for page in [
            Page::Screen,
            Page::Run,
            Page::Encounters,
            Page::Sessions,
            Page::Timeline,
            Page::World,
            Page::Party,
            Page::Library,
            Page::Campaign,
            Page::Settings,
        ] {
            let found = key_table::clashes(&sections(page));
            assert!(found.is_empty(), "{page:?}: {found:#?}");
        }
    }

    /// The sections each page with keys must show, with one known row of each, listed apart
    /// from `page_sections`: a page whose table is lost from the panel fails here.
    #[test]
    fn each_page_with_keys_shows_its_sections() {
        const REQUIRED: &[(Page, &str, &str)] = &[
            (Page::Run, "In a fight", "Next turn"),
            (Page::Screen, "On the DM screen", "Go to tile N"),
            (Page::Screen, "In a tile", "Press quick action N"),
            (Page::Screen, "In Arrange", "Move the tile"),
            (Page::Library, "In the Library list", "Open the entry"),
            (Page::Timeline, "On Timeline", "Choose an event to add"),
            (Page::Timeline, "In event details", "Close event details"),
            (Page::Timeline, "In the event list", "Move up"),
            (
                Page::Library,
                "In the Library",
                "Switch between Read and Source",
            ),
            (Page::Library, "In the Library", "New entry"),
            (
                Page::Sessions,
                "On the Session page",
                "New session or template",
            ),
            (Page::Encounters, "On Encounters", "New encounter or group"),
            (Page::Encounters, "In a roster or group", "Move down"),
            (
                Page::World,
                "On World",
                "New note or add a note to the canvas",
            ),
            (Page::Party, "On Party", "New character"),
            (
                Page::Sessions,
                "On the Session page",
                "Show or hide the session list",
            ),
            (Page::Sessions, "On a row of the plan", "Move up"),
        ];
        for page in [
            Page::Encounters,
            Page::Sessions,
            Page::Timeline,
            Page::World,
            Page::Party,
            Page::Library,
            Page::Campaign,
        ] {
            let all = sections(page);
            if page == Page::Library {
                assert!(!all.iter().any(|s| s.heading == "In a list"));
                assert!(all.iter().any(|s| {
                    s.heading == "In the Library list"
                        && s.lines().any(|(_, words)| {
                            words == "Show available actions and shortcuts, if any"
                        })
                }));
                continue;
            }
            let list = all
                .iter()
                .find(|s| s.heading == "In a list")
                .expect("shared list keys");
            assert_eq!(
                list.lines().map(|(_, text)| text).collect::<Vec<_>>(),
                [
                    "Move in the list",
                    "Open the row",
                    "Show available actions and shortcuts, if any"
                ],
                "{page:?} leaves object commands to the selected row’s menu"
            );
        }
        for (page, heading, action) in REQUIRED {
            let all = sections(*page);
            let section = all.iter().find(|section| section.heading == *heading);
            let Some(section) = section else {
                panic!("{page:?} shows `{heading}`");
            };
            assert!(
                section.lines().any(|(_, words)| words == *action),
                "{page:?} `{heading}` names `{action}`"
            );
            assert_eq!(
                all.get(super::page_sections(*page).len())
                    .map(|section| section.heading),
                Some("On every page"),
                "{page:?} shows the app's keys immediately after its own"
            );
        }
    }
}
