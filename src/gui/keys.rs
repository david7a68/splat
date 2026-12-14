//! The app's keys and the one Keys panel (`docs/design-system.md`, Keys).
//!
//! [`APP_KEYS`] is the one table of the keys that work on every page. GPUI binds each row's keys
//! to its action ([`bind`]), and the bindings come from the rows only, so an app key cannot exist
//! without its row. A page with keys of its own has its table ([`page_sections`]); the Keys panel
//! ([`panel`]) shows the app's table and the shown page's, so the list cannot be wrong. A test
//! refuses one keystroke in two rows that are live together on a page (`key_table::clashes`).
//!
//! The Keys panel opens from `Keys` beside Settings on every page.
//! F1 opens and closes it, and Escape closes it.
use crate::Page;
use crate::gui::kit::key_table::{self, Bound, Section};
use crate::gui::kit::{self, Chord};
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::gui::{SplatRoot, pages, places};
use gpui::{
    Action, AnyElement, App, ClipboardItem, Context, ElementId, IntoElement, ParentElement, Styled,
    Window, actions, div, px,
};

actions!(
    app_keys,
    [
        /// F1: the Keys panel, open or closed.
        ToggleKeys,
        /// Ctrl+Q: close the window through its close path (`SplatRoot::should_close`).
        Quit,
        /// Ctrl+,: Settings.
        OpenSettings,
        /// F11: full screen, or back.
        FullScreen,
        /// F6: the keyboard to the next pane.
        NextPane,
        /// Shift+F6: the keyboard to the previous pane.
        PreviousPane,
        /// Ctrl+Tab: the next tab of the row that has or heads the keyboard.
        NextTab,
        /// Ctrl+Shift+Tab: the previous tab.
        PreviousTab,
    ]
);

kit::key_table::actions! {
    pub(crate) AppKey, APP_KEYS {
        Keys [Chord::Plain("f1")] => "Show or hide these keys",
        Lookup [Chord::Ctrl("k")] =>
            "Open or focus Lookup. Press again to close the panel. The Lookup tile stays open. \
             In a note, link the selected words",
        Notes [Chord::Ctrl("j")] =>
            "Write under What happened. On other pages, open or close the Notes panel",
        Rolls [Chord::Alt("r")] => "Show or hide recent D&D Beyond rolls",
        Trackers [Chord::Ctrl("t")] => "Open or close Trackers",
        Find [Chord::Ctrl("f")] =>
            "Find in the note or the reader, or go to the page\u{2019}s search",
        Replace [Chord::Ctrl("h")] => "Find and replace in the note you are writing",
        Save [Chord::Ctrl("s")] => "Save the draft you are working on",
        Back [Chord::Alt("left")] =>
            "Go back. In Lookup, follow its own history",
        Forward [Chord::Alt("right")] =>
            "Go forward. In Lookup, follow its own history",
        NextPane [Chord::Plain("f6")] =>
            "Move to the next pane and restore focus",
        PreviousPane [Chord::Shift("f6")] => "Move to the previous pane and restore focus",
        NextTab [Chord::Ctrl("tab")] =>
            "Go to the next tab in this pane",
        PreviousTab [Chord::CtrlShift("tab")] => "Go to the previous tab",
        Escape [Chord::Plain("escape")] =>
            "Close the menu or dialog, then Notes, then the Lookup panel. Then step back on the page",
        Undo [Chord::Ctrl("z")] =>
            "Undo edits in a field or note. Elsewhere, use the latest Undo in the active pane, panel, tile or form",
        Settings [Chord::Ctrl(",")] => "Open Settings",
        FullScreen [Chord::Plain("f11")] => "Full screen, or back to a window",
        Quit [Chord::Ctrl("q")] =>
            "Quit. Splat keeps local drafts and asks first if you could lose work or need to make a choice",
    }
}

/// The keys whose order the app's rows say (`Section::orders`): a page's own row of one is its
/// step in that order. Escape's is `SplatRoot::take_escape`; Ctrl+Z's is `kit::undo_key` (a page
/// that claims the key, the live run, is the place its Undo is pressed).
const ORDERED: &[Chord] = &[
    Chord::Plain("escape"),
    Chord::Ctrl("z"),
    Chord::Ctrl("tab"),
    Chord::CtrlShift("tab"),
];

