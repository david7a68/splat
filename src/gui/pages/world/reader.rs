//! The note reader of the World page and of Lookup.
mod choices;
mod connections;
pub(super) mod images;
mod note;
mod relationships;
mod sections;
mod suggestions;
pub(super) mod values;
pub(in crate::gui::pages) mod visits;

use super::{SplatRoot, act, on_key};
use crate::design::{OVERWRITE_DRAFT, RELOAD_DRAFT, SaveWord};
use crate::gui::kit::WithTooltip as _;
use crate::gui::pages::encounters::add_to;
use crate::gui::pages::party;
use crate::gui::pages::reader::entry::{self, EntryText, EntryView, Source};
use crate::gui::pages::screen::placement;
use crate::gui::{icons, kit, kit::key_list::Place as Order, theme};
use crate::lookup::card::Destination;
use crate::lookup::{ContentIndex, Item};
use crate::persistence::Campaign;
use crate::world::files::Note;
use crate::world::reader::LogView;
use crate::world::texts::{Place, TextState, TextView};
use crate::world::{InlineField, Nav, Passage, Reader, edit, stories};
pub(crate) use choices::{creation_place, new_place_choices, place_choices};
pub(super) use connections::{CONNECTIONS_WIDTH, connections, connections_width};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*,
    px,
};
pub(crate) use note::pinned_note;
use splat_content_ui::note_editor::FreshLine;
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Snapshot};
use std::sync::Arc;
use uuid::Uuid;
pub(crate) use values::{lost as lost_value, plain as plain_values};

pub(crate) const SUMMARY_LINE: FreshLine = FreshLine {
    at: 0,
    before: "",
    then: "\n\n",
};

/// The reader keeps its note even while another pane covers it.
pub(super) fn draft_note(root: &SplatRoot, campaign: Uuid) -> Option<Uuid> {
    let page = &root.app.world_page;
    let reader = &page.reader;
    let id = reader.showing()?;
    let draft = reader.unsaved(id)
        || root.pages.world.threads.has_draft(campaign, id)
        || page.has_answer_text(Some(id));
    draft.then_some(id)
}

/// Runs an act on the reader while it still shows the note `id`, then goes where the act leads.
fn on_note<E: ?Sized + 'static>(
    cx: &mut Context<SplatRoot>,
    host: Host,
    id: Uuid,
    f: impl Fn(&mut Reader, &ContentIndex) + 'static,
) -> super::Handler<E> {
    act(cx, move |root, _, index, _, _| {
        let reader = host.reader(root);
        if reader.showing() == Some(id) {
            f(reader, index);
            host.settle(root, index);
        }
    })
}

fn go(to: Uuid) -> impl Fn(&mut Reader, &ContentIndex) {
    move |reader, index| reader.nav = index.position(to).and_then(|at| reader.go(at, None))
}

