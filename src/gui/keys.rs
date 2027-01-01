//! The app's keys and the Keys panel. GPUI binds each row's keys to its action, so a key without a
//! row cannot exist.
use super::{Dismiss, LookUpSelection, Save, ToggleLookup, live_rolls};
use crate::gui::kit::key_table::{self, Bound, Section, bindings};
use crate::gui::kit::{self, Chord, KeyRow, RowAction};
use crate::gui::theme::{Density, L, M, Type, XS, colors};
use crate::gui::{SplatRoot, Surface, pages, places};
use crate::text_size::TextSize;
use crate::{CloseState, Page};
use gpui::{
    AnyElement, App, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, actions, div, prelude::FluentBuilder as _, px,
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
            "Search in Lookup",
        QuickOpen [Chord::Ctrl("p"), Chord::Ctrl("o")] => "Search in Lookup, also from a note",
        LookUpSelection [Chord::CtrlShift("k")] => "Look up the selected words",
        Notes [Chord::Ctrl("j")] =>
            "Open or close Notes",
        StopRecording [Chord::CtrlShift("r")] => "Stop recording without leaving this page",
        Rolls [Chord::Alt("r")] => "Show or hide recent D&D Beyond rolls",
        Trackers [Chord::Ctrl("t")] => "Open or close Trackers",
        Find [Chord::Ctrl("f")] =>
            "Find in the note or the reader, or go to the page\u{2019}s search",
        Replace [Chord::Ctrl("h")] => "Find and replace in the note you are writing",
        Save [Chord::Ctrl("s")] => "Save the draft you are working on",
        Back [Chord::Alt("left")] => "Go back",
        Forward [Chord::Alt("right")] => "Go forward",
        NextPane [Chord::Plain("f6")] => "Go to the next pane, where the keyboard was",
        PreviousPane [Chord::Shift("f6")] => "Go to the previous pane",
        NextTab [Chord::Ctrl("tab")] => "Go to the next tab in this pane, or on the page",
        PreviousTab [Chord::CtrlShift("tab")] => "Go to the previous tab",
        Escape [key_table::ESCAPE] =>
            "Close the menu, the dialog or the panel, or go back to the list. A field that you write in comes first",
        ClosePanel [Chord::Ctrl("w")] => "Close the open side panel",
        Reload [Chord::Plain("f5")] => "Read the files from disk again",
        Undo [key_table::UNDO] => "Undo typing, a fight step or the last action",
        Redo [key_table::REDO] => "Redo the last step taken back",
        Settings [Chord::Ctrl(",")] => "Open Settings",
        LargerText [Chord::Ctrl("="), Chord::Ctrl("+")] => "Make the text larger or zoom in on a canvas",
        SmallerText [Chord::Ctrl("-")] => "Make the text smaller or zoom out on a canvas",
        UsualText [Chord::Ctrl("0")] =>
            "Restore text size or canvas zoom to 100%. In a note, make the line plain text",
        FullScreen [Chord::Plain("f11")] => "Enter or leave full screen",
        Quit [Chord::Ctrl("q")] =>
            "Quit. Splat keeps your drafts, and asks first if you could lose work",
    }
}

/// The keys that a DM presses each session. The panel shows them first.
const EVERYDAY: &[AppKey] = &[
    AppKey::Lookup,
    AppKey::Notes,
    AppKey::Trackers,
    AppKey::Find,
    AppKey::Save,
    AppKey::Undo,
    AppKey::Back,
    AppKey::Escape,
    AppKey::Keys,
];
const NEW: KeyRow<()> = KeyRow::new((), &[kit::new_key::CHORD], "Press New");
const RENAME: KeyRow<()> = KeyRow::new((), &[Chord::Plain("f2")], "Rename the open item");
const SOURCE: KeyRow<()> = KeyRow::new(
    (),
    &[Chord::Ctrl("e")],
    "Switch between reading and editing",
);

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
    key_table::ESCAPE,
    key_table::UNDO,
    key_table::REDO,
    Chord::Ctrl("tab"),
    Chord::CtrlShift("tab"),
];

pub(crate) fn is(key: AppKey, event: &gpui::KeyDownEvent, cx: &App) -> bool {
    app_key(&event.keystroke, cx) == Some(key)
}

