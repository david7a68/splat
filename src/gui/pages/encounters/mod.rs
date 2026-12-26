//! The Encounters page: the list, and the editor of an encounter or a group.

use crate::gui::theme::{M, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div,
};
use kit::reveal::Align;
use splat_encounters_ui::encounters::{Encounters, NarrowPane, ROLL, Roster, RosterFault};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use uuid::Uuid;

pub(crate) mod add_to;
mod creature;
mod details;
mod editor;
mod finder;
mod list;
mod loot;
mod row;
pub(crate) mod settings;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use editor::{lookup_width, work_limit};
pub(super) use loot::reward;

#[derive(Default)]
pub struct State {
    /// The width of the editor, as the last frame measured it.
    room: Rc<Cell<Option<Pixels>>>,
    notes: HashMap<Uuid, kit::NoteHandle>,
    pub(crate) loot: HashMap<String, loot::State>,
    replacing: HashMap<String, row::Replacing>,
    /// The highlighted row of a picker, by the picker's identity.
    choice: Option<(ElementId, String)>,
    reveal_choice: Cell<bool>,
    /// The row form to scroll into view.
    reveal: Option<String>,
    /// The row of the last add, the number of that add, and the strength of the row's tint.
    marked: Option<(String, u32)>,
    tint: f32,
    /// The field of a form that takes the keyboard: the row and the name of its typed words.
    focus: Option<(String, &'static str)>,
    /// The side field that `Other…` opened.
    other_side: Option<String>,
    focus_other_side: Cell<bool>,
    editor: Option<Uuid>,
    /// The result of Save in this editor, if Save issued one.
    saved: Option<crate::design::ResultOrder>,
    roster_scroll: gpui::ScrollHandle,
    finder: finder::State,
    pub(crate) list: list::State,
    add_to: add_to::State,
}

/// The forms of this page that Ctrl+S can save.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SaveTarget {
    Encounter,
    Creature,
    Group,
}

impl super::save::Form for SaveTarget {
    fn key(&self) -> SharedString {
        match self {
            Self::Encounter => "encounter",
            Self::Creature => "creature",
            Self::Group => "group",
        }
        .into()
    }
}

fn save_target(root: &SplatRoot) -> Option<SaveTarget> {
    let (focus, page) = (&root.pages.save, &root.app.encounters);
    if !focus.on_page() {
        return None;
    }
    if page.open.group.is_some() {
        return Some(SaveTarget::Group);
    }
    page.open.draft.as_ref()?;
    let creature = page.creature_form().is_some() && page.creature_disk().is_none();
    let shown = creature && (!narrow(root) || page.pane == NarrowPane::Add);
    let forms = [
        (SaveTarget::Encounter, page.encounter_dirty()),
        (SaveTarget::Creature, page.creature_dirty()),
    ];
    focus.owner(forms.into_iter().take(1 + usize::from(shown)))
}

fn save(root: &mut SplatRoot, target: SaveTarget) {
    let page = &mut root.app.encounters;
    match target {
        SaveTarget::Creature if !page.creature_dirty() => {}
        SaveTarget::Creature => page.save_creature(),
        _ if !page.encounter_dirty() => {}
        SaveTarget::Encounter | SaveTarget::Group => {
            let newest = |page: &Encounters| page.acts.newest_first().next().map(|act| act.id);
            let before = newest(page);
            if page.save()
                && let Some(save) = newest(page).filter(|id| Some(*id) != before)
            {
                root.pages.encounters.saved = Some(save);
            }
        }
    }
}

pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    if let Some(target) = save_target(root) {
        save(root, target);
    }
}

pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    add_to::poll(root);
    let (page, state) = (&root.app.encounters, &mut root.pages.encounters);
    let open = page.open.id();
    if state.editor != open {
        // Its Undo stays in Recent actions. Other results can belong to the editor that opens.
        if let Some(save) = state.saved {
            kit::results::end(save, window, cx);
        }
        let list = std::mem::take(&mut state.list);
        let add_to = std::mem::take(&mut state.add_to);
        let room = Rc::clone(&state.room);
        *state = State {
            room,
            list,
            add_to,
            editor: open,
            ..State::default()
        };
        root.ctx.set(editor::PARTY_OPEN, false);
    }
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let page = &root.app.encounters;
    let body = if root.app.campaigns.active_campaign().is_none() {
        div().into_any_element()
    } else if page.open.draft.is_some() {
        editor::render(root, Roster::Encounter, window, cx)
    } else if page.editor_open() {
        editor::render(root, Roster::Group, window, cx)
    } else {
        list::render(root, window, cx)
    };
    let frame = div().key_context("Encounters").size_full().child(body);
    frame.into_any_element()
}