/// Whether `event` is the app table's `key`, the one place that reads a listener's app key.
pub(crate) fn is(key: AppKey, event: &gpui::KeyDownEvent, cx: &App) -> bool {
    let keys = &event.keystroke;
    let ctrl = keys.modifiers.secondary(cx);
    key_table::find(APP_KEYS, &keys.key, keys.modifiers, ctrl) == Some(key)
}

/// The actions an app key's row binds, each in its key context. Back and Forward are Lookup's
/// while the keyboard is inside it (its deeper context wins), else the window's.
fn bound(key: AppKey) -> Vec<Bound> {
    let one = |action: Box<dyn Action>, context| vec![(action, context)];
    match key {
        AppKey::Keys => one(Box::new(ToggleKeys), None),
        AppKey::Lookup => one(Box::new(super::ToggleLookup), None),
        AppKey::Notes => one(Box::new(super::ToggleNotes), None),
        AppKey::Rolls => one(Box::new(super::ToggleRolls), None),
        AppKey::Trackers => one(Box::new(super::ToggleTrackers), None),
        AppKey::Find => one(Box::new(kit::find::Find), None),
        AppKey::Replace => one(Box::new(kit::find::FindReplace), None),
        AppKey::Save => one(Box::new(super::Save), Some("SplatRoot")),
        AppKey::Back => vec![
            (Box::new(places::Back), Some("SplatRoot")),
            (Box::new(pages::lookup::Back), Some("Lookup")),
        ],
        AppKey::Forward => vec![
            (Box::new(places::Forward), Some("SplatRoot")),
            (Box::new(pages::lookup::Forward), Some("Lookup")),
        ],
        AppKey::NextPane => one(Box::new(NextPane), None),
        AppKey::PreviousPane => one(Box::new(PreviousPane), None),
        AppKey::NextTab => one(Box::new(NextTab), None),
        AppKey::PreviousTab => one(Box::new(PreviousTab), None),
        AppKey::Escape => one(Box::new(super::Dismiss), Some("SplatRoot")),
        // A key listener, not an action (`SplatRoot::undo_key`): a field's own Ctrl+Z binding
        // comes first, and the press needs the key's place.
        AppKey::Undo => Vec::new(),
        AppKey::Settings => one(Box::new(OpenSettings), None),
        AppKey::FullScreen => one(Box::new(FullScreen), None),
        AppKey::Quit => one(Box::new(Quit), None),
    }
}

/// Bind the app's keys and every page table whose rows are GPUI actions. Once, at `init`.
pub(crate) fn bind(cx: &mut App) {
    let mut all = key_table::bindings(APP_KEYS, bound, cx);
    all.extend(pages::library::bindings(cx));
    all.extend(pages::sessions::bindings(cx));
    all.extend(kit::note_editor::bindings(cx));
    cx.bind_keys(all);
}

/// The shown page's own keys, as the Keys panel shows them: none on a page whose keys are all
/// its parts' (a list's arrows, a field's own keys).
pub(crate) fn page_sections(page: Page) -> Vec<Section> {
    match page {
        Page::Run => pages::run::key_sections(),
        Page::Screen => pages::screen::key_sections(),
        Page::Library => pages::library::key_sections(),
        Page::Sessions => pages::sessions::key_sections(),
        Page::Encounters
        | Page::Timeline
        | Page::World
        | Page::Party
        | Page::Campaign
        | Page::Settings => Vec::new(),
    }
}

