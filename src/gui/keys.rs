//! The app's keys and the one Keys panel (`docs/design-system.md`, Keys).
//!
//! [`APP_KEYS`] and [`PAGE_KEYS`] hold the common and navigation keys. GPUI binds each row's keys
//! to its action ([`bind`]), and the bindings come from the rows only, so an app key cannot exist
//! without its row. A page with keys of its own has its table ([`page_sections`]); the Keys panel
//! ([`panel`]) shows the app's table and the shown page's, so the list cannot be wrong. A test
//! refuses one keystroke in two rows that are live together on a page (`key_table::clashes`).
//!
//! The Keys panel opens from `Keys` beside Settings on every page.
//! F1 opens and closes it, and Escape closes it.
use crate::Page;
use crate::gui::kit::key_table::{self, Bound, Section};
use crate::gui::kit::{self, Chord, KeyRow};
use crate::gui::theme::{Density, S, Type, TypeFace, XS, colors};
use crate::gui::{SplatRoot, pages, places};
use gpui::{
    Action, AnyElement, App, Context, ElementId, IntoElement, ParentElement, Styled, Window,
    actions, div, px,
};

actions!(
    app_keys,
    [
        /// F1: the Keys panel, open or closed.
        ToggleKeys,
        /// Ctrl+Shift+R stops capture without moving the keyboard.
        StopRecording,
        /// Ctrl+Q: close the window through its close path (`SplatRoot::should_close`).
        Quit,
        /// Ctrl+,: Settings.
        OpenSettings,
        /// Ctrl+N: open the New form on a list page.
        NewItem,
        /// Ctrl+E: the Library entry's source.
        EntrySource,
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

const NEW: &[KeyRow<()>] = &[KeyRow::new((), &[Chord::Ctrl("n")], "Open the New form")];
const SOURCE: &[KeyRow<()>] = &[KeyRow::new(
    (),
    &[Chord::Ctrl("e")],
    "Switch between Read and Source",
)];

/// Keep Ctrl+digit and Alt+digit for the DM screen and the run.
const PAGE_KEYS: &[KeyRow<Page>] = &[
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
    PAGE_KEYS
        .iter()
        .find(|row| row.action == page)
        .map(|row| format!("{} ({})", row.words, row.keys()))
}

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = app_keys, no_json)]
pub(super) struct OpenPage(Page);