fn go_excerpt(
    to: Uuid,
    line: crate::world::lines::SourceLine,
) -> impl Fn(&mut Reader, &ContentIndex) {
    move |reader, index| {
        if let Some(at) = index.position(to) {
            reader.show_passage(Some(to), Some(Passage::Excerpt(line, None)));
            reader.nav = Some(Nav::Item(at));
        }
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    campaign: &Campaign,
    index: &Arc<ContentIndex>,
    at: usize,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let item = &index.items[at];
    let id = item.entry.id;
    root.app.world_page.reader.open_item(item);
    let passage = root.app.world_page.passage();
    let jump = &mut root.pages.world.jump;
    (jump.campaign, jump.passage) = (Some(campaign.id), passage);
    let (scroll, page) = (jump.scroll(id), &mut root.app.world_page);
    if let Some(y) = page.resume_scroll(id) {
        scroll.set_offset(gpui::point(px(0.), px(y)));
    }
    if let Some(left) = page.follow_scroll(id, scroll.offset().y.into()) {
        root.ctx.request_repaint_after(left);
    }
    let choices = link_choices(root, Host::World, index, cx);
    let mut footer = Vec::from_iter(choices);
    footer.extend(super::footer::page_acts(root, Some(id), cx));
    footer.extend(super::super::trackers::history::results(root, id, cx));
    let (body, stopped, _) = render_reader(root, Host::World, at, index, campaign, window, cx);
    footer.splice(0..0, stopped.message);
    let jump = &mut root.pages.world.jump;
    let pane = kit::Pane::new(("world-reader", id.as_u128() as u64))
        .scroll(&jump.scroll(id))
        .foot(theme::L)
        .find(&jump.find, "Find in note")
        .reads(index.reader_title(item).to_owned())
        .messages(footer)
        .compared(stopped.compared)
        .child(body);
    let open = session_open(root, Host::World, item, cx);
    open.into_iter()
        .fold(pane, kit::Pane::header)
        .note_column()
        .into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Host {
    World,
    Lookup,
}

impl Host {
    pub(crate) fn id(self, id: impl Into<gpui::ElementId>) -> gpui::ElementId {
        use gpui::ElementId::{Name, NamedChild, NamedInteger};
        match (self, id.into()) {
            (Host::World, id) => id,
            (Host::Lookup, Name(name)) => Name(format!("lookup-{name}").into()),
            (Host::Lookup, NamedInteger(name, n)) => {
                NamedInteger(format!("lookup-{name}").into(), n)
            }
            (Host::Lookup, id) => NamedChild(Arc::new(id), "lookup".into()),
        }
    }

    fn adds(self) -> add_to::From {
        match self {
            Host::World => add_to::From::World,
            Host::Lookup => add_to::From::Lookup,
        }
    }

    pub(crate) fn reader(self, root: &mut SplatRoot) -> &mut Reader {
        match self {
            Host::World => &mut root.app.world_page.reader,
            Host::Lookup => &mut root.app.lookup.reader,
        }
    }

    pub(crate) fn take_nav(self, root: &mut SplatRoot, nav: Nav, index: &ContentIndex) {
        match self {
            Host::World => {
                let page = &mut root.app.world_page;
                let follow = match nav {
                    Nav::Item(_) => true,
                    Nav::Show(id) => page.at.note != Some(id),
                    Nav::Missing(_) => false,
                };
                page.take_nav(nav, index);
                if follow {
                    root.pages.world.jump.resume_text = page.at.note;
                }
            }
            Host::Lookup => root.app.lookup.follow_nav(nav),
        }
    }

    /// Goes where the last act of the reader leads.
    pub(crate) fn settle(self, root: &mut SplatRoot, index: &ContentIndex) {
        if let Some(nav) = self.reader(root).nav.take() {
            self.take_nav(root, nav, index);
        }
    }

    pub(crate) fn go(self, root: &mut SplatRoot, index: &ContentIndex, page: usize) {
        self.take_nav(root, Nav::Item(page), index);
    }

    pub(crate) fn place(self) -> Place {
        match self {
            Host::World => Place::World,
            Host::Lookup => Place::Lookup,
        }
    }

    fn field_context(self) -> &'static str {
        match self {
            Host::World => "WorldStatus",
            Host::Lookup => "LookupStatus",
        }
    }

    fn focused_field(self, window: &Window) -> Option<InlineField> {
        let contexts = window.context_stack();
        let mut keys = contexts
            .iter()
            .filter_map(|context| context.get(self.field_context()));
        keys.find_map(|key| InlineField::of_key(key))
    }

    /// Where the keyboard waits in the pane while no control there has it.
    fn rest(self, root: &SplatRoot) -> gpui::FocusHandle {
        let panel = root.pages.lookup.panel_focus.as_ref();
        let panel = panel.filter(|_| self == Host::Lookup);
        panel.unwrap_or(&root.focus).clone()
    }

    pub(crate) fn jump(self, root: &mut SplatRoot) -> &mut Jump {
        match self {
            Host::World => &mut root.pages.world.jump,
            Host::Lookup => &mut root.pages.lookup.jump,
        }
    }
}

/// The campaign, the note and the visit that a place in the reader belongs to.
type Reading = (Option<Uuid>, Uuid, u64);

/// Where the reader of one host is, and what it goes to.
#[derive(Default)]
pub(crate) struct Jump {
    pub(crate) resume_text: Option<Uuid>,
    picture: crate::gui::links::ImageImport<images::Target>,
    comparing: bool,
    connections: Option<connections::Connections>,
    campaign: Option<Uuid>,
    visits: Vec<(Reading, Visit)>,
    pub(super) passage: u64,
    destination: Option<(Reading, Target)>,
    pub(crate) asked: kit::markdown::PaneJump<Uuid>,
    pub(crate) find: kit::FindHandle,
    log: Option<gpui::FocusHandle>,
    text: Option<gpui::FocusHandle>,
    editors: visits::Visits<(Uuid, Uuid, u64)>,
}

/// A passage to show: asked for, waited for in the drawn headings, or not found in this text.
enum Target {
    Asked(Passage),
    Drawing(BodyRevision, String),
    Missing(BodyRevision, String),
}

#[derive(Default)]
struct Visit {
    scroll: gpui::ScrollHandle,
    groups: std::collections::HashMap<(bool, String), bool>,
    /// How many rows show in each list that the DM asked more of.
    more: std::collections::HashMap<String, usize>,
    target: Option<Passage>,
}

pub(in crate::gui::pages) fn recent<K: Eq, V>(
    items: &mut Vec<(K, V)>,
    key: K,
    limit: usize,
    new: impl FnOnce() -> V,
) -> &mut V {
    let value = match items.iter().rposition(|(k, _)| *k == key) {
        Some(at) => items.remove(at).1,
        None => {
            if items.len() == limit {
                items.remove(0);
            }
            new()
        }
    };
    &mut items.push_mut((key, value)).1
}

fn focus_of(slot: &mut Option<gpui::FocusHandle>, cx: &mut gpui::App) -> gpui::FocusHandle {
    slot.get_or_insert_with(|| cx.focus_handle()).clone()
}

impl Jump {
    fn visit(&mut self, id: Uuid) -> &mut Visit {
        let key = (self.campaign, id, self.passage);
        let limit = crate::places::KEPT + 1;
        recent(&mut self.visits, key, limit, Default::default)
    }

    pub(crate) fn scroll(&mut self, id: Uuid) -> gpui::ScrollHandle {
        self.visit(id).scroll.clone()
    }

    pub(crate) fn shows_editor(
        &self,
        campaign: Uuid,
        note: Uuid,
        visit: u64,
        editor: &kit::NoteHandle,
    ) -> bool {
        self.editors
            .current()
            .is_some_and(|(key, shown)| *key == (campaign, note, visit) && shown == editor)
    }

    #[cfg(test)]
    pub(crate) fn editor(&self, campaign: Uuid, id: Uuid) -> kit::NoteHandle {
        let (key, handle) = self.editors.current().expect("reader has a note");
        assert_eq!(*key, (campaign, id, self.passage));
        handle.clone()
    }

    pub(crate) fn writing(&self, window: &Window, cx: &gpui::App) -> Option<(Uuid, Uuid)> {
        let (&(campaign, id, _), handle) = self.editors.current()?;
        handle.focused(window, cx).then_some((campaign, id))
    }
}

/// What has the keyboard in the reader of a note.
enum Keyboard {
    /// A value of the note, or the message of that value.
    Field(InlineField),
    /// The text of the note, in this campaign.
    Text(Uuid, Uuid),
    /// Another field with its own Escape, such as the Log line.
    Own,
    /// No edit, but a form is open around it.
    Form,
    /// No edit and no form, but a link to several notes shows its choices.
    Choice,
}

/// The one answer for Escape and Ctrl+S: the edit in the pane that has the keyboard.
fn keyboard(root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> Option<(Host, Keyboard)> {
    use super::super::lookup;
    let (host, note) = if lookup::has_keyboard(root, window, cx) {
        (Host::Lookup, lookup::reading(root)?)
    } else if root.focus.contains_focused(window, cx) {
        (Host::World, super::reading(root)?)
    } else {
        return None;
    };
    let text = host.jump(root).writing(window, cx);
    let reader = host.reader(root);
    let edit = if let Some((campaign, note)) = text {
        Keyboard::Text(campaign, note)
    } else if let Some(field) = host.focused_field(window) {
        Keyboard::Field(field)
    } else if kit::field::has_own_escape(window) {
        Keyboard::Own
    } else if reader.form || reader.picker.is_some() || reader.ends_editing() {
        Keyboard::Form
    } else if reader.many.is_some() {
        Keyboard::Choice
    } else {
        return None;
    };
    (reader.showing() == Some(note)).then_some((host, edit))
}

/// Escape in the reader with the keyboard, before the page and the side panels: the edit ends,
/// then the form around it. `Some(false)` leaves the key to the edit itself.
pub(crate) fn escape_key(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Option<bool> {
    let (host, edit) = keyboard(root, window, cx)?;
    let reader = host.reader(root);
    match edit {
        Keyboard::Text(..) | Keyboard::Own => return Some(false),
        Keyboard::Field(field) => {
            reader.leave_field(field);
            kit::pane_step::leave(&host.rest(root), window, cx);
        }
        // The choices of a link came last, so they close before the form.
        Keyboard::Form | Keyboard::Choice => {
            if reader.many.take().is_none() {
                reader.escape();
            } else {
                kit::pane_step::leave(&host.rest(root), window, cx);
            }
        }
    }
    settle_shown(root, host);
    Some(true)
}

/// Ctrl+S on the same edit as Escape.
pub(crate) fn save_key(root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    let Some((host, edit)) = keyboard(root, window, cx) else {
        return false;
    };
    match edit {
        Keyboard::Text(campaign, note) => root.app.world_notes.save_now(campaign, note),
        Keyboard::Own | Keyboard::Choice => return false,
        Keyboard::Field(field) => host.reader(root).finish_field(field),
        Keyboard::Form => host.reader(root).save_values(),
    }
    settle_shown(root, host);
    true
}

fn settle_shown(root: &mut SplatRoot, host: Host) {
    if let Some((_, index)) = super::world(root) {
        host.settle(root, &index);
    }
}

/// After each draw: saves the fields that the keyboard left.
pub(crate) fn end_draw(root: &mut SplatRoot, window: &Window) {
    let pressed = root.ctx.get(crate::gui::PRESSED).is_some();
    let ends = [Host::World, Host::Lookup].map(|host| host.reader(root).end_draw(pressed));
    if ends.contains(&true) {
        kit::refresh_next_frame(window);
    }
}

pub(crate) fn lookup_save_key(root: &mut SplatRoot, window: &Window) -> bool {
    let lookup = &mut root.app.lookup;
    let here = lookup.drawn()
        && lookup.generated_on_screen()
        && super::super::lookup::panel::generated_focused(window);
    if here {
        lookup.save_generated(&mut root.app.world_page.files);
    }
    here
}

pub(crate) fn ask_link_heading(root: &mut SplatRoot, host: Host, id: Uuid) {
    if host == Host::Lookup {
        let jump = &mut root.pages.lookup.jump;
        jump.campaign = root.app.campaigns.active_id();
        jump.passage = root.app.lookup.here.seen.passage;
    }
    let passage = &mut host.reader(root).passage;
    if let Some((_, target)) = passage.take_if(|(to, _)| to.is_none_or(|to| to == id)) {
        let jump = host.jump(root);
        let scroll = jump.scroll(id);
        let heading = target.heading().map(str::to_owned);
        jump.asked.ask(id, id, heading, &scroll);
        jump.visit(id).target = Some(target.clone());
        let visit = (jump.campaign, id, jump.passage);
        jump.destination = Some((visit, Target::Asked(target)));
    }
}

pub(crate) fn link_choices(
    root: &mut SplatRoot,
    host: Host,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let many = host.reader(root).many.as_ref()?;
    let choice = many.id;
    let words = (!many.words.is_empty()).then(|| many.words.clone());
    let words = words.map(|words| kit::text(theme::Type::Strong, theme::colors().text, words));
    let choices = many.positions.iter().map(|&position| {
        let item = &index.items[position];
        let generation = index.generation();
        let label = if item.owner.is_empty() || item.is_world_note() {
            item.entry.path.clone()
        } else {
            format!("{} · {}", item.owner, item.entry.path)
        };
        let to = Some(index.object_at(position, many.heading.clone()));
        kit::Link::object(host.id(("world-many", position)), label, to)
            .wrap()
            .on_click(kit::clicked(cx, move |root| {
                if let Some(index) = root.app.lookup.index()
                    && index.generation() == generation
                    && let Some(nav) = host.reader(root).choose_many(&index, choice, position)
                {
                    host.take_nav(root, nav, &index);
                    if host == Host::Lookup {
                        super::super::screen::chose_link(root, choice);
                    }
                }
            }))
    });
    let help = format!("{} Choose one.", crate::lookup::card::LINK_MANY);
    let column = kit::v_flex()
        .children(words)
        .child(kit::secondary_text(help))
        .children(choices);
    let cancel = kit::Button::quiet(host.id("world-many-cancel"), "Cancel")
        .density(theme::Density::Read)
        .on_click(kit::clicked(cx, move |root| host.reader(root).many = None));
    Some(
        column
            .child(kit::button::flush_line([cancel]))
            .into_any_element(),
    )
}

fn session_open(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if item.note_role() != Some(crate::world::Role::Session) {
        return None;
    }
    let target = host.jump(root).visit(item.entry.id).target.clone();
    let (path, name) = (item.entry.path.clone(), item.entry.name.clone());
    let open = kit::Button::quiet(host.id("world-open-session"), "Open this session");
    let open = open.on_click(act(cx, move |root, campaign, _, _, _| {
        if let Err(why) = open_session(root, campaign, (&path, &name), target.as_ref()) {
            host.reader(root).acts.refuse(why);
            return;
        }
        root.app.lookup.close();
        root.app.page = crate::Page::Sessions;
    }));
    Some(kit::button::line([open]).into_any_element())
}

fn open_session(
    root: &mut SplatRoot,
    campaign: &Campaign,
    (path, name): (&str, &str),
    target: Option<&Passage>,
) -> Result<(), String> {
    let sessions = &mut root.app.sessions;
    let notes = sessions.gv_notes();
    let mut own = notes
        .iter()
        .filter(|note| crate::world::indexed_path(&campaign.path, &note.path) == path);
    let id = own.next().map(|note| note.id);
    let id = id.ok_or("This session is missing. Check its file.")?;
    if notes.iter().filter(|note| note.id == id).count() != 1 {
        return Err("Check the copies of this session first.".into());
    }
    sessions.open(id);
    let Some(target) = target else {
        return Ok(());
    };
    let start = sessions
        .gv_note_snapshot()
        .and_then(|snapshot| match target {
            Passage::Excerpt(source, _) => source.session_start(&snapshot.words, name),
            _ => target.range(&snapshot).map(|range| range.start),
        });
    sessions.gv_show_in_note(start.ok_or_else(|| target.missing())?);
    Ok(())
}

/// What stops the save of a note's text. The pane keeps it in view.
#[derive(Default)]
pub(crate) struct Stopped {
    pub(crate) message: Option<AnyElement>,
    pub(crate) compared: Option<kit::DraftComparison>,
}

pub(crate) fn render_reader(
    root: &mut SplatRoot,
    host: Host,
    at: usize,
    index: &Arc<ContentIndex>,
    campaign: &Campaign,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Stopped, bool) {
    let item = &index.items[at];
    let id = item.entry.id;
    ask_link_heading(root, host, id);
    let world = item.entry.kind == "world" || item.is_world_note();
    let duplicate = index.duplicate_world.contains_key(&item.entry.path);
    let writable = edit::editable_text(item, index);
    let facts = host.reader(root).facts(item, index);

    let jump = host.jump(root);
    let within = |handle: &Option<gpui::FocusHandle>, cx: &gpui::App| {
        let handle = handle.as_ref();
        handle.is_some_and(|handle| handle.contains_focused(window, cx))
    };
    let (log_focused, text_focused) = (within(&jump.log, cx), within(&jump.text, cx));
    let beside = host == Host::World && root.pages.world.separate_connections;
    // World shows them under the note, because a link can be far below the title.
    let choices = (host == Host::Lookup).then(|| link_choices(root, host, index, cx));
    let mut column = kit::v_flex()
        .w_full()
        .relative()
        .children(choices.flatten())
        .child(kit::markdown::select::entry(
            host.id(("world-entry", id.as_u128() as u64)),
            Some(crate::lookup::NoteFile::of(&item.entry)),
        ));
    let title = match host {
        Host::World => Some(title_line(root, at, index, campaign, window, cx)),
        Host::Lookup => subtitle(root, item, index),
    };
    let values = values::values(root, host, item, index, window, cx);
    let top = kit::v_flex()
        .flex_1()
        .min_w_0()
        .children(title)
        .child(values);
    let (portrait, banner) = values::picture(host, item, index);
    let art = (host == Host::Lookup && portrait.is_none() && banner.is_none())
        .then(|| entry::measured_art(&item.entry, cx))
        .flatten();
    let (art, art_width) = art.unzip();
    let (measure, beside_text) = match art_width {
        Some(width) => (theme::READER_MEASURE, theme::M + width),
        // The portrait sits beside the values, outside their reading measure.
        None if portrait.is_some() => (
            theme::LIST_MEASURE + theme::M + values::FACE,
            theme::M + values::FACE,
        ),
        None => (theme::LIST_MEASURE, gpui::Pixels::default()),
    };
    let (top, pin_in_menu) = if host == Host::Lookup {
        let room = (root.pages.lookup.room - theme::SCROLL_BAR_WIDTH).min(measure) - beside_text;
        let (actions, menu) = acts_of(root, host, at, index, window, Some(room), cx);
        let acts = kit::wrapping_row().gap_x(theme::S).gap_y(theme::XS);
        (top.child(acts.children(actions)), menu)
    } else {
        (top, false)
    };
    let top = top.children(values::fight(root, host, item, index, window, cx));
    let top = kit::flex_row().items_start().gap(theme::M).child(top);
    let top = kit::v_flex()
        .w_full()
        .max_w(measure)
        .gap(theme::M)
        .children(banner)
        .child(top.children(portrait).children(art));
    column = column.child(images::takes(top, host, item, index, cx));

    let log = host.reader(root).log_view(item, index);
    host.reader(root).form_focused = (log.is_some() && log_focused) || (writable && text_focused);
    column = column.children(log.map(|log| log_field(root, host, id, log, cx)));
    column = column.child(faults(root, host, item, index, facts.warnings.clone(), cx));
    if !stories::is_story(item) && !duplicate {
        column = column.children(super::stories::for_note(index, at, host, cx));
    }
    if world && !facts.has_prose && !writable {
        let none = kit::secondary_text("Nothing written yet.");
        column = column.child(div().pt(theme::L).child(none));
    }
    let text = writable.then(|| text_editor(root, host, item, index, campaign, window, cx));
    let (text, stopped) = text.unzip();
    if host == Host::World && world {
        let focus = &mut root.pages.world.focus_answer;
        let page = &root.app.world_page;
        column = column.children(connections::note_questions(page, index, at, focus, cx));
    }
    if stories::empty_sections(item) {
        column = column.child(kit::help(stories::SECTION_HELP));
    }
    let inline = !beside;
    let plain = item.is_note();
    if plain {
        column = column.children(properties(host, item));
    }
    let history = (!plain)
        .then(|| super::super::trackers::history::render(root, host, &item.entry, window, cx));
    let related = inline.then(|| connections::related(root, host, item, index, window, cx));
    let shared = Arc::clone(index);
    column = if plain {
        let text = plain_text(root, host, (shared, at), text, cx);
        column.child(text).children(related)
    } else {
        let related = kit::v_flex().children(history.flatten()).children(related);
        let entry = (shared, at, facts.unflagged.clone());
        column.child(entry_text(root, host, entry, text, related, cx))
    };
    let column = column
        .child(kit::markdown::select::end())
        .when(host == Host::World, |column| {
            column.child(kit::results::spare_below())
        });
    (
        column.into_any_element(),
        stopped.unwrap_or_default(),
        pin_in_menu,
    )
}

fn entry_text(
    root: &mut SplatRoot,
    host: Host,
    (index, at, unflagged): (
        Arc<ContentIndex>,
        usize,
        Option<Arc<crate::design::memo::Revised<splat::content::Entry>>>,
    ),
    text: Option<AnyElement>,
    related: impl IntoElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let item = &index.items[at];
    let id = item.entry.id;
    let own = item.revision();
    let roster = root.app.encounters.roster_words(&item.entry, own);
    let words = (
        unflagged.as_ref().map_or(own, |entry| entry.revision()),
        roster.as_ref().map_or(own, |(_, creatures)| *creatures),
    );
    let links = index.clone();
    let member = (host == Host::Lookup).then(|| {
        let place = party::sheet::Host::Reader {
            key: "lookup".into(),
            find: root.pages.lookup.jump.find.clone(),
            open: std::rc::Rc::new(follow_destination(host, cx)),
        };
        let room = root.pages.lookup.room - theme::SCROLL_BAR_WIDTH;
        party::shown_member(root, id, &place, room, cx)
    });
    let jump = host.jump(root);
    let view = EntryView::new(
        host.id(("world-entry", id.as_u128() as u64)),
        words,
        move || {
            let item = &index.items[at];
            let (entry, reading) = match unflagged.as_deref() {
                None => (&item.entry, item.reading().cloned()),
                Some(entry) => (&**entry, entry.reading().ok().flatten()),
            };
            let source = Source::of_item(&index, at);
            let body = roster
                .as_ref()
                .map_or(&*item.entry.body, |(words, _)| words);
            EntryText::read(&item.entry.name, Some(entry), reading, body, source)
        },
        links,
    );
    view.member(member.flatten())
        .when_some(text, |view, text| match host {
            Host::World => view.editor(text),
            Host::Lookup => view.text(text),
        })
        .related(related)
        .on_note(follow_destination(host, cx))
        .jump_in(&jump.scroll(id))
        .lands(jump.asked.landing())
        .find(&jump.find)
        .into_any_element()
}

fn plain_text(
    root: &mut SplatRoot,
    host: Host,
    (index, at): (Arc<ContentIndex>, usize),
    editor: Option<AnyElement>,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let column = kit::v_flex().gap(theme::S).pt(theme::S);
    if let Some(editor) = editor {
        return column.child(editor).into_any_element();
    }
    let id = index.items[at].entry.id;
    let jump = host.jump(root);
    let visit = (jump.campaign, id, jump.passage);
    let request = match jump.destination.take() {
        Some((owner, Target::Asked(target @ Passage::Excerpt(..)))) if owner == visit => {
            Some(target)
        }
        _ => None,
    };
    let pane = note::Host::Pane {
        landing: jump.asked.landing().clone(),
        visit,
        request,
    };
    column
        .child(note::NoteSections {
            id: host.id("world-text"),
            index,
            at,
            scroll: jump.scroll(id),
            find: jump.find.clone(),
            on_note: std::rc::Rc::new(follow_destination(host, cx)),
            host: pane,
        })
        .into_any_element()
}

fn follow_destination(
    host: Host,
    cx: &Context<SplatRoot>,
) -> impl Fn(&Destination, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root, to: &Destination, window, cx| {
        if let Some((_, index)) = super::world(root) {
            follow(root, host, &index, to, window, cx);
        }
        cx.notify();
    })
}

/// The press on the link of a value.
fn link_press(
    host: Host,
    cx: &Context<SplatRoot>,
) -> impl Fn(Destination) -> super::Handler<gpui::ClickEvent> + use<> {
    let follow: entry::OnNote = std::rc::Rc::new(follow_destination(host, cx));
    move |to| {
        let follow = follow.clone();
        Box::new(move |_, window, cx| follow(&to, window, cx))
    }
}

/// Goes to the note of a link. Several notes give their choices: in World the keyboard goes to
/// the first one, and back to the link when they close.
fn follow(
    root: &mut SplatRoot,
    host: Host,
    index: &ContentIndex,
    to: &Destination,
    window: &Window,
    cx: &mut gpui::App,
) {
    let reader = host.reader(root);
    reader.many = None;
    if let Some(nav) = reader.follow(index, to) {
        return host.take_nav(root, nav, index);
    }
    if let (Host::World, Some(&first)) = (host, reader.link_choices().first()) {
        kit::pane_step::request(host.id(("world-many", first)), window, cx);
    }
}

pub(crate) fn text_edited(
    root: &SplatRoot,
    campaign: Uuid,
    id: Uuid,
    place: Place,
    base: BodyRevision,
    edit: Edit,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::EditAnswer> {
    let texts = &root.app.world_notes;
    let applied = texts.edit(campaign, id, place, base, edit);
    cx.notify();
    let now = texts.snapshot(campaign, id)?;
    Some(kit::EditAnswer { applied, now })
}

pub(crate) fn text_stepped(
    root: &SplatRoot,
    campaign: Uuid,
    id: Uuid,
    place: Place,
    back: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<Snapshot> {
    let texts = &root.app.world_notes;
    texts.step(campaign, id, place, back);
    cx.notify();
    texts.snapshot(campaign, id)
}

/// Shows the asked passage in the editor, or gives the words that say it is not there.
fn show_target(
    jump: &mut Jump,
    handle: &kit::NoteHandle,
    now: &Snapshot,
    here: Reading,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<String> {
    let (owner, target) = jump.destination.take()?;
    let revision = now.revision;
    match target {
        Target::Asked(target) if owner == here => {
            let headings = now.headings();
            let Some(bytes) = target.range(now) else {
                let missing = target.missing();
                // An entry can draw a heading that its text does not have.
                let drawn = target.heading().is_some() && !now.words.is_empty();
                let next = if drawn {
                    Target::Drawing
                } else {
                    Target::Missing
                };
                jump.destination = Some((here, next(revision, missing.clone())));
                return (!drawn).then_some(missing);
            };
            handle.follow(now, window, cx);
            if matches!(target, Passage::Excerpt(_, Some(_))) {
                handle.show_match(bytes, window, cx);
                return None;
            }
            if target.heading().is_none() || !headings.holds(bytes.start) {
                handle.show_passage(bytes, window, cx);
                return None;
            }
            if handle.focused(window, cx) {
                let list = headings.as_slice();
                let at = list.partition_point(|heading| heading.lines.end <= bytes.start);
                let start = list[at].lines.end;
                let next = list.get(at + 1);
                let end = next.map_or(now.words.len(), |heading| heading.lines.start);
                if now.words[start..end].trim().is_empty() {
                    let line = crate::sessions::fresh_line_at(&now.words, end);
                    handle.open_line(line, window, cx);
                } else {
                    handle.jump_to(start, window, cx);
                }
            }
            handle.mark_passage(bytes, window, cx);
            None
        }
        Target::Drawing(seen, words) if owner == here && seen == revision => {
            if jump.asked.missed() {
                jump.destination = Some((here, Target::Missing(revision, words.clone())));
                return Some(words);
            }
            if jump.asked.pending().is_some() {
                jump.destination = Some((here, Target::Drawing(revision, words)));
            }
            None
        }
        Target::Missing(seen, words) if owner == here && seen == revision => {
            jump.destination = Some((here, Target::Missing(revision, words.clone())));
            Some(words)
        }
        Target::Asked(_) => None,
        Target::Drawing(..) | Target::Missing(..) => {
            jump.asked.shown(None);
            None
        }
    }
}

fn text_editor(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    campaign: &Campaign,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Stopped) {
    let (id, campaign_id, place) = (item.entry.id, campaign.id, host.place());
    let texts = root.app.world_notes.clone();
    let created = match &host.reader(root).focus_text {
        Some(crate::world::TextFocus::Created(note)) => Some(note),
        _ => None,
    };
    let view = match texts.view_with_creation(campaign, item, place, created) {
        Ok(view) => view,
        Err(error) => {
            let message = kit::Message::new(kit::Tone::Error, error);
            return (message.small().into_any_element(), Stopped::default());
        }
    };
    let now = &view.snapshot;
    let can_log = host.reader(root).can_log(item, index);
    let new_note = host
        .reader(root)
        .focus_text
        .take_if(|new| new.id() == id)
        .is_some();
    let jump = host.jump(root);
    let key = (campaign_id, id, jump.passage);
    let handle = jump.editors.open(key, now, window, cx);
    let resume = jump.resume_text.take_if(|note| *note == id).is_some();
    jump.resume_text = None;
    if new_note || resume {
        handle.follow(now, window, cx);
        let kind = crate::world::world_type(&item.entry);
        let fresh = resume
            && handle.at_rest(cx)
            && kind.has_starter_sections(&view.words)
            && !crate::world::uses_template(index, &kind);
        handle.focus(window, cx);
        if (new_note || fresh) && view.words.starts_with("## ") {
            handle.open_line(SUMMARY_LINE, window, cx);
        }
    }
    let here = (Some(campaign_id), id, jump.passage);
    let not_found = show_target(jump, &handle, now, here, window, cx);
    if handle.focused(window, cx) {
        texts.writing(campaign_id, id);
    }
    let focus = focus_of(&mut jump.text, cx);
    let file = crate::lookup::NoteFile::of(&item.entry);
    let (scroll, landing, find) = (
        jump.scroll(id),
        jump.asked.landing().clone(),
        jump.find.clone(),
    );
    if host == Host::World {
        super::repair_link(root, &file, &handle, window, cx);
    }
    let from = file.clone();
    let follow_note = cx.listener(move |root, note: &str, window, cx| {
        if let Some((_, index)) = super::world(root) {
            let to = Destination::from_note(Some(&index), note, Some(&from));
            follow(root, host, &index, &to, window, cx);
        }
        cx.notify();
    });
    let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
    let links = crate::gui::links::Host::World(id);
    let links = crate::gui::links::links_in(root, cx, links, host == Host::World);
    let editor_id = host.id(("world-text", id.as_u128() as u64));
    let editor = kit::NoteEditor::new(editor_id, now.clone(), links)
        .handle(&handle)
        .name("Text")
        .document(file)
        .file(std::path::Path::new(&item.entry.path))
        .entry(item.entry.name.clone())
        .when(!item.is_world_note(), |editor| {
            editor.managed(crate::world::texts::managed_block)
        })
        .when(
            can_log && !matches!(view.state, TextState::Missing),
            |editor| {
                let press = cx.listener(move |root, act: &crate::roll_table::TableAct, _, cx| {
                    let reader = host.reader(root);
                    if reader.showing() == Some(id) {
                        reader.press_table(act.clone());
                        cx.notify();
                    }
                });
                editor.on_table(move |act, window, cx| press(&act, window, cx))
            },
        )
        .scroll_in(&scroll)
        .when(!view.words.is_empty(), |editor| editor.lands(&landing))
        .find(&find)
        .on_note_link(follow_note)
        .on_destination(follow_destination(host, cx))
        .on_edit(move |edit, base, _, cx| {
            let answer = on_edit.update(cx, |root, cx| {
                text_edited(root, campaign_id, id, place, base, edit, cx)
            });
            answer.ok().flatten()
        })
        .on_step(move |back, _, cx| {
            let answer = on_step.update(cx, |root, cx| {
                text_stepped(root, campaign_id, id, place, back, cx)
            });
            answer.ok().flatten()
        });
    let selected = handle.has_selection(cx);
    let escape = cx.listener(
        move |root: &mut SplatRoot, event: &gpui::KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            if !selected && key.key == "escape" && !key.modifiers.modified() {
                kit::pane_step::leave(&host.rest(root), window, cx);
                cx.stop_propagation();
                cx.notify();
            }
        },
    );
    let column = kit::v_flex()
        .gap(theme::S)
        .w_full()
        .children(not_found.map(|words| warning(words).small()))
        .child(kit::markdown::select::editor())
        .child(
            div()
                .w_full()
                .track_focus(&focus)
                .on_key_down(escape)
                .child(editor),
        )
        .child(kit::markdown::select::end())
        .children(save_word(&view));
    let stopped = stopped_save(root, host, item, campaign_id, view, cx);
    (column.into_any_element(), stopped)
}

fn warning(words: impl Into<SharedString>) -> kit::Message {
    kit::Message::new(kit::Tone::Warning, words)
}

/// The line stays from the first letter on, so a save moves nothing below the text.
fn save_word(view: &TextView) -> Option<gpui::Div> {
    let writes = matches!(view.state, TextState::Writing) && view.read_only.is_none();
    let word = match (view.saved, view.edited) {
        (true, _) => SaveWord::Saved,
        (_, true) => SaveWord::Edited,
        _ => return None,
    };
    writes.then(|| kit::status(&kit::Status::of(&word.status())))
}

/// Why the words in the editor do not go to their file, and what the DM can do.
fn stopped_save(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    campaign: Uuid,
    view: TextView,
    cx: &mut Context<SplatRoot>,
) -> Stopped {
    let id = item.entry.id;
    if !matches!(view.state, TextState::Conflict { .. }) {
        host.jump(root).comparing = false;
    }
    let message = match (view.state, view.read_only) {
        (TextState::Conflict { disk, seen_at }, _) => Err((disk, seen_at)),
        (TextState::Writing, Some(why)) if host.reader(root).explains_permission(item, why) => {
            let detail = kit::secondary_text("Changes stay in your local draft.");
            return Stopped {
                message: Some(detail.into_any_element()),
                compared: None,
            };
        }
        (TextState::Writing, Some(why)) => Ok(warning(why.draft_warning())),
        (TextState::Failed(words), _) if !root.has_draft_warning(campaign, id) => {
            let retry = host.id("world-text-retry");
            let retry = SplatRoot::retry_text(retry, campaign, id, cx);
            Ok(kit::Message::new(kit::Tone::Error, words).action(retry))
        }
        (TextState::Missing, _) => Ok(warning(format!(
            "{} is gone from its folder. Your text waits here until it is back.",
            item.entry.path
        ))),
        _ => return Stopped::default(),
    };
    let (disk, seen_at) = match message {
        Ok(message) => {
            let message = Some(message.small().into_any_element());
            let compared = None;
            return Stopped { message, compared };
        }
        Err(conflict) => conflict,
    };
    let comparing = host.jump(root).comparing;
    let name = item.entry.name.clone();
    let revision = view.snapshot.revision;
    let draft = view.snapshot.words;
    let compared = comparing.then(|| {
        let comparison = host.id(("world-text-conflict", seen_at));
        kit::DraftComparison::new(comparison, draft.clone(), disk)
    });
    let label = match comparing {
        true => "Hide comparison",
        false => "Compare changes",
    };
    let toggle = kit::Button::quiet(host.id("world-text-compare"), label)
        .density(theme::Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            let comparing = &mut host.jump(root).comparing;
            *comparing = !*comparing;
            host.jump(root).resume_text = Some(id);
        }));
    let part = match host {
        Host::World => "world-text",
        Host::Lookup => "lookup-world-text",
    };
    let words = format!("{name} changed on disk. Your draft is safe until you choose.");
    let part = |name| SharedString::from(format!("{part}-conflict-{name}"));
    let mut choice = |key, label, overwrite| {
        let name = name.clone();
        let choose = act(cx, move |root, campaign, _, _, _| {
            let texts = &root.app.world_notes;
            if !texts.same_conflict(campaign.id, id, seen_at, revision) {
                let changed = "The note changed again. Look at both versions, then choose.";
                host.reader(root).acts.refuse(changed);
            } else if overwrite {
                host.reader(root).overwrite_text(id);
            } else {
                host.reader(root).reload_text(id, &name);
            }
            host.jump(root).comparing = root.app.world_notes.comparison(campaign.id, id).is_some();
            host.jump(root).resume_text = Some(id);
        });
        kit::Button::secondary(part(key), label)
            .density(theme::Density::Read)
            .on_click(choose)
    };
    // No line says that Undo takes a choice back: it would hide the choices in a small tile.
    let message = kit::Message::new(kit::Tone::Warning, words)
        .action(toggle)
        .copy_draft(part("copy"), draft)
        .action(choice("reload", RELOAD_DRAFT, false))
        .action(choice("overwrite", OVERWRITE_DRAFT, true));
    Stopped {
        message: Some(message.into_any_element()),
        compared,
    }
}

/// The words above the values of an entry in Lookup, where its name stands in the header.
fn subtitle(root: &SplatRoot, item: &Item, index: &ContentIndex) -> Option<AnyElement> {
    if edit::editable_text(item, index) {
        return None;
    }
    let find = &root.pages.lookup.jump.find;
    if item.is_world_note() || item.entry.kind == "world" {
        let facts = root.app.lookup.reader.title_facts(item, index);
        let words = kit::secondary_text(facts.kind_line);
        return Some(kit::find::searched(Some(find), words));
    }
    let member = party::member_line(root, item.entry.id);
    // As in the header: another object opens in Library, where its title is not the same.
    let find = member.as_ref().map(|_| find);
    let words = entry::lookup_subtitle(item, member, item.file_clue.as_deref());
    Some(kit::find::searched(find, words))
}

/// What a World note is, in one word or two.
fn type_words(item: &Item) -> String {
    match item.is_world_note() {
        true => "Plain note".into(),
        false => crate::world::type_label(&crate::world::world_type(&item.entry)),
    }
}

/// The name of what Lookup reads. It stays in view while the entry scrolls.
pub(crate) fn lookup_header(
    root: &mut SplatRoot,
    at: usize,
    index: &ContentIndex,
    campaign: &Campaign,
    pin_in_menu: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let host = Host::Lookup;
    let item = &index.items[at];
    let id = item.entry.id;
    let changes = edit::editable_text(item, index);
    let title = root.app.lookup.reader.title_facts(item, index).title;
    let more = kit::focus::own_handle(&host.id("world-file-more"), window, cx);
    let world = item.is_world_note() || item.entry.kind == "world";
    // Another object opens in Library at the same match, and its title is not the same there.
    let find = world || party::member_line(root, id).is_some();
    let find = find.then(|| host.jump(root).find.clone());
    let detail = changes
        .then(|| type_words(item))
        .or_else(|| item.file_clue.as_deref().map(str::to_owned));
    let name = entry::name_line(&title, detail);
    let sections = changes.then(|| sections::menu(root, host, campaign.id, id, cx));
    let mut first = reader_items(root, host, at, index, cx);
    if changes && !root.app.lookup.reader.edits_values() {
        // The controls stand at the top of the note, which can be far above the view.
        let edit = act(cx, move |root, _, _, window, cx| {
            let reader = host.reader(root);
            if reader.showing() == Some(id) {
                reader.edit_values();
                kit::pane_step::request((type_menu_id(host), 0u32).into(), window, cx);
            }
        });
        first.push((Order::Own, kit::MenuItem::new("Edit fields").on_click(edit)));
    }
    if pin_in_menu && let Some((file, blocked)) = placement::pins(root, id) {
        let pin = cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
            placement::pin_file(root, &file, window, cx);
        });
        let action = kit::MenuItem::new(placement::PIN_MENU).blocked(blocked);
        let action = item
            .file_clue
            .as_deref()
            .map(str::to_owned)
            .into_iter()
            .fold(action, kit::MenuItem::detail);
        first.push((Order::Pin, action.on_click(pin)));
    }
    if world {
        // Its menu names the open canvas, also before the DM visits one.
        crate::gui::pages::canvas::visit(root);
    }
    let menu = super::files::title_menu(root, host, item, campaign, first, &more, cx);
    let line = kit::flex_row()
        .items_start()
        .gap(theme::XS)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(kit::find::searched(find.as_ref(), name)),
        )
        .children(sections)
        .children(menu);
    let open = session_open(root, host, item, cx);
    kit::v_flex().child(line).children(open).into_any_element()
}