fn app_key(keys: &gpui::Keystroke, cx: &App) -> Option<AppKey> {
    let ctrl = keys.modifiers.secondary(cx);
    key_table::find(APP_KEYS, &keys.key, keys.modifiers, ctrl)
}

/// The first down can move focus to a field before GPUI sees the next one.
pub(super) fn hold_panel_toggle(key: &gpui::Keystroke, window: &Window, cx: &mut App) {
    if key.modifiers.modified()
        && matches!(app_key(key, cx), Some(AppKey::Notes | AppKey::Trackers))
    {
        key_table::hold(&key.key, window, cx);
    }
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
        sections.extend(pages::canvas::key_sections());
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
        Page::Library => own.push_words(&RENAME, "Rename the open entry or the row"),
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
    let shown = shown(Some(page), Some("New".into()), true, &Panel::default());
    [shown.open, shown.own, shown.closed].concat()
}

/// What the panel shows open: the everyday keys, this page's and the pages. Then the groups that
/// stay closed until the DM opens one.
struct Shown {
    open: Vec<Section>,
    own: Vec<Section>,
    closed: Vec<Section>,
}

/// A note with the keyboard puts its keys first.
fn shown(
    page: Option<Page>,
    new: Option<SharedString>,
    campaign_open: bool,
    panel: &Panel,
) -> Shown {
    let mut common = APP_KEYS.to_vec();
    if let Some(row) = common.iter_mut().find(|row| row.action == AppKey::Notes) {
        row.words = match page {
            _ if !campaign_open => NOTES_SETUP,
            Some(Page::Sessions) => "Write in What happened of the current session",
            Some(Page::Screen) => {
                "Write in the What happened tile, or go back from it. With no such tile, open or close Notes"
            }
            _ => row.words,
        };
    }
    let (everyday, rest): (Vec<_>, Vec<_>) = common
        .into_iter()
        .partition(|row| EVERYDAY.contains(&row.action));
    let open = vec![
        Section::new("Everyday keys", &everyday).orders(ORDERED),
        Section::new("Go to a page", PAGE_KEYS),
    ];
    let mut own = page
        .map(|page| page_sections(page, new))
        .unwrap_or_default();
    let no_list = [Page::Run, Page::Screen, Page::Library, Page::Settings];
    if page.is_some_and(|page| !no_list.contains(&page)) {
        let heading = match page {
            Some(Page::Campaign) => "In a list on the Packages tab",
            _ => "In a list",
        };
        let mut list = Section::in_mode::<RowAction>(heading, "the list has the keyboard", &[]);
        // The DM can ask before moving to a list. Warn about the immediate save then too.
        let actions = match (&panel.row, page) {
            ((None, None), Some(Page::Campaign)) => (
                Some("Open a row. In review, tick or untick a change.".into()),
                Some("Save an entry choice now. On other rows, do what Enter does.".into()),
            ),
            _ => panel.row.clone(),
        };
        for row in kit::ROW_KEYS {
            match (row.action, &actions) {
                (RowAction::Open, (enter, Some(space))) => {
                    let (first, second) = row.chords.split_at(1);
                    let enter = enter.clone().unwrap_or_else(|| row.words.into());
                    for (chords, words) in [(first, enter), (second, space.clone())] {
                        let row = KeyRow { chords, ..*row };
                        list.push_words(&row, words);
                    }
                }
                (RowAction::Open, (Some(words), None)) => list.push_words(row, words.clone()),
                (RowAction::Move | RowAction::Open | RowAction::Menu, _) => list.push(row),
                _ => {}
            }
        }
        own.push(list);
    }
    let note = Section::in_field("In a note", "a note’s words have the keyboard", kit::note_editor::KEYS)
        .note("With no selection, Escape leaves the text in World or Lookup. In a table, Tab goes to the next cell, Shift+Tab goes back and Enter goes down. In the last cell or row they add a row. Enter in an empty last row takes it away and goes on below the table.");
    let mut closed = vec![
        Section::new("On every page", &rest)
            .orders(ORDERED)
            .note("With focus in Lookup, Alt+Left and Alt+Right follow Lookup’s own history."),
        Section::in_mode(
            "On a row of tabs",
            "a tab has the keyboard",
            kit::tabs::KEYS,
        )
        // A tab that has a name takes F2 before the page does.
        .orders(RENAME.chords),
        Section::in_field(
            "In the find bar",
            "a find bar has the keyboard",
            kit::find::KEYS,
        ),
        Section::in_field(
            "In Replace with",
            "the find bar’s Replace with field has the keyboard",
            kit::find::REPLACE_KEYS,
        ),
    ];
    if panel.in_note {
        own.insert(0, note);
    } else {
        closed.insert(1, note);
    }
    Shown { open, own, closed }
}