pub(super) fn open_page(
    root: &mut SplatRoot,
    page: &OpenPage,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if !root.modal_open(window, cx) {
        root.show_page(page.0, cx);
        window.focus(&root.focus, cx);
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
        AppKey::StopRecording => one(Box::new(StopRecording), None),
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
    all.extend(key_table::bindings(
        PAGE_KEYS,
        |page| vec![(Box::new(OpenPage(page)), None)],
        cx,
    ));
    all.extend(key_table::bindings(
        NEW,
        |_| vec![(Box::new(NewItem), Some("SplatRoot"))],
        cx,
    ));
    all.extend(key_table::bindings(
        SOURCE,
        |_| vec![(Box::new(EntrySource), Some("Library"))],
        cx,
    ));
    all.extend(pages::library::bindings(cx));
    all.extend(pages::sessions::bindings(cx));
    all.extend(kit::note_editor::bindings(cx));
    cx.bind_keys(all);
}

/// The shown page's own keys, as the Keys panel shows them: none on a page whose keys are all
/// its parts' (a list's arrows, a field's own keys).
pub(crate) fn page_sections(page: Page) -> Vec<Section> {
    let mut sections = match page {
        Page::Run => pages::run::key_sections(),
        Page::Screen => pages::screen::key_sections(),
        Page::Library => pages::library::key_sections(),
        Page::Sessions => pages::sessions::key_sections(),
        Page::Encounters => vec![Section::in_mode(
            "In a roster or group",
            "a roster or group row has the keyboard",
            kit::key_list::ORDER_KEYS,
        )],
        Page::Timeline => pages::timeline::key_sections(),
        Page::World => vec![Section::in_mode(
            "In the Places tree",
            "the tree has the keyboard",
            kit::key_list::TREE_KEYS,
        )],
        Page::Party => vec![Section::in_mode(
            "In party inventory",
            "the unfiltered inventory has the keyboard",
            kit::key_list::TREE_KEYS,
        )],
        Page::Campaign | Page::Settings => Vec::new(),
    };
    if matches!(page, Page::World | Page::Sessions) {
        sections.push(pages::canvas::key_section());
    }
    if let Some(action) = pages::new_item(page) {
        let new = KeyRow {
            words: action.label,
            ..NEW[0]
        };
        match page {
            Page::Library => sections.push(Section::new("In the Library", &[new, SOURCE[0]])),
            Page::Sessions => sections[0].push(&new),
            Page::Encounters => sections.push(Section::new("On Encounters", &[new])),
            Page::World => sections.push(Section::new("On World", &[new])),
            Page::Timeline => sections.push(Section::new("On Timeline", &[new])),
            Page::Party => sections.push(Section::new("On Party", &[new])),
            _ => unreachable!("each New command needs a page heading"),
        }
    }
    sections
}

pub(super) const NOTES_SETUP: &str = "Open or add a campaign to take notes";

#[cfg(test)]
pub(crate) fn sections(page: Page) -> Vec<Section> {
    panel_sections(Some(page), true)
}

/// Show the page's own keys first, then those of the app.
fn panel_sections(page: Option<Page>, campaign_open: bool) -> Vec<Section> {
    let mut all = page.map(page_sections).unwrap_or_default();
    let mut common = APP_KEYS.to_vec();
    if !campaign_open && let Some(row) = common.iter_mut().find(|row| row.action == AppKey::Notes) {
        row.words = NOTES_SETUP;
    }
    all.push(
        Section::new("On every page", &common)
            .orders(ORDERED)
            .note("With focus in Lookup, Alt+Left and Alt+Right follow Lookup’s own history."),
    );
    all.push(Section::new("Navigation", PAGE_KEYS));
    // An object can have different commands from its neighbour. Its menu shows the
    // actual shortcuts, including disabled commands and their reasons.
    if matches!(
        page,
        Some(
            Page::Encounters
                | Page::Sessions
                | Page::Timeline
                | Page::World
                | Page::Party
                | Page::Campaign
        )
    ) {
        use kit::RowGesture;
        let shared: Vec<_> = kit::ROW_KEYS
            .iter()
            .copied()
            .filter(|row| {
                matches!(
                    row.action,
                    RowGesture::Move | RowGesture::Open | RowGesture::Menu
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
        .note("With no selection, Escape leaves the text in World or Lookup. In a table, Tab moves to the next cell, Shift+Tab goes back and Enter moves down. Ctrl+Alt+Down adds a row below."),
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
        root.copied_system = None;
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
    if root.app.close_state != crate::CloseState::Open {
        return;
    }
    if root.should_close(window, cx) {
        window.remove_window();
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
pub(super) fn step_tab(forward: bool, window: &mut Window, cx: &mut App) {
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

pub(crate) fn stop_recording(
    root: &mut SplatRoot,
    _: &StopRecording,
    _: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.sessions.recording() {
        root.app.sessions.gv_stop_recording(&root.ctx);
        cx.notify();
    }
}

/// Ctrl+,: Settings, as the rail's `Settings` shows it.
pub(crate) fn open_settings(
    root: &mut SplatRoot,
    _: &OpenSettings,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    open_page(root, &OpenPage(Page::Settings), window, cx);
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
    let panel = panel(root, window.viewport_size().width - left, cx);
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

/// Read down the first column and then the second. Keep each group together.
fn panel(root: &SplatRoot, room: gpui::Pixels, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let mut keys = panel_sections(
        root.app.content_page(),
        root.app.campaigns.active_id().is_some(),
    );
    if root.keys_for_note {
        // The menu has focus now. Put the shortcuts for the editor it came from first.
        if let Some(at) = keys
            .iter()
            .position(|section| section.heading == "In a note")
        {
            keys[..=at].rotate_right(1);
        }
    }
    let column = px(520.0);
    let gap = crate::gui::theme::L;
    let wide = room >= px(440.0) * 2.0 + gap * 3.0;
    // Give the longer shortcut descriptions a line of their own before adding
    // a scroll bar just for the last two buttons.
    let column = if wide {
        ((room - gap * 3.0) / 2.0).min(column + gap * 4.0)
    } else {
        column
    };
    let tables = if wide {
        let total = keys.iter().map(|s| s.lines().count() + 1).sum::<usize>();
        let mut left = 0;
        let split = keys
            .iter()
            .enumerate()
            .map(|(at, section)| {
                left += section.lines().count() + 1;
                (left.abs_diff(total - left), at + 1)
            })
            .min()
            .map_or(keys.len(), |(_, at)| at);
        kit::flex_row()
            .items_start()
            .gap(gap)
            .child(key_table::panel(&keys[..split]).w(column))
            .child(key_table::panel(&keys[split..]).w(column))
    } else {
        key_table::panel(&keys).w(column)
    };
    kit::target(
        kit::v_flex()
            .gap(S)
            .p(XS)
            .w(if wide { column * 2.0 + gap } else { column } + XS * 2.0)
            .child(kit::text(Type::Heading, c.text, "Keys"))
            .child(tables)
            .child(report_section(root, "keys-report-problem", cx)),
        "Keys panel",
    )
    .into_any_element()
}

enum Report {
    Issue,
    Copy,
}

/// Opening an issue preserves the DM's clipboard. Only the separate copy action replaces it.
pub(crate) fn report_section(
    root: &SplatRoot,
    id: &'static str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let action = |what| {
        cx.listener(move |root, event: &gpui::ClickEvent, window, cx| {
            // After Tab, a key or the wheel can scroll the button out of view.
            if let gpui::ClickEvent::Keyboard(press) = event
                && let Some(scroll) = kit::menu::layer_scroll(window, cx)
                && !scroll.bounds().contains(&press.bounds.center())
            {
                return;
            }
            match what {
                Report::Issue => {
                    cx.open_url(&issue_page());
                    root.reported = Some(id);
                }
                Report::Copy => {
                    root.copied_system = Some(kit::Copied::write(id, system_words(), window, cx));
                }
            }
            cx.notify();
        })
    };
    let copied = root.copied_system.as_ref().and_then(kit::Copied::owner) == Some(&id);
    let buttons = kit::button::line([
        kit::Button::quiet(id, "Report a problem")
            .density(Density::Read)
            .hint(REPORT_HINT)
            .on_click(action(Report::Issue)),
        kit::Button::quiet(
            ElementId::Name(format!("{id}-copy").into()),
            "Copy system details",
        )
        .copied(copied)
        .density(Density::Read)
        .hint("Copy the Splat version and operating system to the clipboard")
        .on_click(action(Report::Copy)),
    ]);
    let mut section = kit::v_flex().gap(XS).child(buttons);
    if root.reported == Some(id) {
        section = section.child(kit::help(format!(
            "If no browser opened, go to {}",
            issue_page()
        )));
    } else if id == "settings-report-problem" {
        section = section.child(kit::gap(Type::Small.line_px()));
    }
    section.into_any_element()
}

/// What `Report a problem` does.
pub(crate) const REPORT_HINT: &str =
    "Open the issue page in your browser. Splat sends nothing and leaves the clipboard unchanged.";

/// The project's page for a new issue, from the package's `repository`.
pub(crate) fn issue_page() -> String {
    format!(
        "{}/issues/new",
        env!("CARGO_PKG_REPOSITORY").trim_end_matches('/')
    )
}

/// The words `Copy system details` puts on the clipboard.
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