/// Start or join a fight from a reader.
fn press_fight(
    host: Host,
    id: Uuid,
    cx: &mut Context<SplatRoot>,
) -> super::Handler<gpui::ClickEvent> {
    super::act(cx, move |root, _, _, _, _| {
        let reader = host.reader(root);
        let shown = reader.showing() == Some(id);
        if let Some(mut fight) = shown.then(|| reader.press_fight()).flatten()
            && let Ok(count) = add_to::count(root, host.adds(), id)
        {
            fight.count = count;
            crate::gui::pages::screen::fight_with(root, &fight);
        }
    })
}

/// A note without a stat block starts a fight from the menu. With a draft open, the
/// menu keeps a way to choose another encounter.
fn reader_items(
    root: &mut SplatRoot,
    host: Host,
    at: usize,
    index: &ContentIndex,
    cx: &mut Context<SplatRoot>,
) -> Vec<(Order, kit::MenuItem)> {
    let item = &index.items[at];
    let mut items = Vec::new();
    let reader = host.reader(root);
    if reader.sides.is_none()
        && let Some(fight) = reader.title_facts(item, index).fight
        && fight.creature.is_none()
    {
        let start = kit::MenuItem::new("Start fight")
            .blocked(root.app.encounters.unplanned_blocked(&fight))
            .on_click(press_fight(host, item.entry.id, cx));
        items.push((Order::Own, start));
    }
    if root.app.encounters.editor_open() && add_to::offered(root, index, at) {
        let (id, from) = (item.entry.id, host.adds());
        let ask = add_to::menu_label(root, from, id, add_to::LABEL);
        let choose = kit::MenuItem::new(ask)
            .blocked(add_to::blocked(root, from, id))
            .on_click(super::act(cx, move |root, _, _, _, cx| {
                add_to::ask(root, id, from, cx);
            }));
        items.push((Order::Own, choose));
    }
    items
}