/// Every section of the Keys panel on `page`: the page's own keys first, where a short window
/// shows them without a scroll, then the app's.
pub(crate) fn sections(page: Page) -> Vec<Section> {
    let mut all = page_sections(page);
    all.push(Section::new("On every page", APP_KEYS).orders(ORDERED));
    // An object can have different commands from its neighbour. Its menu shows the
    // actual shortcuts, including disabled commands and their reasons.
    if matches!(
        page,
        Page::Encounters
            | Page::Sessions
            | Page::Timeline
            | Page::World
            | Page::Party
            | Page::Library
            | Page::Campaign
    ) {
        use kit::RowAction;
        let shared: Vec<_> = kit::ROW_KEYS
            .iter()
            .copied()
            .filter(|row| {
                matches!(
                    row.action,
                    RowAction::Move | RowAction::Open | RowAction::Menu
                )
            })
            .collect();
        all.push(Section::in_mode(
            "In a list",
            "the list has the keyboard",
            &shared,
        ));
    }
    // Only while a tab has the keyboard: a place of its own, as a mode is.
    all.push(Section::in_mode(
        "On a row of tabs",
        "a tab has the keyboard",
        kit::tabs::KEYS,
    ));
    // A find bar's own keys, while it has the keyboard; its `Replace with` field (Ctrl+H, in
    // Write) has its own Enter.
    all.push(Section::in_field(
        "In the find bar",
        "a find bar has the keyboard",
        kit::find::KEYS,
    ));
    all.push(Section::in_field(
        "In Replace with",
        "the find bar’s Replace with field has the keyboard",
        kit::find::REPLACE_KEYS,
    ));
    // A note's own keys, while its words have the keyboard (Write): on every page, as the
    // keys are bound in the editor's own key context (`kit::note_editor::bindings`), and a note
    // editor can be on any page (Lookup, the Notes panel beside Run, a page's own note).
    all.push(
        Section::in_field(
            "In a note",
            "a note’s words have the keyboard",
            kit::note_editor::KEYS,
        )
        .note("In a table, Tab moves to the next cell, Shift+Tab goes back and Enter moves down."),
    );
    all
}

/// The Keys panel's layer.
fn layer_id() -> ElementId {
    ElementId::Name("app-keys".into())
}

/// Whether the Keys panel is open.
pub(crate) fn open(window: &Window, cx: &App) -> bool {
    kit::menu::is_open(&layer_id(), window, cx)
}

/// F1, `Keys` in the rail and `Keys` in Settings: open the Keys panel, or close it. It opens only
/// over the page: under the close prompt, the copy dialog, a dialog or another open layer (a
/// run row's menu that holds a pending choice), nothing opens, and that layer stays as it is.
pub(crate) fn toggle(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if open(window, cx) {
        kit::menu::close_open_popup(window, cx);
    } else if !root.modal_open(window, cx) {
        root.reported = None;
        root.keys_for_note = window
            .context_stack()
            .iter()
            .any(|context| context.contains("NoteEditor"));
        kit::menu::open_for_reading(layer_id(), window, cx);
    }
    cx.notify();
}

/// F1 (`ToggleKeys`).
pub(crate) fn toggle_keys(
    root: &mut SplatRoot,
    _: &ToggleKeys,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    toggle(root, window, cx);
}

/// Ctrl+Q takes the same close path as the window's close button.
pub(crate) fn quit(
    root: &mut SplatRoot,
    _: &Quit,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.confirm_close {
        return;
    }
    if root.should_close(window, cx) {
        root.close_window(window, cx);
    }
}

/// F6 and Shift+F6 (`kit::pane_step`, which waits under any raised layer, the close prompt too).
fn step_pane(
    root: &mut SplatRoot,
    forward: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    kit::pane_step::step(forward, &root.focus, window, cx);
    cx.notify();
}

pub(crate) fn next_pane(
    root: &mut SplatRoot,
    _: &NextPane,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step_pane(root, true, window, cx);
}

/// Ctrl+Tab or Ctrl+Shift+Tab: the row of tabs that has or heads the keyboard steps
/// (`kit::tabs::step`). Over a raised layer, or with no such row, the key goes on: a DM screen
/// tile's own tabs take it then.
fn step_tab(forward: bool, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if kit::layer::raised_drawn(window, cx) || !kit::tabs::step(forward, window, cx) {
        cx.propagate();
    }
}

pub(crate) fn next_tab(
    _: &mut SplatRoot,
    _: &NextTab,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step_tab(true, window, cx);
}

pub(crate) fn previous_tab(
    _: &mut SplatRoot,
    _: &PreviousTab,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step_tab(false, window, cx);
}

pub(crate) fn previous_pane(
    root: &mut SplatRoot,
    _: &PreviousPane,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step_pane(root, false, window, cx);
}

/// Ctrl+,: Settings, as the rail's `Settings` shows it.
pub(crate) fn open_settings(
    root: &mut SplatRoot,
    _: &OpenSettings,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if !root.modal_open(window, cx) {
        root.show_page(Page::Settings, cx);
    }
}

/// F11: full screen, or back to a window.
pub(crate) fn full_screen(
    _: &mut SplatRoot,
    _: &FullScreen,
    window: &mut Window,
    _: &mut Context<SplatRoot>,
) {
    window.toggle_fullscreen();
}

