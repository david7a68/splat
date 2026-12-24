//! The app's keys and the Keys panel. GPUI binds each row's keys to its action, so a key without a
//! row cannot exist.
use super::{Dismiss, LookUpSelection, Save, ToggleLookup, live_rolls};
use crate::gui::kit::key_table::{self, Bound, Section, bindings};
use crate::gui::kit::{self, Chord, KeyRow, RowAction};
use crate::gui::theme::{Density, L, S, Type, XS, colors};
use crate::gui::{SplatRoot, Surface, pages, places};
use crate::{CloseState, Page};
use gpui::{
    AnyElement, App, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, actions, div, px,
};

actions!(app_keys, [NewItem, EntrySource]);

/// A key of the app that no other part of the window takes.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = app_keys, no_json)]
pub(super) struct Press(pub AppKey);

kit::key_table::actions! {
    pub(crate) AppKey, APP_KEYS {
        Keys [Chord::Plain("f1"), Chord::Ctrl("/")] => "Show or hide these keys",
        Lookup [Chord::Ctrl("k")] =>
            "Search in Lookup, from every place. Escape closes the panel. \
             In a note, link selected words or change a link",
        QuickOpen [Chord::Ctrl("p"), Chord::Ctrl("o")] => "Search in Lookup, also from a note",
        LookUpSelection [Chord::CtrlShift("k")] => "Look up the selected words",
        Notes [Chord::Ctrl("j")] =>
            "Open or close Notes. On the DM screen, write in the What happened tile, and press again to go back. On Session, go to What happened. Alt+Left goes back",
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
            "Go to the next tab in this pane, or on the page",
        PreviousTab [Chord::CtrlShift("tab")] => "Go to the previous tab",
        Escape [Chord::Plain("escape")] =>
            "Close the menu or dialog. Leave the active edit before closing a side panel",
        ClosePanel [Chord::Ctrl("w")] => "Close the open side panel",
        Reload [Chord::Plain("f5")] => "Read the files from disk again",
        Undo [Chord::Ctrl("z")] => "Undo typing, a fight step or the last action",
        Redo [Chord::CtrlShift("z")] => "Redo the last step taken back",
        Settings [Chord::Ctrl(",")] => "Open Settings",
        FullScreen [Chord::Plain("f11")] => "Enter or leave full screen",
        Quit [Chord::Ctrl("q")] =>
            "Quit. Splat keeps local drafts and asks first if you could lose work or need to make a choice",
    }
}

const NEW: KeyRow<()> = KeyRow::new((), &[kit::new_key::CHORD], "Press New");
const RENAME: KeyRow<()> = KeyRow::new((), &[Chord::Plain("f2")], "Rename the open item");
const SOURCE: KeyRow<()> = KeyRow::new((), &[Chord::Ctrl("e")], "Switch between Read and Markdown");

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
    Chord::CtrlShift("z"),
    Chord::Ctrl("tab"),
    Chord::CtrlShift("tab"),
];

pub(crate) fn is(key: AppKey, event: &gpui::KeyDownEvent, cx: &App) -> bool {
    let keys = &event.keystroke;
    let ctrl = keys.modifiers.secondary(cx);
    key_table::find(APP_KEYS, &keys.key, keys.modifiers, ctrl) == Some(key)
}

/// F2. A list takes it first, for the row with its ring.
pub(super) fn renames(event: &gpui::KeyDownEvent, cx: &App) -> bool {
    let keys = &event.keystroke;
    let ctrl = keys.modifiers.secondary(cx);
    key_table::find(&[RENAME], &keys.key, keys.modifiers, ctrl).is_some()
}

/// Lookup's deeper context wins for Back and Forward while the keyboard is inside it. A key
/// listener (`SplatRoot::undo_key`) takes Undo, because a field's own Ctrl+Z comes first.
fn bound(key: AppKey) -> Vec<Bound> {
    let (root, lookup) = (Some("SplatRoot"), Some("Lookup"));
    match key {
        AppKey::Undo | AppKey::Redo => Vec::new(),
        AppKey::Back => vec![
            (Box::new(places::Back), root),
            (Box::new(pages::lookup::Back), lookup),
        ],
        AppKey::Forward => vec![
            (Box::new(places::Forward), root),
            (Box::new(pages::lookup::Forward), lookup),
        ],
        AppKey::Save => vec![(Box::new(Save), root)],
        AppKey::Escape => vec![(Box::new(Dismiss), root)],
        AppKey::Lookup => vec![(Box::new(ToggleLookup), None)],
        AppKey::LookUpSelection => vec![(Box::new(LookUpSelection), None)],
        AppKey::Find => vec![(Box::new(kit::find::Find), None)],
        AppKey::Replace => vec![(Box::new(kit::find::FindReplace), None)],
        AppKey::Settings => vec![(Box::new(OpenPage(Page::Settings)), None)],
        _ => vec![(Box::new(Press(key)), None)],
    }
}