fn acts_of(
    root: &mut SplatRoot,
    host: Host,
    at: usize,
    index: &Arc<ContentIndex>,
    window: &Window,
    lookup_line: Option<gpui::Pixels>,
    cx: &mut Context<SplatRoot>,
) -> (Vec<AnyElement>, bool) {
    let item = &index.items[at];
    let id = item.entry.id;
    let quiet = |key, label| {
        // Lookup has no gutter: the words of each row start at the text edge.
        let button = kit::Button::quiet(host.id(key), label);
        button.density(theme::Density::Read).flush()
    };
    let pinned = host == Host::World || root.app.lookup.reading_section().is_none();
    let mut pin_in_menu = false;
    let pin = placement::pin_control(host.id("world-pin")).flush();
    let reader = host.reader(root);
    let facts = reader.title_facts(item, index);
    let mut actions = Vec::new();
    let starting = reader.sides.is_none();
    let from = host.adds();
    let copies = add_to::copies(root, from, id);
    let mut counter = add_to::counter(root, from, id, window, cx);
    if let Some(fight) = &facts.fight
        && (!starting || fight.creature.is_some())
    {
        let name = item.name_with_file();
        let refused = fight.refused(index);
        let button = if starting {
            quiet("world-start-fight", "Start fight")
                .icon(icons::RUN)
                .name(format!("Start a fight with {copies}{name}"))
                .blocked(
                    refused
                        .or_else(|| root.app.encounters.unplanned_blocked(fight))
                        .or_else(|| add_to::miscounted(root, from, id)),
                )
        } else {
            let button = quiet("world-add-to-fight", "Add to fight")
                .icon(icons::ADD)
                .name(format!("Add {name} to the fight"))
                .blocked(refused);
            match fight.addition(id) {
                Some(_) => button,
                None => button.opens_form(),
            }
        };
        let press = press_fight(host, id, cx);
        let button = button.on_click(press).into_any_element();
        actions.push(add_to::counted(button, counter.take()));
    }
    if add_to::offered(root, index, at) {
        let (label, name) = add_to::words(root, &format!("{copies}{}", item.name_with_file()));
        let add = kit::Button::quiet(host.id("world-add-to-encounter"), label)
            .fit()
            .density(theme::Density::Read)
            .flush()
            .icon(icons::ADD)
            .name(name)
            .blocked(add_to::direct_blocked(root, from, id))
            .on_click(super::act(cx, move |root, _, _, _, cx| {
                add_to::press(root, id, from, cx);
            }));
        // Keep Pin beside Add even when both wrap below the fight and count.
        pin_in_menu = pinned
            && lookup_line
                .is_some_and(|room| add.width(window) + theme::S + pin.width(window) > room);
        actions.push(add.into_any_element());
        // Beside an editor the draft action replaces Start fight. Its count stays editable.
        actions.extend(counter.map(IntoElement::into_any_element));
    }
    if pinned && !pin_in_menu {
        actions.extend(placement::pin_button(root, id, None, pin, cx));
    }
    if facts.add_log {
        let add = quiet("world-add-to-log", "Add to Log").icon(icons::ADD_TO_LOG);
        let add = add.on_click(on_note(cx, host, id, |reader, _| reader.add_to_log()));
        actions.push(add.into_any_element());
        if stories::is_story(item) && !index.duplicate_world.contains_key(&item.entry.path) {
            actions.extend(super::stories::for_note(index, at, host, cx));
        }
    }
    if root.app.world_note_marked(id) && host == Host::Lookup {
        actions.push(kit::unsaved_mark(host.id("world-title-unsaved")).into_any_element());
    }
    (actions, pin_in_menu)
}