pub(super) fn new_item(root: &mut SplatRoot) {
    let page = &mut root.app.encounters;
    if page.new_blocked().is_some() {
        return;
    }
    // An open editor gives way to a new one of its kind. Its unsaved words wait as a draft.
    let group = match page.editor_open() {
        true => page.open.group.is_some(),
        false => root.app.encounter_section == crate::EncounterSection::Groups,
    };
    if group {
        page.new_group();
    } else {
        page.new_encounter();
    }
}

// Parts that the views share.

fn name_id(name: impl Into<SharedString>) -> ElementId {
    ElementId::Name(name.into())
}

type Clicked = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>;

/// `kit::clicked` for a closure that several controls call.
fn press(cx: &Context<SplatRoot>, act: impl Fn(&mut SplatRoot) + 'static) -> Clicked {
    Box::new(kit::clicked(cx, act))
}

/// `kit::clicked` for one act of the app.
fn app_act<T>(
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut crate::Splat) -> T + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    kit::clicked(cx, move |root: &mut SplatRoot| {
        act(&mut root.app);
    })
}

/// `app_act` for one act of the model.
fn page_act<T>(
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut Encounters) -> T + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    app_act(cx, move |app| act(&mut app.encounters))
}

/// `kit::on_edit` for one edit of the model.
fn page_edit<V: ?Sized, T>(
    cx: &Context<SplatRoot>,
    edit: impl Fn(&mut Encounters, &V) -> T + 'static,
) -> impl Fn(&V, &mut Window, &mut gpui::App) + 'static {
    kit::on_edit(cx, move |root: &mut SplatRoot, value: &V| {
        edit(&mut root.app.encounters, value);
    })
}

/// `page_edit` for the row, or the draft, with this key.
fn on_row<V: ?Sized, T>(
    key: &str,
    cx: &Context<SplatRoot>,
    edit: impl Fn(&mut Encounters, &str, &V) -> T + 'static,
) -> impl Fn(&V, &mut Window, &mut gpui::App) + 'static {
    let key = key.to_owned();
    page_edit(cx, move |page, value: &V| edit(page, &key, value))
}

fn narrow(root: &SplatRoot) -> bool {
    let room = root.pages.encounters.room.get();
    room.is_some_and(|room| room < editor::NARROW)
}

fn results(id: &'static str, root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    if let Some(words) = root.app.encounters.copy.take() {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(words));
    }
    let root = &*root;
    let page = &root.app.encounters;
    let world: fn(&mut SplatRoot) -> &mut Encounters = |root| &mut root.app.encounters;
    let files = page
        .acts
        .newest_first()
        .filter(|act| !add_to::reader_owns(root, act.id));
    let mut lines = kit::acts(id, files, cx, world, |page| &mut page.acts);
    if page.editor_open() || page.open.group.is_some() {
        let rows = page.row_results();
        let rows = kit::acts("row-acts", rows, cx, world, |page| &mut page.open.row_acts);
        lines.splice(0..0, rows);
    }
    lines.extend(kit::acts(
        "encounter-plans",
        plan_act(&root.app),
        cx,
        |root: &mut SplatRoot| &mut root.app.sessions,
        |sessions| &mut sessions.acts,
    ));
    lines
}

/// The result of a plan act that the page shows. The editor shows only that of its encounter.
pub(crate) fn plan_act(
    app: &crate::Splat,
) -> Option<&crate::design::acts::Act<crate::sessions::page::Sessions>> {
    let page = &app.encounters;
    match &page.open.draft {
        Some(draft) => app.sessions.planned_act_of(draft.id),
        None if page.open.group.is_some() => None,
        None => app.sessions.planned_act(),
    }
}

fn row_menu_button(id: ElementId) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id), "button".into())
}

