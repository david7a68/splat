//! The note reader of the World page and of Lookup.
mod choices;
mod connections;
mod note;
mod relationships;
mod sections;
mod values;
pub(in crate::gui::pages) mod visits;

use super::panes::conflict_message;
use super::{SplatRoot, act, on_key, on_words};
use crate::gui::pages::reader::entry::{self, EntryLink, EntryText, EntryView, Source};
use crate::gui::{icons, kit, theme};
use crate::lookup::card::Destination;
use crate::lookup::{ContentIndex, Item};
use crate::persistence::Campaign;
use crate::world::files::Note;
use crate::world::reader::LogView;
use crate::world::texts::{Place, TextState, TextView};
use crate::world::{InlineField, Nav, Passage, Reader, edit, stories};
pub(crate) use choices::{NEEDS_TYPE, creation_place, place_choices};
pub(super) use connections::{connections, needs_column};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*,
    px,
};
pub(crate) use note::pinned_note;
use splat_content_ui::note_editor::FreshLine;
use splat_content_ui::note_editor::history::{BodyRevision, Edit, Snapshot};
use std::sync::Arc;
use uuid::Uuid;

pub(crate) const SUMMARY_LINE: FreshLine = FreshLine {
    at: 0,
    before: "",
    then: "\n\n",
};

pub(crate) type OnTable =
    std::rc::Rc<dyn Fn(&crate::roll_table::TableAct, &mut Window, &mut gpui::App)>;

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
    move |reader, index| reader.nav = index.position(to).and_then(|at| reader.go_to(at))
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
    index: &ContentIndex,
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
    let scope = &super::detail_scope();
    let mut footer = super::footer::page_acts(root, Some(id), cx);
    footer.extend(super::super::trackers::history::results(
        root, id, scope, cx,
    ));
    let body = render_reader(root, Host::World, (item, at), index, campaign, window, cx);
    let jump = &mut root.pages.world.jump;
    let pane = kit::Pane::form(("world-reader", id.as_u128() as u64), scope)
        .scroll(&jump.scroll(id))
        .find(&jump.find, "Find in note")
        .messages(footer)
        .child(body);
    session_header(pane, root, Host::World, item, cx)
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
                    Nav::Show(id) => page.selected() != Some(id),
                    Nav::Missing(_) => false,
                };
                page.take_nav(nav, index);
                if follow {
                    root.pages.world.jump.resume_text = page.selected();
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
    log_origin: kit::pane_step::Detour<(Uuid, Uuid)>,
    form_origin: kit::pane_step::Detour<(Uuid, Uuid)>,
    comparing: bool,
    connections: Option<connections::Connections>,
    connection_start: [usize; 8],
    connection_size: usize,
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
    excerpts: std::collections::HashMap<(bool, Uuid), usize>,
    target: Option<Passage>,
}

pub(in crate::gui::pages) fn recent<K: Eq, V: Clone>(
    items: &mut Vec<(K, V)>,
    key: K,
    limit: usize,
    new: impl FnOnce() -> V,
) -> V {
    recent_mut(items, key, limit, new).clone()
}

fn recent_mut<K: Eq, V>(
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
        recent_mut(&mut self.visits, key, limit, Default::default)
    }

    pub(crate) fn scroll(&mut self, id: Uuid) -> gpui::ScrollHandle {
        self.visit(id).scroll.clone()
    }

    #[cfg(test)]
    pub(crate) fn editor(
        &self,
        campaign: Uuid,
        id: Uuid,
        _window: &mut Window,
        _cx: &mut gpui::App,
    ) -> kit::NoteHandle {
        let (key, handle) = self.editors.current().expect("reader has a note");
        assert_eq!(*key, (campaign, id, self.passage));
        handle.clone()
    }

    pub(crate) fn writing(&self, window: &Window, cx: &gpui::App) -> Option<(Uuid, Uuid)> {
        let (&(campaign, id, _), handle) = self.editors.current()?;
        handle.focused(window, cx).then_some((campaign, id))
    }
}

fn field_save_key(root: &mut SplatRoot, host: Host, window: &Window) -> bool {
    let Some(field) = host.focused_field(window) else {
        return false;
    };
    let reader = host.reader(root);
    if reader.field_unsaved(field) {
        reader.save_field(field);
    }
    if let Some((_, index)) = super::world(root) {
        host.settle(root, &index);
    }
    true
}