fn title_line(
    root: &mut SplatRoot,
    at: usize,
    index: &Arc<ContentIndex>,
    campaign: &Campaign,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let host = Host::World;
    let item = &index.items[at];
    let id = item.entry.id;
    let (mut actions, _) = acts_of(root, host, at, index, window, None, cx);
    let changes = edit::editable_text(item, index);
    if changes {
        actions.push(sections::menu(root, host, campaign.id, id, cx).into_any_element());
    }
    if root.pages.world.list.copied_title(id) {
        actions.push(kit::secondary_text("Copied").into_any_element());
    }
    // Under the words, their own heading opens them.
    let away = root.pages.world.hide_connections && root.pages.world.separate_connections;
    if away && connections::any(root, item, index) {
        let show = kit::Button::quiet("world-show-connections", "Show connections")
            .density(theme::Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.pages.world.hide_connections = false;
            }));
        actions.push(show.into_any_element());
    }
    if root.app.world_note_marked(id) {
        actions.push(kit::unsaved_mark(host.id("world-title-unsaved")).into_any_element());
    }
    let first = reader_items(root, host, at, index, cx);
    let more = kit::focus::own_handle(&host.id("world-file-more"), window, cx);
    let menu = super::files::title_menu(root, host, item, campaign, first, &more, cx);
    let facts = host.reader(root).title_facts(item, index);
    // A note that the DM can change has its type in the line of its values.
    let kind_line = if changes { "" } else { &facts.kind_line };
    let head_words = entry::title_with_art(&facts.title, kind_line, Some(&item.entry), cx);
    let find = host.jump(root).find.clone();
    // The menu of the file stays beside the actions that wrap.
    let row = kit::wrapping_row()
        .gap_x(theme::S)
        .gap_y(theme::XS)
        .min_w_0();
    let row = kit::flex_row()
        .items_start()
        .gap(theme::XS)
        .child(row.children(actions))
        .children(menu.map(|menu| div().flex_none().child(menu)));
    let title = entry::title_width(&facts.title, &item.entry, window, cx);
    let head = div().flex_grow(1.0).flex_basis(title).min_w_0();
    kit::wrapping_row()
        .items_start()
        .gap_x(theme::M)
        .child(
            head.max_w(theme::LIST_MEASURE)
                .child(kit::find::searched(Some(&find), head_words)),
        )
        .child(row)
        .into_any_element()
}