fn row_menu(id: impl Into<ElementId>, name: &str, items: Vec<kit::MenuItem>) -> Div {
    let id: ElementId = id.into();
    let button = row_menu_button(id.clone());
    let menu = items.into_iter().fold(
        kit::MenuButton::more(id, button, name),
        kit::MenuButton::item,
    );
    div().flex_none().child(menu)
}

/// The arrow keys and Enter of a search field with its results under it. `first`: Enter takes
/// the first result without an arrow key.
fn picker_keys(
    field: kit::TextField,
    id: ElementId,
    rows: Vec<String>,
    first: bool,
    pick: impl Fn(&mut SplatRoot, Option<usize>) + 'static,
    cx: &mut Context<SplatRoot>,
) -> kit::TextField {
    let rows = Rc::new(rows);
    let (owner, all) = (id.clone(), rows.clone());
    let keys = cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
        if all.is_empty() || event.keystroke.modifiers.modified() {
            return;
        }
        let at = active_choice(root, &owner, &all, first);
        let next = match (event.keystroke.key.as_str(), at) {
            ("down", None) => 0,
            ("down", Some(at)) => (at + 1).min(all.len() - 1),
            ("up", Some(at)) => at.saturating_sub(1),
            _ => return,
        };
        root.pages.encounters.choice = Some((owner.clone(), all[next].clone()));
        root.pages.encounters.reveal_choice.set(true);
        cx.stop_propagation();
        cx.notify();
    });
    let field = field.list_keys(keys);
    field.on_enter(kit::on_act(cx, move |root| {
        let at = active_choice(root, &id, &rows, first);
        let chosen = root.pages.encounters.choice.take();
        // The chosen row can go with an outside change: Enter then takes no other row.
        if at.is_some() || chosen.is_none_or(|(owner, _)| owner != id) {
            pick(root, at);
        }
    }))
}

fn active_choice(root: &SplatRoot, id: &ElementId, rows: &[String], first: bool) -> Option<usize> {
    match &root.pages.encounters.choice {
        Some((owner, chosen)) if owner == id => rows.iter().position(|row| row == chosen),
        _ => (first && !rows.is_empty()).then_some(0),
    }
}

/// Scroll to the row that an arrow key made active.
fn choice_mark(root: &SplatRoot, active: bool) -> Option<impl IntoElement> {
    (active && root.pages.encounters.reveal_choice.take())
        .then(|| kit::reveal::reveal(Align::Least))
}

fn section_title(label: impl Into<SharedString>) -> Div {
    kit::h_flex()
        .min_h(crate::gui::theme::Density::Read.control())
        .child(kit::text(Type::Section, colors().text, label))
}

fn heading(label: &str, count: usize, cost: impl IntoElement) -> Div {
    let count = crate::design::grouped_number(count);
    let title = section_title(label.to_owned()).gap(S).child(kit::text(
        Type::Numeral,
        colors().muted,
        count,
    ));
    kit::wrapping_row()
        .items_center()
        .justify_between()
        .gap_x(S)
        .child(title)
        .child(cost)
}

fn detail_line(detail: &str, status: bool) -> Div {
    let words = kit::secondary_text(detail.replace(" · ", "\u{a0}· "));
    kit::flex_row()
        .items_start()
        .min_w_0()
        .children(status.then(|| kit::icon(icons::RUN, Type::Small, colors().muted).mr(XS)))
        .child(words.flex_1().min_w_0())
}

/// The table rows that Splat could not read, with a link to their file after the last one.
pub(super) fn unread_rows(
    id: &str,
    rows: &[RosterFault],
    file: Option<&(std::path::PathBuf, String)>,
) -> Vec<AnyElement> {
    let line = |(at, row): (usize, &RosterFault)| {
        let message = kit::Message::new(kit::Tone::Error, row.words()).small();
        match file.filter(|_| at + 1 == rows.len()) {
            Some((root, path)) => {
                use kit::file::OpenFile::{Edit, Show};
                let file = root.join(path);
                let show = Show(file.clone()).footer_link(name_id(format!("{id}-show-{at}")), path);
                let edit = Edit(file).footer_link(name_id(format!("{id}-unread-{at}")), path);
                message
                    .after(kit::wrapping_row().gap_x(M).child(edit).child(show))
                    .into_any_element()
            }
            None => message.into_any_element(),
        }
    };
    rows.iter().enumerate().map(line).collect()
}