pub(crate) fn bind(cx: &mut App) {
    let new = |_| -> Vec<Bound> { vec![(Box::new(NewItem), Some("SplatRoot"))] };
    let source = |_| -> Vec<Bound> { vec![(Box::new(EntrySource), Some("Library"))] };
    let page = |page| -> Vec<Bound> { vec![(Box::new(OpenPage(page)), None)] };
    let mut all = bindings(APP_KEYS, bound, cx);
    all.extend(bindings(PAGE_KEYS, page, cx));
    all.extend(bindings(&[NEW], new, cx));
    all.extend(bindings(&[SOURCE], source, cx));
    all.extend(pages::library::bindings(cx));
    all.extend(pages::sessions::bindings(cx));
    all.extend(kit::note_editor::bindings(cx));
    cx.bind_keys(all);
}

/// `new` is what Ctrl+N does on the page, if it does something.
fn page_sections(page: Page, new: Option<SharedString>) -> Vec<Section> {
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
    let mut own = match page {
        Page::Screen | Page::Sessions => sections.remove(0),
        Page::Library => Section::new("In the Library", &[SOURCE]),
        page => Section::new::<()>(format!("On {}", page.name()), &[]),
    };
    if let Some(words) = new {
        own.push_words(&NEW, words);
    }
    match page {
        Page::World => own.push_words(&RENAME, "Rename the open note or the row"),
        Page::Sessions => own.push_words(&RENAME, "Rename the open session or the row"),
        _ => {}
    }
    if own.lines().next().is_some() {
        sections.insert(0, own);
    }
    sections
}

pub(super) const NOTES_SETUP: &str = "Open or add a campaign to take notes";

#[cfg(test)]
pub(crate) fn sections(page: Page) -> Vec<Section> {
    panel_sections(Some(page), Some("New".into()), true)
}