fn log_field(
    root: &mut SplatRoot,
    host: Host,
    id: Uuid,
    view: LogView,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let read = theme::Density::Read;
    let reveal = view.select || view.focus;
    if reveal {
        host.reader(root).log_selected();
    }
    let enter = on_key(cx, move |root, _, index, window, cx| {
        let reader = host.reader(root);
        if reader.showing() == Some(id) {
            reader.save_log();
            host.settle(root, index);
            kit::pane_step::leave(&host.rest(root), window, cx);
        }
    });
    // Escape closes an empty line only: the words stay.
    let empty_line = view.words.is_empty();
    let escape = on_key(cx, move |root, _, _, window, cx| {
        if empty_line {
            host.reader(root).discard_log();
        }
        kit::pane_step::leave(&host.rest(root), window, cx);
    });
    let discard = on_note(cx, host, id, |reader, _| reader.discard_log());
    let cancel = if empty_line {
        kit::Button::quiet(host.id("world-log-cancel"), "Cancel").reserve_label("Discard")
    } else {
        kit::Button::quiet(host.id("world-log-discard"), "Discard").name("Discard Log line")
    };
    let cancel = cancel.density(read).on_click(discard);
    let reminder = view.reminder.is_some();
    let empty = view.words.trim().is_empty();
    let field = kit::TextField::new(host.id(("world-log", id.as_u128() as u64)), view.words)
        .placeholder(match reminder {
            true => "What happened?",
            false => "Who heard what, and from whom?",
        })
        .name(view.name)
        .focus_selected(view.select)
        .focus(view.focus && !view.select)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            let reader = host.reader(root);
            if reader.showing() == Some(id) {
                reader.set_log_words(words);
            }
        }))
        .on_enter(enter);
    let add = if reminder { "Log and clear" } else { "Add" };
    let add = kit::Button::secondary(host.id("world-log-add"), add)
        .density(read)
        .blocked(empty.then_some("Type a Log line first."))
        .on_click(on_note(cx, host, id, |reader, _| reader.save_log()));
    let next = view.more.then(|| {
        kit::Button::quiet(host.id("world-next-log"), "Next Log draft").on_click(on_note(
            cx,
            host,
            id,
            |reader, _| reader.next_log(),
        ))
    });
    let reminder = view.reminder;
    let reminder = reminder.map(|words| kit::secondary_text(format!("DM only · {words}")).w_full());
    let focus = focus_of(&mut host.jump(root).log, cx);
    kit::pane_step::form(Default::default(), escape)
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(theme::S)
        .pt(theme::S)
        .max_w(theme::READER_MEASURE)
        .children(reminder)
        .children(view.stamp.map(|(label, next)| {
            let stamp = kit::Link::new(host.id("world-log-stamp"), label).small();
            stamp
                .hint(next)
                .on_click(on_note(cx, host, id, |reader, _| {
                    reader.press_stamp();
                }))
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(160.0))
                .track_focus(&focus)
                .child(field),
        )
        .child(kit::button::inline_form_actions(cancel, add).flex_none())
        .children(next)
        .children(view.last.into_iter().map(|line| {
            let line = kit::secondary_text(line).truncate();
            div().w_full().min_w_0().child(line)
        }))
        .relative()
        .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
        .into_any_element()
}