pub(crate) fn lookup_save_key(root: &mut SplatRoot, window: &Window, _: &gpui::App) -> bool {
    let lookup = &mut root.app.lookup;
    if !lookup.drawn() {
        return false;
    }
    if lookup.generated_on_screen() && super::super::lookup::panel::generated_focused(window) {
        lookup.save_generated(&mut root.app.world_page.files);
        return true;
    }
    field_save_key(root, Host::Lookup, window)
}

pub(crate) fn text_save_key(root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    let on_page = root.app.page == crate::Page::World;
    for host in [Host::Lookup, Host::World] {
        let visible = match host {
            Host::Lookup => root.app.lookup.drawn(),
            Host::World => on_page,
        };
        if visible && let Some((campaign, id)) = host.jump(root).writing(window, cx) {
            root.app.world_notes.texts().save_now(campaign, id);
            return true;
        }
    }
    on_page && field_save_key(root, Host::World, window)
}

pub(crate) fn ask_link_heading(root: &mut SplatRoot, host: Host, id: Uuid) {
    if host == Host::Lookup {
        let jump = &mut root.pages.lookup.jump;
        jump.campaign = root.app.campaigns.active_id();
        jump.passage = root.app.lookup.passage();
    }
    if let Some(target) = host.reader(root).take_passage_for(id) {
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
    let reader = host.reader(root);
    reader.refresh_choice(index);
    let many = reader.many.as_ref()?;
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
        let to = Some(index.result_destination(position));
        kit::Link::object(host.id(("world-many", position)), label, to)
            .wrap()
            .on_click(kit::clicked(cx, move |root| {
                if let Some(index) = root.app.lookup.index()
                    && index.generation() == generation
                    && let Some(nav) = host.reader(root).choose_many(&index, position)
                {
                    host.take_nav(root, nav, &index);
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
        .on_click(kit::clicked(cx, move |root| {
            host.reader(root).drop_choice()
        }));
    Some(
        column
            .child(kit::button::flush_line([cancel]))
            .into_any_element(),
    )
}

pub(crate) fn session_header(
    pane: kit::Pane,
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    cx: &mut Context<SplatRoot>,
) -> kit::Pane {
    if item.note_role() != Some(crate::world::Role::Session) {
        return pane;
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
    pane.header(kit::button::line([open]))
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

pub(crate) fn render_reader(
    root: &mut SplatRoot,
    host: Host,
    (item, at): (&Item, usize),
    index: &ContentIndex,
    campaign: &Campaign,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    ask_link_heading(root, host, id);
    let shared = root.app.lookup.index();
    let shared = shared.filter(|shared| shared.generation() == index.generation());
    let world = item.entry.kind == "world" || item.is_world_note();
    let duplicate = index.duplicate_world.contains_key(&item.entry.path);
    let writable = edit::editable_text(item, index);
    let facts = host.reader(root).facts(item, index);
    let faults = Faults::of(item, index, facts.warnings.clone());
    // A note with no fault has the commands of its file in its menu.
    let file_line = world && item.is_private();
    let in_menu = file_line
        && !item.is_note()
        && !index.shares_name(at)
        && faults.none()
        && Note::of(index, id).is_some();

    let jump = host.jump(root);
    jump.connection_size = connections::page_size(window.viewport_size().height);
    let within = |handle: &Option<gpui::FocusHandle>, cx: &gpui::App| {
        let handle = handle.as_ref();
        handle.is_some_and(|handle| handle.contains_focused(window, cx))
    };
    let (log_focused, text_focused) = (within(&jump.log, cx), within(&jump.text, cx));
    let wide = jump.connections.as_ref().is_some_and(|view| view.wide);
    let beside = host == Host::World && root.pages.world.separate_connections;
    let mut column = kit::v_flex()
        .w_full()
        .relative()
        .pb(theme::L)
        .when(beside && !wide, |column| {
            column.max_w(theme::READER_MEASURE).ml_auto()
        })
        .children(link_choices(root, host, index, cx))
        .child(kit::markdown::select::entry(
            host.id(("world-entry", id.as_u128() as u64)),
            Some(crate::lookup::NoteFile::of(&item.entry)),
        ))
        .child(title_line(root, host, item, index, campaign, in_menu, cx));

    let log = host.reader(root).log_view(item, index);
    let fields_open = host.reader(root).open_fields().next().is_some();
    let field_focused = fields_open && host.focused_field(window).is_some();
    let page = root.focus.clone();
    let owner = (campaign.id, id);
    let jump = host.jump(root);
    jump.log_origin
        .show(owner, log.is_some(), &page, window, cx);
    jump.form_origin.show(owner, fields_open, &page, window, cx);
    host.reader(root).set_fields_focused(
        (log.is_some() && log_focused) || field_focused || (writable && text_focused),
    );
    column = column.children(log.map(|log| log_field(root, host, id, log, cx)));
    if !stories::is_story(item)
        && !duplicate
        && let Some(shared) = &shared
    {
        column = column.children(super::stories::for_note(shared, at, host, cx));
    }
    let file_line = file_line && !in_menu;
    column = column.child(faults.draw(host, item, index.shares_name(at), file_line, campaign, cx));
    let mut empty_values = false;
    if item.entry.kind == "world" {
        let rows = match duplicate {
            true => Reader::duplicate_rows(item, index),
            false => host.reader(root).value_rows(item, index),
        };
        empty_values =
            !duplicate && rows.is_empty() && !fields_open && !crate::world::fights(&item.entry);
        column = if duplicate {
            column.child(values::read_only(host, item, index, rows, window, cx))
        } else if empty_values {
            column
        } else {
            column.child(values::values(root, host, item, index, rows, window, cx))
        };
    }
    if world && !facts.has_prose && !writable {
        let none = kit::secondary_text("Nothing written yet.");
        column = column.child(div().pt(theme::L).child(none));
        empty_values = false;
    }
    let text = writable.then(|| text_editor(root, host, item, index, campaign, window, cx));
    if host == Host::World && world {
        let focus = &mut root.pages.world.focus_answer;
        let page = &root.app.world_page;
        column = column.children(connections::note_questions(page, index, at, focus, cx));
    }
    if stories::empty_sections(item) {
        column = column.child(kit::help(stories::SECTION_HELP));
    }
    let inline = !beside && (host == Host::Lookup || !root.pages.world.hide_connections);
    let plain = item.is_note();
    if plain {
        column = column.children(properties(host, item));
    }
    let history = (!plain)
        .then(|| super::super::trackers::history::render(root, host, &item.entry, window, cx));
    let related = inline.then(|| connections::related(root, host, item, index, cx));
    column = match shared {
        Some(shared) if plain => column
            .child(plain_text(root, host, (shared, at), text, cx))
            .children(related),
        Some(shared) => {
            let related = kit::v_flex().children(history.flatten()).children(related);
            let unflagged = facts.unflagged.clone();
            let entry = (shared, at, unflagged);
            column.child(entry_text(
                root,
                host,
                entry,
                (empty_values, text),
                related,
                cx,
            ))
        }
        None => column.children(related),
    };
    if world && writable {
        column = column.child(make_type(root, host, item, cx));
    }
    column
        .child(kit::markdown::select::end())
        .into_any_element()
}

fn entry_text(
    root: &mut SplatRoot,
    host: Host,
    (index, at, unflagged): (
        Arc<ContentIndex>,
        usize,
        Option<Arc<crate::design::memo::Revised<splat::content::Entry>>>,
    ),
    (empty_values, text): (bool, Option<AnyElement>),
    related: impl IntoElement,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let item = &index.items[at];
    let id = item.entry.id;
    let own = item.revision();
    let words = (
        unflagged.as_ref().map_or(own, |entry| entry.revision()),
        own,
    );
    let go = kit::on_edit(cx, move |root, to: &EntryLink| {
        if let Some((_, index)) = super::world(root)
            && let Some(to) = to.place_in(&index)
            && let Some(nav) = host.reader(root).go_to(to)
        {
            host.take_nav(root, nav, &index);
        }
    });
    let links = entry::index_links(index.clone());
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
            EntryText::read(
                &item.entry.name,
                Some(entry),
                reading,
                &item.entry.body,
                source,
            )
        },
        links,
    );
    view.empty_value_block(empty_values)
        .when_some(text, |view, text| match host {
            Host::World => view.editor(text),
            Host::Lookup => view.text(text),
        })
        .related(related)
        .on_open(move |link, window, cx| go(link, window, cx))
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
    kit::on_edit(cx, move |root, to: &Destination| {
        if let Some((_, index)) = super::world(root)
            && let Some(nav) = host.reader(root).follow_to(&index, to)
        {
            host.take_nav(root, nav, &index);
        }
    })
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
    let texts = root.app.world_notes.texts();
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
    let texts = root.app.world_notes.texts();
    texts.step(campaign, id, place, back);
    cx.notify();
    texts.snapshot(campaign, id)
}

pub(crate) fn resume_task(
    id: Uuid,
    cx: &Context<SplatRoot>,
) -> impl Fn(&str, usize, &mut gpui::App) -> bool + use<> {
    let root = cx.weak_entity();
    move |body, at, cx| {
        let resumed = root.update(cx, |root, cx| {
            let Some(index) = root.app.lookup.index() else {
                return false;
            };
            let inline = root.app.page == crate::Page::World
                && !root.app.lookup.open
                && !root.pages.world.hide_connections;
            let page = &mut root.app.world_page;
            if !page.resume_task(&index, id, body, at, inline) {
                return false;
            }
            root.app.lookup.close();
            root.app.page = crate::Page::World;
            root.pages.world.focus_answer = true;
            cx.notify();
            true
        });
        resumed.unwrap_or(true)
    }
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
) -> AnyElement {
    let (id, campaign_id, place) = (item.entry.id, campaign.id, host.place());
    let texts = root.app.world_notes.texts().clone();
    let view = match texts.view(campaign, item, place) {
        Ok(view) => view,
        Err(error) => {
            let message = kit::Message::new(kit::Tone::Error, error);
            return message.small().into_any_element();
        }
    };
    let now = &view.snapshot;
    let can_log = host.reader(root).can_log(item, index);
    let new_note = host.reader(root).take_text_focus(id);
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
    let follow = kit::on_edit(cx, move |root, note: &str| {
        if let Some((_, index)) = super::world(root)
            && let Some(nav) = host.reader(root).follow(&from, &index, note)
        {
            host.take_nav(root, nav, &index);
        }
    });
    let (on_edit, on_step) = (cx.weak_entity(), cx.weak_entity());
    let links = crate::gui::links::Host::World(id);
    let links = crate::gui::links::links_in(root, cx, links, host == Host::World);
    let editor_id = host.id(("world-text", id.as_u128() as u64));
    let editor = kit::NoteEditor::new(editor_id, now.clone(), links)
        .handle(&handle)
        .when(host == Host::Lookup, |editor| {
            editor.prose_width(theme::READER_MEASURE)
        })
        .resume_task(resume_task(id, cx))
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
                let on_table = table_acts(host, id, cx);
                editor.on_table(move |act, window, cx| on_table(&act, window, cx))
            },
        )
        .scroll_in(&scroll)
        .when(!view.words.is_empty(), |editor| editor.lands(&landing))
        .find(&find)
        .on_note_link(follow)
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
    let escape = move |root: &mut SplatRoot,
                       event: &gpui::KeyDownEvent,
                       window: &mut Window,
                       cx: &mut Context<SplatRoot>| {
        let key = &event.keystroke;
        if !selected && key.key == "escape" && !key.modifiers.modified() {
            window.focus(&root.focus, cx);
            cx.stop_propagation();
            cx.notify();
        }
    };
    let warning = |words: String| kit::Message::new(kit::Tone::Warning, words).small();
    kit::v_flex()
        .gap(theme::S)
        .w_full()
        .children(not_found.map(warning))
        .child(kit::markdown::select::editor())
        .child(
            div()
                .w_full()
                .track_focus(&focus)
                .on_key_down(cx.listener(escape))
                .child(editor),
        )
        .child(kit::markdown::select::end())
        .children(text_state(root, host, item, campaign_id, view, window, cx))
        .into_any_element()
}

/// What stands between the words in the editor and their file.
fn text_state(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    campaign: Uuid,
    view: TextView,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let id = item.entry.id;
    let warning = |words: String| kit::Message::new(kit::Tone::Warning, words).small();
    let (disk, seen_at) = match view.state {
        TextState::Conflict { disk, seen_at } => (disk, seen_at),
        state => {
            host.jump(root).comparing = false;
            return match state {
                TextState::Writing => match view.read_only {
                    Some(words) => Some(warning(words.to_owned()).into_any_element()),
                    None => view.saved.then(|| {
                        let saved = theme::colors().document.saved;
                        let saved = kit::Status::new(icons::OK, "Text saved to file", saved);
                        kit::status(&saved).into_any_element()
                    }),
                },
                TextState::Failed(words) if !root.has_draft_warning(campaign, id) => {
                    let retry = host.id("world-text-retry");
                    let retry = SplatRoot::retry_text(retry, campaign, id, cx);
                    let message = kit::Message::new(kit::Tone::Error, words);
                    Some(message.small().action(retry).into_any_element())
                }
                TextState::Missing => Some(
                    warning(format!(
                        "{} is gone from its folder. Your text waits here until it is back.",
                        item.entry.path
                    ))
                    .into_any_element(),
                ),
                _ => None,
            };
        }
    };
    let comparing = host.jump(root).comparing;
    let name = item.entry.name.clone();
    let revision = view.snapshot.revision;
    let draft = view.snapshot.words;
    let compared = comparing.then(|| {
        let comparison = host.id(("world-text-conflict", seen_at));
        let comparison = kit::DraftComparison::new(comparison, draft.clone(), disk);
        let height = window.viewport_size().height * 0.4;
        div().h(height).child(comparison)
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
    let choose = move |root: &mut SplatRoot, campaign: &Campaign, overwrite: bool| {
        let texts = root.app.world_notes.texts();
        if !texts.same_conflict(campaign.id, id, seen_at, revision) {
            let changed = "The note changed again. Look at both versions, then choose.";
            host.reader(root).acts.refuse(changed);
        } else if overwrite {
            host.reader(root).overwrite_text(id);
        } else {
            host.reader(root).reload_text(id, &name);
        }
        host.jump(root).resume_text = Some(id);
    };
    let message = conflict_message(words, part, draft, false, Some(toggle), cx, choose);
    let column = kit::v_flex().gap(theme::S).w_full().child(message);
    Some(column.children(compared).into_any_element())
}

fn title_line(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    index: &ContentIndex,
    campaign: &Campaign,
    file: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let id = item.entry.id;
    let read = theme::Density::Read;
    let unsaved = root.app.world_note_unsaved(id);
    let pinned = host == Host::World || root.app.lookup.reading_section().is_none();
    let pin = host.id("world-pin");
    let pin = pinned
        .then(|| crate::gui::pages::screen::placement::pin_button(root, id, pin, cx))
        .flatten();
    let reader = host.reader(root);
    let facts = reader.title_facts(item, index);
    let logging = reader.log_view(item, index).is_some();
    let mut actions = Vec::new();
    if let Some(start) = &facts.start {
        let start = kit::Button::quiet(host.id("world-start-fight"), "Start fight")
            .icon(icons::RUN)
            .density(read)
            .name(format!("Start a fight with {}", start.name))
            .blocked(reader.start_blocked)
            .on_click(on_note(cx, host, id, |reader, _| reader.press_fight()));
        actions.push(start.into_any_element());
    }
    if let Some(add) = &facts.add {
        let button = kit::Button::quiet(host.id("world-add-to-fight"), "Add to fight");
        let button = match add.addition(id) {
            Some(_) => button,
            None => button.opens_form(),
        };
        let button = button
            .icon(icons::ADD)
            .density(read)
            .name(format!("Add {} to the fight", add.name))
            .on_click(on_note(cx, host, id, |reader, _| reader.press_fight()));
        actions.push(button.into_any_element());
    }
    actions.extend(pin);
    if facts.add_log {
        if !logging {
            let add = kit::Button::quiet(host.id("world-add-to-log"), "Add to Log")
                .icon(icons::ADD_TO_LOG)
                .density(read)
                .on_click(on_note(cx, host, id, |reader, _| reader.add_to_log()));
            actions.push(add.into_any_element());
        }
        if !logging
            && stories::is_story(item)
            && !index.duplicate_world.contains_key(&item.entry.path)
            && let Some(shared) = root.app.lookup.index()
            && shared.generation() == index.generation()
            && let Some(at) = index.position(id)
        {
            actions.extend(super::stories::for_note(&shared, at, host, cx));
        }
    }
    let files = file.then(|| {
        let path = campaign.path.join(&item.entry.path);
        let edit = kit::OpenFile::Edit(path.clone());
        let show = kit::OpenFile::Show(path);
        let open = |label: &'static str, file: kit::OpenFile, cx: &mut Context<SplatRoot>| {
            let open = cx.listener(move |root, _, _, cx| root.open_file(&file, cx));
            kit::MenuItem::new(label).on_click(open)
        };
        let path = item.entry.path.clone();
        [
            open(crate::design::outcome::EDIT_IN_OBSIDIAN, edit, cx).detail(path),
            open(crate::design::outcome::SHOW_FILE, show, cx),
        ]
    });
    if edit::editable_text(item, index) {
        actions.push(sections::menu(root, host, campaign.id, id, cx).into_any_element());
    }
    if host == Host::World {
        actions.extend(super::files::title_menu(root, id, files, cx));
        if root.pages.world.list.copied_title(id) {
            actions.push(kit::secondary_text("Copied").into_any_element());
        }
        if root.pages.world.hide_connections && connections::any(root, item, index) {
            let show = kit::Button::quiet("world-show-connections", "Show connections")
                .density(read)
                .on_click(kit::clicked(cx, |root| {
                    root.pages.world.hide_connections = false;
                }));
            actions.push(show.into_any_element());
        }
    } else if let Some([edit, show]) = files {
        let menu = host.id(("world-file-menu", id.as_u128() as u64));
        let menu = kit::MenuButton::more(menu, host.id("world-file-more"), &item.entry.name);
        actions.push(menu.item(edit).item(show).into_any_element());
    }
    let head = if host == Host::Lookup && !item.is_world_note() && item.entry.kind != "world" {
        entry::lookup_head(item, &facts.title, cx)
    } else {
        entry::title_with_art(&facts.title, &facts.kind_line, Some(&item.entry), cx)
    };
    let width = match host {
        Host::Lookup => theme::READER_MEASURE,
        Host::World => theme::LIST_MEASURE,
    };
    let row = kit::wrapping_row().gap(theme::XS).children(actions);
    kit::v_flex()
        .w_full()
        .child(
            div()
                .min_w_0()
                .max_w_full()
                .child(div().max_w(width).child(head)),
        )
        .child(row.when(unsaved, |row| {
            row.child(kit::unsaved_mark(host.id("world-title-unsaved")))
        }))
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
            window.focus(&root.focus, cx);
        }
    });
    // Escape closes an empty line only: the words stay.
    let empty_line = view.words.is_empty();
    let escape = on_key(cx, move |root, _, _, window, cx| {
        if empty_line {
            host.reader(root).discard_log();
        }
        window.focus(&root.focus, cx);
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
        .on_change(on_words(cx, move |root, words| {
            let reader = host.reader(root);
            if reader.showing() == Some(id) {
                reader.set_log_words(words);
            }
        }))
        .on_enter(enter)
        .on_escape(escape);
    let add = if reminder { "Log and clear" } else { "Add" };
    let add = kit::Button::secondary(host.id("world-log-add"), add)
        .density(read)
        .blocked(empty.then_some("Type a Log line first."))
        .on_click(on_note(cx, host, id, |reader, _| reader.save_log()));
    let use_current = view.use_current.map(|label| {
        let now = kit::Button::quiet(host.id("world-log-now"), label);
        let now = now.on_click(on_note(cx, host, id, |reader, _| {
            reader.use_current_stamp()
        }));
        kit::button::line([now])
    });
    let next = view.more.then(|| {
        kit::Button::quiet(host.id("world-next-log"), "Next Log draft").on_click(on_note(
            cx,
            host,
            id,
            |reader, _| reader.next_log(),
        ))
    });
    let moved = view.moved.then(|| {
        let label = "Log and clear moved reminder";
        kit::Button::secondary(host.id("world-log-moved"), label).on_click(on_note(
            cx,
            host,
            id,
            |reader, _| reader.reconnect_reminder(),
        ))
    });
    let reminder = view.reminder;
    let reminder = reminder.map(|words| kit::secondary_text(format!("DM only · {words}")).w_full());
    let focus = focus_of(&mut host.jump(root).log, cx);
    kit::wrapping_row()
        .gap(theme::S)
        .pt(theme::S)
        .max_w(theme::READER_MEASURE)
        .children(reminder)
        .children(use_current)
        .children(view.stamp.map(kit::secondary_text))
        .child(
            div()
                .flex_1()
                .min_w(px(160.0))
                .track_focus(&focus)
                .child(field),
        )
        .child(kit::button::inline_form_actions(cancel, add))
        .children(next)
        .children(moved)
        .relative()
        .children(reveal.then(|| kit::reveal::reveal(kit::reveal::Align::Least)))
        .into_any_element()
}

/// What is wrong with the file of a note, and the acts that repair it.
struct Faults {
    flags: Vec<(String, String)>,
    copies: Vec<(crate::content_workspace::DuplicateCopy, String, String)>,
    renamed: Option<String>,
    warnings: Vec<String>,
}

impl Faults {
    fn of(item: &Item, index: &ContentIndex, warnings: Vec<String>) -> Self {
        Self {
            flags: crate::world::reader::flag_words(&item.entry),
            copies: crate::world::reader::separations(item, index),
            renamed: crate::world::renamed_file(item, index),
            warnings,
        }
    }

    fn none(&self) -> bool {
        self.flags.is_empty()
            && self.copies.is_empty()
            && self.renamed.is_none()
            && self.warnings.is_empty()
    }

    fn draw(
        self,
        host: Host,
        item: &Item,
        shared_name: bool,
        file_line: bool,
        campaign: &Campaign,
        cx: &mut Context<SplatRoot>,
    ) -> gpui::Div {
        let id = item.entry.id;
        let read = theme::Density::Read;
        let warning = |words: String| kit::Message::new(kit::Tone::Warning, words);
        let mut column = kit::v_flex().gap(theme::S).max_w(theme::READER_MEASURE);
        if file_line {
            let path = campaign.path.join(&item.entry.path);
            let edit = kit::OpenFile::Edit(path.clone()).link(host.id("world-file-edit"));
            let show = kit::OpenFile::Show(path).link(host.id("world-file-show"));
            let words = kit::secondary_text(item.entry.path.clone())
                .when(!shared_name, |words| words.truncate());
            let row = kit::wrapping_row().gap_x(theme::S).pt(theme::XS);
            column = column.child(row.child(words).child(edit).child(show));
        }
        for (at, (short, whole)) in self.flags.into_iter().enumerate() {
            let line = div()
                .id(host.id(("world-notice", at)))
                .tooltip(kit::tooltip::tip(SharedString::from(whole)));
            column = column.child(line.child(warning(short)));
        }
        if let Some(stem) = self.renamed {
            let name = &item.entry.name;
            let mut message = warning(format!("The file is {stem}.md, but the name is {name}."));
            let note = kit::Button::secondary(
                host.id("world-rename-note"),
                format!("Rename the note to {stem}"),
            );
            let note = note.density(read);
            message = message.action(note.on_click(on_note(cx, host, id, move |reader, _| {
                reader.rename_note(&stem);
            })));
            if let Some(to) = crate::world::files::renamed_path(&item.entry.path, name) {
                let to = to.rsplit('/').next().unwrap_or(&to).to_owned();
                let file = kit::Button::secondary(
                    host.id("world-rename-file"),
                    format!("Rename the file to {to}"),
                );
                let rename = act(cx, move |root, _, index, _, _| {
                    if let Some(note) = Note::of(index, id) {
                        super::footer::protect(root, None);
                        root.app.world_page.files.rename_file(&note);
                    }
                });
                message = message.action(file.density(read).on_click(rename));
            }
            column = column.child(message);
        }
        if !self.copies.is_empty() {
            let words = "These two files claim to be the same note.";
            let mut block = kit::v_flex()
                .gap(theme::XS)
                .pb(theme::M)
                .child(warning(words.to_owned()));
            for (at, (copy, label, consequence)) in self.copies.into_iter().enumerate() {
                let separate = kit::Button::secondary(host.id(("world-separate", at)), label)
                    .density(read)
                    .on_click(on_note(cx, host, id, move |reader, _| {
                        reader.separate(&copy)
                    }));
                let choice = kit::v_flex()
                    .pl(theme::S + theme::ICON_SLOT)
                    .items_start()
                    .gap(theme::XS)
                    .child(separate);
                block = block.child(choice.child(kit::help(consequence)));
            }
            column = column.child(block);
        }
        column.children(self.warnings.into_iter().map(warning))
    }
}

fn table_acts(host: Host, id: Uuid, cx: &mut Context<SplatRoot>) -> OnTable {
    std::rc::Rc::new(cx.listener(
        move |root: &mut SplatRoot, act: &crate::roll_table::TableAct, _, cx| {
            let reader = host.reader(root);
            if reader.showing() == Some(id) {
                reader.press_table(act.clone());
                cx.notify();
            }
        },
    ))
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

fn make_type(
    root: &mut SplatRoot,
    host: Host,
    item: &Item,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use crate::world::{BUILTINS, TYPE_HELP, TYPE_STORAGE, WorldType, type_label, world_type};
    let id = item.entry.id;
    let number = id.as_u128() as u64;
    let plain = item.is_world_note();
    let current = world_type(&item.entry);
    let words = host.reader(root).other_type.clone();
    let other = WorldType::from_words(&words);
    let show_other = !other.is_none() && other != current;
    let make = |cx: &mut Context<SplatRoot>, key: &str, label: String, kind: WorldType| {
        let key = SharedString::from(format!("world-make-{key}"));
        let new_type = type_label(&kind);
        let question = if plain {
            format!("Give this note the type “{new_type}”?")
        } else {
            let current = type_label(&current);
            format!("Change type from “{current}” to “{new_type}”?")
        };
        let keep = match plain {
            true => "Keep plain note",
            false => "Keep current type",
        };
        let button = host.id(gpui::ElementId::NamedInteger(key.clone(), number));
        let button = kit::Button::quiet(button, format!("{label}…")).density(theme::Density::Read);
        let make = kit::MenuItem::new(label).rule_before();
        kit::MenuButton::new(host.id(gpui::ElementId::Name(key)), button)
            .heading(question)
            .item(kit::MenuItem::new(keep).on_click(|_, _, _| {}))
            .item(make.on_click(on_note(cx, host, id, move |reader, _| {
                reader.make_type(&kind);
            })))
    };
    let types = BUILTINS
        .iter()
        .filter(|entry| entry.key != current.as_str());
    let types: Vec<_> = types
        .map(|entry| make(cx, entry.key, format!("Make {}", entry.label), entry.kind()))
        .collect();
    let field = kit::TextField::new(host.id(("world-other-type", number)), words)
        .name("Another type")
        .on_enter(on_key(cx, move |_, _, _, window, cx| {
            if show_other {
                kit::menu::open_popup(host.id("world-make-other"), window, cx);
            }
        }))
        .on_change(on_words(cx, move |root, words| {
            words.clone_into(&mut host.reader(root).other_type);
        }));
    let example = Some("A word of your own, such as faction.".into());
    let field = kit::field("Another type", example, None, field);
    let (title, help) = if plain {
        ("Give this note a type", TYPE_HELP)
    } else {
        (
            "Change type",
            "The new type changes which fields you see. Your text, file and existing values stay in place.",
        )
    };
    let other = show_other.then(|| {
        make(
            cx,
            "other",
            format!("Make {}", other.as_str()),
            other.clone(),
        )
    });
    let storage = plain.then(|| {
        let storage = host.id(("world-type-storage", number));
        kit::QuietSection::new(storage, "Technical details").child(kit::help(TYPE_STORAGE))
    });
    let section = kit::QuietSection::new(host.id(("world-make-type", number)), title)
        .child(kit::help(help))
        .child(kit::wrapping_row().gap(theme::S).children(types))
        .child(div().max_w(theme::FORM_WIDTH).child(field))
        .when_some(other, |section, other| section.child(other))
        .when_some(storage, |section, storage| section.child(storage));
    div().pt(theme::M).child(section).into_any_element()
}