/// The Keys panel from its opening to its close.
#[derive(Default)]
pub(crate) struct Panel {
    filter: String,
    /// The groups that the DM opened.
    open: Vec<SharedString>,
    in_note: bool,
    row: (Option<SharedString>, Option<SharedString>),
    /// The filter takes the keyboard in the first frame.
    focus: bool,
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
        root.reported = None;
        root.keys = Panel {
            in_note: kit::field::in_context("NoteEditor", window),
            row: kit::key_list::action_words(window),
            focus: true,
            ..Panel::default()
        };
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

pub(super) fn nothing_recording(needs: &str) -> String {
    format!("Nothing is recording. {needs}")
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
                Some(_) => app.sessions.record_blocked(&app.processing),
            };
            let needs = needs.unwrap_or("To start, choose Record on the Session page.".into());
            root.undo.notice = Some(nothing_recording(&needs));
            cx.notify();
        }
        AppKey::NextPane => step_pane(true, &root.focus, window, cx),
        AppKey::PreviousPane => step_pane(false, &root.focus, window, cx),
        AppKey::NextTab => step_page_tab(root, true, window, cx),
        AppKey::PreviousTab => step_page_tab(root, false, window, cx),
        // A canvas that shows takes these keys for its own zoom.
        AppKey::LargerText | AppKey::SmallerText | AppKey::UsualText
            if pages::canvas::takes_zoom_keys(root, window, cx) =>
        {
            cx.propagate();
        }
        // A binding runs before a key listener, and the note's own Ctrl+0 is a listener.
        AppKey::UsualText if kit::note_editor::takes_level_keys(window) => cx.propagate(),
        AppKey::LargerText => set_text_size(root, root.app.text_size.step(true), cx),
        AppKey::SmallerText => set_text_size(root, root.app.text_size.step(false), cx),
        AppKey::UsualText => set_text_size(root, Default::default(), cx),
        AppKey::FullScreen => window.toggle_fullscreen(),
        AppKey::Quit
            if root.app.close_state == CloseState::Open && root.should_close(window, cx) =>
        {
            window.remove_window();
        }
        _ => {}
    }
}

fn set_text_size(root: &mut SplatRoot, size: TextSize, cx: &mut Context<SplatRoot>) {
    root.app.text_size = size;
    cx.notify();
}

pub(super) fn listeners(surface: Surface, cx: &mut Context<SplatRoot>) -> Surface {
    surface
        .on_action(cx.listener(|root, &Press(key), window, cx| press(root, key, window, cx)))
        .on_action(cx.listener(|root, &OpenPage(page), window, cx| {
            if open(window, cx) {
                kit::menu::close_open_popup(window, cx);
            }
            if !root.modal_open(window, cx) {
                let page = root.asked(page);
                root.show_page(page, cx);
                window.focus(&root.focus, cx);
            }
        }))
}

pub(crate) fn layer(
    root: &mut SplatRoot,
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
    // The layer adds its own gap, and then covers the buttons of the page's header.
    let origin = div().absolute().left(left).top(XS).w(px(0.0));
    Some(origin.child(layer).into_any_element())
}