/// What is wrong with the file of a note, and the acts that repair it.
fn faults(
    root: &SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    warnings: Vec<String>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let id = item.entry.id;
    let button = |key: gpui::ElementId, label| {
        kit::Button::secondary(host.id(key), label).density(theme::Density::Read)
    };
    let mut column = kit::v_flex().gap(theme::S).max_w(theme::READER_MEASURE);
    for (at, flag) in item.entry.flags.iter().enumerate() {
        let whole = SharedString::from(flag.message.to_string());
        let line = div().id(host.id(("world-notice", at)));
        let line = line.with_tooltip(whole);
        column = column.child(line.child(warning(flag.short_message().to_owned())));
    }
    if let Some(stem) = crate::world::renamed_file(item, index) {
        let name = &item.entry.name;
        let words = format!("The file is {stem}.md, but the name is {name}.");
        let note = button(
            "world-rename-note".into(),
            format!("Rename the note to {stem}"),
        );
        let mut message =
            warning(words).action(note.on_click(on_note(cx, host, id, move |reader, _| {
                reader.rename_note(&stem)
            })));
        if let Some(to) = crate::world::files::renamed_path(&item.entry.path, name) {
            let to = to.rsplit('/').next().unwrap_or(&to);
            let file = button(
                "world-rename-file".into(),
                format!("Rename the file to {to}"),
            );
            message = message.action(file.on_click(act(cx, move |root, _, index, _, _| {
                if let Some(note) = Note::of(index, id) {
                    super::footer::protect(root);
                    root.app.world_page.files.rename_file(&note);
                }
            })));
        }
        column = column.child(message);
    }
    if let Some(group) = index.duplicate_copies(item) {
        let count = group.len();
        let shared = group[0].id();
        let log = root.app.world_page.reader.waiting_log(shared)
            || root.app.lookup.reader.waiting_log(shared);
        let mut words = format!(
            "{count} files share this ID. Path links still open the same files. A name can match several notes."
        );
        if group[0].needs_library() {
            words.push(' ');
            words.push_str(crate::content_workspace::DuplicateCopy::CHECK_LIBRARY);
        } else if group.iter().any(|copy| copy.kind() != "world") {
            words.push_str(" Repair other kinds of entries in Library.");
        }
        column = column.child(warning(words));
        for (at, (copy, label, mut consequence)) in crate::world::reader::separations(item, index)
            .into_iter()
            .enumerate()
        {
            if log {
                if count > 2 {
                    consequence.push_str(" The Log draft waits.");
                } else if group.iter().all(|file| file.kind() == "world") {
                    consequence.push_str(" Save the Log draft there.");
                } else {
                    consequence.push_str(" Copy the Log draft to a World note.");
                }
            }
            let path = copy.path().to_owned();
            let separate = button(("world-separate", at).into(), "Separate".to_owned())
                .name(label)
                .on_click(act(cx, move |root, _, index, _, _| {
                    let modules = root.app.campaigns.modules().to_vec();
                    let reader = host.reader(root);
                    if reader.showing() == Some(id) {
                        reader.separate(&copy, &modules);
                        host.settle(root, index);
                    }
                }));
            column = column.child(
                kit::button::file_choice(separate, path, Some(consequence))
                    .pl(theme::S + theme::ICON_SLOT),
            );
        }
    }
    column.children(warnings.into_iter().map(warning))
}