fn panel_sections(
    page: Option<Page>,
    new: Option<SharedString>,
    campaign_open: bool,
) -> Vec<Section> {
    let mut common = APP_KEYS.to_vec();
    if !campaign_open && let Some(row) = common.iter_mut().find(|row| row.action == AppKey::Notes) {
        row.words = NOTES_SETUP;
    }
    let own = page.map(|page| page_sections(page, new));
    let mut all = own.unwrap_or_default();
    all.push(
        Section::new("On every page", &common)
            .orders(ORDERED)
            .note("With focus in Lookup, Alt+Left and Alt+Right follow Lookup’s own history."),
    );
    all.push(Section::new("Navigation", PAGE_KEYS));
    let no_list = [Page::Run, Page::Screen, Page::Library, Page::Settings];
    if page.is_some_and(|page| !no_list.contains(&page)) {
        let shared = [RowAction::Move, RowAction::Open, RowAction::Menu];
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
        .note("With no selection, Escape leaves the text in World or Lookup. In a table, Tab goes to the next cell, Shift+Tab goes back and Enter goes down. In the last cell or row they add a row. Enter in an empty last row takes it away and goes on below the table."),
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
        root.copied = None;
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

/// With the keyboard on the page and off its tabs, the key steps the first row of tabs of the page.
fn step_page_tab(root: &SplatRoot, forward: bool, window: &mut Window, cx: &mut App) {
    let on_page = root.app.page != Page::Screen && root.focus.contains_focused(window, cx);
    if !on_page || kit::layer::raised_drawn(window, cx) {
        return step_tab(forward, window, cx);
    }
    if !kit::tabs::step(forward, window, cx)
        && !kit::tabs::step_first(&root.focus, forward, window, cx)
    {
        cx.propagate();
    }
}

pub(super) fn step_pane(forward: bool, home: &FocusHandle, window: &mut Window, cx: &mut App) {
    kit::pane_step::step(forward, home, window, cx);
    window.refresh();
}

fn press(root: &mut SplatRoot, key: AppKey, window: &mut Window, cx: &mut Context<SplatRoot>) {
    match key {
        AppKey::Keys => toggle(root, window, cx),
        AppKey::Notes => root.notes_key(window, cx),
        AppKey::QuickOpen => root.lookup_key(window, cx),
        AppKey::ClosePanel => root.close_panel_key(window, cx),
        AppKey::Reload if !root.modal_open(window, cx) => {
            pages::settings::reload(root);
            root.undo.notice = pages::settings::reload_notice(root);
            cx.notify();
        }
        AppKey::Rolls => live_rolls::toggle(root, false, window, cx),
        AppKey::Trackers => root.trackers_key(window, cx),
        AppKey::StopRecording if root.app.sessions.recording() => {
            root.app.sessions.stop_recording(&root.ctx);
            cx.notify();
        }
        AppKey::StopRecording => {
            let app = &root.app;
            let needs = match app.campaigns.active_campaign() {
                None => Some("Open a campaign first.".into()),
                Some(_) if app.sessions.gv_none_yet() && !app.sessions.folder_missing() => {
                    Some("Make a session first. Then choose Record on the Session page.".into())
                }
                Some(_) => app.sessions.record_blocked(&app.processing),
            };
            let needs = needs.unwrap_or("To start, choose Record on the Session page.".into());
            root.undo.notice = Some(format!("Nothing is recording. {needs}"));
            cx.notify();
        }
        AppKey::NextPane => step_pane(true, &root.focus, window, cx),
        AppKey::PreviousPane => step_pane(false, &root.focus, window, cx),
        AppKey::NextTab => step_page_tab(root, true, window, cx),
        AppKey::PreviousTab => step_page_tab(root, false, window, cx),
        AppKey::FullScreen => window.toggle_fullscreen(),
        AppKey::Quit
            if root.app.close_state == CloseState::Open && root.should_close(window, cx) =>
        {
            window.remove_window();
        }
        _ => {}
    }
}

pub(super) fn listeners(surface: Surface, cx: &mut Context<SplatRoot>) -> Surface {
    surface
        .on_action(cx.listener(|root, &Press(key), window, cx| press(root, key, window, cx)))
        .on_action(cx.listener(|root, &OpenPage(page), window, cx| {
            if !root.modal_open(window, cx) {
                let page = root.asked(page);
                root.show_page(page, cx);
                window.focus(&root.focus, cx);
            }
        }))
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
    let new = kit::new_key::words(window, cx);
    let panel = panel(root, new, window.viewport_size().width - left, cx);
    let id = PANEL.into();
    let layer = kit::menu::layer_for(&id, panel, window, cx);
    let origin = div().absolute().left(left).top(S * 2.0).w(px(0.0));
    Some(origin.child(layer).into_any_element())
}

fn panel(
    root: &SplatRoot,
    new: Option<SharedString>,
    room: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let campaign = root.app.campaigns.active_id().is_some();
    let mut keys = panel_sections(root.app.content_page(), new, campaign);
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
    let report = kit::Button::quiet(id, "Report a problem")
        .density(Density::Read)
        .hint(REPORT_HINT)
        .on_click(|_, _, cx| cx.open_url(&issue_page()));
    let owner = format!("{id}-copy");
    let copied = root.copied.as_ref().and_then(kit::Copied::owner) == Some(&owner);
    let copy = kit::Button::quiet(owner.clone(), "Copy system details")
        .copied(copied)
        .density(Density::Read)
        .hint("Copy the Splat version and operating system to the clipboard")
        .on_click(cx.listener(move |root, _, window, cx| {
            let owner = owner.clone();
            root.copied = Some(kit::Copied::write(owner, system_words(), window, cx));
            cx.notify();
        }));
    let words = format!("If no browser opened, go to {}", issue_page());
    kit::v_flex()
        .gap(XS)
        .child(kit::button::line([report, copy]))
        .child(kit::help(words))
        .into_any_element()
}

pub(crate) const REPORT_HINT: &str =
    "Open the issue page in your browser. Splat sends nothing and leaves the clipboard unchanged.";

pub(crate) fn issue_page() -> String {
    let repository = env!("CARGO_PKG_REPOSITORY").trim_end_matches('/');
    format!("{repository}/issues/new")
}

pub(crate) fn system_words() -> String {
    use std::env::consts::{ARCH, OS};
    let version = crate::commands::VERSION;
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    format!("Splat {version}\nSystem: {OS} {ARCH} {session}")
        .trim_end()
        .to_owned()
}
#[cfg(test)]
mod tests {
    use super::{key_table, sections};
    use crate::Page;

    #[test]
    fn each_page_shows_its_keys_and_none_twice() {
        let own = |page| match page {
            Page::Run => ["In a fight"].as_slice(),
            Page::Screen => &["On the DM screen", "In a tile", "In Arrange"],
            Page::Library => &["In the Library list", "In the Library"],
            Page::Timeline => &["On Timeline", "In event details", "In the event list"],
            Page::Sessions => &["On the Session page", "On a row of Events", "In a list"],
            Page::Encounters => &["On Encounters", "In a roster or group", "In a list"],
            Page::World => &["On World", "In a list"],
            Page::Party => &["On Party", "In a list"],
            Page::Campaign => &["In a list"],
            Page::Settings => &[],
        };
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
            let all = sections(page);
            let found = key_table::clashes(&all);
            assert!(found.is_empty(), "{page:?}: {found:#?}");
            for heading in own(page) {
                let shown = all.iter().any(|section| section.heading == *heading);
                assert!(shown, "{page:?} shows {heading}");
            }
        }
    }
}