/// The root draws the Keys panel at the rail's top edge, with room to open down the window.
pub(crate) fn layer(
    root: &SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if !open(window, cx) {
        return None;
    }
    let id = layer_id();
    let left = root.rail_width(window, cx);
    let panel = panel(root, cx);
    Some(
        div()
            .absolute()
            .left(left)
            // Inside the window's room (one `S` in from its edges), so the anchor is in view.
            .top(S * 2.0)
            .w(px(0.0))
            .child(kit::menu::layer_for(&id, panel, window, cx))
            .into_any_element(),
    )
}

/// The panel opens for reading. Tab reaches its one action, `Report a problem`.
fn panel(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let mut keys = sections(root.app.page);
    if root.keys_for_note {
        // The menu has focus now. Put the shortcuts for the editor it came from first.
        if let Some(at) = keys
            .iter()
            .position(|section| section.heading == "In a note")
        {
            keys[..=at].rotate_right(1);
        }
    }
    kit::target(
        kit::v_flex()
            .gap(S)
            .p(XS)
            .w(px(520.0))
            .child(kit::text(Type::Heading, c.text, "Keys"))
            .child(report_section(root, "keys-report-problem", cx))
            .child(key_table::panel(&keys)),
        "Keys panel",
    )
    .into_any_element()
}

/// `Report a problem`: the project's issue page in the browser, and the version and system on
/// the clipboard for the DM to paste. Splat sends nothing itself.
/// The button, and under it its result once pressed: what is on the clipboard, and the address
/// to go to when no browser opened (Splat cannot learn whether one did).
pub(crate) fn report_section(
    root: &SplatRoot,
    id: &'static str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let button = kit::Button::quiet(id, "Report a problem")
        .density(Density::Read)
        .line_start()
        .hint(REPORT_HINT)
        .on_click(cx.listener(move |root, event, window, cx| {
            // After Tab, a key or the wheel can scroll the button out of view.
            if let gpui::ClickEvent::Keyboard(press) = event
                && let Some(scroll) = kit::menu::layer_scroll(window, cx)
                && !scroll.bounds().contains(&press.bounds.center())
            {
                return;
            }
            report_problem(cx);
            root.reported = Some(id);
            cx.notify();
        }));
    let mut section = kit::v_flex().gap(XS).child(button);
    if root.reported == Some(id) {
        section = section.child(
            kit::Message::new(
                kit::Tone::Success,
                "The version and system are on the clipboard. Paste them in the issue.",
            )
            .small()
            .detail(kit::help(format!(
                "If no browser opened, go to {}",
                issue_page()
            ))),
        );
    }
    section.into_any_element()
}

/// What `Report a problem` does, in its hint and beside it in Settings.
pub(crate) const REPORT_HINT: &str = "Opens the issue page in your browser and copies the version and system for you to paste. Splat sends nothing itself.";

/// The project's page for a new issue, from the package's `repository`.
pub(crate) fn issue_page() -> String {
    format!(
        "{}/issues/new",
        env!("CARGO_PKG_REPOSITORY").trim_end_matches('/')
    )
}

/// The words `Report a problem` puts on the clipboard: the version and the system.
pub(crate) fn system_words() -> String {
    let session = std::env::var("XDG_SESSION_TYPE")
        .ok()
        .filter(|session| !session.is_empty())
        .map_or(String::new(), |session| format!(", {session}"));
    format!(
        "Splat {}\nSystem: {} {}{session}",
        crate::commands::VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn report_problem(cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(system_words()));
    cx.open_url(&issue_page());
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
            (Page::Run, "On the run", "Next turn"),
            (Page::Screen, "On the DM screen", "Go to tile N"),
            (Page::Screen, "In a tile", "Press quick action N"),
            (Page::Screen, "In Arrange", "Move the tile"),
            (Page::Library, "In the Library list", "Open the entry"),
            (
                Page::Sessions,
                "On the Session page",
                "Show or hide the session list",
            ),
            (
                Page::Sessions,
                "On a row of the plan",
                "Move the row up in the plan",
            ),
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

    #[test]
    fn the_issue_page_is_the_repository_s() {
        let page = super::issue_page();
        assert!(page.starts_with("https://"), "{page}");
        assert!(
            page.ends_with("/issues/new"),
            "the page for a new issue: {page}"
        );
        assert!(super::system_words().starts_with("Splat "));
    }
}
