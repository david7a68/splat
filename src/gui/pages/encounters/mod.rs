//! The Encounters page: the list, and the editor of an encounter or a group.

use crate::gui::theme::{S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div,
};
use kit::reveal::Align;
use splat_encounters_ui::encounters::{Encounters, NarrowPane, Roster, RosterFault};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use uuid::Uuid;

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
    /// The search for a replacement: its words, whether it takes all rows, and its page.
    replacing: HashMap<String, (String, bool, usize)>,
    /// The highlighted row of a picker, by the picker's identity.
    choice: Option<(ElementId, usize)>,
    reveal_choice: Cell<bool>,
    /// The row form to scroll into view.
    reveal: Option<String>,
    /// The field of a form that takes the keyboard: the row and the name of its typed words.
    focus: Option<(String, &'static str)>,
    /// The side field that `Other…` opened.
    other_side: Option<String>,
    focus_other_side: Cell<bool>,
    editor: Option<Uuid>,
    roster_scroll: gpui::ScrollHandle,
    finder: finder::State,
    pub(crate) list: list::State,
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
    if page.group.is_some() {
        let in_plan = root.app.page == crate::Page::Sessions && root.app.sessions.gv_form_open();
        return (!in_plan || group_owns_save(root)).then_some(SaveTarget::Group);
    }
    page.draft.as_ref()?;
    let creature = page.creature_form().is_some() && page.creature_disk().is_none();
    let shown = creature && (!narrow(root) || page.pane == NarrowPane::Add);
    let forms = [
        (SaveTarget::Encounter, page.encounter_dirty()),
        (SaveTarget::Creature, page.creature_dirty()),
    ];
    focus.owner(forms.into_iter().take(1 + usize::from(shown)))
}

pub(super) fn group_owns_save(root: &SplatRoot) -> bool {
    root.pages.save.in_form(SaveTarget::Group)
}

fn save(root: &mut SplatRoot, target: SaveTarget) {
    let page = &mut root.app.encounters;
    match target {
        SaveTarget::Creature if !page.creature_dirty() => {}
        SaveTarget::Creature => page.save_creature(),
        _ if !page.encounter_dirty() => {}
        SaveTarget::Encounter => _ = page.save_draft(),
        SaveTarget::Group => _ = page.save_group(),
    }
}

pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    if let Some(target) = save_target(root) {
        save(root, target);
    }
}

pub(crate) fn poll(root: &mut SplatRoot, _: &mut Window, _: &mut Context<SplatRoot>) {
    let (page, state) = (&root.app.encounters, &mut root.pages.encounters);
    let open = page.draft.as_ref().map(|draft| draft.id);
    let open = open.or_else(|| page.group.as_ref().map(|group| group.id));
    if state.editor != open {
        let list = std::mem::take(&mut state.list);
        let room = Rc::clone(&state.room);
        *state = State {
            room,
            list,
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
    } else if page.draft.is_some() {
        editor::render(root, Roster::Encounter, window, cx)
    } else if page.editor_open() {
        editor::render(root, Roster::Group, window, cx)
    } else {
        list::render(root, window, cx)
    };
    let frame = div().key_context("Encounters").size_full().child(body);
    frame.into_any_element()
}

pub(crate) fn render_group_in_plan(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut context = super::save::scope(SaveTarget::Group);
    context.add("Encounters");
    div()
        .key_context(context)
        .size_full()
        .child(editor::render(root, Roster::Group, window, cx))
        .into_any_element()
}

pub(super) fn new_item(root: &mut SplatRoot) {
    let page = &mut root.app.encounters;
    if page.editor_open() || page.new_blocked().is_some() {
        return;
    }
    if root.app.encounter_section == crate::EncounterSection::Groups {
        page.new_group();
    } else {
        page.new_encounter();
    }
}

// Parts that the views share.

fn name_id(name: impl Into<SharedString>) -> ElementId {
    ElementId::Name(name.into())
}

/// `kit::clicked` for a closure that several controls call.
fn press(
    cx: &Context<SplatRoot>,
    act: impl Fn(&mut SplatRoot) + 'static,
) -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)> {
    Box::new(kit::clicked(cx, act))
}

fn small_icon(glyph: &'static str, color: gpui::Hsla) -> Div {
    kit::icon(glyph, Type::Small, color)
}

fn narrow(root: &SplatRoot) -> bool {
    let room = root.pages.encounters.room.get();
    room.is_some_and(|room| room < editor::NARROW)
}

fn results(
    id: &'static str,
    scope: &kit::UndoScope,
    root: &SplatRoot,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    let page = &root.app.encounters;
    let world: fn(&mut SplatRoot) -> &mut Encounters = |root| &mut root.app.encounters;
    let files = page.acts.newest_first();
    let files = files.filter(|act| act.object != splat_encounters_ui::encounters::SAVED);
    let mut lines = kit::acts(id, scope, files, cx, world, |page| &mut page.acts);
    if page.editor_open() || page.group.is_some() {
        let rows = page.row_acts.newest_first();
        let rows = kit::acts("row-acts", scope, rows, cx, world, |page| {
            &mut page.row_acts
        });
        lines.splice(0..0, rows);
    }
    lines
}

fn row_menu(id: impl Into<ElementId>, name: &str, items: Vec<kit::MenuItem>) -> Div {
    let id: ElementId = id.into();
    let button = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "button".into());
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
    count: usize,
    first: bool,
    pick: impl Fn(&mut SplatRoot, Option<usize>) + 'static,
    cx: &mut Context<SplatRoot>,
) -> kit::TextField {
    let owner = id.clone();
    let keys = cx.listener(move |root, event: &gpui::KeyDownEvent, _, cx| {
        if count == 0 || event.keystroke.modifiers.modified() {
            return;
        }
        let at = active_choice(root, &owner, count, first);
        let next = match (event.keystroke.key.as_str(), at) {
            ("down", None) => 0,
            ("down", Some(at)) => (at + 1).min(count - 1),
            ("up", Some(at)) => at.saturating_sub(1),
            _ => return,
        };
        root.pages.encounters.choice = Some((owner.clone(), next));
        root.pages.encounters.reveal_choice.set(true);
        cx.stop_propagation();
        cx.notify();
    });
    field.list_keys(keys).on_enter(kit::on_act(cx, move |root| {
        pick(root, active_choice(root, &id, count, first));
    }))
}

fn active_choice(root: &SplatRoot, id: &ElementId, count: usize, first: bool) -> Option<usize> {
    let chosen = root.pages.encounters.choice.as_ref();
    let chosen = chosen.filter(|(owner, at)| owner == id && *at < count);
    chosen
        .map(|(_, at)| *at)
        .or((first && count > 0).then_some(0))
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
        .children(status.then(|| small_icon(icons::RUN, colors().muted).mr(XS)))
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
                message.after(show).after(edit).into_any_element()
            }
            None => message.into_any_element(),
        }
    };
    rows.iter().enumerate().map(line).collect()
}
