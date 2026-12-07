//! The app's keys and the one Keys panel (`docs/design-system.md`, Keys).
//!
//! [`APP_KEYS`] is the one table of the keys that work on every page. GPUI binds each row's keys
//! to its action ([`bind`]), and the bindings come from the rows only, so an app key cannot exist
//! without its row. A page with keys of its own has its table ([`page_sections`]); the Keys panel
//! ([`panel`]) shows the app's table and the shown page's, so the list cannot be wrong. A test
//! refuses one keystroke in two rows that are live together on a page (`key_table::clashes`).
//!
//! The Keys panel is a layer from `Keys` at the end of the rail's first row (the app's name), the
//! same place on every page; F1 opens and closes it, and Escape closes it.
use crate::Page;
use crate::gui::kit::key_table::{self, Bound, Section};
use crate::gui::kit::{self, Chord, KeyRow};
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

/// What a key of the app does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppKey {
    Keys,
    Lookup,
    Notes,
    Trackers,
    Find,
    Replace,
    Save,
    Back,
    Forward,
    NextPane,
    PreviousPane,
    NextTab,
    PreviousTab,
    Escape,
    Undo,
    Settings,
    FullScreen,
    Quit,
}

const fn row(action: AppKey, chords: &'static [Chord], words: &'static str) -> KeyRow<AppKey> {
    KeyRow {
        action,
        chords,
        words,
    }
}

/// The keys that work on every page, in the order the Keys panel lists them.
pub(crate) const APP_KEYS: &[KeyRow<AppKey>] = &[
    row(
        AppKey::Keys,
        &[Chord::Plain("f1")],
        "Show or hide these keys",
    ),
    row(
        AppKey::Lookup,
        &[Chord::Ctrl("k")],
        "Open Lookup, or move into it when it is open. In it, Ctrl+K closes it. \
         In a note with words selected, it links them",
    ),
    row(
        AppKey::Notes,
        &[Chord::Ctrl("j")],
        "Open or close this session\u{2019}s notes beside the page",
    ),
    row(
        AppKey::Trackers,
        &[Chord::Ctrl("t")],
        "Open or close Trackers",
    ),
    row(
        AppKey::Find,
        &[Chord::Ctrl("f")],
        "Find in the note or the reader, or go to the page\u{2019}s search",
    ),
    row(
        AppKey::Replace,
        &[Chord::Ctrl("h")],
        "Find and replace in the note you are writing",
    ),
    row(
        AppKey::Save,
        &[Chord::Ctrl("s")],
        "Save the draft you are working on",
    ),
    row(
        AppKey::Back,
        &[Chord::Alt("left")],
        "Back: in Lookup while the keyboard is in it, else to the place before",
    ),
    row(
        AppKey::Forward,
        &[Chord::Alt("right")],
        "Forward: in Lookup while the keyboard is in it, else to the place Back left",
    ),
    row(
        AppKey::NextPane,
        &[Chord::Plain("f6")],
        "The keyboard to the next pane, panel or tile, where it was in it",
    ),
    row(
        AppKey::PreviousPane,
        &[Chord::Shift("f6")],
        "The keyboard to the previous pane, panel or tile",
    ),
    row(
        AppKey::NextTab,
        &[Chord::Ctrl("tab")],
        "The next tab: of the row of tabs where the keyboard is, or over the page it is in",
    ),
    row(
        AppKey::PreviousTab,
        &[Chord::CtrlShift("tab")],
        "The tab before",
    ),
    row(
        AppKey::Escape,
        &[Chord::Plain("escape")],
        "Close the open menu or dialog, then Notes, then Lookup; then the page\u{2019}s own step back",
    ),
    row(
        AppKey::Undo,
        &[Chord::Ctrl("z")],
        "Press the newest Undo of the pane, panel, tile or form where the keyboard is",
    ),
    row(AppKey::Settings, &[Chord::Ctrl(",")], "Open Settings"),
    row(
        AppKey::FullScreen,
        &[Chord::Plain("f11")],
        "Full screen, or back to a window",
    ),
    row(
        AppKey::Quit,
        &[Chord::Ctrl("q")],
        "Quit. Work that is not saved asks first, as the window\u{2019}s close button does",
    ),
];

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
    // A page list's keys (`kit::Keys`: the arrows, Enter, the row's command keys and its
    // menu), only while the list or its search has the keyboard.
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
        all.push(Section::in_mode(
            "In a list",
            "the list has the keyboard",
            kit::ROW_KEYS,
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
    all.push(Section::in_field(
        "In a note",
        "a note’s words have the keyboard",
        kit::note_editor::KEYS,
    ));
    all.push(Section::new("On every page", APP_KEYS).orders(ORDERED));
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
        kit::menu::open_popup(layer_id(), window, cx);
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

/// Ctrl+Q: the window's close path, as its close button takes it: work that is not saved opens
/// the close prompt; else the window closes, and with it the app.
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

/// The Keys panel's layer while it is open: drawn by the root at the rail's top edge, beside
/// `Keys`, so its room is the window and not the rail's narrow column. It opens downward from there.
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

/// The Keys panel: `Report a problem`, then the shown page's keys and the app's. The button is
/// the panel's one Tab stop, and the keyboard goes to it as the panel opens (`kit::menu`'s first
/// stop), so it stands at the top: the panel opens at its top, with the page's own keys in view,
/// however long the list is. A list taller than the panel scrolls by key (`kit::menu`'s popover
/// keys: Down, Up, Page Down, Page Up, Home and End).
fn panel(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    kit::target(
        div()
            .flex()
            .flex_col()
            .gap(S)
            .p(XS)
            .w(px(520.0))
            .child(kit::text(Type::Heading, c.text, "Keys"))
            .child(report_section(root, "keys-report-problem", cx))
            .child(key_table::panel(&sections(root.app.page))),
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
        .on_click(cx.listener(move |root, _, _, cx| {
            report_problem(cx);
            root.reported = Some(id);
            cx.notify();
        }));
    let mut section = div().flex().flex_col().gap(XS).child(button);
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
                all.last().map(|section| section.heading),
                Some("On every page"),
                "{page:?} ends with the app's keys"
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