fn panel(
    root: &mut SplatRoot,
    new: Option<SharedString>,
    room: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let campaign = root.app.campaigns.active_id().is_some();
    let Shown { open, own, closed } = shown(root.app.content_page(), new, campaign, &root.keys);
    let filter = kit::TextField::search_for(
        "keys-filter",
        root.keys.filter.clone(),
        "Find a key",
        "Find a key by its name or what it does…",
        cx,
        |root: &mut SplatRoot, words| root.keys.filter = words.to_owned(),
    )
    .clearable("keys-filter-clear", "Clear key search")
    .focus(std::mem::take(&mut root.keys.focus));
    let wide = room >= px(440.0) * 2.0 + L * 4.0;
    let column = if wide {
        ((room - L * 4.0) / 2.0).min(px(520.0) + L * 4.0)
    } else {
        px(520.0)
    };
    let width = if wide { column * 2.0 + L } else { column };
    let tables = if root.keys.filter.trim().is_empty() {
        let closed = closed.iter().map(|section| {
            let heading = section.heading.clone();
            let shown = root.keys.open.contains(&heading);
            let id = SharedString::from(format!("keys-{heading}"));
            kit::QuietSection::new(id, heading.clone())
                .open(shown)
                .on_toggle(kit::on_edit(
                    cx,
                    move |root: &mut SplatRoot, open: &bool| {
                        root.keys.open.retain(|other| *other != heading);
                        root.keys.open.extend(open.then(|| heading.clone()));
                    },
                ))
                .when(shown, |group| group.child(key_table::rows(section)))
        });
        let closed = kit::v_flex().gap(XS).children(closed);
        // The page's own keys stand beside the everyday ones, or right under them.
        if wide {
            let (everyday, pages) = open.split_at(1);
            let second = [pages, own.as_slice()].concat();
            let (first, second) = match own.is_empty() {
                true => (everyday.to_vec(), second),
                false => (open.clone(), own),
            };
            let first = kit::v_flex()
                .gap(M)
                .child(key_table::panel(&first))
                .child(closed);
            let row = kit::flex_row().items_start().gap(L);
            row.child(first.w(column))
                .child(key_table::panel(&second).w(column))
        } else {
            let mut order = own;
            order.splice(0..0, open[..1].iter().cloned());
            order.extend(open[1..].iter().cloned());
            let column = key_table::panel(&order);
            kit::v_flex().gap(M).child(column).child(closed)
        }
    } else {
        let found = [own, open, closed].concat();
        let found = found
            .iter()
            .filter_map(|section| section.having(&root.keys.filter));
        let found: Vec<_> = found.collect();
        let none = found
            .is_empty()
            .then(|| kit::help("No key has these words."));
        key_table::panel(&found).w(column).children(none)
    };
    let title = kit::text(Type::Title, colors().text, "Keys").flex_none();
    let head = kit::h_flex()
        .gap(L)
        .child(title)
        .child(div().flex_1().min_w_0().max_w(px(400.0)).child(filter));
    let panel = kit::v_flex()
        .gap(M)
        .p(M)
        .w(width + M * 2.0)
        .child(head)
        .child(tables)
        .child(report_section(root, "keys-report-problem", cx));
    kit::target(panel, "Keys panel").into_any_element()
}

/// Report a problem, and separately the system details, which replace the clipboard. A browser that
/// does not open gives no error, so the press shows the address.
pub(crate) fn report_section(
    root: &SplatRoot,
    id: &'static str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let report = kit::Button::quiet(id, "Report a problem")
        .density(Density::Read)
        .hint(REPORT_HINT)
        .on_click(cx.listener(move |root, _, _, cx| {
            cx.open_url(&issue_page());
            root.reported = Some(id);
            root.reveal_report.set(true);
            cx.notify();
        }));
    let copy = |part: &str, label: &'static str, hint: &'static str, words: fn() -> String| {
        let owner = format!("{id}-{part}");
        let copied = root.copied.as_ref().and_then(kit::Copied::owner) == Some(&owner);
        kit::Button::quiet(owner.clone(), label)
            .copied(copied)
            .density(Density::Read)
            .hint(hint)
            .on_click(cx.listener(move |root, _, window, cx| {
                let owner = owner.clone();
                root.copied = Some(kit::Copied::write(owner, words(), window, cx));
                cx.notify();
            }))
    };
    let system = copy(
        "copy",
        "Copy system details",
        "Copy the Splat version and operating system to the clipboard",
        system_words,
    );
    let asked = (root.reported == Some(id)).then(|| {
        let address = copy(
            "address",
            "Copy address",
            "Copy the address of the issue page to the clipboard",
            issue_page,
        );
        kit::v_flex()
            .child(kit::help(format!(
                "If no browser opened, go to {}",
                issue_page()
            )))
            .child(kit::button::line([address]))
            .children(
                root.reveal_report
                    .take()
                    .then(|| kit::reveal::reveal(kit::reveal::Align::Least)),
            )
    });
    kit::v_flex()
        .gap(XS)
        .child(kit::button::line([report, system]))
        .children(asked)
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
            Page::Campaign => &["In a list on the Packages tab"],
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