fn properties(host: Host, item: &Item) -> Option<gpui::Div> {
    let properties = item.properties()?.clone();
    let id = host.id(format!("world-properties-{}", item.entry.id));
    let section = kit::QuietSection::new(id, "Properties").children_when_open(move |_, _| {
        let rows = properties.rows().iter();
        rows.map(|(name, values)| kit::fact::fact_line(name, values).into_any_element())
            .collect()
    });
    let column = div().pb(theme::S).max_w(theme::READER_MEASURE);
    Some(column.child(section))
}

fn type_menu_id(host: Host) -> &'static str {
    match host {
        Host::World => "world-make-type",
        Host::Lookup => "lookup-make-type",
    }
}

fn type_menu(
    host: Host,
    item: &Item,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let id = item.entry.id;
    let label = match item.is_world_note() {
        true => "Give this note a type",
        false => "Change type",
    };
    let action = kit::world_type::Action::Change(type_words(item), label);
    kit::world_type::menu_for(
        type_menu_id(host),
        action,
        window,
        cx,
        move |root, kind, _, _| {
            super::footer::protect(root);
            if host.reader(root).showing() == Some(id)
                && let Some((_, index)) = super::world(root)
            {
                host.reader(root).make_type(&kind);
                host.settle(root, &index);
            }
            kit::Answer::Took
        },
    )
}
